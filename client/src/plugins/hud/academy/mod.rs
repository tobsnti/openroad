//! The window of the academy: who is in it, and what its leader lets all of them know.
//!
//! `ifapprenticeship.txt` says where the leader, the rows, the notice and the buttons stand, and
//! `ifapprenticeshipslot.txt` what a row has. Both are read from the player's own files. What
//! shows is made anew when it changes. The first two rows are of those who help the leader, the
//! other five of those who learn. The leader sees a button in each row, and everybody else one in
//! the own [F OpenVSRO, e404152d5]. An apprentice that graduates says what it thinks of the academy
//! ([`appraisal`]). Some of it the client does by itself ([`newcomers`]).
//!
//! The string table calls an academy `TC`, a training camp, and the files an apprenticeship.
//!
//! **Stated deviations (ADR 0009).** The original shows this as a page of its main window, and the
//! head of a member's model as its picture. Here it is a window of its own, and the picture is the
//! icon of the model.

mod appraisal;
pub mod circles;
pub mod matching;
mod newcomers;
pub mod points;
pub mod questions;

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, Button};

use packets::agent::academy::{
    AcademyMember, ACADEMY_APPRENTICE, ACADEMY_GUARDIAN, ACADEMY_LEADER,
};

use crate::assets::resinfo::interface_text::InterfaceTextAsset;
use crate::assets::FontAssets;
use crate::plugins::hud::community::notice_write::{GuildNoticeWrite, NoticeOf};
use crate::plugins::hud::community::page::{
    spawn_long_text, spawn_tree, spawn_window_button, text_font, SelectedPlayer,
};
use crate::plugins::hud::game_window::{
    abs_node, spawn_game_window, spawn_nine_slice, text_line, tiles,
};
use crate::plugins::hud::layout::{HudLayouts, LayoutEntities};
use crate::plugins::hud::modal_dialog::{Area, BoxBuilder};
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::net::academy::{AcademyAction, AcademyRoster};
use crate::plugins::textdata::Tables;

const WINDOW_FILE: &str = "ifapprenticeship.txt";
const ROW_FILE: &str = "ifapprenticeshipslot.txt";

/// As large as `GDR_APPRENTICESHIP_FRAMEL` is wide, and down to the lower edge of the buttons.
const SIZE: (f32, f32) = (364.0, 363.0);
/// Where the text of the notice opens, and in there its grounds, the text with its bar and the
/// button that closes it [F OpenVSRO, e404152d5: `CIFGuildNotifyContents`].
const NOTICE: Area = (0.0, 102.0, 364.0, 201.0);
const NOTICE_FRAME: &str = "media://interface/inventory/int_window_";
const NOTICE_GROUNDS: [(Area, &str); 2] = [
    (
        (10.0, 8.0, 344.0, 180.0),
        "media://interface/ifcommon/bg_tile/com_bg_tile_b.ddj",
    ),
    (
        (10.0, 11.0, 332.0, 139.0),
        "media://interface/ifcommon/bg_tile/com_bg_tile_e.ddj",
    ),
];
const NOTICE_TEXT: Area = (23.0, 27.0, 293.0, 109.0);
const NOTICE_BAR: Area = (326.0, 28.0, 16.0, 92.0);
const NOTICE_CLOSE: (f32, f32) = (142.0, 168.0);
/// The title in its strip [F OpenVSRO, e404152d5].
const TITLE_AT: (f32, f32) = (80.0, 7.0);

/// The controls of the window that a value goes into or a press on does something, by `ID`.
const LEADER_MARK: i32 = 14;
const LEADER_CAPTION: i32 = 43;
const DISBAND: i32 = 48;
const INVITE: i32 = 20;
const MATCH: i32 = 22;
const TITLE: i32 = 61;
const WRITE_NOTICE: i32 = 62;
const FIRST_ROW: i32 = 30;
/// And of a row.
const ROW_BUTTON: i32 = 18;

/// How many are in an academy: the leader, those who help it, and those who learn.
const ROOM: [(u8, usize); 3] = [
    (ACADEMY_LEADER, 1),
    (ACADEMY_GUARDIAN, 2),
    (ACADEMY_APPRENTICE, 5),
];

/// Where a member stands: the controls for its picture, its mark, name, level and rank.
struct Cells {
    picture: i32,
    mark: i32,
    name: i32,
    level: i32,
    rank: i32,
}

const LEADER_CELLS: Cells = Cells {
    picture: 41,
    mark: 15,
    name: 42,
    level: 44,
    rank: 45,
};
const ROW_CELLS: Cells = Cells {
    picture: 9,
    mark: 10,
    name: 11,
    level: 13,
    rank: 14,
};

#[derive(Resource, Default)]
pub struct AcademyWindowState {
    pub open: bool,
    /// Whether the text of the notice shows.
    notice: bool,
}

#[derive(Component)]
pub struct AcademyWindowRoot;

/// The part of the window that is made anew, at the scale the window was built with.
#[derive(Component)]
pub struct AcademyBoard {
    scale: f32,
}

/// What a press on a button of the window does.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
enum AcademyButton {
    Ask(AcademyAction),
    /// Ask the apprentice what it thinks of the academy.
    Appraise,
    Invite,
    Match,
    Notice,
    WriteNotice,
}

/// What the window shows.
#[derive(Debug, Default, PartialEq)]
struct View {
    is_in_one: bool,
    leads: bool,
    honor_rank: u8,
    title: String,
    notice: Option<String>,
    /// The leader, then the rows.
    members: Vec<Option<MemberView>>,
}

#[derive(Debug, PartialEq)]
struct MemberView {
    name: String,
    level: String,
    rank: u8,
    /// The number of its model, while it is online.
    model: Option<u32>,
    /// The button of its row.
    button: Option<AcademyButton>,
}

impl View {
    /// The academy as the player `own` sees it, with the text of the notice if that is `open`.
    fn of(roster: &AcademyRoster, own: &str, open: bool) -> Self {
        let Some(academy) = &roster.0 else {
            return Self::default();
        };
        let leads = roster.is_led_by(own);
        let show = |member: &AcademyMember| MemberView {
            name: member.name.clone(),
            level: format!("{}({})", member.level, member.highest_level),
            rank: rank(member.role, member.highest_level),
            model: (!member.offline).then_some(member.ref_id),
            button: row_button(member, member.name == own, leads),
        };
        let mut members = Vec::new();
        for (role, room) in ROOM {
            let mut of_role = academy.members.iter().filter(|member| member.role == role);
            members.extend((0..room).map(|_| of_role.next().map(show)));
        }
        let has_notice = open && !academy.notice_title.is_empty();
        Self {
            is_in_one: true,
            leads,
            honor_rank: academy.honor_rank,
            title: academy.notice_title.clone(),
            notice: has_notice.then(|| academy.notice.clone()),
            members,
        }
    }
}

/// The button in the row of `member`: with it the member itself goes, or the leader sends it away.
/// With the level for it the member graduates, and one level later the leader can have it graduate
/// [F OpenVSRO, e404152d5].
fn row_button(member: &AcademyMember, is_own: bool, leads: bool) -> Option<AcademyButton> {
    let is_apprentice = member.role == ACADEMY_APPRENTICE;
    let level = if is_apprentice { 40 } else { 60 };
    let action = match (is_own, leads) {
        (true, false) if member.highest_level < level => AcademyAction::Leave,
        (true, false) if is_apprentice => return Some(AcademyButton::Appraise),
        (true, false) => AcademyAction::Graduate(0),
        (false, true) if member.highest_level <= level => AcademyAction::Expel(member.name.clone()),
        (false, true) => AcademyAction::HaveGraduate(member.name.clone()),
        _ => return None,
    };
    Some(AcademyButton::Ask(action))
}

/// The rank of a member, 1 to 7, by its role and the highest level it ever had
/// [F OpenVSRO, e404152d5].
fn rank(role: u8, highest_level: u8) -> u8 {
    match (role, highest_level) {
        (ACADEMY_LEADER, _) => 7,
        (ACADEMY_GUARDIAN, 50..) => 6,
        (ACADEMY_GUARDIAN, _) => 5,
        (_, ..=10) => 1,
        (_, ..=20) => 2,
        (_, ..=30) => 3,
        _ => 4,
    }
}

/// The key of a rank's name, and what to show without one.
fn rank_name(rank: u8) -> (&'static str, &'static str) {
    match rank {
        1 => ("UIIT_STT_TC_FIRST_STUDENT", "New apprentice"),
        2 => ("UIIT_STT_TC_STUDENT", "Novice apprentice"),
        3 => ("UIIT_STT_TC_SECOND_STUDENT", "Junior apprentice"),
        4 => ("UIIT_STT_TC_THIRD_STUDENT", "Senior apprentice"),
        5 => ("UIIT_STT_TC_FIRST_GUARDIAN", "Novice guardian"),
        6 => ("UIIT_STT_TC_SECOND_GUARDIAN", "Junior guardian"),
        _ => ("UIIT_STT_TC_GUARDIAN", "Guardian"),
    }
}

fn request_layouts(mut layouts: ResMut<HudLayouts>, asset_server: Res<AssetServer>) {
    for file in [WINDOW_FILE, ROW_FILE] {
        layouts.request(&asset_server, file);
    }
}

fn spawn_academy_window(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    tables: Res<Tables>,
    cameras: Query<Entity, With<Camera2d>>,
    mut state: ResMut<AcademyWindowState>,
) {
    let Ok(camera) = cameras.single() else {
        warn!("academy: no 2d camera to attach the window to");
        return;
    };
    *state = AcademyWindowState::default();
    let scale = hud_scale();
    let window = spawn_game_window(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        tables
            .ui_strings
            .get_or("UIIT_CTL_TC_TRAININGCAMP", "Academy"),
        SIZE,
        (150.0, 110.0),
        scale,
    );
    commands.entity(window.root).insert(AcademyWindowRoot);
    commands.entity(window.expect_close_button()).observe(
        |_: On<Activate>, mut state: ResMut<AcademyWindowState>| {
            state.open = false;
        },
    );
    commands
        .entity(window.content)
        .insert(AcademyBoard { scale })
        .despawn_related::<Children>();
}

/// Make what the window shows anew when it has changed, and first when its trees have loaded.
fn update_academy_window(
    (state, roster, vitals): (
        Res<AcademyWindowState>,
        Res<AcademyRoster>,
        Res<PlayerVitals>,
    ),
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    boards: Query<(Entity, &AcademyBoard, Has<Children>)>,
    mut shown: Local<View>,
    mut commands: Commands,
) {
    let Ok((board, &AcademyBoard { scale: s }, drawn)) = boards.single() else {
        return;
    };
    if !state.open {
        return;
    }
    let view = View::of(&roster, &vitals.name, state.notice);
    if drawn && *shown == view {
        return;
    }
    let [Some(tree), Some(row_tree)] =
        [WINDOW_FILE, ROW_FILE].map(|file| layouts.get(file, &files))
    else {
        return;
    };

    let ui_strings = &tables.ui_strings;
    let text = |(key, english): (&str, &'static str)| ui_strings.get_or(key, english).to_string();
    let font = TextFont::from(fonts.two.clone());
    commands.entity(board).despawn_related::<Children>();
    let controls = tree.0.iter().rev().flat_map(|section| &section.structs);
    let parts = spawn_tree(
        &mut commands,
        &asset_server,
        ui_strings,
        &font,
        controls,
        board,
        s,
    );

    let mut buttons = Vec::new();
    let fill = |commands: &mut Commands,
                parts: &LayoutEntities,
                cells: &Cells,
                member: &MemberView,
                mark: Option<String>| {
        let rank = text(rank_name(member.rank));
        for (id, value) in [
            (cells.name, &member.name),
            (cells.level, &member.level),
            (cells.rank, &rank),
        ] {
            if let Some(cell) = parts.text_by_id.get(&id) {
                commands.entity(*cell).insert(Text::new(value.clone()));
            }
        }
        let row = |model: u32| tables.character_data.get(&(model as i32));
        let picture = match member.model {
            Some(model) => row(model).and_then(|row| row.icon_path()),
            None => Some("media://interface/party/pt_no_face.ddj".to_string()),
        };
        for (id, path) in [(cells.picture, picture), (cells.mark, mark)] {
            if let (Some(cell), Some(path)) = (parts.by_id.get(&id), path) {
                let art = ImageNode::new(asset_server.load(path));
                commands.entity(*cell).insert(art);
            }
        }
    };
    let mark = |of: &str, level: u8| {
        let path = format!("media://interface/ifcommon/com_{of}_level_{level}.ddj");
        (level > 0).then_some(path)
    };
    let mut members = view.members.iter();
    match members.next().and_then(Option::as_ref) {
        Some(leader) => {
            let mark = mark("honor", view.honor_rank);
            fill(&mut commands, &parts, &LEADER_CELLS, leader, mark);
        }
        None => {
            for id in [LEADER_MARK, LEADER_CAPTION] {
                if let Some(part) = parts.by_id.get(&id) {
                    commands.entity(*part).despawn();
                }
            }
        }
    }
    for (id, member) in (FIRST_ROW..).zip(members) {
        let (Some(row), Some(member)) = (parts.by_id.get(&id), member) else {
            continue;
        };
        let controls = row_tree.0.iter().flat_map(|section| &section.structs);
        let cells = spawn_tree(
            &mut commands,
            &asset_server,
            ui_strings,
            &font,
            controls,
            *row,
            s,
        );
        let mark = mark("icon", member.rank);
        fill(&mut commands, &cells, &ROW_CELLS, member, mark);
        let label = text(match member.button {
            Some(AcademyButton::Ask(AcademyAction::Leave)) => ("UIIT_CTL_LEAVE_PARTY", "Leave"),
            Some(AcademyButton::Ask(AcademyAction::Expel(_))) => ("UIIT_CTL_BAN_PARTY", "Banish"),
            _ => ("UIIT_CTL_TC_GRADUATION", "Graduate"),
        });
        let button = cells.by_id.get(&ROW_BUTTON).copied();
        buttons.push((button, member.button.clone(), label));
    }

    let part = |id: i32| parts.by_id.get(&id).copied();
    let disband = AcademyButton::Ask(AcademyAction::Disband);
    let label = text(("UIIT_CLT_TC_DISSOLUTION_BUTTON", "Disband"));
    buttons.push((part(DISBAND), view.leads.then_some(disband), label));
    let write = view.leads.then_some(AcademyButton::WriteNotice);
    buttons.push((part(WRITE_NOTICE), write, String::new()));
    buttons.push((part(INVITE), Some(AcademyButton::Invite), String::new()));
    buttons.push((part(MATCH), Some(AcademyButton::Match), String::new()));
    for (button, does, label) in buttons {
        let Some(button) = button else {
            continue;
        };
        let Some(does) = does else {
            commands.entity(button).despawn();
            continue;
        };
        let mut button = commands.entity(button);
        if does == AcademyButton::Invite && !view.leads {
            button.insert(InteractionDisabled);
        }
        button
            .insert((does, Button, Hovered::default(), Pickable::default()))
            .observe(on_academy_button);
        if !label.is_empty() {
            button.with_child((
                Text::new(label),
                text_font(&fonts, s),
                TextLayout::justify(Justify::Center),
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Percent(-100.0),
                    width: Val::Percent(300.0),
                    align_self: AlignSelf::Center,
                    ..default()
                },
                Pickable::IGNORE,
            ));
        }
    }

    if let (Some(strip), true) = (part(TITLE), view.is_in_one) {
        let none = text(("UIIT_MSG_GUILD_COMMON_NOTEXIST", "There is no notice."));
        let title = Some(view.title.clone()).filter(|title| !title.is_empty());
        let (x, y) = TITLE_AT;
        commands
            .entity(strip)
            .insert((AcademyButton::Notice, Button, Pickable::default()))
            .observe(on_academy_button)
            .with_child((
                Text::new(title.unwrap_or(none)),
                text_line(&fonts, 0, Justify::Left, (x, y, SIZE.0 - x, 12.0)),
            ));
    }
    if let Some(notice) = &view.notice {
        let plate = commands.spawn((abs_node(NOTICE, s), ChildOf(board))).id();
        commands.entity(plate).with_children(|plate| {
            let frame = (0.0, 0.0, NOTICE.2, NOTICE.3);
            spawn_nine_slice(plate, &asset_server, NOTICE_FRAME, frame, 16.0, s);
            for (rect, ddj) in NOTICE_GROUNDS {
                plate.spawn(tiles(&asset_server, rect, s, ddj));
            }
            let font = text_font(&fonts, s);
            let words = (Text::new(notice.clone()), font.clone());
            spawn_long_text(plate, &asset_server, (NOTICE_TEXT, NOTICE_BAR), words, s);
            let close = text(("UIIS_CTL_CONFIRM", "Confirm"));
            spawn_window_button(plate, &asset_server, NOTICE_CLOSE, &close, &font, s)
                .insert(AcademyButton::Notice)
                .observe(on_academy_button);
        });
    }
    *shown = view;
}

/// "Invite" asks the player who is selected, and nobody without one.
fn on_academy_button(
    press: On<Activate>,
    buttons: Query<&AcademyButton>,
    selected: SelectedPlayer,
    mut state: ResMut<AcademyWindowState>,
    mut pending: ResMut<PendingPetition>,
    mut write: ResMut<GuildNoticeWrite>,
    mut board: ResMut<matching::model::Matching>,
    mut actions: MessageWriter<AcademyAction>,
    boxes: BoxBuilder,
    mut commands: Commands,
) {
    match buttons.get(press.entity) {
        Ok(AcademyButton::Ask(action)) => {
            pending.0 = Some(Question::Academy(action.clone()));
        }
        Ok(AcademyButton::Appraise) => appraisal::open_appraisal(&boxes, &mut commands),
        Ok(AcademyButton::Invite) => {
            if let Some(id) = selected.id() {
                actions.write(AcademyAction::Invite(id));
            }
        }
        Ok(AcademyButton::Notice) => state.notice = !state.notice,
        Ok(AcademyButton::WriteNotice) => write.0 = Some(NoticeOf::Academy),
        Ok(AcademyButton::Match) => board.open = true,
        Err(_) => {}
    }
}

fn apply_academy_window_visibility(
    state: Res<AcademyWindowState>,
    mut roots: Query<&mut Node, With<AcademyWindowRoot>>,
) {
    if !state.is_changed() {
        return;
    }
    let display = if state.open {
        Display::Flex
    } else {
        Display::None
    };
    for mut node in roots.iter_mut() {
        if node.display != display {
            node.display = display;
        }
    }
}

/// The academy is that of the character who leaves the world.
fn cleanup_academy_window(
    mut commands: Commands,
    roots: Query<Entity, With<AcademyWindowRoot>>,
    mut state: ResMut<AcademyWindowState>,
    mut roster: ResMut<AcademyRoster>,
) {
    for root in roots.iter() {
        commands.entity(root).despawn();
    }
    *state = AcademyWindowState::default();
    *roster = AcademyRoster::default();
}

pub struct AcademyPlugin;

impl Plugin for AcademyPlugin {
    fn build(&self, app: &mut App) {
        use crate::scenes::SceneState;

        app.add_plugins(matching::MatchingPlugin)
            .init_resource::<AcademyWindowState>()
            .add_systems(
                OnEnter(SceneState::GameWorld),
                (request_layouts, spawn_academy_window),
            )
            .add_systems(OnExit(SceneState::GameWorld), cleanup_academy_window)
            .add_systems(
                Update,
                (
                    (apply_academy_window_visibility, update_academy_window).chain(),
                    circles::mark_circle,
                    (
                        newcomers::on_membership,
                        newcomers::light_mark,
                        newcomers::hint_at_window,
                    )
                        .chain(),
                )
                    .run_if(in_state(SceneState::GameWorld)),
            );
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::academy::Academy;

    use super::circles::Circle;
    use super::*;
    use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
    use crate::plugins::hud::modal_dialog;
    use crate::plugins::hud::window_smoke::{hud_app, plant_tree};
    use crate::plugins::net::academy::tests::{academy, member};
    use crate::plugins::net::entities::{NetworkId, RemoteEntity};

    /// The window as the member `own` has it.
    fn window(own: &str) -> App {
        let mut app = hud_app();
        let cells = |of: &Cells| [of.picture, of.mark, of.name, of.level, of.rank];
        let others = [LEADER_CAPTION, DISBAND, INVITE, MATCH, TITLE, WRITE_NOTICE];
        let parts = cells(&LEADER_CELLS).into_iter().chain(others);
        let parts = parts.chain(FIRST_ROW..FIRST_ROW + 7);
        let parts: Vec<_> = parts.map(|id| ("PART", id)).collect();
        let row = cells(&ROW_CELLS).into_iter().chain([ROW_BUTTON]);
        let row: Vec<_> = row.map(|id| ("PART", id)).collect();
        plant_tree(&mut app, WINDOW_FILE, &parts);
        plant_tree(&mut app, ROW_FILE, &row);
        let members = vec![
            member(1, "Master", ACADEMY_LEADER),
            member(2, "Helper", ACADEMY_GUARDIAN),
            AcademyMember {
                level: 22,
                highest_level: 39,
                offline: true,
                ..member(3, "Grunt", ACADEMY_APPRENTICE)
            },
        ];
        app.insert_resource(AcademyRoster(Some(Academy {
            notice_title: "Hunt at nine".into(),
            notice: "Meet at the gate.".into(),
            ..academy(members)
        })));
        app.world_mut().resource_mut::<PlayerVitals>().name = own.into();
        app.world_mut().resource_mut::<AcademyWindowState>().open = true;
        app.update();
        app
    }

    fn texts(app: &mut App) -> Vec<String> {
        let world = app.world_mut();
        let mut boards = world.query_filtered::<Entity, With<AcademyBoard>>();
        let board = boards.single(world).unwrap();
        let mut children = world.query::<&Children>();
        let below: Vec<_> = children.query(world).iter_descendants(board).collect();
        let texts = below.into_iter().filter_map(|part| world.get::<Text>(part));
        texts.map(|text| text.0.clone()).collect()
    }

    fn button(app: &mut App, which: &AcademyButton) -> Option<Entity> {
        let mut buttons = app.world_mut().query::<(Entity, &AcademyButton)>();
        let mut buttons = buttons.iter(app.world());
        Some(buttons.find(|(_, button)| *button == which)?.0)
    }

    fn press(app: &mut App, which: AcademyButton) {
        let entity = button(app, &which).unwrap();
        app.world_mut().trigger(Activate { entity });
        app.update();
    }

    #[test]
    fn the_rows_name_the_members_and_the_strip_opens_the_notice() {
        let mut app = window("Master");
        let shown = texts(&mut app);
        for text in [
            "Master",
            "40(40)",
            "Guardian",
            "Helper",
            "Novice guardian",
            "Grunt",
            "22(39)",
            "Senior apprentice",
            "Hunt at nine",
        ] {
            assert!(shown.iter().any(|part| part == text), "{text}: {shown:?}");
        }
        for open in [true, false] {
            press(&mut app, AcademyButton::Notice);
            let shown = texts(&mut app);
            for text in ["Meet at the gate.", "Confirm"] {
                assert_eq!(shown.iter().any(|part| part == text), open, "{text}");
            }
        }
    }

    /// The leader sends away the others and ends the academy, and they can leave it. Every one of
    /// these is asked about first.
    #[test]
    fn a_member_has_the_buttons_of_its_role() {
        let expel = |name: &str| AcademyAction::Expel(name.into());
        let all = [
            expel("Master"),
            expel("Helper"),
            expel("Grunt"),
            AcademyAction::Disband,
            AcademyAction::Leave,
        ];
        for (own, has) in [
            ("Master", [false, true, true, true, false]),
            ("Grunt", [false, false, false, false, true]),
        ] {
            let mut app = window(own);
            for (action, has) in all.iter().zip(has) {
                let which = AcademyButton::Ask(action.clone());
                assert_eq!(button(&mut app, &which).is_some(), has, "{own}: {action:?}");
                if has {
                    press(&mut app, which);
                    let asked = &app.world().resource::<PendingPetition>().0;
                    assert!(matches!(asked, Some(Question::Academy(asked)) if asked == action));
                }
            }
        }
    }

    #[test]
    fn who_has_the_level_for_it_graduates() {
        use AcademyAction::{Expel, Graduate, HaveGraduate, Leave};
        let ask = AcademyButton::Ask;
        let name = String::from("Grunt");
        let (expel, graduate) = (Expel(name.clone()), HaveGraduate(name));
        for (role, level, own, leaders) in [
            (ACADEMY_APPRENTICE, 39, ask(Leave), &expel),
            (ACADEMY_APPRENTICE, 40, AcademyButton::Appraise, &expel),
            (ACADEMY_APPRENTICE, 41, AcademyButton::Appraise, &graduate),
            (ACADEMY_GUARDIAN, 59, ask(Leave), &expel),
            (ACADEMY_GUARDIAN, 60, ask(Graduate(0)), &expel),
            (ACADEMY_GUARDIAN, 61, ask(Graduate(0)), &graduate),
        ] {
            let who = AcademyMember {
                highest_level: level,
                ..member(3, "Grunt", role)
            };
            assert_eq!(row_button(&who, true, false), Some(own), "{level}");
            let leaders = ask(leaders.clone());
            assert_eq!(row_button(&who, false, true), Some(leaders), "{level}");
        }
    }

    /// Who takes the question back stays.
    #[test]
    fn an_apprentice_graduates_with_its_opinion() {
        let mut app = window("Grunt");
        let mut roster = app.world_mut().resource_mut::<AcademyRoster>();
        roster.0.as_mut().unwrap().members[2].highest_level = 40;
        app.update();
        for (confirms, sent) in [(false, vec![]), (true, vec![AcademyAction::Graduate(4)])] {
            press(&mut app, AcademyButton::Appraise);
            let world = app.world_mut();
            let mut circles = world.query::<(Entity, &Circle)>();
            let best = circles.iter(world).find(|(_, circle)| circle.0 == 4);
            let entity = best.expect("the best opinion").0;
            world.trigger(Activate { entity });
            modal_dialog::press(world, confirms);
            let mut actions = world.resource_mut::<Messages<AcademyAction>>();
            assert_eq!(actions.drain().collect::<Vec<_>>(), sent);
        }
    }

    #[test]
    fn only_the_leader_can_ask_the_selected_player_in() {
        let locked = |app: &mut App| {
            let invite = button(app, &AcademyButton::Invite).unwrap();
            app.world().get::<InteractionDisabled>(invite).is_some()
        };
        assert!(locked(&mut window("Grunt")));
        let mut app = window("Master");
        assert!(!locked(&mut app));
        let entity = button(&mut app, &AcademyButton::Invite).unwrap();
        let world = app.world_mut();
        let selected = world.spawn((NetworkId(77), RemoteEntity::Player)).id();
        world.resource_mut::<SelectedEntity>().0 = Some(selected);
        world.trigger(Activate { entity });
        world.flush();
        let mut actions = world.resource_mut::<Messages<AcademyAction>>();
        let sent: Vec<_> = actions.drain().collect();
        assert_eq!(sent, [AcademyAction::Invite(77)]);
    }

    #[test]
    fn the_leader_writes_the_notice() {
        let mut app = window("Master");
        press(&mut app, AcademyButton::WriteNotice);
        let writes = &app.world().resource::<GuildNoticeWrite>().0;
        assert_eq!(*writes, Some(NoticeOf::Academy));
        let mut app = window("Grunt");
        assert_eq!(button(&mut app, &AcademyButton::WriteNotice), None);
    }

    #[test]
    fn the_rank_goes_by_the_role_and_the_highest_level() {
        let ranks = |role, levels: [u8; 4]| levels.map(|level| rank(role, level));
        assert_eq!(ranks(ACADEMY_APPRENTICE, [10, 20, 30, 31]), [1, 2, 3, 4]);
        assert_eq!(ranks(ACADEMY_GUARDIAN, [40, 49, 50, 60]), [5, 5, 6, 6]);
        assert_eq!(rank(ACADEMY_LEADER, 60), 7);
    }
}
