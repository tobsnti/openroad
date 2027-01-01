//! Which guild holds which fortress (`0x385F`): of all of them when the character comes into
//! the world, and of one when a guild takes it. The banner of a fortress town and the world map
//! say it. The war for them is kept too, as far as the notices and the counters of the player
//! need it, and what the NPCs of a fortress say of the application for it, of its tax and of its
//! structures.

use std::collections::BTreeMap;
use std::time::Duration;

use bevy::prelude::*;
use packets::agent::guild_crest::CrestUpdate;
use packets::agent::siege::{FortressStatus, SiegeUpdate, StructureStatus};
use packets::agent::siege_request::{
    BuildTime, ForgeInfo, OwnApplication, PlanTime, SiegeDone, SiegeResponse, SiegeReturnResponse,
};

use super::guild::crest::{worn, Crests};
use super::guild::GuildRoster;
use crate::plugins::error_text::Refusal;
use crate::scenes::SceneState;

/// The bit of the war in the phases of the list.
const WAR: u8 = 1;

/// How long the heart of a fortress stays shut once the towers of its seal have fallen
/// [F OpenVSRO, e404152d5].
const SEAL_SECONDS: u64 = 180;

/// The posts for the battle, a bit each: the master, the deputy and the administrator of the
/// battle.
const BATTLE_POSTS: u8 = 1 | 2 | 4;

/// By the ids of `siegefortress.txt`.
#[derive(Resource, Default, Clone, Debug, PartialEq)]
pub struct FortressHolders(BTreeMap<u32, Holder>);

#[derive(Clone, Debug, PartialEq)]
pub struct Holder {
    pub guild: String,
    pub master: String,
    /// What the guild says of itself, for everybody to read.
    pub greeting: String,
    pub crests: Crests,
}

impl FortressHolders {
    /// `None` for a fortress that nobody holds.
    pub fn of(&self, fortress_id: u32) -> Option<&Holder> {
        let holder = self.0.get(&fortress_id)?;
        (!holder.guild.is_empty()).then_some(holder)
    }

    /// The fortress that the guild of this name holds.
    pub fn held_by(&self, guild: &str) -> Option<u32> {
        let mut all = self.0.iter();
        all.find(|(_, holder)| holder.guild == guild)
            .map(|(id, _)| *id)
    }

    /// The posts of the player `name` in the guild that holds the fortress, a bit for each.
    /// `None` if its guild does not hold it.
    pub fn post(&self, fortress_id: u32, roster: &GuildRoster, name: &str) -> Option<u8> {
        let guild = roster.data.as_ref()?;
        let holds = self.of(fortress_id)?.guild == guild.name;
        let post = roster.member(name).map_or(0, |own| own.fortress_position);
        holds.then_some(post)
    }

    /// Whether one of them is for the battle: the master, the deputy or the administrator of
    /// the battle [F OpenVSRO, e404152d5].
    pub fn battle_post(&self, fortress_id: u32, roster: &GuildRoster, name: &str) -> Option<bool> {
        let post = self.post(fortress_id, roster, name)?;
        Some(post & BATTLE_POSTS != 0)
    }

    /// Whether the player's guild or one of its union holds the fortress.
    pub fn is_held_by_kin(&self, fortress_id: u32, roster: &GuildRoster) -> bool {
        let Some(holder) = self.of(fortress_id) else {
            return false;
        };
        let own = roster.data.as_ref();
        own.is_some_and(|own| own.name == holder.guild)
            || roster.allies().iter().any(|ally| ally.name == holder.guild)
    }

    #[cfg(test)]
    pub fn with(fortress_id: u32, guild: &str, master: &str) -> Self {
        let [guild, master] = [guild, master].map(str::to_owned);
        let crests = Crests::default();
        let holder = Holder {
            guild,
            master,
            greeting: String::new(),
            crests,
        };
        Self([(fortress_id, holder)].into())
    }

    #[cfg(test)]
    pub fn wearing(mut self, fortress_id: u32, crests: Crests) -> Self {
        let holder = self.0.get_mut(&fortress_id);
        holder.expect("somebody holds it").crests = crests;
        self
    }

    #[cfg(test)]
    pub fn greeting(mut self, fortress_id: u32, text: &str) -> Self {
        let holder = self.0.get_mut(&fortress_id);
        holder.expect("somebody holds it").greeting = text.to_owned();
        self
    }
}

/// Only another holder is a change: the list comes again after every teleport.
fn on_siege_update(mut reader: MessageReader<SiegeUpdate>, mut holders: ResMut<FortressHolders>) {
    for update in reader.read().cloned() {
        let mut now = holders.clone();
        match update {
            SiegeUpdate::Fortresses { fortresses, .. } => {
                let holder = |one: FortressStatus| Holder {
                    guild: one.guild,
                    master: one.master,
                    greeting: one.greeting,
                    crests: Crests {
                        guild: worn(one.guild_id, one.crest),
                        union: worn(one.union_id, one.union_crest),
                    },
                };
                let all = fortresses.into_iter();
                now.0 = all.map(|one| (one.fortress_id, holder(one))).collect();
            }
            SiegeUpdate::Taken {
                fortress_id,
                guild,
                master,
                greeting,
                guild_id,
                crest,
                union_id,
                union_crest,
                ..
            } => {
                let crests = Crests {
                    guild: worn(guild_id, crest),
                    union: worn(union_id, union_crest),
                };
                let holder = Holder {
                    guild,
                    master,
                    greeting,
                    crests,
                };
                now.0.insert(fortress_id, holder);
            }
            _ => continue,
        }
        holders.set_if_neq(now);
    }
}

/// A guild that changes its crest, or that of its union, changes the one on its fortress.
fn on_crest_updates(mut reader: MessageReader<CrestUpdate>, mut holders: ResMut<FortressHolders>) {
    for update in reader.read() {
        let mut now = holders.clone();
        for holder in now.0.values_mut() {
            match update {
                CrestUpdate::Guild {
                    guild_id,
                    guild_name,
                    revision,
                } if holder.guild == *guild_name => {
                    holder.crests.guild = worn(*guild_id, *revision);
                }
                CrestUpdate::Union {
                    union_id,
                    guild_names,
                    revision,
                } if guild_names.contains(&holder.guild) => {
                    holder.crests.union = worn(*union_id, *revision);
                }
                _ => {}
            }
        }
        holders.set_if_neq(now);
    }
}

/// The war as the player has it. The counters hold the time they end at, so that nobody has to
/// count them down.
#[derive(Resource, Default, Debug, PartialEq)]
pub struct FortressWar {
    pub on: bool,
    /// The fortress that the player's guild holds or has applied for, 0 for none.
    pub own_fortress: u32,
    /// By fortress: when attackers may come in again, and when its heart can be struck.
    closed_until: BTreeMap<u32, Duration>,
    sealed_until: BTreeMap<u32, Duration>,
    /// By fortress and place, as the last list of the fortress has it.
    structures: BTreeMap<(u32, u32), StructureStatus>,
    /// The guilds that defend the fortress the player is in, by the last list of them.
    defenders: Vec<u32>,
    /// How many the player has killed in this war, and how often it died.
    pub kills: u32,
    pub deaths: u32,
}

impl FortressWar {
    /// For how many seconds more no attacker comes into `fortress`, 0 if they may.
    pub fn closed_for(&self, fortress_id: u32, now: Duration) -> u32 {
        seconds_left(self.closed_until.get(&fortress_id), now)
    }

    /// For how many seconds more the heart of `fortress` cannot be struck, 0 if it can.
    pub fn sealed_for(&self, fortress_id: u32, now: Duration) -> u32 {
        seconds_left(self.sealed_until.get(&fortress_id), now)
    }

    /// Whether the guild defends the fortress that the player is in.
    pub fn is_defended_by(&self, guild_id: u32) -> bool {
        self.defenders.contains(&guild_id)
    }

    /// Whether any guild does.
    pub fn is_defended(&self) -> bool {
        !self.defenders.is_empty()
    }

    /// What stands at the place of the fortress, as the last list of its structures says.
    pub fn structure_at(&self, fortress_id: u32, place: u32) -> Option<&StructureStatus> {
        self.structures.get(&(fortress_id, place))
    }

    /// All that stands in the fortress, by its places.
    pub fn structures_of(&self, fortress_id: u32) -> impl Iterator<Item = &StructureStatus> {
        let places = (fortress_id, 0)..=(fortress_id, u32::MAX);
        self.structures.range(places).map(|(_, one)| one)
    }

    #[cfg(test)]
    pub fn with_structure(mut self, fortress_id: u32, place: u32, ref_id: u32) -> Self {
        let one = StructureStatus {
            place,
            ref_id,
            ..default()
        };
        self.structures.insert((fortress_id, place), one);
        self
    }

    #[cfg(test)]
    pub fn with_defenders(mut self, guilds: impl Into<Vec<u32>>) -> Self {
        self.defenders = guilds.into();
        self
    }
}

/// A part of a second counts as a whole one: the counter shows 1 until it is over.
fn seconds_left(until: Option<&Duration>, now: Duration) -> u32 {
    let left = until.map_or(Duration::ZERO, |until| until.saturating_sub(now));
    (left.as_secs() + u64::from(left.subsec_nanos() > 0)) as u32
}

/// What the war announces and the list of the fortresses says of it. The war ends for the guild
/// with it, whatever it held [F OpenVSRO, e404152d5].
pub fn on_war_update(
    mut reader: MessageReader<SiegeUpdate>,
    mut war: ResMut<FortressWar>,
    time: Res<Time>,
) {
    let now = time.elapsed();
    let ends_in = |seconds: u64| now + Duration::from_secs(seconds);
    for update in reader.read() {
        match update {
            SiegeUpdate::Fortresses {
                fortresses,
                phases,
                own_fortress,
            } => {
                war.on = phases & WAR != 0;
                war.own_fortress = *own_fortress;
                let ends = |one: &FortressStatus, seconds: Option<u32>| {
                    Some((one.fortress_id, ends_in(seconds?.into())))
                };
                war.closed_until = fortresses
                    .iter()
                    .filter_map(|one| ends(one, one.closed_for))
                    .collect();
                war.sealed_until = fortresses
                    .iter()
                    .filter_map(|one| ends(one, one.heart_guarded_for))
                    .collect();
            }
            SiegeUpdate::WarBegins => war.on = true,
            SiegeUpdate::WarEnds => {
                war.on = false;
                war.own_fortress = 0;
                war.closed_until.clear();
                war.sealed_until.clear();
                war.defenders.clear();
                (war.kills, war.deaths) = (0, 0);
            }
            SiegeUpdate::Score { kills, deaths, .. } => {
                (war.kills, war.deaths) = (*kills, *deaths);
            }
            SiegeUpdate::Defenders { guilds, .. } => war.defenders.clone_from(guilds),
            SiegeUpdate::SealBroken { fortress_id } => {
                war.sealed_until.insert(*fortress_id, ends_in(SEAL_SECONDS));
            }
            SiegeUpdate::Applied { fortress_id, .. } => war.own_fortress = *fortress_id,
            SiegeUpdate::Withdrawn { .. } => war.own_fortress = 0,
            SiegeUpdate::Structures {
                fortress_id,
                structures,
            } => {
                war.structures
                    .retain(|(fortress, _), _| fortress != fortress_id);
                let places = structures
                    .iter()
                    .map(|one| ((*fortress_id, one.place), one.clone()));
                war.structures.extend(places);
            }
            _ => {}
        }
    }
}

/// What an official of the fortresses has told of the next war and of the application for it
/// (0xB05E 6 to 8), for the window that shows it. `None` while that window is closed: the plan
/// opens it and its close clears it.
#[derive(Resource, Default, Clone, Debug, PartialEq)]
pub struct FortressApplication(pub Option<Application>);

#[derive(Clone, Debug, PartialEq)]
pub struct Application {
    /// When the next war is, and when its applications are taken. `None` without a plan: the
    /// server then sends zeros.
    pub war: Option<[PlanTime; 2]>,
    pub applications: Option<[PlanTime; 2]>,
    /// What the guild of the player applied for.
    pub own: Option<OwnApplication>,
}

/// What a manager of the fortresses has told of the tax of one (0xB05E 0 to 2), for the window
/// that shows it. `None` while that window is closed, as with [`FortressApplication`].
#[derive(Resource, Default, Clone, Copy, Debug, PartialEq)]
pub struct FortressTax(pub Option<Tax>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tax {
    pub fortress_id: u32,
    /// From -20 to 20.
    pub percent: i16,
    /// The gold that came in.
    pub chest: i64,
}

/// A new rate and gold that was taken out change what an open window shows.
fn on_tax(mut answers: MessageReader<SiegeResponse>, mut tax: ResMut<FortressTax>) {
    for answer in answers.read() {
        let SiegeResponse::Done(done) = answer else {
            continue;
        };
        let now = match *done {
            SiegeDone::TaxChest {
                fortress_id,
                percent,
                chest,
            } => Some(Tax {
                fortress_id,
                percent,
                chest,
            }),
            SiegeDone::TaxSet { percent } => tax.0.map(|shown| Tax { percent, ..shown }),
            SiegeDone::TaxTaken { gold } => tax.0.map(|shown| Tax {
                chest: shown.chest - gold,
                ..shown
            }),
            _ => continue,
        };
        tax.set_if_neq(FortressTax(now));
    }
}

/// What the smith or the trainer of a fortress makes (0xB05E 13 to 20), for the window that shows
/// it. `None` while that window is closed, as with [`FortressApplication`].
#[derive(Resource, Default, Clone, Debug, PartialEq)]
pub struct FortressForge(pub Option<Forge>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Forge {
    pub fortress_id: u32,
    pub maker: Maker,
    pub job: Option<Job>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Maker {
    Smith,
    Trainer,
}

/// The one order there is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub item: u32,
    /// So many have not been taken yet.
    pub count: u16,
    /// In the client's time, as the server says how long it still takes.
    pub done_at: Duration,
}

/// An order that is given, called off or taken changes what an open window shows.
fn on_forge(
    mut answers: MessageReader<SiegeResponse>,
    mut forge: ResMut<FortressForge>,
    time: Res<Time>,
) {
    let job = |item, count, seconds: i64| Job {
        item,
        count,
        done_at: time.elapsed() + Duration::from_secs(seconds.max(0) as u64),
    };
    for answer in answers.read() {
        let SiegeResponse::Done(done) = answer else {
            continue;
        };
        let opens = |maker, info: &ForgeInfo| Forge {
            fortress_id: info.fortress_id,
            maker,
            job: info
                .job
                .as_ref()
                .map(|now| job(now.item, now.count, now.seconds)),
        };
        let now = match done {
            SiegeDone::Forge(info) => Some(opens(Maker::Smith, info)),
            SiegeDone::Training(info) => Some(opens(Maker::Trainer, info)),
            SiegeDone::ForgeOrdered(new) | SiegeDone::TrainingOrdered(new) => {
                let job = Some(job(new.item, new.count, new.seconds));
                forge.0.clone().map(|shown| Forge { job, ..shown })
            }
            SiegeDone::ForgeCancelled(_) | SiegeDone::TrainingCancelled(_) => {
                forge.0.clone().map(|shown| Forge { job: None, ..shown })
            }
            SiegeDone::ForgeCollected(taken) | SiegeDone::TrainingCollected(taken) => {
                let left = |job: Job| {
                    let count = job.count.saturating_sub(taken.count);
                    (count > 0).then_some(Job { count, ..job })
                };
                forge.0.clone().map(|shown| Forge {
                    job: shown.job.and_then(left),
                    ..shown
                })
            }
            _ => continue,
        };
        forge.set_if_neq(FortressForge(now));
    }
}

fn span(from: &PlanTime, to: &PlanTime) -> Option<[PlanTime; 2]> {
    let zero = PlanTime::default();
    (*from != zero || *to != zero).then(|| [from.clone(), to.clone()])
}

/// The plan, and the application of the guild, are those of the last answer. A yes to an
/// application or to taking it back changes that application, and only in an open window.
fn on_application(
    mut answers: MessageReader<SiegeResponse>,
    mut application: ResMut<FortressApplication>,
) {
    for answer in answers.read() {
        let SiegeResponse::Done(done) = answer else {
            continue;
        };
        let shown = application.0.clone();
        let now = match done {
            SiegeDone::Application {
                war_begins,
                war_ends,
                applications_open,
                applications_close,
                own,
            } => Some(Application {
                war: span(war_begins, war_ends),
                applications: span(applications_open, applications_close),
                own: own.clone(),
            }),
            SiegeDone::Applied { fortress_id, side } => {
                let own = OwnApplication {
                    fortress_id: *fortress_id,
                    side: *side,
                };
                shown.map(|shown| Application {
                    own: Some(own),
                    ..shown
                })
            }
            SiegeDone::Withdrawn { .. } => shown.map(|shown| Application { own: None, ..shown }),
            _ => continue,
        };
        application.set_if_neq(FortressApplication(now));
    }
}

/// What the war aide of a fortress has told of its structures (0xB05E 24), for the window that
/// shows them. `None` while that window is closed, as with [`FortressApplication`].
#[derive(Resource, Default, Clone, Debug, PartialEq)]
pub struct FortressPlan(pub Option<Plan>);

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub fortress_id: u32,
    /// By place: from when on its structure can be built up.
    ready_at: BTreeMap<u32, Duration>,
}

impl Plan {
    /// How many minutes more the structure at `place` has to stand before it can be built up.
    pub fn minutes_left(&self, place: u32, now: Duration) -> u32 {
        seconds_left(self.ready_at.get(&place), now).div_ceil(60)
    }
}

/// A repair is told by its answer alone, while what is built up comes with a new list of the
/// structures.
fn on_structures(
    mut answers: MessageReader<SiegeResponse>,
    (mut plan, mut war): (ResMut<FortressPlan>, ResMut<FortressWar>),
    time: Res<Time>,
) {
    for answer in answers.read() {
        match answer {
            SiegeResponse::Done(SiegeDone::BuildTimes { fortress_id, times }) => {
                let ready_at = |one: &BuildTime| {
                    let wait = Duration::from_secs(60 * u64::from(one.minutes));
                    (one.place, time.elapsed() + wait)
                };
                plan.0 = Some(Plan {
                    fortress_id: *fortress_id,
                    ready_at: times.iter().map(ready_at).collect(),
                });
            }
            SiegeResponse::Done(SiegeDone::Repaired {
                fortress_id,
                place,
                hp,
            }) => {
                if let Some(one) = war.structures.get_mut(&(*fortress_id, *place)) {
                    one.hp = *hp;
                }
            }
            _ => {}
        }
    }
}

/// What a fortress refuses is told as the original tells it, by the group of its table that the
/// answer belongs to: 30 for a request, 31 for the way back. The answers that say yes are for the
/// windows of the fortress.
fn on_refusals(
    mut requests: MessageReader<SiegeResponse>,
    mut returns: MessageReader<SiegeReturnResponse>,
    mut refusals: MessageWriter<Refusal>,
) {
    for answer in requests.read() {
        if let SiegeResponse::Refused { error_code, .. } = answer {
            refusals.write(Refusal::Fortress(*error_code));
        }
    }
    for answer in returns.read() {
        if let Some(code) = answer.error_code {
            refusals.write(Refusal::FortressReturn(code));
        }
    }
}

/// Owns [`FortressHolders`], [`FortressWar`], [`FortressApplication`], [`FortressTax`],
/// [`FortressForge`] and [`FortressPlan`]. The list comes before there is a HUD.
pub struct SiegePlugin;

impl Plugin for SiegePlugin {
    fn build(&self, app: &mut App) {
        let holders = (on_siege_update, on_crest_updates).chain();
        let answers = (on_refusals, on_application, on_tax, on_forge, on_structures);
        let read = (holders, on_war_update, answers);
        app.init_resource::<FortressHolders>()
            .init_resource::<FortressWar>()
            .init_resource::<FortressApplication>()
            .init_resource::<FortressTax>()
            .init_resource::<FortressForge>()
            .init_resource::<FortressPlan>()
            .add_message::<Refusal>()
            .add_systems(OnExit(SceneState::GameWorld), |mut commands: Commands| {
                commands.insert_resource(FortressWar::default());
            })
            .add_systems(Update, read);
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::siege_request::{ForgeCancelled, ForgeCollected, ForgeOrdered};

    use super::*;
    use crate::plugins::error_text::refusals_told;

    /// A clock that stands still until a test moves it.
    fn app() -> App {
        let mut app = App::new();
        app.init_resource::<Time>()
            .add_message::<CrestUpdate>()
            .add_message::<SiegeUpdate>()
            .add_message::<SiegeResponse>()
            .add_message::<SiegeReturnResponse>()
            .add_plugins(SiegePlugin);
        app
    }

    fn hear(app: &mut App, update: SiegeUpdate) {
        app.world_mut().write_message(update);
        app.update();
    }

    fn list(fortresses: Vec<FortressStatus>) -> SiegeUpdate {
        SiegeUpdate::Fortresses {
            fortresses,
            phases: 0,
            own_fortress: 0,
        }
    }

    /// The Reds hold the fortress 1 and nobody the 6, which the Blues then take.
    #[test]
    fn the_holders_are_those_of_the_list_and_whoever_takes_one_later() {
        let mut app = app();
        let reds = FortressStatus {
            fortress_id: 1,
            guild: "Reds".to_owned(),
            master: "Hero".to_owned(),
            greeting: "Ours!".to_owned(),
            ..default()
        };
        let nobodys = FortressStatus {
            fortress_id: 6,
            ..default()
        };
        hear(&mut app, list(vec![reds, nobodys.clone()]));
        let guild = |app: &App, fortress_id| {
            let holder = app.world().resource::<FortressHolders>().of(fortress_id);
            holder.map(|holder| [&*holder.guild, &*holder.greeting].join(" say "))
        };
        assert_eq!(guild(&app, 1).as_deref(), Some("Reds say Ours!"));
        assert_eq!(guild(&app, 6), None);

        let taken = SiegeUpdate::Taken {
            fortress_id: 6,
            guild: "Blues".to_owned(),
            master: "Kiro".to_owned(),
            greeting: "No, ours!".to_owned(),
            guild_id: 2,
            crest: 0,
            union_id: 0,
            union_crest: 0,
        };
        hear(&mut app, taken);
        assert_eq!(guild(&app, 6).as_deref(), Some("Blues say No, ours!"));
        assert_eq!(
            guild(&app, 1).as_deref(),
            Some("Reds say Ours!"),
            "as before"
        );

        hear(&mut app, list(vec![nobodys]));
        assert_eq!(guild(&app, 6), None);
    }

    /// The Reds hold a fortress with their crest on it, and delete that of the guild later.
    #[test]
    fn a_fortress_has_the_crests_of_its_holder() {
        let mut app = app();
        let taken = SiegeUpdate::Taken {
            fortress_id: 6,
            guild: "Reds".to_owned(),
            master: "Hero".to_owned(),
            greeting: String::new(),
            guild_id: 2,
            crest: 1,
            union_id: 3,
            union_crest: 5,
        };
        hear(&mut app, taken);
        let crests = |app: &App| {
            let holder = app.world().resource::<FortressHolders>().of(6);
            holder.expect("the Reds").crests
        };
        let mut both = Crests {
            guild: Some(2),
            union: Some(3),
        };
        assert_eq!(crests(&app), both);

        let deleted = CrestUpdate::Guild {
            guild_id: 2,
            guild_name: "Reds".to_owned(),
            revision: 0,
        };
        app.world_mut().write_message(deleted);
        app.update();
        both.guild = None;
        assert_eq!(crests(&app), both);
    }

    fn counters(app: &App) -> (u32, u32) {
        let now = app.world().resource::<Time>().elapsed();
        let war = app.world().resource::<FortressWar>();
        (war.closed_for(1, now), war.sealed_for(1, now))
    }

    /// The list gives the time that a fortress stays shut, the fall of its seal starts the time of
    /// its heart, and the end of the war ends both.
    #[test]
    fn the_counters_run_down_with_time_and_end_with_the_war() {
        let mut app = app();
        let shut = FortressStatus {
            fortress_id: 1,
            closed_for: Some(300),
            ..default()
        };
        let fortresses = vec![shut];
        hear(
            &mut app,
            SiegeUpdate::Fortresses {
                fortresses,
                phases: WAR,
                own_fortress: 1,
            },
        );
        assert_eq!(counters(&app), (300, 0));

        let later = Duration::from_millis(10_500);
        app.world_mut().resource_mut::<Time>().advance_by(later);
        assert_eq!(counters(&app), (290, 0), "a part of a second counts as one");

        hear(&mut app, SiegeUpdate::SealBroken { fortress_id: 1 });
        assert_eq!(counters(&app), (290, 180));

        hear(&mut app, SiegeUpdate::WarEnds);
        assert_eq!(counters(&app), (0, 0));
        let war = app.world().resource::<FortressWar>();
        assert!(!war.on);
        assert_eq!(war.own_fortress, 0, "the war ends for the guild too");
    }

    /// The fortress of the guild is that of the list, of an application, and none once it is
    /// taken back.
    #[test]
    fn the_own_fortress_follows_the_applications() {
        let mut app = app();
        let own = |app: &App| app.world().resource::<FortressWar>().own_fortress;
        hear(
            &mut app,
            SiegeUpdate::Applied {
                fortress_id: 6,
                side: 0,
            },
        );
        assert_eq!(own(&app), 6);
        hear(
            &mut app,
            SiegeUpdate::Withdrawn {
                fortress_id: 6,
                side: 0,
            },
        );
        assert_eq!(own(&app), 0);
    }

    /// A refusal is told by the group of the answer, a request's or the way back's. An answer that
    /// says yes is told by none.
    #[test]
    fn a_refusal_of_a_fortress_goes_to_the_group_of_its_answer() {
        let mut app = app();
        let refused = SiegeResponse::Refused {
            ask: 7,
            error_code: 0x2814,
        };
        let done = SiegeResponse::Done(SiegeDone::Helpers { hired: 3 });
        app.world_mut().write_message(refused);
        app.world_mut().write_message(done);
        let back = SiegeReturnResponse::of(Err(0x7C06));
        app.world_mut().write_message(back);
        app.world_mut()
            .write_message(SiegeReturnResponse::of(Ok(())));
        app.update();
        let told = refusals_told(&mut app);
        assert_eq!(
            told,
            [Refusal::Fortress(0x2814), Refusal::FortressReturn(0x7C06)]
        );
    }

    /// What stands at a place is what the last list of its fortress says, and the lists of the
    /// other fortresses do not touch it.
    #[test]
    fn the_structures_are_those_of_the_last_list_of_their_fortress() {
        let mut app = app();
        let at = |place, ref_id| StructureStatus {
            place,
            ref_id,
            ..default()
        };
        let list = |fortress_id, structures| SiegeUpdate::Structures {
            fortress_id,
            structures,
        };
        hear(&mut app, list(1, vec![at(3, 100), at(4, 101)]));
        hear(&mut app, list(6, vec![at(3, 200)]));
        hear(&mut app, list(1, vec![at(3, 102)]));
        let war = app.world().resource::<FortressWar>();
        let model = |fortress_id, place| Some(war.structure_at(fortress_id, place)?.ref_id);
        assert_eq!(model(1, 3), Some(102));
        assert_eq!(model(1, 4), None, "it is not listed any more");
        assert_eq!(model(6, 3), Some(200));
        assert_eq!(war.structures_of(1).count(), 1, "the others are of the 6");
    }

    /// The aide tells the minutes once, and the clock of the player counts them down. A repair
    /// has its new HP in the answer.
    #[test]
    fn an_aide_tells_when_a_structure_can_be_built_up_and_what_is_mended() {
        let mut app = app();
        let gate = StructureStatus {
            place: 3,
            ref_id: 100,
            hp: 40,
            ..default()
        };
        let list = SiegeUpdate::Structures {
            fortress_id: 1,
            structures: vec![gate],
        };
        hear(&mut app, list);
        let wait = BuildTime {
            place: 3,
            minutes: 90,
        };
        for done in [
            SiegeDone::BuildTimes {
                fortress_id: 1,
                times: vec![wait],
            },
            SiegeDone::Repaired {
                fortress_id: 1,
                place: 3,
                hp: 936,
            },
        ] {
            app.world_mut().write_message(SiegeResponse::Done(done));
        }
        app.update();

        let plan = app.world().resource::<FortressPlan>().0.as_ref();
        let plan = plan.expect("the aide has answered");
        let left = |place, seconds| plan.minutes_left(place, Duration::from_secs(seconds));
        assert_eq!([left(3, 0), left(3, 61), left(3, 90 * 60)], [90, 89, 0]);
        assert_eq!(left(4, 0), 0, "the aide has not named this one");
        let war = app.world().resource::<FortressWar>();
        assert_eq!(war.structure_at(1, 3).map(|one| one.hp), Some(936));
    }

    fn at(month: u8, day: u8, hour: u8) -> PlanTime {
        PlanTime {
            month,
            day,
            hour,
            minute: 0,
        }
    }

    /// What the app holds of the application once an official has said `done`.
    fn told(app: &mut App, done: SiegeDone) -> Option<Application> {
        app.world_mut().write_message(SiegeResponse::Done(done));
        app.update();
        app.world().resource::<FortressApplication>().0.clone()
    }

    /// The plan opens what an official tells, a yes to an application or to taking it back
    /// changes the application in it, and without a plan there are no times.
    #[test]
    fn an_official_tells_the_plan_and_what_the_guild_applied_for() {
        let mut app = app();
        let applied = SiegeDone::Applied {
            fortress_id: 6,
            side: 1,
        };
        assert_eq!(told(&mut app, applied.clone()), None, "nothing is open");

        let plan = SiegeDone::Application {
            war_begins: at(1, 7, 20),
            war_ends: at(1, 7, 21),
            applications_open: at(1, 1, 0),
            applications_close: at(1, 6, 20),
            own: None,
        };
        let shown = told(&mut app, plan).expect("the plan opens it");
        assert_eq!(shown.war, Some([at(1, 7, 20), at(1, 7, 21)]));
        assert_eq!(shown.applications, Some([at(1, 1, 0), at(1, 6, 20)]));
        assert_eq!(shown.own, None);

        let own = OwnApplication {
            fortress_id: 6,
            side: 1,
        };
        assert_eq!(told(&mut app, applied).and_then(|it| it.own), Some(own));
        let withdrawn = SiegeDone::Withdrawn {
            fortress_id: 6,
            side: 1,
        };
        assert_eq!(told(&mut app, withdrawn).and_then(|it| it.own), None);

        let none = SiegeDone::Application {
            war_begins: PlanTime::default(),
            war_ends: PlanTime::default(),
            applications_open: PlanTime::default(),
            applications_close: PlanTime::default(),
            own: Some(OwnApplication::default()),
        };
        let shown = told(&mut app, none).expect("the plan opens it");
        assert_eq!((shown.war, shown.applications), (None, None));
    }

    /// What a smith tells opens the window, and what the master orders, takes and calls off then
    /// changes it. Without the window an order opens none.
    #[test]
    fn a_smith_tells_what_it_makes_and_the_master_changes_it() {
        let mut app = app();
        let mut forge = |done| {
            app.world_mut().write_message(SiegeResponse::Done(done));
            app.update();
            let shown = app.world().resource::<FortressForge>().0.clone();
            shown.map(|it| (it.maker, it.job.map(|job| (job.item, job.count))))
        };
        let ordered = ForgeOrdered {
            fortress_id: 1,
            item: 11,
            count: 5,
            seconds: 60,
        };
        let taken = ForgeCollected {
            fortress_id: 1,
            item: 11,
            count: 3,
        };
        let off = ForgeCancelled {
            fortress_id: 1,
            item: 11,
        };
        let nothing = ForgeInfo {
            fortress_id: 1,
            job: None,
        };
        let [smith, trainer] = [Maker::Smith, Maker::Trainer];
        assert_eq!(forge(SiegeDone::ForgeOrdered(ordered.clone())), None);
        assert_eq!(
            forge(SiegeDone::Forge(nothing.clone())),
            Some((smith, None))
        );
        let now = forge(SiegeDone::ForgeOrdered(ordered.clone()));
        assert_eq!(now, Some((smith, Some((11, 5)))));
        let now = forge(SiegeDone::ForgeCollected(taken.clone()));
        assert_eq!(now, Some((smith, Some((11, 2)))));
        assert_eq!(forge(SiegeDone::ForgeCollected(taken)), Some((smith, None)));

        forge(SiegeDone::Training(nothing));
        let now = forge(SiegeDone::TrainingOrdered(ordered));
        assert_eq!(now, Some((trainer, Some((11, 5)))));
        assert_eq!(
            forge(SiegeDone::TrainingCancelled(off)),
            Some((trainer, None))
        );
    }

    /// What a manager tells opens the window, and what the master sets and takes then changes it.
    #[test]
    fn a_manager_tells_the_tax_and_the_master_changes_it() {
        let mut app = app();
        let mut tax = |done| {
            app.world_mut().write_message(SiegeResponse::Done(done));
            app.update();
            app.world().resource::<FortressTax>().0
        };
        let set = SiegeDone::TaxSet { percent: 5 };
        assert_eq!(tax(set.clone()), None, "nothing is open");

        let chest = SiegeDone::TaxChest {
            fortress_id: 1,
            percent: -5,
            chest: 700,
        };
        let now = |percent, chest| {
            Some(Tax {
                fortress_id: 1,
                percent,
                chest,
            })
        };
        assert_eq!(tax(chest), now(-5, 700));
        assert_eq!(tax(set), now(5, 700));
        assert_eq!(tax(SiegeDone::TaxTaken { gold: 200 }), now(5, 500));
    }

    #[test]
    fn what_the_player_did_in_the_war_ends_with_it() {
        let mut app = app();
        let counts = |app: &App| {
            let war = app.world().resource::<FortressWar>();
            (war.kills, war.deaths)
        };
        let score = SiegeUpdate::Score {
            fortress_id: 1,
            kills: 3,
            deaths: 1,
        };
        hear(&mut app, score);
        assert_eq!(counts(&app), (3, 1));
        hear(&mut app, SiegeUpdate::WarEnds);
        assert_eq!(counts(&app), (0, 0));
    }
}
