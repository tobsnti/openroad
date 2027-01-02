//! Region-select board — the original step between character select and
//! character creation.
//!
//! Idea: in v1.188 the Create button does not open the creation screen
//! directly; it swaps the select screen into a "Region Select" sub-mode
//! (resinfo/pscharacterselect.txt, section `Select`): the title image fades
//! over to `text-region.ddj` while the camera flies from the lineup to the map
//! table, where an idol stands for each race. Pointing at one brings up its
//! translucent plate (`china.ddj` / `europe.ddj`, 440x152, sections
//! `China`/`Europe`), and Cancel flies back [F original client, 1.188].
//! Picking an idol fades to black while the camera goes to it, then cuts to a
//! full-screen race-themed loading screen (`loading_charactercustom[_europe].ddj`
//! + `loading_form`/`nowloading`) and then enters the per-race creation screen.
//! The flight's keys and the table with its idols are in the stage's
//! `.selection` file.

use std::time::Duration;

use bevy::animation::graph::AnimationNodeIndex;
use bevy::animation::transition::AnimationTransitions;
use bevy::camera::primitives::Aabb;
use bevy::ecs::relationship::RelatedSpawnerCommands;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::Overflow;
use bevy::ui_widgets::Activate;
use sro_ui::fade::FadeTo;
use sro_ui::focus::{EnterConsumed, EscConsumed, FocusKeys};
use sro_ui::screen::UiScreen;

use crate::assets::char_select_scene::{backwards, FlightKey, StageIdol, StageModel};
use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::FontAssets;
use crate::commands::AnimationLibrary;
use crate::core::animation::{resolve_clip, Act, AnimInput, GroupSel};
use crate::plugins::camera::CinematicCamera2;
use crate::plugins::cursor::interactions::entity_select::{merged_subtree_bounds, HitProxyVolume};
use crate::plugins::dynamic_resource_loader::{MirroredResource, UnloadedResource};
use crate::plugins::hud::layer;
use crate::plugins::hud::world_anchor::{move_ui_node, project_world_anchor};
use crate::plugins::map::surroundings::{Surroundings, MAX_WAIT_SECS};
use crate::plugins::textdata::{ClientCharacterData, ClientUiStrings, Tables};
use crate::plugins::ui_v2::style::ButtonSound;
use crate::plugins::ui_v2::widgets::{image_button, label};
use crate::plugins::world_origin::WorldOrigin;
use crate::scenes::intro_v2::character_create::{
    creation_place, figure_variants, CharCreateSelection, Gender, Race,
};
use crate::scenes::loading_screen::spawn_loading_surface;

use super::assets::IntroV2Assets;
use super::camera_flight::{CameraFlight, LobbyCamera};
use super::character_select::CharSelectControls;
use super::chrome::InfoTextV2Update;
use super::fade::{brighten, FadeToBlack};
use super::login_form::main_button_style;
use super::scene_data::ActiveCharSelectSceneV2;
use super::{IntroV2State, IntroV2Ui};

/// Root marker of the region-select UI.
#[derive(Component, Default, Clone)]
pub struct RegionSelectRoot;

/// The title over the lineup, `GDR_STA_TITLE`; it goes with the lineup.
#[derive(Component)]
pub struct SelectTitle;

/// There while the camera is on its way: to the table, or on to the state it
/// enters `then`. That one it keeps until the board is gone, so nothing can be
/// chosen twice.
#[derive(Resource)]
pub struct BoardFlight {
    timer: Timer,
    then: Option<IntroV2State>,
}

/// There from the click that ended a flight until its button is up: what the
/// camera has brought under the pointer is not chosen by that click.
#[derive(Resource)]
pub struct SpentClick;

/// Stands on the stage or over it with the lineup, and goes with it.
#[derive(Component)]
pub struct StageProp;

/// The lizard on the map table. It is there only while the camera is.
#[derive(Component)]
pub struct Lizard;

/// The idol on the map table that is clicked for its race.
#[derive(Component)]
pub struct Idol(Race);

/// The layer the race plates lie in.
#[derive(Component)]
pub struct RegionPlates;

/// The plate of a race: a hint over its idol, not a button.
#[derive(Component, Clone, Copy)]
pub struct RegionPlate(pub Race);

/// The full-screen loading cut shown between the board and the creation
/// screen (original: GDR_LOADING_CHINA/EUROPE), and the black one on the way back.
/// The camera jumps to another part of the world under it, so it stays until that
/// is there. The original gauge is skipped.
#[derive(Component)]
pub struct CreationLoadingCut {
    /// How long it stays at least, and how long it has been up, in seconds.
    least: f32,
    waited: f32,
    /// The region the camera has gone to.
    region: u16,
}

/// Plate texture paths from pscharacterselect.txt, section `Select`.
const PLATE_CHINA_DDJ: &str = "media://interface/outer/china.ddj";
const PLATE_EUROPE_DDJ: &str = "media://interface/outer/europe.ddj";
const TITLE_SELECT_DDJ: &str = "media://interface/outer/text-characterselect.ddj";
const TITLE_REGION_DDJ: &str = "media://interface/outer/text-region.ddj";
/// `GDR_STA_TITLE` "47,110,368,36": the place of [`TITLE_RECT`], but wider.
const TITLE_SELECT_WIDTH: f32 = 368.0;

/// Buttons and plates fade in half a second; the titles take the whole flight
/// [F original client, 1.188].
const CONTROL_FADE_SECS: f32 = 0.5;
/// A plate comes and goes in a third of a second, and the way to a chosen idol
/// takes one [F original client, 1.188]; [`FadeToBlack`] is as long.
const PLATE_FADE_SECS: f32 = 1.0 / 3.0;
const IDOL_FLIGHT_SECS: f32 = 1.0;
/// How the lizard goes from moving to standing [F OpenVSRO, e404152d5].
const LIZARD_BLEND: Duration = Duration::from_millis(200);

/// Every rect this screen takes from the data, in one place so a test can pin
/// them (#644).
///
/// **What the data does and does not author.** All three plates —
/// `GDR_STA_CHINA` (9), `GDR_STA_ISLAM` (10), `GDR_STA_EUROPE` (11) — declare
/// `Rect="0,0,440,152"`: the **size** is authored, the **screen position is
/// not**, exactly like the twelve other `0,0,w,h` controls in section
/// `Select`: it follows the idol ([`plate_place`]). The title, in contrast, *is*
/// placed by the data at `47,110`.
///
/// Each plate's insides come from its own race section, and the label x
/// genuinely differs per race — China `318`, Europe `250`.
const TITLE_RECT: (f32, f32, f32, f32) = (47.0, 110.0, 292.0, 36.0);
/// The 1600x1200 virtual canvas the `Select` rects are authored on.
const DESIGN: (f32, f32) = (1600.0, 1200.0);
const PLATE_SIZE: (f32, f32) = (440.0, 152.0);
/// `GDR_STATIC1` in sections `China`/`Europe`, plate-local; only x differs.
const PLATE_LABEL_RECT: (f32, f32, f32, f32) = (0.0, 9.0, 92.0, 15.0);
/// Both plate texts name their own size, and they do **not** agree with each
/// other: `GDR_STATIC1` carries `FontIndex=2` = 16 px
/// (`pscharacterselect.txt:25,67`, indices on `:31,73`) while the body box
/// `GDR_TEXT_CHINA`/`GDR_TEXT_EUROPE` carries `FontIndex=0` = 12 px (`:6,48`
/// -> `:12,54`). The 12 px and 10 px this file drew were both a step under
/// what the tree states ([`font_index_px`]).
///
/// The label's own rect is 15 tall for that 16 px line — the same one-pixel
/// tightness the minimap and the stall board have; nothing clips it.
const PLATE_LABEL_FONT_INDEX: usize = 2;
const PLATE_BODY_FONT_INDEX: usize = 0;
/// `GDR_STATIC1` in both race sections: `HAlign=1`, `VAlign=1` and
/// `FontColor=255,0,0,0`, black on the gold of the tab.
const PLATE_LABEL_COLOR: Color = Color::BLACK;
const PLATE_LABEL_X_CHINA: f32 = 318.0;
const PLATE_LABEL_X_EUROPE: f32 = 250.0;
/// `GDR_TEXT_CHINA`/`GDR_TEXT_EUROPE` `CIFTextBox`, plate-local.
const PLATE_BODY_RECT: (f32, f32, f32, f32) = (19.0, 47.0, 401.0, 87.0);
const LOADING_CHINA_DDJ: &str = "media://interface/loading/loading_charactercustom.ddj";
const LOADING_EUROPE_DDJ: &str = "media://interface/loading/loading_charactercustom_europe.ddj";

/// Minimum display time of the loading cut. The original shows it for the
/// duration of the scene load; what we have seen before is there at once, so
/// this keeps the cut readable (**ours**).
const LOADING_CUT_SECS: f32 = 1.2;

/// Dim tint of a data-blocked plate (no body rows for the race).
const PLATE_DISABLED_TINT: Color = Color::srgba(0.45, 0.45, 0.45, 1.0);

/// Reason shown in the body rect of a data-blocked plate. Deliberate
/// deviation from the original (#643): the v1.188 client always ships both
/// races, so it has no "this race is missing" state and no textuisystem key
/// for one. A corpus without `CHAR_EU_*` figure rows (verified on the
/// maintainer's Media.pk2: `characterdata_5000.txt` holds the 26 `CHAR_CH_*`
/// bodies, ids 1907-1932, and no shard holds a `CHAR_EU_*` row) would
/// otherwise dim the plate with no stated cause, which reads as a client bug.
const PLATE_DISABLED_REASON: &str =
    "Unavailable: this PK2 ships no character bodies for this race\n     (server_dep/silkroad/textdata/characterdata*.txt).";

/// Whether `race` can be created at all on this corpus: the race board and the
/// plate click must agree, so both ask this one predicate. A race is offerable
/// exactly when characterdata holds at least one body row for either gender
/// (`CHAR_{CH,EU}_{MAN,WOMAN}_*`, see `Race::body_prefix`).
pub(crate) fn race_available(char_data: &ClientCharacterData, race: Race) -> bool {
    !figure_variants(char_data, race, Gender::Male).is_empty()
        || !figure_variants(char_data, race, Gender::Female).is_empty()
}

/// A title at the original anchor (47,110 on the 1600x1200 virtual canvas, as
/// percent so it tracks the window).
fn title(image: Handle<Image>, width: f32) -> impl Bundle {
    (
        Node {
            position_type: PositionType::Absolute,
            left: Val::Percent(100.0 * TITLE_RECT.0 / DESIGN.0),
            top: Val::Percent(100.0 * TITLE_RECT.1 / DESIGN.1),
            width: Val::Px(width),
            height: Val::Px(TITLE_RECT.3),
            ..default()
        },
        ImageNode::new(image),
        Pickable::IGNORE,
    )
}

/// Last of the `OnEnter(CharacterList)` chain.
pub fn spawn_select_title(
    asset_server: Res<AssetServer>,
    cam_query: Query<Entity, With<Camera2d>>,
    mut commands: Commands,
) {
    let Some(camera) = cam_query.iter().next() else {
        return;
    };
    commands.spawn((
        SelectTitle,
        StageProp,
        UiTargetCamera(camera),
        Name::from("Character Select Title"),
        title(asset_server.load(TITLE_SELECT_DDJ), TITLE_SELECT_WIDTH),
        FadeTo::appear(CONTROL_FADE_SECS),
    ));
}

/// `OnEnter(RegionSelect)`: clears the connection keep-alive marker (its job
/// ended with the CharacterList exit) and spawns title + plates + Cancel.
pub fn enter_region_select(
    mut commands: Commands,
    assets: Res<IntroV2Assets>,
    fonts: Res<FontAssets>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    cam_query: Query<Entity, With<Camera2d>>,
    scene: Res<ActiveCharSelectSceneV2>,
    origin: Res<WorldOrigin>,
    mut stage_camera: LobbyCamera,
    lineup: Query<(Entity, Has<ImageNode>), Or<(With<SelectTitle>, With<CharSelectControls>)>>,
) {
    let ui_strings = &tables.ui_strings;
    let char_data = &tables.character_data;
    commands.remove_resource::<super::character_create::EnteringCharacterCreate>();

    let Some(camera) = cam_query.iter().next() else {
        warn!("no 2d camera found");
        return;
    };

    let mut keys = scene.0.region_flight(origin.0);
    let secs = keys.last().map_or(0.0, |key| key.secs);
    if let Some(shot) = stage_camera.shot() {
        // Create may be pressed while the camera still comes in
        keys[0].shot = shot;
        fly(&mut commands, &mut stage_camera, keys, 0.0, None);
    }
    fade_all(&mut commands, lineup.iter(), false, secs, 0.0);

    commands.spawn((
        RegionSelectRoot,
        IntroV2Ui,
        UiTargetCamera(camera),
        Name::from("Region Select Title"),
        title(asset_server.load(TITLE_REGION_DDJ), TITLE_RECT.2),
        FadeTo::appear_after(secs / 2.0, secs / 2.0),
    ));

    let eu_available = race_available(&char_data, Race::European);
    let cn_available = race_available(&char_data, Race::Chinese);
    commands
        .spawn((
            RegionSelectRoot,
            RegionPlates,
            IntroV2Ui,
            UiTargetCamera(camera),
            Name::from("Region Select Plates"),
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
            Pickable::IGNORE,
        ))
        .with_children(|row| {
            spawn_plate(
                row,
                &asset_server,
                &ui_strings,
                &fonts,
                Race::European,
                PLATE_EUROPE_DDJ,
                // label tab rect from section `Europe`: 250,9 (92x15)
                PLATE_LABEL_X_EUROPE,
                "UIO_NEWCHAR_CTL_EUROPEAN",
                "European",
                "UIO_NEWCHAR_CTL_EUROPEAN_TT",
                eu_available,
            );
            spawn_plate(
                row,
                &asset_server,
                &ui_strings,
                &fonts,
                Race::Chinese,
                PLATE_CHINA_DDJ,
                // label tab rect from section `China`: 318,9 (92x15)
                PLATE_LABEL_X_CHINA,
                "UIO_NEWCHAR_CTL_CHINESE",
                "Chinese",
                "UIO_NEWCHAR_CTL_CHINESE_TT",
                cn_available,
            );
        });

    // Cancel back to the list (original: one of the GDR_BTN_CANCEL trio —
    // which of the three belongs to the board sub-mode is UNKNOWN).
    let cancel_font = fonts.nine.clone();
    let cancel_sound = assets.sound_button_sound_a.clone();
    let cancel_text = ui_strings
        .get_or("UIO_COMMON_CTL_CANCEL", "Cancel")
        .to_string();
    commands
        .spawn_scene(bsn! {
            RegionSelectRoot
            Name("Region Select Controls")
            Node {
                position_type: PositionType::Absolute,
                flex_direction: FlexDirection::Row,
                // where Cancel is in the lineup's row [F OpenVSRO, e404152d5]
                left: percent(100),
                top: percent(100.0 * super::chrome::LOWER_BAR),
                margin: {UiRect::new(px(-105), px(0), px(27), px(0))},
            }
            Children [
                @image_button(main_button_style(&assets), 91.0, 41.0)
                ButtonSound({cancel_sound})
                Children [ @label(&cancel_text, cancel_font, 16.0) TextColor(Color::WHITE) ]
                on(fly_home)
        ]
        })
        .insert((UiTargetCamera(camera), IntroV2Ui))
        .insert(FadeTo::appear(CONTROL_FADE_SECS));
}

/// Sends the camera along `keys`, the first `behind` of them already flown.
fn fly(
    commands: &mut Commands,
    camera: &mut LobbyCamera,
    keys: Vec<FlightKey>,
    behind: f32,
    then: Option<IntroV2State>,
) {
    let secs = keys.last().map_or(0.0, |key| key.secs);
    let mut timer = Timer::from_seconds(secs, TimerMode::Once);
    timer.set_elapsed(Duration::from_secs_f32(behind));
    camera.fly(keys, behind);
    commands.insert_resource(BoardFlight { timer, then });
}

/// Fades roots in or out: a title, itself an image, over half the flight, the
/// rows of buttons and plates fast. Both titles stand in one place, so the one
/// that comes waits for `title_wait` seconds until the other is gone.
fn fade_all(
    commands: &mut Commands,
    roots: impl Iterator<Item = (Entity, bool)>,
    shown: bool,
    flight_secs: f32,
    title_wait: f32,
) {
    for (root, is_title) in roots {
        let secs = [CONTROL_FADE_SECS, flight_secs / 2.0][usize::from(is_title)];
        let mut root = commands.entity(root);
        if is_title && title_wait > 0.0 {
            root.insert(FadeTo::appear_after(title_wait, secs));
        } else {
            root.insert(FadeTo { shown, secs });
        }
    }
}

/// Enter, Escape or a click brings the camera to the end of its way. Whatever runs
/// beside it is brought there too, so all stands as after the whole flight. Before
/// the lineup a click already picks a figure, so only the keys do it there.
pub fn skip_flight(
    In(over_ui): In<bool>,
    keys: FocusKeys,
    buttons: Res<ButtonInput<MouseButton>>,
    mut escape: ResMut<EscConsumed>,
    mut enter: ResMut<EnterConsumed>,
    mut camera: Single<&mut CameraFlight, With<CinematicCamera2>>,
    board: Option<ResMut<BoardFlight>>,
    mut fades: Query<
        &mut FadeTo,
        Or<(
            With<RegionSelectRoot>,
            With<SelectTitle>,
            With<CharSelectControls>,
        )>,
    >,
    mut commands: Commands,
) {
    if !camera.under_way() {
        return;
    }
    let clicked = board.is_some() && !over_ui && buttons.just_pressed(MouseButton::Left);
    let pressed = (keys.esc() && escape.claim()) || (keys.enter() && enter.claim());
    if !clicked && !pressed {
        return;
    }
    if clicked {
        commands.insert_resource(SpentClick);
    }
    camera.skip();
    let Some(mut board) = board else {
        return;
    };
    let end = board.timer.duration();
    board.timer.set_elapsed(end);
    for mut fade in &mut fades {
        fade.secs = 0.0;
    }
    if board.then == Some(IntroV2State::CharacterCreate) {
        // the dark half of the fade is over
        commands.run_system_cached(brighten::<255, 1000>);
    }
}

/// The release is a click for picking before this runs, so that one is spent too.
pub fn forget_spent_click(buttons: Res<ButtonInput<MouseButton>>, mut commands: Commands) {
    if !buttons.pressed(MouseButton::Left) {
        commands.remove_resource::<SpentClick>();
    }
}

/// The camera has arrived: the idols can be chosen, or the next state begins.
pub fn land(
    time: Res<Time>,
    mut flight: ResMut<BoardFlight>,
    mut next_state: ResMut<NextState<IntroV2State>>,
    mut commands: Commands,
) {
    if !flight.timer.tick(time.delta()).just_finished() {
        return;
    }
    match flight.then {
        Some(state) => next_state.set(state),
        None => commands.remove_resource::<BoardFlight>(),
    }
}

/// The camera is at the table: the lizard is there, moves once, and stands
/// [F OpenVSRO, e404152d5].
pub fn wake_lizard(
    mut lizards: Query<(&mut Visibility, Option<&Children>), With<Lizard>>,
    mut bodies: Query<(&AnimationLibrary, &mut AnimationPlayer)>,
    mut commands: Commands,
) {
    for (mut visibility, children) in &mut lizards {
        *visibility = Visibility::Inherited;
        for &body in children.into_iter().flatten() {
            let Ok((library, mut player)) = bodies.get_mut(body) else {
                continue;
            };
            if let Some(walk) = lizard_clip(library, Act::Walk) {
                let mut transitions = AnimationTransitions::new();
                player.stop_all();
                transitions.play(&mut player, walk, Duration::ZERO);
                commands.entity(body).insert(transitions);
            }
        }
    }
}

/// Once it has moved, the lizard goes over to standing.
pub fn calm_lizard(
    lizards: Query<&Children, With<Lizard>>,
    mut bodies: Query<(
        &AnimationLibrary,
        &mut AnimationPlayer,
        &mut AnimationTransitions,
    )>,
) {
    for &body in lizards.iter().flatten() {
        let Ok((library, mut player, mut transitions)) = bodies.get_mut(body) else {
            continue;
        };
        let walk = lizard_clip(library, Act::Walk);
        if walk.is_none() || transitions.get_main_animation() != walk {
            continue;
        }
        let walks = walk.and_then(|walk| player.animation(walk));
        let over = walks.is_none_or(|walk| walk.is_finished());
        if let (true, Some(stand)) = (over, lizard_clip(library, Act::Stand)) {
            transitions.play(&mut player, stand, LIZARD_BLEND).repeat();
        }
    }
}

fn lizard_clip(library: &AnimationLibrary, act: Act) -> Option<AnimationNodeIndex> {
    let group = GroupSel::Default;
    resolve_clip(library, &AnimInput { group, act }).map(|clip| clip.node)
}

/// `Activate` observer of the board's Cancel: the same flight backwards. Pressed
/// on the way to the table, it turns round there.
fn fly_home(
    _activate: On<Activate>,
    flight: Option<Res<BoardFlight>>,
    scene: Res<ActiveCharSelectSceneV2>,
    origin: Res<WorldOrigin>,
    mut stage_camera: LobbyCamera,
    board: Query<(Entity, Has<ImageNode>), (With<RegionSelectRoot>, Without<RegionPlates>)>,
    lineup: Query<(Entity, Has<ImageNode>), Or<(With<SelectTitle>, With<CharSelectControls>)>>,
    mut commands: Commands,
) {
    if flight.as_ref().is_some_and(|flight| flight.then.is_some()) {
        return;
    }
    // what was left of the way there is already behind it on the way back
    let behind = flight.map_or(0.0, |flight| flight.timer.remaining_secs());
    let keys = backwards(&scene.0.region_flight(origin.0));
    let secs = keys.last().map_or(0.0, |key| key.secs);
    let then = Some(IntroV2State::CharacterList);
    fly(&mut commands, &mut stage_camera, keys, behind, then);
    // turned round in the first half, the title of the lineup is not gone yet and the other unseen
    let wait = if behind < secs / 2.0 { secs / 2.0 } else { 0.0 };
    fade_all(&mut commands, board.iter(), false, secs, 0.0);
    fade_all(&mut commands, lineup.iter(), true, secs, wait);
}

/// One 440x152 race plate: baked art + label text on its tab + the vanilla
/// race description in the body rect (19,47,401x87).
#[allow(clippy::too_many_arguments)]
fn spawn_plate(
    parent: &mut RelatedSpawnerCommands<ChildOf>,
    asset_server: &AssetServer,
    ui_strings: &ClientUiStrings,
    fonts: &FontAssets,
    race: Race,
    plate_ddj: &str,
    label_x: f32,
    label_key: &str,
    label_fallback: &str,
    desc_key: &str,
    available: bool,
) {
    let tint = if available {
        Color::WHITE
    } else {
        PLATE_DISABLED_TINT
    };
    let mut plate = parent.spawn((
        RegionPlate(race),
        FadeTo {
            shown: false,
            secs: PLATE_FADE_SECS,
        },
        Visibility::Hidden,
        Pickable::IGNORE,
        Name::from(format!("Region Plate {race:?}")),
        Node {
            position_type: PositionType::Absolute,
            width: Val::Px(PLATE_SIZE.0),
            height: Val::Px(PLATE_SIZE.1),
            ..default()
        },
        ImageNode {
            image: asset_server.load(plate_ddj.to_string()),
            color: tint,
            ..default()
        },
    ));
    plate.with_children(|p| {
        p.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(label_x),
                top: Val::Px(PLATE_LABEL_RECT.1),
                width: Val::Px(PLATE_LABEL_RECT.2),
                height: Val::Px(PLATE_LABEL_RECT.3),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            Pickable::IGNORE,
            children![(
                Text::new(ui_strings.get_or(label_key, label_fallback).to_string()),
                TextFont {
                    font: fonts.nine.clone().into(),
                    font_size: FontSize::Px(font_index_px(PLATE_LABEL_FONT_INDEX)),
                    ..default()
                },
                TextColor(PLATE_LABEL_COLOR),
                Pickable::IGNORE,
            )],
        ));
        // A blocked plate states its reason in the body rect instead of the
        // race description: dimming alone is indistinguishable from a client
        // bug, and the cause (missing characterdata rows) is not guessable.
        let body_text = if available {
            super::unescape_newlines(ui_strings.get_or(desc_key, ""))
        } else {
            PLATE_DISABLED_REASON.to_string()
        };
        p.spawn((
            Text::new(body_text),
            TextFont {
                font: fonts.nine.clone().into(),
                font_size: FontSize::Px(font_index_px(PLATE_BODY_FONT_INDEX)),
                ..default()
            },
            TextColor(Color::srgba(0.9, 0.9, 0.9, 0.9)),
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(PLATE_BODY_RECT.0),
                top: Val::Px(PLATE_BODY_RECT.1),
                width: Val::Px(PLATE_BODY_RECT.2),
                height: Val::Px(PLATE_BODY_RECT.3),
                overflow: Overflow::clip(),
                ..default()
            },
            Pickable::IGNORE,
        ));
    });
}

/// Last of the `OnEnter(CharacterList)` chain: the table and its idols stand on
/// the stage from the start, out of sight of the lineup's camera.
pub fn spawn_region_stage(
    scene: Res<ActiveCharSelectSceneV2>,
    origin: Res<WorldOrigin>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let model = |model: &StageModel| {
        (
            StageProp,
            scene.0.stage_transform(model, origin.0),
            MirroredResource,
            Visibility::default(),
            UnloadedResource(asset_server.load(model.model.clone())),
        )
    };
    for prop in &scene.0.region_props {
        commands.spawn(model(prop));
    }
    let lizard = commands.spawn(model(&scene.0.region_lizard)).id();
    commands.entity(lizard).insert((Lizard, Visibility::Hidden));
    for race in [Race::Chinese, Race::European] {
        let idol = model(&stage_idol(&scene, race).idol);
        commands
            .spawn((idol, Idol(race), Hovered::default()))
            .observe(on_idol_clicked);
    }
}

fn stage_idol(scene: &ActiveCharSelectSceneV2, race: Race) -> &StageIdol {
    match race {
        Race::Chinese => &scene.0.region_china,
        Race::European => &scene.0.region_europe,
    }
}

/// Shows the plate of the idol under the pointer, at the idol's middle, while the
/// camera rests at the table.
pub fn show_plates(
    flight: Option<Res<BoardFlight>>,
    idols: Query<(Entity, &GlobalTransform, &Idol, &Hovered)>,
    mut plates: Query<(&RegionPlate, &mut FadeTo, &mut UiTransform)>,
    eye: Single<(&Camera, &GlobalTransform), With<CinematicCamera2>>,
    children: Query<&Children>,
    volumes: Query<(), With<HitProxyVolume>>,
    aabbs: Query<(&Aabb, &GlobalTransform)>,
    screen: UiScreen,
) {
    for (plate, mut fade, mut transform) in &mut plates {
        let Some((idol, place, _, hovered)) = idols.iter().find(|idol| idol.2 .0 == plate.0) else {
            continue;
        };
        let shown = hovered.0 && flight.is_none();
        let secs = [PLATE_FADE_SECS, CONTROL_FADE_SECS][usize::from(flight.is_some())];
        fade.set_if_neq(FadeTo { shown, secs });
        if !shown {
            continue;
        }
        let (_, min, max) = merged_subtree_bounds(idol, place, &children, &volumes, &aabbs);
        let middle = place.transform_point((min + max) / 2.0);
        if let Some(middle) = project_world_anchor(eye.0, eye.1, middle) {
            move_ui_node(&mut transform, plate_place(screen.ui(middle)));
        }
    }
}

/// The plate hangs centred from the middle of the idol, at least 5 px from the
/// left edge [F OpenVSRO, e404152d5]. On whole pixels: textures repeat here, so
/// between two pixels its gold lower edge would show as a line along its top.
fn plate_place(middle: Vec2) -> Vec2 {
    Vec2::new((middle.x - PLATE_SIZE.0 / 2.0).max(5.0), middle.y).round()
}

/// Click on an idol: data-blocked races only report the gap; otherwise seed the
/// creation selection with the race and go to the idol while the screen fades
/// to black.
fn on_idol_clicked(
    click: On<PointerClick>,
    idols: Query<&Idol>,
    state: Res<State<IntroV2State>>,
    flight: Option<Res<BoardFlight>>,
    spent: Option<Res<SpentClick>>,
    tables: Res<Tables>,
    scene: Res<ActiveCharSelectSceneV2>,
    origin: Res<WorldOrigin>,
    mut stage_camera: LobbyCamera,
    mut info_text_writer: MessageWriter<InfoTextV2Update>,
    mut fade_writer: MessageWriter<FadeToBlack>,
    mut commands: Commands,
) {
    let ui_strings = &tables.ui_strings;
    let char_data = &tables.character_data;
    if *state.get() != IntroV2State::RegionSelect
        || flight.is_some()
        || spent.is_some()
        || click.button != PointerButton::Primary
    {
        return;
    }
    let (Ok(&Idol(race)), Some(shot)) = (idols.get(click.entity), stage_camera.shot()) else {
        return;
    };
    if !race_available(&char_data, race) {
        // The label key follows the clicked idol — reporting "European" for a
        // blocked Chinese plate was the original wording bug here (#643).
        let (key, fallback) = match race {
            Race::Chinese => ("UIO_NEWCHAR_CTL_CHINESE", "Chinese"),
            Race::European => ("UIO_NEWCHAR_CTL_EUROPEAN", "European"),
        };
        info_text_writer.write(InfoTextV2Update(format!(
            "No {} character data in this client's PK2.",
            ui_strings.get_or(key, fallback)
        )));
        return;
    }

    commands.insert_resource(CharCreateSelection {
        race,
        ..Default::default()
    });

    let there = (scene.0).idol_shot(stage_idol(&scene, race), shot, origin.0);
    let keys =
        [(0.0, shot), (IDOL_FLIGHT_SECS, there)].map(|(secs, shot)| FlightKey { secs, shot });
    let then = Some(IntroV2State::CharacterCreate);
    fly(&mut commands, &mut stage_camera, keys.into(), 0.0, then);
    fade_writer.write(FadeToBlack);
}

/// From the board to the creation, in the dark of the fade.
pub fn cut_to_creation(
    selection: Res<CharCreateSelection>,
    scene: Res<ActiveCharSelectSceneV2>,
    asset_server: Res<AssetServer>,
    cam_query: Query<Entity, With<Camera2d>>,
    mut commands: Commands,
) {
    if let Some(camera) = cam_query.iter().next() {
        let region = creation_place(&scene, selection.race).region();
        spawn_loading_cut(&mut commands, &asset_server, selection.race, region, camera);
    }
}

/// From the creation back to the lineup, whose harbour has to load again.
pub fn cover_way_back(
    scene: Res<ActiveCharSelectSceneV2>,
    cam_query: Query<Entity, With<Camera2d>>,
    mut commands: Commands,
) {
    if let Some(camera) = cam_query.iter().next() {
        spawn_cover(&mut commands, 0.0, scene.0.stage_region(), camera);
    }
}

fn spawn_cover<'a>(
    commands: &'a mut Commands,
    least: f32,
    region: u16,
    camera: Entity,
) -> EntityCommands<'a> {
    commands.spawn((
        CreationLoadingCut {
            least,
            waited: 0.0,
            region,
        },
        UiTargetCamera(camera),
        Name::from("Creation Loading Cut"),
        Node {
            position_type: PositionType::Absolute,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            // the backdrop overflows on the axis that does not fit
            overflow: Overflow::clip(),
            ..default()
        },
        BackgroundColor(Color::BLACK),
        layer::LOADING,
    ))
}

/// The original board→creation cut: the race's art over its blurred backdrop, and the loading-bar
/// chrome (gauge skipped — no real progress source).
fn spawn_loading_cut(
    commands: &mut Commands,
    asset_server: &AssetServer,
    race: Race,
    region: u16,
    camera: Entity,
) {
    let art = match race {
        Race::Chinese => LOADING_CHINA_DDJ,
        Race::European => LOADING_EUROPE_DDJ,
    };
    spawn_cover(commands, LOADING_CUT_SECS, region, camera).with_children(|cut| {
        spawn_loading_surface(cut, asset_server, asset_server.load(art), false);
    });
}

/// Lifts the loading cut once the world around the camera stands, and lets it come
/// out of the dark.
pub fn tick_loading_cut(
    time: Res<Time>,
    around: Surroundings,
    eye: Query<&Transform, With<CinematicCamera2>>,
    mut cuts: Query<(Entity, &mut CreationLoadingCut)>,
    mut commands: Commands,
) {
    for (entity, mut cut) in cuts.iter_mut() {
        cut.waited += time.delta_secs();
        if cut.waited < cut.least {
            continue;
        }
        let eye = eye.single().ok();
        if !eye.is_some_and(|eye| around.stand(cut.region, eye.translation)) {
            if cut.waited < MAX_WAIT_SECS {
                continue;
            }
            warn!(
                "creation loading cut lifted by the {MAX_WAIT_SECS}s safety net: region={:04X} \
                 terrain={:?} models coming={:?}",
                cut.region,
                around.terrain(Some(cut.region)),
                eye.map(|eye| around.coming(eye.translation)),
            );
        }
        commands.entity(entity).despawn();
        commands.run_system_cached(brighten::<255, 500>);
    }
}

/// `OnExit(RegionSelect)` cleanup.
pub fn despawn_region_select(
    roots: Query<Entity, With<RegionSelectRoot>>,
    mut lizards: Query<&mut Visibility, With<Lizard>>,
    mut commands: Commands,
) {
    for mut visibility in &mut lizards {
        *visibility = Visibility::Hidden;
    }
    commands.remove_resource::<BoardFlight>();
    for entity in roots.iter() {
        commands.entity(entity).despawn();
    }
}

/// Safety net: a lingering cut is removed when creation or the lineup is left.
pub fn despawn_loading_cut(cuts: Query<Entity, With<CreationLoadingCut>>, mut commands: Commands) {
    for entity in cuts.iter() {
        commands.entity(entity).despawn();
    }
}

#[cfg(test)]
mod tests {
    use bevy::camera::NormalizedRenderTarget;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::picking::backend::HitData;
    use bevy::picking::events::Pointer;
    use bevy::picking::pointer::{Location, PointerId};

    use super::*;
    use crate::assets::char_select_scene::CameraShot;
    use crate::assets::textdata::characterdata::{CharacterData, CharacterDataRow};
    use crate::plugins::map::terrain::{Terrain, TerrainId};
    use crate::scenes::intro_v2::camera_flight::fly_camera;
    use crate::scenes::intro_v2::character_select::{
        on_character_clicked, CharacterInfoV2, SelectedCharacterV2,
    };
    use crate::scenes::loading_screen::DesignFit;
    use crate::scenes::testing::char_select_ui::dummy_character;
    use std::collections::HashMap;

    /// The picture is 4:3 and the window seldom is, so something has to lie over what is left of
    /// the stage beside it.
    #[test]
    fn the_cut_covers_the_window() {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>();
        let world = app.world_mut();
        let camera = world.spawn_empty().id();
        world
            .run_system_once(move |mut commands: Commands, assets: Res<AssetServer>| {
                spawn_loading_cut(&mut commands, &assets, Race::Chinese, 0, camera);
            })
            .unwrap();

        let mut fits = world.query::<&DesignFit>();
        assert!(fits.iter(world).any(|fit| *fit == DesignFit::COVER));
    }

    fn shot(x: f32) -> CameraShot {
        CameraShot {
            point: Vec3::X * x,
            pitch: 0.2,
            yaw: 1.0,
            distance: 30.0,
        }
    }

    /// The camera and a title on a way of five seconds.
    fn on_the_way(then: Option<IntroV2State>) -> (App, Entity, Entity) {
        let mut app = App::new();
        app.add_plugins(sro_ui::fade::FadePlugin)
            .init_resource::<Time>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<EscConsumed>()
            .init_resource::<EnterConsumed>()
            .init_resource::<NextState<IntroV2State>>()
            .add_systems(
                Update,
                (
                    ((|| false).pipe(skip_flight), fly_camera, land)
                        .chain()
                        .run_if(any_with_component::<CameraFlight>),
                    forget_spent_click.run_if(resource_exists::<SpentClick>),
                ),
            );
        let world = app.world_mut();
        let eye = (CinematicCamera2, Transform::default(), shot(0.0));
        let eye = world.spawn(eye).id();
        let title = world.spawn((SelectTitle, Node::default())).id();
        world
            .run_system_once(move |mut commands: Commands, mut camera: LobbyCamera| {
                let keys = [(0.0, shot(0.0)), (5.0, shot(9.0))];
                let keys = keys.map(|(secs, shot)| FlightKey { secs, shot });
                fly(&mut commands, &mut camera, keys.into(), 0.0, then);
                fade_all(&mut commands, [(title, true)].into_iter(), false, 5.0, 0.0);
            })
            .unwrap();
        (app, eye, title)
    }

    fn pass(app: &mut App, secs: f32) {
        let mut time = app.world_mut().resource_mut::<Time>();
        time.advance_by(Duration::from_secs_f32(secs));
        app.update();
    }

    /// Skipped on its second frame, the way home ends as after all its seconds;
    /// the press that sent it off does not skip it.
    #[test]
    fn a_skipped_flight_ends_like_a_whole_one() {
        let end = |skipped: bool| {
            let (mut app, eye, title) = on_the_way(Some(IntroV2State::CharacterList));
            let press = |app: &mut App| {
                let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
                keys.reset_all();
                keys.press(KeyCode::Enter);
            };
            press(&mut app);
            pass(&mut app, 0.1);
            assert!(app.world().get::<CameraFlight>(eye).is_some());
            if skipped {
                press(&mut app);
                pass(&mut app, 0.1);
            } else {
                app.world_mut()
                    .resource_mut::<ButtonInput<KeyCode>>()
                    .reset_all();
                pass(&mut app, 5.0);
            }
            let world = app.world();
            assert!(world.get::<CameraFlight>(eye).is_none());
            assert!(matches!(
                world.resource::<NextState<IntroV2State>>(),
                NextState::Pending(IntroV2State::CharacterList)
            ));
            (
                *world.get::<CameraShot>(eye).unwrap(),
                *world.get::<Visibility>(title).unwrap(),
            )
        };
        assert_eq!(end(true), end(false));
        assert_eq!(end(true), (shot(9.0), Visibility::Hidden));
    }

    /// The titles stand in one place, so at no time are both to be seen.
    #[test]
    fn one_title_goes_before_the_other_comes() {
        let mut app = App::new();
        app.add_plugins(sro_ui::fade::FadePlugin)
            .init_resource::<Time>();
        let title = || (Node::default(), BackgroundColor(Color::WHITE));
        let world = app.world_mut();
        let goes = world.spawn(title()).id();
        let comes = world.spawn((title(), Visibility::Hidden)).id();
        world
            .run_system_once(move |mut commands: Commands| {
                fade_all(&mut commands, [(goes, true)].into_iter(), false, 2.0, 0.0);
                fade_all(&mut commands, [(comes, true)].into_iter(), true, 2.0, 1.0);
            })
            .unwrap();
        for step in 0..22 {
            pass(&mut app, 0.1);
            let seen = [goes, comes].map(|title| {
                let world = app.world();
                let shown = *world.get::<Visibility>(title).unwrap() != Visibility::Hidden;
                shown && world.get::<BackgroundColor>(title).unwrap().0.alpha() > 0.0
            });
            assert_ne!(seen, [true, true], "step {step}");
        }
        let world = app.world();
        assert_eq!(*world.get::<Visibility>(goes).unwrap(), Visibility::Hidden);
        assert_eq!(world.get::<BackgroundColor>(comes).unwrap().0.alpha(), 1.0);
    }

    /// Neither an idol nor a figure that comes to lie under the pointer, up to and
    /// with the release. The click after it chooses again.
    #[test]
    fn the_click_that_ends_a_flight_chooses_nothing() {
        let (mut app, eye, _) = on_the_way(None);
        app.add_message::<InfoTextV2Update>()
            .add_message::<FadeToBlack>()
            .init_resource::<Tables>()
            .init_resource::<WorldOrigin>()
            .insert_resource(ActiveCharSelectSceneV2(default()));
        let world = app.world_mut();
        let idol = world
            .spawn(Idol(Race::Chinese))
            .observe(on_idol_clicked)
            .id();
        let figure = (Transform::default(), CharacterInfoV2(dummy_character()));
        let figure = world.spawn(figure).observe(on_character_clicked).id();

        // Without character data an idol only says so.
        let chosen = |app: &mut App| {
            let world = app.world_mut();
            for (state, entity) in [
                (IntroV2State::RegionSelect, idol),
                (IntroV2State::CharacterList, figure),
            ] {
                world.insert_resource(State::new(state));
                world.trigger(click_on(entity));
                world.flush();
            }
            let mut said = world.resource_mut::<Messages<InfoTextV2Update>>();
            let said = said.drain().count() == 1;
            let selected = world.remove_resource::<SelectedCharacterV2>();
            [said, selected.is_some()]
        };
        let button = |app: &mut App, down: bool| {
            let mut buttons = app.world_mut().resource_mut::<ButtonInput<MouseButton>>();
            buttons.clear();
            if down {
                buttons.press(MouseButton::Left);
            } else {
                buttons.release(MouseButton::Left);
            }
        };

        pass(&mut app, 0.1);
        button(&mut app, true);
        pass(&mut app, 0.1);
        assert!(app.world().get::<CameraFlight>(eye).is_none());
        assert_eq!(chosen(&mut app), [false; 2], "in the same frame");
        button(&mut app, true);
        pass(&mut app, 0.1);
        assert_eq!(chosen(&mut app), [false; 2], "while it is held");
        button(&mut app, false);
        assert_eq!(chosen(&mut app), [false; 2], "with the release");
        pass(&mut app, 0.1);
        assert_eq!(chosen(&mut app), [true; 2], "with the next click");
    }

    fn click_on(entity: Entity) -> PointerClick {
        let nowhere = Location {
            target: NormalizedRenderTarget::None {
                width: 1,
                height: 1,
            },
            position: Vec2::ZERO,
        };
        PointerClick {
            entity,
            pointer: Pointer::new(PointerId::Mouse, nowhere),
            button: PointerButton::Primary,
            hit: HitData::new(entity, 0.0, None, None),
            duration: Duration::ZERO,
            count: 1,
        }
    }

    /// The regions left behind are done, and the time is up: still it waits for the
    /// one the camera has gone to, but not for ever.
    #[test]
    fn the_cut_waits_for_the_place_behind_it() {
        let up = |here: bool, secs: f32| {
            let mut app = App::new();
            app.add_plugins((
                bevy::app::TaskPoolPlugin::default(),
                bevy::asset::AssetPlugin::default(),
            ))
            .init_resource::<Time>();
            let world = app.world_mut();
            world.spawn((CinematicCamera2, Transform::default()));
            world.spawn(Terrain(TerrainId(1)));
            if here {
                world.spawn(Terrain(TerrainId(2)));
            }
            let camera = world.spawn_empty().id();
            world
                .run_system_once(move |mut commands: Commands| {
                    spawn_cover(&mut commands, LOADING_CUT_SECS, 2, camera);
                })
                .unwrap();
            let mut time = world.resource_mut::<Time>();
            time.advance_by(Duration::from_secs_f32(secs));
            world.run_system_once(tick_loading_cut).unwrap();
            let mut cuts = world.query::<&CreationLoadingCut>();
            cuts.iter(world).next().is_some()
        };
        assert!(up(true, LOADING_CUT_SECS / 2.0), "it can be read");
        assert!(!up(true, LOADING_CUT_SECS));
        assert!(up(false, LOADING_CUT_SECS), "only the old region is there");
        assert!(!up(false, MAX_WAIT_SECS));
    }

    /// Every rect this screen takes from `resinfo/pscharacterselect.txt`
    /// section `Select` and its `China`/`Europe` sections, pinned so a later
    /// edit cannot drift them (#644). Values re-read from the maintainer's own
    /// Media.pk2 on 2026-08-15, cross-checked against the DDS headers of the
    /// art they place.
    #[test]
    fn the_board_rects_are_the_authored_ones() {
        // GDR_STA_REGIONTITLE "47,110,292,36" — text-region.ddj measures 292x36
        assert_eq!(TITLE_RECT, (47.0, 110.0, 292.0, 36.0));
        // GDR_STA_CHINA / _ISLAM / _EUROPE all "0,0,440,152"; all three arts
        // measure 440x152
        assert_eq!(PLATE_SIZE, (440.0, 152.0));
        // GDR_STATIC1 in each race section: 92x15 at y=9, x per race
        assert_eq!(
            (PLATE_LABEL_RECT.1, PLATE_LABEL_RECT.2, PLATE_LABEL_RECT.3),
            (9.0, 92.0, 15.0)
        );
        assert_eq!(PLATE_LABEL_X_CHINA, 318.0);
        assert_eq!(PLATE_LABEL_X_EUROPE, 250.0);
        assert_ne!(
            PLATE_LABEL_X_CHINA, PLATE_LABEL_X_EUROPE,
            "the label x really does differ per race section"
        );
        // GDR_TEXT_CHINA / GDR_TEXT_EUROPE "19,47,401,87"
        assert_eq!(PLATE_BODY_RECT, (19.0, 47.0, 401.0, 87.0));
    }

    /// The plate hangs centred from its point, but not over the left edge.
    #[test]
    fn a_plate_stays_off_the_left_edge() {
        assert_eq!(plate_place(Vec2::new(900.0, 80.0)), Vec2::new(680.0, 80.0));
        assert_eq!(plate_place(Vec2::new(100.0, 48.0)), Vec2::new(5.0, 48.0));
        assert_eq!(plate_place(Vec2::new(900.4, 79.6)), Vec2::new(680.0, 80.0));
    }

    /// The plate-local rects have to fit the plate, and the title has to fit
    /// the 1600x1200 canvas its percentage placement is derived from.
    #[test]
    fn the_authored_rects_fit_their_parents() {
        assert_eq!(DESIGN, (1600.0, 1200.0));
        assert!(TITLE_RECT.0 + TITLE_RECT.2 <= DESIGN.0);
        assert!(TITLE_RECT.1 + TITLE_RECT.3 <= DESIGN.1);
        for x in [PLATE_LABEL_X_CHINA, PLATE_LABEL_X_EUROPE] {
            assert!(x + PLATE_LABEL_RECT.2 <= PLATE_SIZE.0);
        }
        assert!(PLATE_LABEL_RECT.1 + PLATE_LABEL_RECT.3 <= PLATE_SIZE.1);
        assert!(PLATE_BODY_RECT.0 + PLATE_BODY_RECT.2 <= PLATE_SIZE.0);
        assert!(PLATE_BODY_RECT.1 + PLATE_BODY_RECT.3 <= PLATE_SIZE.1);
        // label above body, both inside the plate
        assert!(PLATE_LABEL_RECT.1 + PLATE_LABEL_RECT.3 <= PLATE_BODY_RECT.1);
    }

    /// Characterdata row of zeros: only the id and the code name (column 2)
    /// matter for the race predicate.
    fn row(id: i32, code_name: &str) -> (i32, CharacterDataRow) {
        let mut cols = vec![String::from("0"); 105];
        cols[1] = id.to_string();
        cols[2] = code_name.to_string();
        (id, crate::assets::textdata::test_row(cols))
    }

    fn char_data(rows: Vec<(i32, CharacterDataRow)>) -> ClientCharacterData {
        ClientCharacterData::from_table(CharacterData(rows.into_iter().collect::<HashMap<_, _>>()))
    }

    /// The maintainer's Media.pk2 as read through our own textdata parser
    /// (#643): `characterdata_5000.txt` carries the 26 `CHAR_CH_*` player
    /// bodies at ids 1907-1932 and **no** shard carries a `CHAR_EU_*` row —
    /// the `MOB_EU_*`/`NPC_EU_*` rows in the other shards prove the `EU`
    /// token itself reads fine, so the absence is data, not a decode bug.
    /// Consequence: Chinese is offerable, European is not.
    #[test]
    fn a_corpus_without_european_bodies_blocks_only_the_europe_plate() {
        let data = char_data(vec![
            row(1907, "CHAR_CH_MAN_ADVENTURER"),
            row(1919, "CHAR_CH_MAN_WARRIOR"),
            row(1920, "CHAR_CH_WOMAN_ADVENTURER"),
            row(1932, "CHAR_CH_WOMAN_WARRIOR"),
            // same corpus, same read path: EU exists as monsters/NPCs only
            row(5851, "MOB_EU_MOVOI"),
            row(41769, "NPC_EU_EVENT_CARNIVAL_OBJECT_2011"),
        ]);
        assert!(race_available(&data, Race::Chinese));
        assert!(!race_available(&data, Race::European));
    }

    /// The regression guard proper: when a corpus *does* ship European bodies,
    /// the predicate must offer Europe. This is what would have caught a
    /// broken race predicate, which is indistinguishable in the UI from a
    /// corpus that simply has no European rows.
    #[test]
    fn european_bodies_make_the_europe_plate_offerable() {
        let male_only = char_data(vec![row(14000, "CHAR_EU_MAN_FIGHTER")]);
        assert!(race_available(&male_only, Race::European));

        let female_only = char_data(vec![row(14100, "CHAR_EU_WOMAN_FIGHTER")]);
        assert!(race_available(&female_only, Race::European));
    }

    /// A blocked plate must name its cause; dimming alone is what made #643
    /// look like a client defect rather than a data gap.
    #[test]
    fn a_blocked_plate_names_the_file_that_would_unblock_it() {
        assert!(PLATE_DISABLED_REASON.contains("characterdata"));
    }

    /// The plate's two texts come from two blocks that name **different**
    /// slots: the short caption is `FontIndex=2` (16 px) and the long body
    /// `FontIndex=0` (12 px), so the caption is the *bigger* text. That is the
    /// opposite of what "label vs. body" suggests, which is exactly why the
    /// size is read from the tree instead of styled — and the label's own box
    /// is a pixel shorter than the line it holds, which the tree also states.
    #[test]
    fn the_plate_caption_is_the_bigger_of_the_two_data_sizes() {
        assert_eq!(font_index_px(PLATE_LABEL_FONT_INDEX), 16.0);
        assert_eq!(font_index_px(PLATE_BODY_FONT_INDEX), 12.0);
        assert!(
            font_index_px(PLATE_LABEL_FONT_INDEX) > font_index_px(PLATE_BODY_FONT_INDEX),
            "FontIndex 2 is a larger size than FontIndex 0"
        );
        assert_eq!(PLATE_LABEL_RECT.3, 15.0);
        assert!(PLATE_LABEL_RECT.3 < font_index_px(PLATE_LABEL_FONT_INDEX));
    }
}
