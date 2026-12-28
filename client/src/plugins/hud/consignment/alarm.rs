//! The mark of a running ticket, and the list that a press on it opens: what becomes of the goods
//! of the account, wherever the player is `[F OpenVSRO, e404152d5: CIFOpenMarketAlramGuide,
//! CNIFOpenMarketAlramWnd, CNIFOpenMarketAlramSlot]`.
//!
//! The mark has the second place of the row under the minimap, beside that of a new letter. It
//! pulses once a good was sold or nobody bought it in time, until the player looks at the list.

use bevy::prelude::*;
use bevy::ui::{ScrollPosition, UiTargetCamera};
use bevy::ui_widgets::Activate;
use packets::agent::consignment::{
    consignment_state, ConsignedGood, ConsignmentListResponse, ConsignmentUpdate,
};
use sro_layout::tree::{Art, LayoutNode};

use super::model::{now, Consignment};
use super::ui::{button, name, small_font};
use crate::plugins::hud::community::letter_alarm::pulse;
use crate::plugins::hud::file_window::FileWindows;
use crate::plugins::hud::layer;
use crate::plugins::hud::layout::rect_of;
use crate::plugins::hud::modal_dialog::plate_node;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// The second place of the row, from the top right corner of the screen.
const LEFT: f32 = -90.0;
const TOP: f32 = 180.0;
const SIDE: f32 = 40.0;

const MARK_DDJ: &str = "media://icon/etc/sell_icon_1.ddj";
/// Lies over the mark, and comes and goes.
const GLOW_DDJ: &str = "media://icon/etc/sell_icon_2.ddj";

const LAYOUT: &str = "media://res_ui/open_market_2.2dt";
/// What the frame of the window leaves of the 339 x 331 in the file.
const CONTENT_SIZE: (f32, f32) = (315.0, 279.0);
/// How many rows show at once, and how far one is below the other.
const ROWS: i32 = 10;
const PITCH: i32 = 23;

// The numbers of the controls in the file.
const FIRST_ROW: i32 = 30;
const BAR: i32 = 80;
const NAME: i32 = 21;
const MINUTES: i32 = 41;
const FOLD: i32 = 58;

/// The button of a head that shows its goods. The file has the other one.
const UNFOLDED_ART: &str = "interface\\guild\\gil_friend_grop_close.ddj";
const EXPIRED: Color = Color::srgb_u8(0xFF, 0x4A, 0x4A);

/// The groups of the list, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    ForSale,
    Sold,
    Expired,
}

impl Group {
    const ALL: [Self; 3] = [Self::ForSale, Self::Sold, Self::Expired];

    fn of(good: &ConsignedGood) -> Self {
        match good.state {
            consignment_state::SOLD => Self::Sold,
            consignment_state::EXPIRED => Self::Expired,
            _ => Self::ForSale,
        }
    }

    fn title(self) -> (&'static str, &'static str) {
        match self {
            Self::ForSale => (
                "UIIT_STT_OPEN_MARKET_ANNOUNCING_UI_TRADE_ENTER",
                "Sale Registered",
            ),
            Self::Sold => (
                "UIIT_STT_OPEN_MARKET_ANNOUNCING_UI_TRADE_FINISH",
                "Sale Complete",
            ),
            Self::Expired => (
                "UIIT_STT_OPEN_MARKET_ANNOUNCING_UI_DELETE_WAIT",
                "Deletion Pending",
            ),
        }
    }
}

#[derive(Resource, Default)]
pub struct Notice {
    /// Whether a good was sold or ran out since the player looked.
    unseen: bool,
    open: bool,
    /// The group that shows its goods.
    unfolded: Option<Group>,
}

#[derive(Component)]
pub struct TicketMark;

#[derive(Component)]
pub struct TicketGlow;

#[derive(Component)]
pub struct NoticeWindow;

/// The rows go in here, each like this one of the file.
#[derive(Component)]
pub struct GoodsList(LayoutNode);

/// 0xB50E and 0x350D.
pub fn notice_news(
    mut answers: MessageReader<ConsignmentListResponse>,
    mut updates: MessageReader<ConsignmentUpdate>,
    mut notice: ResMut<Notice>,
) {
    let own = answers.read().flat_map(|answer| match answer {
        ConsignmentListResponse::Goods { goods } => goods.as_slice(),
        ConsignmentListResponse::Refused { .. } => &[],
    });
    let changes = updates.read().flat_map(|update| &update.goods);
    let states = own
        .map(|good| good.state)
        .chain(changes.map(|change| change.state));
    let news = states
        .filter(|state| matches!(*state, consignment_state::SOLD | consignment_state::EXPIRED));
    if news.count() > 0 && !notice.open {
        notice.unseen = true;
    }
}

/// The mark is there as long as a ticket runs, and leaves for the list.
pub fn show_mark(
    state: Res<Consignment>,
    notice: Res<Notice>,
    asset_server: Res<AssetServer>,
    cameras: Query<Entity, With<Camera2d>>,
    marks: Query<Entity, With<TicketMark>>,
    mut commands: Commands,
) {
    if state.ticket.is_none() || notice.open {
        for mark in &marks {
            commands.entity(mark).despawn();
        }
        return;
    }
    let Some(camera) = cameras.iter().next().filter(|_| marks.is_empty()) else {
        return;
    };
    let picture = |path: &'static str| {
        let image = ImageNode {
            image: asset_server.load(path),
            image_mode: NodeImageMode::Stretch,
            ..default()
        };
        (plate_node((0.0, 0.0, SIDE, SIDE)), image, Pickable::IGNORE)
    };
    let corner = Node {
        position_type: PositionType::Absolute,
        right: Val::ZERO,
        top: Val::ZERO,
        ..default()
    };
    commands
        .spawn((
            TicketMark,
            Name::from("Consignment Ticket Mark"),
            corner,
            layer::STANDING,
            UiTargetCamera(camera),
            DespawnOnExit(SceneState::GameWorld),
        ))
        .with_children(|corner| {
            corner
                .spawn((
                    button(),
                    plate_node((LEFT, TOP, SIDE, SIDE)),
                    children![picture(MARK_DDJ), (TicketGlow, picture(GLOW_DDJ))],
                ))
                .observe(|_: On<Activate>, mut notice: ResMut<Notice>| {
                    notice.open = true;
                    notice.unseen = false;
                });
        });
}

pub fn pulse_mark(
    time: Res<Time>,
    notice: Res<Notice>,
    mut glows: Query<&mut ImageNode, With<TicketGlow>>,
) {
    let alpha = match notice.unseen {
        true => pulse(time.elapsed_secs()),
        false => 0.0,
    };
    for mut glow in &mut glows {
        let color = glow.color.with_alpha(alpha);
        if glow.color != color {
            glow.color = color;
        }
    }
}

/// The list is there until the player closes it.
pub fn sync_window(
    notice: Res<Notice>,
    windows: Query<Entity, With<NoticeWindow>>,
    mut files: FileWindows,
) {
    if !notice.open {
        for window in &windows {
            files.commands.entity(window).despawn();
        }
    }
    if !notice.open || !windows.is_empty() {
        return;
    }
    let close = |_: On<Activate>, mut notice: ResMut<Notice>| notice.open = false;
    let title = (
        "UIIT_STT_OPEN_MARKET_ANNOUNCING_UI",
        "Consignment Notification Window",
    );
    let opened = files.open(NoticeWindow, LAYOUT, CONTENT_SIZE, title, close);
    let Some((window, parts)) = opened else {
        return;
    };
    let is_row = |id: i32| (FIRST_ROW..FIRST_ROW + ROWS).contains(&id);
    for part in &parts {
        if !is_row(part.id) && part.id != BAR {
            files.spawn(part, window);
        }
    }
    let part = |id: i32| parts.iter().find(|part| part.id == id);
    let (Some(row), Some(bar)) = (part(FIRST_ROW), part(BAR)) else {
        error_once!("{LAYOUT}: there is no list in it");
        return;
    };
    let (x, y, w, _) = rect_of(row);
    let place = (x, y, w, (ROWS * PITCH) as f32);
    let list = GoodsList(row.clone());
    files.spawn_list(place, rect_of(bar), PITCH as f32, list, window);
}

/// What a row of the list shows.
#[derive(Debug, PartialEq)]
enum Row<'a> {
    /// A group, and how many goods it has.
    Head(Group, usize),
    Good(&'a ConsignedGood),
}

/// All groups, and under the unfolded one its goods.
fn rows(own: &[ConsignedGood], unfolded: Option<Group>) -> Vec<Row<'_>> {
    let mut rows = Vec::new();
    for group in Group::ALL {
        let goods = || own.iter().filter(move |good| Group::of(good) == group);
        rows.push(Row::Head(group, goods().count()));
        if unfolded == Some(group) {
            rows.extend(goods().map(Row::Good));
        }
    }
    rows
}

/// What a control of a row says.
fn words(tables: &Tables, control: i32, row: &Row, most_goods: usize) -> Option<String> {
    let text = |(key, english)| tables.ui_strings.get_or(key, english);
    match (control, row) {
        (NAME, Row::Head(group, goods)) => {
            Some(format!("{} ({goods}/{most_goods})", text(group.title())))
        }
        (NAME, Row::Good(good)) => Some(format!("- {}", name(tables, good.ref_id))),
        (MINUTES, Row::Good(good)) => {
            let minutes = good.ends.saturating_sub(now()) / 60;
            let unit = text(("UIIT_STT_QUEST_MINUTE", "Minutes"));
            Some(format!("{minutes} {unit}"))
        }
        _ => None,
    }
}

/// Build the rows anew when they change. The minutes that are left pass by themselves.
pub fn list_goods(
    state: Res<Consignment>,
    notice: Res<Notice>,
    mut minute: Local<u32>,
    lists: Query<(Entity, Ref<GoodsList>)>,
    mut files: FileWindows,
) {
    let this_minute = now() / 60;
    let passed = std::mem::replace(&mut *minute, this_minute) != this_minute;
    let Ok((list, pattern)) = lists.single() else {
        return;
    };
    if !(passed || state.is_changed() || notice.is_changed() || pattern.is_added()) {
        return;
    }
    files.commands.entity(list).despawn_related::<Children>();
    if notice.is_changed() {
        let top = ScrollPosition::default();
        files.commands.entity(list).insert(top);
    }
    let font = files.font();
    let most_goods = state.terms().most_goods;
    for (at, row) in (0..).zip(rows(&state.own, notice.unfolded)) {
        let mut plate = pattern.0.clone();
        (plate.rect.x, plate.rect.y) = (0, at * PITCH);
        let (parent, _) = files.spawn(&plate, list);
        for mut part in plate.children {
            let head = match row {
                Row::Head(group, _) if part.id == FOLD => Some(group),
                Row::Good(_) if part.id == FOLD => continue,
                _ => None,
            };
            if head.is_some() && head == notice.unfolded {
                part.art = Art::Image(UNFOLDED_ART.to_owned());
            }
            let (control, text) = files.spawn(&part, parent);
            if let Some(group) = head {
                let fold = move |_: On<Activate>, mut notice: ResMut<Notice>| {
                    notice.unfolded = (notice.unfolded != Some(group)).then_some(group);
                };
                let mut control = files.commands.entity(control);
                control.insert(button()).observe(fold);
            }
            let words = words(&files.tables, part.id, &row, most_goods);
            let (Some(text), Some(words)) = (text, words) else {
                continue;
            };
            let mut text = files.commands.entity(text);
            text.insert(Text::new(words));
            if part.id == MINUTES {
                text.insert(small_font(&font));
            }
            if matches!(row, Row::Good(good) if Group::of(good) == Group::Expired) {
                text.insert(TextColor(EXPIRED));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::consignment::consignment_terms::COMMON;
    use packets::agent::consignment::ConsignmentChange;

    use super::super::model::test::good;
    use super::super::model::Ticket;
    use super::*;
    use crate::plugins::hud::game_window::outer_size;
    use crate::plugins::hud::window_smoke::hud_app;

    #[test]
    fn the_window_is_as_large_as_in_the_file() {
        assert_eq!(outer_size(CONTENT_SIZE), (339.0, 331.0));
    }

    #[test]
    fn a_group_shows_its_goods_when_it_is_unfolded() {
        let own = [
            good(1, consignment_state::FOR_SALE),
            good(2, consignment_state::SOLD),
            good(3, consignment_state::EXPIRED),
            good(4, consignment_state::SOLD),
        ];
        let listed = |unfolded| {
            let rows = rows(&own, unfolded);
            let row = |row: &Row| match row {
                Row::Head(group, goods) => format!("{group:?} {goods}"),
                Row::Good(good) => good.id.to_string(),
            };
            rows.iter().map(row).collect::<Vec<_>>()
        };
        assert_eq!(listed(None), ["ForSale 1", "Sold 2", "Expired 1"]);
        let sold = listed(Some(Group::Sold));
        assert_eq!(sold, ["ForSale 1", "Sold 2", "2", "4", "Expired 1"]);
    }

    /// Through the whole HUD.
    #[test]
    fn the_mark_of_a_ticket_pulses_for_a_sold_good_until_the_player_looks() {
        let mut app = hud_app();
        let mut mark = |ticket: bool| {
            let ticket = ticket.then_some(Ticket {
                ref_id: 35582,
                ends: u32::MAX,
                runs: 1,
                terms: COMMON,
            });
            app.world_mut().resource_mut::<Consignment>().ticket = ticket;
            app.world_mut().write_message(ConsignmentUpdate {
                goods: vec![ConsignmentChange {
                    id: 1,
                    state: consignment_state::SOLD,
                    ref_id: 1,
                    ends: 0,
                }],
            });
            app.update();
            app.update();
            let mut marks = app.world_mut().query_filtered::<Entity, With<TicketMark>>();
            let mark = marks.iter(app.world()).next()?;
            assert!(app.world().resource::<Notice>().unseen);
            let button = app.world().get::<Children>(mark)?[0];
            app.world_mut().trigger(Activate { entity: button });
            app.update();
            assert_eq!(marks.iter(app.world()).count(), 0, "the list is there");
            let notice = std::mem::take(&mut *app.world_mut().resource_mut::<Notice>());
            Some((notice.open, notice.unseen))
        };
        assert_eq!(mark(false), None);
        assert_eq!(mark(true), Some((true, false)));
        assert!(mark(true).is_some(), "the list is closed again");
        assert_eq!(mark(false), None);
    }
}
