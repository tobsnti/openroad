//! The gauges of what the character does for some seconds: a scroll that takes it away, a gathering
//! for a quest, the call of its guild's leader. The original's `CIFDelayGaugeBoard`
//! `[F OpenVSRO, e404152d5: CIFDelayGaugeBoard, CIFDelayInfo]`.
//!
//! The server counts the seconds too, and says when a cast breaks off. A gauge only shows them. Of
//! the building in a fortress alone the server hears when the gauge is full. One of each kind can
//! run, the newest at the bottom.

use std::mem::discriminant;
use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::ui::UiTargetCamera;
use bevy::ui_widgets::Activate;
use packets::agent::inventory::ItemUseResponse;
use packets::agent::prelude::{EntityStateUpdate, GameReset, TransitionCastingCancelRequest};
use packets::agent::quest::{
    QuestGatheringBegin, QuestGatheringCancelRequest, QuestGatheringCancelResponse,
};
use sro_ui::gauge::Gauge;

use crate::assets::resinfo::interface_text::Value;
use crate::core::hands::HandsAppExt;
use crate::net::out::NetOut;
use crate::plugins::hud::layer;
use crate::plugins::hud::message_box::{change, MessageBoxes};
use crate::plugins::hud::modal_dialog::plate_node;
use crate::plugins::hud::quest::model::quest_title;
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::hud::toast::{ShowToast, ToastKind};
use crate::plugins::hud::underbar::cast::{unpack_type_id, UseItemRequest};
use crate::plugins::net::entities::NetworkId;
use crate::plugins::player::Player;
use crate::plugins::textdata::{item_name, Tables};
use crate::scenes::SceneState;

const FILE: &str = "media://resinfo/ifdelayinfo.txt";
const SECTION: &str = "Create";

// Its controls, by their `ID`.
const FILL: i32 = 10;
const CANCEL: i32 = 11;
const NAME: i32 = 12;

const PLATE: &str = "media://interface/ifcommon/com_casting_window.ddj";
/// How large that picture is, and with it a gauge.
const SIZE: (f32, f32) = (192.0, 36.0);
/// From the lowest gauge to the edge of the screen, and to the one above it.
const BELOW: f32 = 53.0;
const BETWEEN: f32 = 2.0;

/// The return scrolls and the reverse return scrolls, by their type ids.
const SCROLLS: [(u32, u32, u32, u32); 2] = [(3, 3, 3, 1), (3, 3, 3, 3)];
/// The parameter of a scroll with the milliseconds that it takes.
const SCROLL_TIME: usize = 1;

/// The kind of [`EntityStateUpdate`] that tells of a cast; the value 0 says that it broke off
/// `[F OpenVSRO, e404152d5]`.
const STATE_KIND_CAST: u8 = 11;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CastKind {
    Scroll,
    Gathering { quest: u32 },
    Recall,
    Building,
}

/// A gauge that runs.
#[derive(Component)]
pub struct Cast {
    kind: CastKind,
    label: String,
    timer: Timer,
}

impl Cast {
    /// Whether it keeps the hands busy. The character uses nothing but potions and cures
    /// meanwhile.
    pub fn holds_hands(&self) -> bool {
        matches!(self.kind, CastKind::Gathering { .. } | CastKind::Building)
    }
}

/// Where the gauges stand.
#[derive(Component)]
struct Board;

/// The control that fills, once the gauge is drawn.
#[derive(Component)]
struct Fill(Entity);

/// Starts and stops gauges.
#[derive(SystemParam)]
pub struct CastGauge<'w, 's> {
    commands: Commands<'w, 's>,
    casts: Query<'w, 's, (Entity, &'static Cast)>,
    board: Query<'w, 's, Entity, With<Board>>,
}

impl CastGauge<'_, '_> {
    /// Start a gauge, in place of one of the same kind.
    pub fn start(&mut self, kind: CastKind, label: String, time: Duration) {
        self.stop(|old| discriminant(&old) == discriminant(&kind));
        let Ok(board) = self.board.single() else {
            return;
        };
        let timer = Timer::new(time, TimerMode::Once);
        self.commands.spawn((
            Cast { kind, label, timer },
            Name::from("Cast Gauge"),
            Node {
                position_type: PositionType::Relative,
                ..plate_node((0.0, 0.0, SIZE.0, SIZE.1))
            },
            ChildOf(board),
        ));
    }

    /// Whether the gauge of this kind is full. `None` if none runs.
    pub fn is_full(&self, kind: CastKind) -> Option<bool> {
        let mut casts = self.casts.iter();
        let (_, cast) = casts.find(|(_, cast)| cast.kind == kind)?;
        Some(cast.timer.is_finished())
    }

    /// Take the gauges of `these` kinds away. `false` if none ran.
    pub fn stop(&mut self, these: impl Fn(CastKind) -> bool) -> bool {
        let mut stopped = false;
        for (gauge, _) in self.casts.iter().filter(|(_, cast)| these(cast.kind)) {
            self.commands.entity(gauge).despawn();
            stopped = true;
        }
        stopped
    }
}

pub struct CastGaugePlugin;

impl Plugin for CastGaugePlugin {
    fn build(&self, app: &mut App) {
        let packets = (
            start_scroll,
            break_off,
            start_gathering,
            stop_gathering,
            clear,
        );
        app.hold_hands_while(|casts: Query<&Cast>| casts.iter().any(Cast::holds_hands))
            .add_systems(OnEnter(SceneState::GameWorld), spawn_board)
            .add_systems(
                Update,
                (packets.chain(), draw_gauges, run_gauges)
                    .chain()
                    .run_if(super::hud_scenes),
            );
    }
}

pub(super) fn spawn_board(mut commands: Commands, cameras: Query<Entity, With<Camera2d>>) {
    let Ok(camera) = cameras.single() else {
        warn!("cast gauge: no 2d camera");
        return;
    };
    let height = |units| plate_node((0.0, 0.0, 0.0, units)).height;
    commands.spawn((
        Board,
        Name::from("Cast Gauges"),
        DespawnOnExit(SceneState::GameWorld),
        Node {
            position_type: PositionType::Absolute,
            bottom: height(BELOW),
            width: Val::Percent(100.0),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: height(BETWEEN),
            ..default()
        },
        layer::STANDING_POPUP,
        UiTargetCamera(camera),
        Pickable::IGNORE,
    ));
}

/// The server lets the character read the scroll. The answer names the slot of the bag, which may
/// be empty by now, so the item is the scroll that the player used last.
fn start_scroll(
    mut uses: MessageReader<UseItemRequest>,
    mut answers: MessageReader<ItemUseResponse>,
    mut used: Local<Option<u32>>,
    tables: Res<Tables>,
    mut gauges: CastGauge,
) {
    let items = &tables.item_data;
    let row = |ref_id: u32| items.get(&(ref_id as i32));
    for request in uses.read() {
        let type_ids = row(request.ref_id).and_then(|row| row.type_ids());
        if type_ids.is_some_and(|ids| SCROLLS.contains(&ids)) {
            *used = Some(request.ref_id);
        }
    }
    for answer in answers.read() {
        let ItemUseResponse::Success { type_id, .. } = answer else {
            continue;
        };
        if !SCROLLS.contains(&unpack_type_id(*type_id)) {
            continue;
        }
        let Some(ref_id) = used.take() else {
            continue;
        };
        let time = row(ref_id).and_then(|row| row.param(SCROLL_TIME));
        if let Some(time) = time.and_then(|time| u64::try_from(time).ok()) {
            let name = item_name(items, &tables.text_names, ref_id);
            gauges.start(CastKind::Scroll, name, Duration::from_millis(time));
        }
    }
}

/// The character does not go: for the button of the gauge, or for what else ends its cast.
fn break_off(
    mut states: MessageReader<EntityStateUpdate>,
    players: Query<&NetworkId, With<Player>>,
    tables: Res<Tables>,
    mut gauges: CastGauge,
    mut log: ResMut<SystemMessageLog>,
) {
    for state in states.read() {
        let own = players.iter().any(|id| id.0 == state.unique_id);
        if !own || (state.kind, state.value) != (STATE_KIND_CAST, 0) {
            continue;
        }
        if gauges.stop(|kind| matches!(kind, CastKind::Scroll | CastKind::Recall)) {
            log.tell(tables.ui_strings.get_message_or(
                "UIIT_MSG_TRANSITION_CANCEL_RESULT",
                "The teleport was called off.",
            ));
        }
    }
}

fn start_gathering(
    mut begins: MessageReader<QuestGatheringBegin>,
    tables: Res<Tables>,
    mut gauges: CastGauge,
) {
    for &QuestGatheringBegin { quest, seconds } in begins.read() {
        let speech = |key: &str| tables.speech_text.get(key);
        let title = quest_title(tables.quest_table.table(), speech, quest);
        let time = Duration::from_secs(seconds.into());
        gauges.start(CastKind::Gathering { quest }, title, time);
    }
}

fn stop_gathering(
    mut answers: MessageReader<QuestGatheringCancelResponse>,
    tables: Res<Tables>,
    mut gauges: CastGauge,
    mut toasts: MessageWriter<ShowToast>,
    mut log: ResMut<SystemMessageLog>,
) {
    let word = |key, english| tables.ui_strings.get_message_or(key, english);
    for answer in answers.read() {
        match *answer {
            QuestGatheringCancelResponse::Cancelled { quest } => {
                if gauges.stop(|kind| kind == CastKind::Gathering { quest }) {
                    let failed = word(
                        "UIIT_MSG_QUEST_GET_ITEM_FAILURE",
                        "You did not get the item(s).",
                    );
                    toasts.write(ShowToast::new(ToastKind::Warning, failed));
                }
            }
            QuestGatheringCancelResponse::Refused { .. } => log.tell(word(
                "UIIT_STT_ERR_COMMON_NOT_ACCEPT",
                "Request was not executed correctly.",
            )),
        }
    }
}

/// The character is elsewhere.
fn clear(mut resets: MessageReader<GameReset>, mut gauges: CastGauge) {
    if resets.read().count() > 0 {
        gauges.stop(|_| true);
    }
}

fn draw_gauges(casts: Query<(Entity, &Cast), Without<Fill>>, mut boxes: MessageBoxes) {
    for (gauge, cast) in &casts {
        let Some(mut controls) = boxes.controls_in(FILE, SECTION, &[FILL, CANCEL, NAME]) else {
            return;
        };
        let art = match cast.kind {
            CastKind::Scroll | CastKind::Recall | CastKind::Building => "com_casting_gauge_return",
            CastKind::Gathering { .. } => "com_casting_gauge_collection",
        };
        let art = Value::Str(format!("interface\\ifcommon\\{art}.ddj"));
        change(&mut controls, FILL, "DDJ", art);

        boxes.picture(gauge, PLATE.into());
        let drawn = boxes.draw_on(gauge, &controls, |_| true);
        boxes.write(&drawn, NAME, cast.label.clone());
        let kind = cast.kind;
        boxes
            .button(drawn.by_id[&CANCEL], "ifcommon/com_casting_cancel")
            .observe(move |_: On<Activate>, out: NetOut, mut gauges: CastGauge| {
                match kind {
                    CastKind::Scroll | CastKind::Recall => out.send(TransitionCastingCancelRequest),
                    CastKind::Gathering { quest } => {
                        out.send(QuestGatheringCancelRequest { quest })
                    }
                    CastKind::Building => gauges.stop(|old| old == kind),
                };
            });
        let fill = drawn.by_id[&FILL];
        boxes.commands.entity(fill).insert(Gauge(0.0));
        boxes.commands.entity(gauge).insert(Fill(fill));
    }
}

/// Nothing comes at the end of a gathering, so its gauge goes by itself. Another one stays full
/// until the character is elsewhere.
fn run_gauges(
    time: Res<Time>,
    mut casts: Query<(Entity, &mut Cast, Option<&Fill>)>,
    mut fills: Query<&mut Gauge>,
    mut commands: Commands,
) {
    for (gauge, mut cast, fill) in &mut casts {
        cast.timer.tick(time.delta());
        if cast.timer.is_finished() && matches!(cast.kind, CastKind::Gathering { .. }) {
            commands.entity(gauge).despawn();
            continue;
        }
        if let Some(mut fill) = fill.and_then(|fill| fills.get_mut(fill.0).ok()) {
            fill.set_if_neq(Gauge(cast.timer.fraction()));
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::state::app::StatesPlugin;
    use bevy::ui::UiGlobalTransform;

    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::hud::message_box::testing::{box_app, control, file_comes_in};
    use crate::plugins::hud::underbar::cast::pack_type_id;
    use crate::plugins::hud::window_smoke::layout_app;
    use crate::plugins::textdata::ClientItemData;

    const SCROLL: u32 = 61;
    const OWN: u32 = 9;

    /// A gathering that runs.
    pub(in crate::plugins::hud) fn gathering() -> Cast {
        Cast {
            kind: CastKind::Gathering { quest: 3 },
            label: String::new(),
            timer: Timer::from_seconds(10.0, TimerMode::Once),
        }
    }

    /// The character `OWN` in the world, whose bag has had a scroll of five seconds.
    fn playing() -> App {
        let mut fields = vec![String::from("0"); 161];
        for (field, value) in [(9, "3"), (10, "3"), (11, "3"), (12, "1"), (118, "5000")] {
            fields[field] = value.into();
        }
        let scroll = crate::assets::textdata::test_row(fields);
        let mut app = box_app();
        app.add_plugins((StatesPlugin, CastGaugePlugin))
            .insert_state(SceneState::GameWorld)
            .insert_resource(Tables {
                item_data: ClientItemData::from_data(ItemData([(SCROLL as i32, scroll)].into())),
                ..default()
            })
            .init_resource::<Time>()
            .init_resource::<SystemMessageLog>()
            .add_message::<UseItemRequest>()
            .add_message::<ItemUseResponse>()
            .add_message::<EntityStateUpdate>()
            .add_message::<QuestGatheringBegin>()
            .add_message::<QuestGatheringCancelResponse>()
            .add_message::<GameReset>()
            .add_message::<ShowToast>();
        app.world_mut().spawn((Player, NetworkId(OWN)));
        app
    }

    /// What runs, and for how many seconds in all.
    fn running(app: &mut App) -> Vec<(CastKind, u64)> {
        let mut casts = app.world_mut().query::<&Cast>();
        let casts = casts.iter(app.world());
        casts
            .map(|cast| (cast.kind, cast.timer.duration().as_secs()))
            .collect()
    }

    #[test]
    fn the_newest_of_each_kind_stands_lowest() {
        let screen = UVec2::new(1600, 900);
        let (mut app, _) = layout_app(screen);
        let world = app.world_mut();
        world.run_system_once(spawn_board).expect("a board");
        let [first, second] = [1, 2].map(|quest| CastKind::Gathering { quest });
        for kind in [CastKind::Scroll, first, second] {
            let start = move |mut gauges: CastGauge| {
                gauges.start(kind, String::new(), Duration::from_secs(9));
            };
            world.run_system_once(start).expect("a gauge");
        }
        app.update();
        let world = app.world_mut();
        let mut gauges = world.query::<(&Cast, &ComputedNode, &UiGlobalTransform)>();
        let below = gauges.iter(world).map(|(cast, node, at)| {
            let below = screen.y as f32 - at.translation.y - node.size().y / 2.0;
            (cast.kind, (below / node.size().y * SIZE.1).round())
        });
        let mut below: Vec<_> = below.collect();
        below.sort_by(|a, b| b.1.total_cmp(&a.1));
        assert_eq!(below, [(CastKind::Scroll, 91.0), (second, 53.0)]);
    }

    #[test]
    fn a_scroll_runs_from_the_answer_until_it_breaks_off() {
        let mut app = playing();
        app.world_mut().write_message(UseItemRequest {
            ref_id: SCROLL,
            slot: None,
            target_slot: None,
        });
        app.update();
        assert_eq!(running(&mut app), [], "the server has not answered");
        app.world_mut().write_message(ItemUseResponse::Success {
            slot: 13,
            remaining: 0,
            type_id: pack_type_id(3, 3, 3, 1),
        });
        app.update();
        assert_eq!(running(&mut app), [(CastKind::Scroll, 5)]);
        for (unique_id, left) in [(OWN + 1, 1), (OWN, 0)] {
            app.world_mut().write_message(EntityStateUpdate {
                unique_id,
                kind: STATE_KIND_CAST,
                value: 0,
                unk_u8_00: None,
            });
            app.update();
            assert_eq!(running(&mut app).len(), left, "{unique_id}");
        }
    }

    #[test]
    fn a_gathering_fills_its_gauge_and_ends_by_itself() {
        let mut app = playing();
        let (connection, _peer) = SilkroadConnection::loopback();
        let world = app.world_mut();
        let server = world.spawn((connection, AgentConnection)).id();
        world.write_message(QuestGatheringBegin {
            quest: 3,
            seconds: 10,
        });
        app.update();
        file_comes_in(&mut app, FILE, SECTION, [FILL, CANCEL, NAME]);
        let entity = control(app.world_mut(), CANCEL).expect("it is drawn");
        app.world_mut().trigger(Activate { entity });
        let connection = app.world().get::<SilkroadConnection>(server).unwrap();
        assert_eq!(connection.queued(), [(0x70DB, vec![3, 0, 0, 0])]);

        let half = Duration::from_secs(5);
        for filled in [Some(Gauge(0.5)), None] {
            app.world_mut().resource_mut::<Time>().advance_by(half);
            app.update();
            let fill = control(app.world_mut(), FILL);
            let fill = fill.and_then(|fill| app.world().get::<Gauge>(fill).copied());
            assert_eq!(fill, filled);
        }
    }
}
