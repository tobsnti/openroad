//! Which guild holds which fortress (`0x385F`): of all of them when the character comes into
//! the world, and of one when a guild takes it. The banner of a fortress town and the world map
//! say it. The war for them is kept too, as far as the notices and the counters of the player
//! need it.

use std::collections::BTreeMap;
use std::time::Duration;

use bevy::prelude::*;
use packets::agent::guild_crest::CrestUpdate;
use packets::agent::siege::{FortressStatus, SiegeUpdate};
use packets::agent::siege_request::{SiegeResponse, SiegeReturnResponse};

use super::guild::crest::{worn, Crests};
use crate::plugins::error_text::Refusal;

/// The bit of the war in the phases of the list.
const WAR: u8 = 1;

/// How long the heart of a fortress stays shut once the towers of its seal have fallen
/// [F OpenVSRO, e404152d5].
const SEAL_SECONDS: u64 = 180;

/// By the ids of `siegefortress.txt`.
#[derive(Resource, Default, Clone, Debug, PartialEq)]
pub struct FortressHolders(BTreeMap<u32, Holder>);

#[derive(Clone, Debug, PartialEq)]
pub struct Holder {
    pub guild: String,
    pub master: String,
    pub crests: Crests,
}

impl FortressHolders {
    /// `None` for a fortress that nobody holds.
    pub fn of(&self, fortress_id: u32) -> Option<&Holder> {
        let holder = self.0.get(&fortress_id)?;
        (!holder.guild.is_empty()).then_some(holder)
    }

    #[cfg(test)]
    pub fn with(fortress_id: u32, guild: &str, master: &str) -> Self {
        let [guild, master] = [guild, master].map(str::to_owned);
        let crests = Crests::default();
        let holder = Holder {
            guild,
            master,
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
    /// By fortress and place: the row of `characterdata` that stands there, by the last list.
    structures: BTreeMap<(u32, u32), u32>,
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

    /// What stands at the place of the fortress, as the last list of its structures says.
    pub fn structure_at(&self, fortress_id: u32, place: u32) -> Option<u32> {
        self.structures.get(&(fortress_id, place)).copied()
    }

    #[cfg(test)]
    pub fn with_structure(mut self, fortress_id: u32, place: u32, ref_id: u32) -> Self {
        self.structures.insert((fortress_id, place), ref_id);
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
fn on_war_update(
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
            }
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
                    .map(|one| ((*fortress_id, one.place), one.ref_id));
                war.structures.extend(places);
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

/// Owns [`FortressHolders`] and [`FortressWar`]. The list comes before there is a HUD.
pub struct SiegePlugin;

impl Plugin for SiegePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FortressHolders>()
            .init_resource::<FortressWar>()
            .add_message::<Refusal>()
            .add_systems(
                Update,
                (
                    (on_siege_update, on_crest_updates).chain(),
                    on_war_update,
                    on_refusals,
                ),
            );
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::siege::StructureStatus;
    use packets::agent::siege_request::SiegeDone;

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
            ..default()
        };
        let nobodys = FortressStatus {
            fortress_id: 6,
            ..default()
        };
        hear(&mut app, list(vec![reds, nobodys.clone()]));
        let guild = |app: &App, fortress_id| {
            let holder = app.world().resource::<FortressHolders>().of(fortress_id);
            holder.map(|holder| holder.guild.clone())
        };
        assert_eq!(guild(&app, 1).as_deref(), Some("Reds"));
        assert_eq!(guild(&app, 6), None);

        let taken = SiegeUpdate::Taken {
            fortress_id: 6,
            guild: "Blues".to_owned(),
            master: "Kiro".to_owned(),
            greeting: String::new(),
            guild_id: 2,
            crest: 0,
            union_id: 0,
            union_crest: 0,
        };
        hear(&mut app, taken);
        assert_eq!(guild(&app, 6).as_deref(), Some("Blues"));
        assert_eq!(guild(&app, 1).as_deref(), Some("Reds"), "as before");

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
        assert_eq!(war.structure_at(1, 3), Some(102));
        assert_eq!(war.structure_at(1, 4), None, "it is not listed any more");
        assert_eq!(war.structure_at(6, 3), Some(200));
    }
}
