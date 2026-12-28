//! The hints for new players. What happens to the player may come with a topic of the help book
//! (`eventguidedata.txt`): the first step, a new level, an NPC, an item. The server keeps which
//! ones a character has had. The client asks it for one (0x70EA), and with the answer (0xB0EA) the
//! hint shows: a mark at the edge of the screen leads to the topic, or the book opens by itself
//! where the player has chosen that [F OpenVSRO, e404152d5].

use std::ops::RangeInclusive;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use packets::agent::guide::{GameGuideFlagRequest, GameGuideFlagResponse};
use packets::agent::ingame::{MovementResponse, ReceiveExperience, SelectEntityResponse};
use packets::agent::job::JobJoinResponse;
use packets::agent::quest::{QuestJournalUpdate, QUEST_UPDATE_ADD};
use packets::agent::stall::StallTalkResponse;
use sro_ui::sound::UiSound;

use crate::net::out::NetOut;
use crate::plugins::hud::action::ActionOrder;
use crate::plugins::hud::edge_marks::{mark, EdgeMarks};
use crate::plugins::hud::game_guide::GameGuideWindowState;
use crate::plugins::hud::party::model::PartyWindowState;
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::underbar::model::{on_experience_gain, PlayerProgress};
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::entities::{CharacterRef, EntityAilments, NetworkEntities};
use crate::plugins::net::inventory::{Inventory, BAG_FIRST_SLOT};
use crate::plugins::options_game::toggle_on;
use crate::plugins::player::Player;
use crate::plugins::settings::options::GameOptions;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// The category of the help book that holds the hints, and the first of them.
const CATEGORY: u32 = 50000;
const FIRST: u32 = CATEGORY + 1;

/// `OpenTheGuideCheckbox` of the options.
const OPENS_THE_BOOK: u16 = 2025;

const ART: [&str; 2] = [
    "media://icon/etc/eventguide_1.ddj",
    "media://icon/etc/eventguide_2.ddj",
];

/// The towns, by the low and the high byte of a region [F OpenVSRO, e404152d5].
const TOWNS: [(RangeInclusive<u8>, RangeInclusive<u8>); 5] = [
    (0xA7..=0xA9, 0x61..=0x62),
    (0x4D..=0x50, 0x67..=0x6B),
    (0x6B..=0x6C, 0x6A..=0x6B),
    (0x86..=0x88, 0x5B..=0x5E),
    (0x98..=0x99, 0x66..=0x67),
];

/// What a hint comes with [V PK2, eventguidedata.txt].
pub enum Kind {
    Level = 1,
    Quest = 2,
    Npc = 3,
    Item = 4,
    Job = 5,
    State = 6,
    Action = 7,
    Window = 8,
    Other = 9,
}

/// The hints of the player.
#[derive(Resource, Default)]
pub struct Hints {
    /// Those it has had: bit n is the topic `FIRST + n`.
    seen: u64,
    /// Those that the server has yet to answer for.
    asked: u64,
    /// The topic that the mark at the edge of the screen leads to.
    marked: Option<u32>,
}

impl Hints {
    /// The book does not list a hint that the player has not had.
    pub fn hides(&self, topic: u32) -> bool {
        (FIRST..FIRST + u64::BITS).contains(&topic) && self.seen & flag(topic) == 0
    }
}

fn flag(topic: u32) -> u64 {
    1 << (topic - FIRST)
}

/// Asks the server for hints.
#[derive(SystemParam)]
pub struct Ask<'w, 's> {
    hints: ResMut<'w, Hints>,
    tables: Res<'w, Tables>,
    out: NetOut<'w, 's>,
}

impl Ask<'_, '_> {
    /// Ask for the hint that comes with `which`, if there is one that the player may have. A topic
    /// without a page in the book is none.
    pub fn hint(&mut self, kind: Kind, which: &str) -> bool {
        let Some(row) = self.tables.hints.of(kind as u8, which) else {
            return false;
        };
        let mut pages = self.tables.game_guide.nodes().iter();
        if !pages.any(|page| page.enabled && page.id == row.topic) {
            return false;
        }
        let flags = flag(row.topic);
        let had = if row.again { 0 } else { self.hints.seen };
        if (had | self.hints.asked) & flags != 0 {
            return false;
        }
        self.hints.asked |= flags;
        self.out.send(GameGuideFlagRequest { flags });
        true
    }
}

/// The mark that leads to the topic of the last hint.
#[derive(Component)]
struct HintMark;

pub struct HintsPlugin;

impl Plugin for HintsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Hints>()
            .add_message::<UiSound>()
            .add_systems(
                Update,
                (
                    on_entry,
                    on_level.after(on_experience_gain),
                    on_quest,
                    on_npc,
                    on_item,
                    on_job,
                    on_state,
                    on_action,
                    on_party_window,
                    on_step,
                    on_stall,
                    on_answer,
                    show_mark,
                )
                    .chain()
                    .run_if(in_state(SceneState::GameWorld)),
            )
            .add_systems(OnExit(SceneState::GameWorld), |mut commands: Commands| {
                commands.insert_resource(Hints::default());
            });
    }
}

/// The record of the character (0x3013) names the hints that it has had.
fn on_entry(fresh: Query<&CharacterInfo, (With<Player>, Added<CharacterInfo>)>, mut ask: Ask) {
    for extras in fresh.iter().filter_map(|info| info.extras.as_ref()) {
        ask.hints.seen = extras.guide_flag;
        ask.hint(Kind::Other, "1");
    }
}

fn on_level(
    mut gains: MessageReader<ReceiveExperience>,
    progress: Res<PlayerProgress>,
    mut ask: Ask,
) {
    // Only a new level comes with stat points.
    if gains.read().any(|gain| gain.stat_points.is_some()) {
        ask.hint(Kind::Level, &progress.level.to_string());
    }
}

fn on_quest(mut journal: MessageReader<QuestJournalUpdate>, tables: Res<Tables>, mut ask: Ask) {
    let quests = tables.quest_table.table();
    for news in journal.read().filter(|news| news.kind == QUEST_UPDATE_ADD) {
        if let Some(quest) = quests.and_then(|quests| quests.quest(news.quest_id)) {
            ask.hint(Kind::Quest, &quest.codename);
        }
    }
}

fn on_npc(
    mut answers: MessageReader<SelectEntityResponse>,
    known: Res<NetworkEntities>,
    characters: Query<&CharacterRef>,
    tables: Res<Tables>,
    mut ask: Ask,
) {
    for picked in answers.read().filter(|answer| answer.result == 1) {
        let row = known
            .get(picked.unique_id)
            .and_then(|entity| characters.get(entity).ok())
            .and_then(|character| tables.character_data.get(&(character.0 as i32)));
        if let Some(row) = row {
            ask.hint(Kind::Npc, row.code_name());
        }
    }
}

/// What the bag holds is no hint before the player has had another one
/// [F OpenVSRO, e404152d5].
fn on_item(
    bags: Query<&Inventory, (With<Player>, Changed<Inventory>)>,
    tables: Res<Tables>,
    mut ask: Ask,
) {
    let Some(bag) = bags.iter().next().filter(|_| ask.hints.seen != 0) else {
        return;
    };
    let slots = bag.slots.iter().skip(BAG_FIRST_SLOT.into());
    for item in slots.flatten() {
        let Some(row) = tables.item_data.get(&(item.ref_id as i32)) else {
            continue;
        };
        if row.is_equipment() {
            ask.hint(Kind::Item, "1");
        } else if row.is_cos_summon_scroll() {
            // It calls a mount, and not a beast of burden.
            let mount = row
                .cos_code_name()
                .is_some_and(|pet| pet.starts_with("COS_C_"));
            if mount {
                ask.hint(Kind::Item, "2");
            }
        }
    }
}

fn on_job(mut answers: MessageReader<JobJoinResponse>, mut ask: Ask) {
    for answer in answers.read() {
        if let JobJoinResponse::Joined { job, .. } = answer {
            ask.hint(Kind::Job, &job.to_string());
        }
    }
}

/// One hint at a time: the first of these that the player may still have
/// [F OpenVSRO, e404152d5].
fn on_state(
    vitals: Res<PlayerVitals>,
    progress: Res<PlayerProgress>,
    ailments: Query<Ref<EntityAilments>, With<Player>>,
    mut ask: Ask,
) {
    let ailments = ailments.single().ok();
    let ailing = ailments
        .as_ref()
        .is_some_and(|ailments| ailments.is_changed());
    if !(vitals.is_changed() || progress.is_changed() || ailing) {
        return;
    }
    let hurt = vitals.max_hp.is_some_and(|max| vitals.hp * 100 <= max * 99);
    let states = [
        ("1", vitals.berserk_pips == 5),
        ("4", progress.skill_points > 0),
        ("2", hurt),
        ("3", ailments.is_some_and(|ailments| ailments.0 .0 != 0)),
    ];
    for (which, there) in states {
        if there && ask.hint(Kind::State, which) {
            return;
        }
    }
}

fn on_action(mut orders: MessageReader<ActionOrder>, mut ask: Ask) {
    for order in orders.read() {
        ask.hint(Kind::Action, &order.0.to_string());
    }
}

fn on_party_window(window: Res<PartyWindowState>, mut ask: Ask) {
    if window.is_changed() && window.open {
        ask.hint(Kind::Window, "72");
    }
}

/// A step that names its start, and one outside the towns.
fn on_step(
    mut moves: MessageReader<MovementResponse>,
    known: Res<NetworkEntities>,
    players: Query<(), With<Player>>,
    mut ask: Ask,
) {
    for step in moves.read() {
        let own = known
            .get(step.unique_id)
            .is_some_and(|entity| players.contains(entity));
        let Some(start) = step.source.as_ref().filter(|_| own) else {
            continue;
        };
        ask.hint(Kind::Other, "2");
        if !in_town(start.region) {
            ask.hint(Kind::Other, "3");
        }
    }
}

fn in_town(region: u16) -> bool {
    let [x, y] = region.to_le_bytes();
    TOWNS
        .iter()
        .any(|(xs, ys)| xs.contains(&x) && ys.contains(&y))
}

fn on_stall(mut answers: MessageReader<StallTalkResponse>, mut ask: Ask) {
    for answer in answers.read() {
        if matches!(answer, StallTalkResponse::Success { .. }) {
            ask.hint(Kind::Other, "5");
        }
    }
}

/// The server has kept the hint, and now it shows.
fn on_answer(
    mut answers: MessageReader<GameGuideFlagResponse>,
    options: Res<GameOptions>,
    mut hints: ResMut<Hints>,
    mut book: ResMut<GameGuideWindowState>,
    mut sounds: MessageWriter<UiSound>,
) {
    for answer in answers.read() {
        let GameGuideFlagResponse::Seen { flags } = *answer else {
            continue;
        };
        hints.seen |= flags;
        hints.asked &= !flags;
        let Some(bit) = flags.checked_ilog2() else {
            continue;
        };
        let topic = FIRST + bit;
        if toggle_on(&options, OPENS_THE_BOOK) {
            book.show(CATEGORY, topic);
            continue;
        }
        hints.marked = Some(topic);
        sounds.write(UiSound {
            handle: "SND_QUEST",
            source: Entity::PLACEHOLDER,
        });
    }
}

/// Put the mark up, or take it away. A press on it leads to the topic.
fn show_mark(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    hints: Res<Hints>,
    marks: Query<Entity, With<HintMark>>,
    rows: Query<Entity, With<EdgeMarks>>,
) {
    if hints.marked.is_none() {
        for mark in &marks {
            commands.entity(mark).despawn();
        }
        return;
    }
    let Some(row) = rows.iter().next().filter(|_| marks.is_empty()) else {
        return;
    };
    let drawn = mark(&asset_server, ART);
    commands
        .spawn((HintMark, Name::from("Hint Mark"), drawn, ChildOf(row)))
        .observe(
            |_: On<Activate>, mut hints: ResMut<Hints>, mut book: ResMut<GameGuideWindowState>| {
                if let Some(topic) = hints.marked.take() {
                    book.show(CATEGORY, topic);
                }
            },
        );
}

#[cfg(test)]
mod tests {
    use std::net::TcpStream;

    use sro_textdata::Table;

    use super::*;
    use crate::assets::textdata::eventguide::HintRow;
    use crate::assets::textdata::gameguide::GuideIndex;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::hud::window_smoke::{hud_app, reached};
    use crate::plugins::textdata::{ClientGameGuide, ClientHints};

    /// The whole HUD with a server. The hint of the trader comes once and the one of the thief
    /// each time, the one of the hunter has no page.
    fn game() -> (App, TcpStream) {
        let rows = "1\t-\t-\t5\t1\t0\t50014\n\
                    1\t-\t-\t5\t2\t1\t50016\n\
                    1\t-\t-\t5\t3\t0\t50015\n\
                    1\t-\t-\t6\t1\t0\t50009\n\
                    1\t-\t-\t6\t2\t0\t50007\n\
                    1\t-\t-\t6\t4\t0\t50024\n";
        let book = "1\t50000\tHints\t0\t6\t\t\n\
                    1\t50007\tHurt\t1\t50000\t\t\n\
                    1\t50009\tBerserk\t1\t50000\t\t\n\
                    1\t50014\tTrader\t1\t50000\t\t\n\
                    0\t50015\tHunter\t1\t50000\t\t\n\
                    1\t50016\tThief\t1\t50000\t\t\n\
                    1\t50024\tSkills\t1\t50000\t\t\n";
        let mut app = hud_app();
        let (connection, server) = SilkroadConnection::loopback();
        app.world_mut().spawn((connection, AgentConnection));
        let mut tables = app.world_mut().resource_mut::<Tables>();
        let rows = Table::<HintRow>::parse(rows).unwrap().into_rows();
        tables.hints = ClientHints::from_rows(rows);
        tables.game_guide = ClientGameGuide::from_index(GuideIndex::parse(book).unwrap());
        (app, server)
    }

    fn joins(app: &mut App, job: u8) {
        app.world_mut().write_message(JobJoinResponse::Joined {
            job,
            level: 1,
            experience: 0,
        });
    }

    /// The hints that the client asks for in the next frame.
    fn asks(app: &mut App, server: &mut TcpStream) -> Vec<u64> {
        app.update();
        let bodies = reached(server, 0x70EA).into_iter();
        bodies
            .map(|body| u64::from_le_bytes(body.try_into().unwrap()))
            .collect()
    }

    fn answers(app: &mut App, topic: u32) {
        let flags = flag(topic);
        app.world_mut()
            .write_message(GameGuideFlagResponse::Seen { flags });
        app.update();
        app.update();
    }

    fn marks(app: &mut App) -> Vec<Entity> {
        let mut marks = app.world_mut().query_filtered::<Entity, With<HintMark>>();
        marks.iter(app.world()).collect()
    }

    #[test]
    fn a_hint_shows_once_the_server_has_kept_it() {
        let (mut app, mut server) = game();
        let mut options = app.world_mut().resource_mut::<GameOptions>();
        options.gameplay.toggles.insert(OPENS_THE_BOOK, false);
        joins(&mut app, 1);
        assert_eq!(asks(&mut app, &mut server), [flag(50014)]);
        joins(&mut app, 1);
        assert!(asks(&mut app, &mut server).is_empty(), "the answer is due");
        assert!(marks(&mut app).is_empty());

        answers(&mut app, 50014);
        let lit = marks(&mut app);
        assert_eq!(lit.len(), 1);
        app.world_mut().trigger(Activate { entity: lit[0] });
        app.update();
        assert!(marks(&mut app).is_empty());
        let book = app.world().resource::<GameGuideWindowState>();
        assert_eq!((book.open, book.page), (true, Some(50014)));

        joins(&mut app, 1);
        assert!(asks(&mut app, &mut server).is_empty(), "it comes once");
    }

    #[test]
    fn the_book_opens_by_itself_where_the_player_has_chosen_that() {
        let (mut app, _server) = game();
        answers(&mut app, 50014);
        assert!(marks(&mut app).is_empty());
        let book = app.world().resource::<GameGuideWindowState>();
        assert_eq!((book.open, book.page), (true, Some(50014)));
    }

    #[test]
    fn some_hints_come_each_time_and_none_comes_without_a_page() {
        let (mut app, mut server) = game();
        for _ in 0..2 {
            joins(&mut app, 2);
            assert_eq!(asks(&mut app, &mut server), [flag(50016)]);
            answers(&mut app, 50016);
        }
        joins(&mut app, 3);
        assert!(asks(&mut app, &mut server).is_empty());
    }

    #[test]
    fn what_ails_the_player_comes_one_hint_at_a_time() {
        let (mut app, mut server) = game();
        app.world_mut()
            .resource_mut::<PlayerProgress>()
            .skill_points = 1;
        for want in [vec![50009], vec![50024], vec![50007], Vec::new()] {
            let mut vitals = app.world_mut().resource_mut::<PlayerVitals>();
            (vitals.hp, vitals.max_hp, vitals.berserk_pips) = (99, Some(100), 5);
            let want: Vec<u64> = want.into_iter().map(flag).collect();
            assert_eq!(asks(&mut app, &mut server), want);
        }
    }

    #[test]
    fn the_book_hides_the_hints_that_are_still_to_come() {
        let hints = Hints {
            seen: flag(50014),
            ..default()
        };
        let hidden = [50000, 50014, 50015, 60000].map(|topic| hints.hides(topic));
        assert_eq!(hidden, [false, false, true, false]);
    }

    #[test]
    fn a_town_is_a_rectangle_of_regions() {
        let regions = [0x61A7, 0x62A9, 0x62AA, 0x63A9, 0xA861];
        assert_eq!(regions.map(in_town), [true, true, false, false, false]);
    }
}
