use std::path::Path;

use bevy::camera::visibility::VisibilitySystems;
use bevy::prelude::*;
use bevy_asset_loader::prelude::{ConfigureLoadingState, LoadingStateAppExt, LoadingStateConfig};
use bevy_tweening::TweenAnim;

use crate::assets::char_select_scene::CharSelectScene;
use crate::assets::intro_scene::{
    camera_anim, IntroOption, IntroScene, IntroSceneAsset, DEFAULT_INTRO_BGM,
};
use crate::assets::textdata::decode::decode_textdata;
use crate::plugins::assets::sro::MediaArchive;
use crate::plugins::audio_events::{spawn_sound, Channel, Sound};
use crate::plugins::camera::{
    despawn_cinematic_camera, disable_camera, enable_camera, spawn_cinematic_camera, CameraLayers,
    CinematicCamera, CinematicCamera2,
};
use crate::plugins::config::ClientConfig;
use crate::plugins::cursor::pointer_over_ui;
use crate::plugins::hud::focus::FocusSystems;
use crate::plugins::hud::inventory::paperdoll::tag_meshes;
use crate::plugins::map::terrain::Terrain;
use crate::plugins::net::gateway::shard_list::ShardList;
use crate::plugins::settings::options::GameOptions;
use crate::plugins::ui_v2::UiV2Plugin;
use crate::plugins::world_origin::{set_world_origin, WorldOrigin};
use crate::scenes::SceneState;

use assets::IntroV2Assets;
use scene_data::{
    ActiveCharSelectSceneV2, ActiveIntroSceneV2, DesiredCharSelectSceneV2, DesiredIntroSceneV2,
};
use sro_ui::windows::{UiAppExt, WindowLook};

pub mod assets;
pub mod camera_flight;
pub mod captcha;
pub mod char_buttons_window;
pub mod char_create_confirm_window;
pub mod char_create_screen_window;
pub mod char_custom_window;
pub mod char_delete_window;
pub mod char_explain_window;
pub mod char_info_window;
pub mod char_loading_window;
pub mod char_preview;
pub mod char_rotate_window;
pub mod character_create;
pub mod character_select;
pub mod chrome;
pub mod dev_fast_login;
pub mod error_text;
pub mod fade;
pub mod login_form;
pub mod login_window;
pub mod net;
pub mod open_options;
pub mod people;
pub mod pose;
pub mod region_select;
pub mod scene_data;
pub mod scrim;
pub mod server_select;
pub mod splash;

/// Sub-state machine of [`SceneState::IntroV2`]. Created when the scene is
/// entered and removed when it is left.
#[derive(SubStates, Reflect, Debug, Hash, Eq, PartialEq, Default, Copy, Clone)]
#[source(SceneState = SceneState::IntroV2)]
pub enum IntroV2State {
    #[default]
    Loading,
    Splash,
    LoginForm,
    ServerSelection,
    CharacterList,
    /// The original "Region Select" board between the list and creation
    /// (race plates over the stage, resinfo/pscharacterselect.txt §Select).
    RegionSelect,
    /// Character creation. **Deliberately a sub-state of [`SceneState::IntroV2`],
    /// not a `SceneState` of its own** (settled for #645).
    ///
    /// In the original, create *is* its own screen — its own resinfo tree
    /// `pscharactercreate{china,_europe}.txt` with its own red chrome
    /// (`docs/re/ui/scene-intro-character-create.md` §3, honoured by
    /// [`chrome::bar_tree`]). But a screen is not a scene: that tree draws
    /// `GDR_CWND_CHARACTER 0,0,1600,1200` over the same world, seen from the
    /// homeland of the picked people, so creation shares this scene's terrain,
    /// cinematic camera and live agent connection (`character_select::disconnect_from_agent_server`
    /// is held across the whole sub-flow on purpose). A separate `SceneState`
    /// tears all three down and rebuilds them, which changes behaviour rather
    /// than fixing it — the same call #372 made for the world scenes.
    ///
    /// The RE data pushes the same way: `docs/re/ui/scene-intro-region-select.md`
    /// §6 names "our code models region select as a separate scene state" the
    /// *substantive defect* of that module. The direction of travel here is
    /// fewer states over one stage, not more.
    CharacterCreate,
}

/// Marker for every UI root spawned by the intro v2 scene, used for cleanup.
#[derive(Component, Default, Clone)]
pub struct IntroV2Ui;

/// Marker for the looping intro background music.
#[derive(Component, Default, Clone)]
pub struct BackgroundMusicV2;

pub struct IntroV2ScenePlugin;

impl Plugin for IntroV2ScenePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiV2Plugin)
            .add_plugins(UiMaterialPlugin::<char_preview::PreviewPicture>::default())
            .register_type::<IntroV2State>()
            .add_sub_state::<IntroV2State>()
            .add_message::<fade::FadeToBlack>()
            .add_message::<chrome::InfoTextV2Update>()
            // FontAssets is loaded by the scene manager (used across all
            // scenes); only the v2 collection needs registering here.
            .configure_loading_state(
                LoadingStateConfig::new(SceneState::Loading).load_collection::<IntroV2Assets>(),
            )
            .init_resource::<server_select::SelectedShardV2>()
            // The list rect fits `VISIBLE_ROWS` rows; a longer shard list is
            // scrolled by respawning the rows from this offset, so the resource
            // has to exist before the first `shard_rows_need_refresh` run
            // condition reads it. `recut/09` never registered it, which is a
            // parameter-validation panic `make ci` cannot see.
            .init_resource::<server_select::ShardListScroll>()
            // the login form is a window of the window service, built from the
            // player's `pstitle.txt` (`login_window`)
            .init_resource::<login_window::LoginScreen>()
            .add_window::<login_window::LoginWindow>()
            .add_observer(login_window::wire_login)
            // the server list, from the player's `pstitle.txt` (`server_select`)
            .init_resource::<server_select::ServerSelectScreen>()
            .add_window::<server_select::ServerSelectWindow>()
            .add_observer(server_select::wire_server_select)
            // the info box of the character selection, from the player's
            // `pscharacterselect.txt` (`char_info_window`)
            .init_resource::<char_info_window::CharInfo>()
            .add_window::<char_info_window::CharInfoWindow>()
            .add_observer(char_info_window::wire_char_info)
            // the delete warning and the remaining time of a pending
            // character, from the same file (`char_delete_window`)
            .init_resource::<char_delete_window::DeleteWarning>()
            .init_resource::<char_delete_window::DeleteRemain>()
            .add_window::<char_delete_window::CharDeleteWindow>()
            .add_window::<char_delete_window::CharRemainWindow>()
            .add_observer(char_delete_window::wire_char_delete)
            .add_observer(scrim::remove_scrim)
            // the button row of the selection (`char_buttons_window`)
            .init_resource::<char_buttons_window::CharButtons>()
            .add_window::<char_buttons_window::CharButtonsWindow>()
            .add_observer(char_buttons_window::wire_char_buttons)
            // the loading screen while the world join is in flight (`char_loading_window`)
            .init_resource::<char_loading_window::CharLoading>()
            .add_window::<char_loading_window::CharLoadingWindow>()
            .add_observer(char_loading_window::wire_char_loading)
            // the question before a character is created (`char_create_confirm_window`)
            .init_resource::<char_create_confirm_window::CreateConfirm>()
            .add_window::<char_create_confirm_window::CharCreateConfirmWindow>()
            .add_observer(char_create_confirm_window::wire_char_create_confirm)
            // the turn and zoom bar under the preview (`char_rotate_window`)
            .init_resource::<char_rotate_window::CharRotate>()
            .add_window::<char_rotate_window::CharRotateWindow>()
            .add_observer(char_rotate_window::wire_char_rotate)
            // the description box, one window per people (`char_explain_window`)
            .init_resource::<char_explain_window::CharExplain>()
            .add_window::<char_explain_window::CharExplainWindow<people::China>>()
            .add_window::<char_explain_window::CharExplainWindow<people::Europe>>()
            .add_observer(char_explain_window::wire_char_explain)
            // title, backdrop and buttons, two windows per people
            // (`char_create_screen_window`)
            .init_resource::<char_create_screen_window::CharCreateScreen>()
            .add_window::<char_create_screen_window::CharCreateScreenWindow<people::China>>()
            .add_window::<char_create_screen_window::CharCreateScreenWindow<people::Europe>>()
            .add_window::<char_create_screen_window::CharCreateButtonsWindow<people::China>>()
            .add_window::<char_create_screen_window::CharCreateButtonsWindow<people::Europe>>()
            .add_observer(char_create_screen_window::wire_char_create_screen)
            // the customize panel, one window per people (`char_custom_window`)
            .init_resource::<char_custom_window::CharCustom>()
            .add_window::<char_custom_window::CharCustomWindow<people::China>>()
            .add_window::<char_custom_window::CharCustomWindow<people::Europe>>()
            .add_observer(char_custom_window::wire_char_custom)
            // the image code check of the login, from the player's
            // `ifconfirmbox.txt` (`captcha`)
            .init_resource::<captcha::CaptchaScreen>()
            .add_window::<captcha::CaptchaWindow>()
            .add_observer(captcha::wire_captcha)
            .add_systems(
                OnEnter(SceneState::IntroV2),
                (
                    init_scene_data,
                    spawn_chrome,
                    server_select::open_server_select,
                    spawn_cinematic_camera::<CinematicCamera>,
                    enable_camera::<CinematicCamera>,
                )
                    .chain(),
            )
            .add_systems(
                Update,
                load_scene_data.run_if(in_state(IntroV2State::Loading)),
            )
            .add_systems(
                OnEnter(IntroV2State::Splash),
                (start_camera_animation, start_background_audio),
            )
            .add_systems(
                Update,
                splash::on_splash_click.run_if(in_state(IntroV2State::Splash)),
            )
            .add_systems(
                OnEnter(IntroV2State::LoginForm),
                (
                    login_window::open_login,
                    fade::show_screen::<login_form::LoginFormRoot>,
                    fade::hide_screen::<splash::SplashRoot>,
                    net::reenable_connect_button,
                    // A successful login despawns the gateway connection; coming
                    // back (restart from the Esc menu, Cancel from character
                    // selection) needs a new one. `init_gateway_service` only
                    // starts the async connect here; `poll_gateway_connection`
                    // requests the shard list once it is established, which
                    // repopulates the (otherwise empty) server window. Gated:
                    // that poller ships with `GatewayPlugin`, so connecting with
                    // networking disabled would hang on `Connecting` forever.
                    crate::plugins::net::gateway::systems::init_gateway_service
                        .run_if(crate::plugins::net::plugin::networking_enabled),
                    // Show a connect failure if one is already pending on entry.
                    net::surface_gateway_error,
                    open_options::open_options_once,
                )
                    .chain(),
            )
            .add_systems(
                OnExit(IntroV2State::LoginForm),
                (
                    fade::hide_screen::<login_form::LoginFormRoot>,
                    captcha::drop_captcha,
                ),
            )
            .add_systems(
                OnEnter(IntroV2State::CharacterList),
                (
                    character_select::set_origin_to_char_select,
                    disable_camera::<CinematicCamera>,
                    spawn_cinematic_camera::<CinematicCamera2>,
                    enable_camera::<CinematicCamera2>,
                    character_select::enable_mesh_picking_camera,
                    character_select::reset_join_state,
                    character_select::start_camera_animation,
                    fade::brighten::<128, 500>,
                    character_select::request_character_list,
                    character_select::open_char_buttons,
                    region_select::spawn_select_title,
                    region_select::spawn_region_stage,
                )
                    .chain()
                    // back from the region board the lineup still stands
                    .run_if(not(any_with_component::<CinematicCamera2>)),
            )
            .add_systems(
                Update,
                (
                    character_select::on_char_selection_action_response,
                    character_select::update_hover_highlight.run_if(not(resource_exists::<
                        character_select::SelectedCharacterV2,
                    >)),
                    character_select::clear_highlights
                        .run_if(resource_added::<character_select::SelectedCharacterV2>),
                    character_select::show_selection
                        .run_if(resource_exists::<character_select::SelectedCharacterV2>),
                    character_select::count_down
                        .run_if(resource_exists::<character_select::SelectedCharacterV2>)
                        .run_if(resource_exists::<character_select::Roster>),
                    character_select::on_deselect
                        .run_if(resource_removed::<character_select::SelectedCharacterV2>),
                    character_select::on_character_delete_response,
                    scrim::fade_scrims,
                    character_select::on_character_join_response,
                )
                    .run_if(in_state(IntroV2State::CharacterList)),
            )
            .add_systems(
                Update,
                (
                    character_select::maintain_preview_hit_proxies,
                    pose::pose_figures,
                    pose::thin_waiting,
                )
                    .run_if(
                        in_state(IntroV2State::CharacterList)
                            .or_else(in_state(IntroV2State::RegionSelect)),
                    ),
            )
            .add_systems(
                OnExit(IntroV2State::CharacterList),
                (
                    character_select::despawn_selection_ui,
                    character_select::despawn_lineup,
                    character_select::disconnect_from_agent_server,
                    despawn_cinematic_camera::<CinematicCamera2>,
                    enable_camera::<CinematicCamera>,
                    // the world origin moved to the char-select anchor on enter, so
                    // the re-enabled intro camera (and its tween targets) must be
                    // rebuilt against the intro anchor
                    set_origin_to_intro,
                    start_camera_animation,
                )
                    .chain()
                    .run_if(not(resource_exists::<
                        character_create::EnteringCharacterCreate,
                    >)),
            )
            .add_systems(
                OnTransition {
                    exited: IntroV2State::CharacterCreate,
                    entered: IntroV2State::CharacterList,
                },
                region_select::cover_way_back,
            )
            .add_systems(
                OnExit(IntroV2State::CharacterList),
                region_select::despawn_loading_cut,
            )
            // The region-select board sits between the list and creation. Its
            // Cancel flies back to the lineup, which therefore stays, with its
            // camera and the agent connection, until creation takes over.
            .add_systems(
                OnEnter(IntroV2State::RegionSelect),
                region_select::enter_region_select,
            )
            .add_systems(
                Update,
                (
                    region_select::land.run_if(resource_exists::<region_select::BoardFlight>),
                    region_select::wake_lizard
                        .run_if(resource_removed::<region_select::BoardFlight>),
                    region_select::calm_lizard,
                    region_select::show_plates,
                )
                    .run_if(in_state(IntroV2State::RegionSelect)),
            )
            .add_systems(
                OnExit(IntroV2State::RegionSelect),
                region_select::despawn_region_select,
            )
            .add_systems(
                OnTransition {
                    exited: IntroV2State::RegionSelect,
                    entered: IntroV2State::CharacterCreate,
                },
                (
                    region_select::cut_to_creation,
                    character_select::despawn_selection_ui,
                    character_select::despawn_lineup,
                    despawn_cinematic_camera::<CinematicCamera2>,
                ),
            )
            .add_systems(
                OnEnter(IntroV2State::CharacterCreate),
                (
                    character_create::set_origin_to_creation,
                    disable_camera::<CinematicCamera>,
                    spawn_cinematic_camera::<CinematicCamera2>,
                    enable_camera::<CinematicCamera2>,
                    character_create::enter_character_create,
                    character_create::turn_world_camera,
                    char_preview::open_preview,
                    char_preview::lay_shadow,
                )
                    .chain(),
            )
            .add_systems(
                Update,
                (
                    character_create::update_preview.run_if(
                        resource_exists_and_changed::<character_create::CharCreateSelection>,
                    ),
                    character_create::highlight_selection_buttons.run_if(
                        resource_exists_and_changed::<character_create::CharCreateSelection>,
                    ),
                    // The rows carry no value text; the Explain box is the
                    // readout, so it re-reads on either a selection change or
                    // a focus change.
                    character_create::update_explain_panel
                        .run_if(resource_exists::<character_create::CharCreateFocus>),
                    character_create::update_slider_thumbs
                        .run_if(resource_exists::<character_create::CharCreateSelection>),
                    character_create::turn_world_camera,
                    char_rotate_window::show_zoom_face,
                    char_preview::turn_preview,
                    char_preview::aim_preview,
                    char_preview::fit_picture,
                    character_create::on_check_name_response,
                    character_create::on_character_create_response,
                )
                    .run_if(in_state(IntroV2State::CharacterCreate)),
            )
            // Before the first picture of a new mesh, or it flashes up in the world.
            .add_systems(
                PostUpdate,
                tag_meshes::<
                    character_create::CharCreatePreview,
                    { CameraLayers::Creation as usize },
                >
                    .before(VisibilitySystems::CheckVisibility)
                    .run_if(in_state(IntroV2State::CharacterCreate)),
            )
            .add_systems(
                Update,
                (
                    (
                        pointer_over_ui
                            .pipe(region_select::skip_flight)
                            .run_if(any_with_component::<camera_flight::CameraFlight>)
                            // a box in front has the keys first
                            .after(FocusSystems::Confirm)
                            .after(FocusSystems::Close)
                            .before(region_select::land),
                        camera_flight::fly_camera,
                    )
                        .chain(),
                    region_select::forget_spent_click
                        .run_if(resource_exists::<region_select::SpentClick>),
                    region_select::tick_loading_cut,
                )
                    .run_if(in_state(SceneState::IntroV2)),
            )
            .add_systems(
                OnExit(IntroV2State::CharacterCreate),
                (
                    character_create::despawn_character_create,
                    char_preview::close_preview,
                    region_select::despawn_loading_cut,
                    despawn_cinematic_camera::<CinematicCamera2>,
                ),
            )
            .add_systems(
                OnEnter(IntroV2State::ServerSelection),
                fade::show_screen::<server_select::ServerSelectRoot>,
            )
            .add_systems(
                OnExit(IntroV2State::ServerSelection),
                fade::hide_screen::<server_select::ServerSelectRoot>,
            )
            .add_systems(
                Update,
                server_select::update_shard_rows
                    .run_if(in_state(SceneState::IntroV2))
                    .run_if(server_select::shard_rows_need_refresh),
            )
            .add_systems(
                Update,
                (
                    server_select::update_shard_row_visuals
                        .run_if(in_state(IntroV2State::ServerSelection)),
                    // the slider's missing half: wheel input, the thumb that
                    // tracks the offset, and Select's disabled state
                    server_select::scroll_shard_list_with_wheel
                        .run_if(in_state(IntroV2State::ServerSelection)),
                    server_select::update_slider_thumb
                        .run_if(in_state(IntroV2State::ServerSelection)),
                    server_select::update_select_button_enabled
                        .run_if(in_state(IntroV2State::ServerSelection)),
                    server_select::update_shard_name_text
                        .run_if(in_state(SceneState::IntroV2))
                        .run_if(resource_exists::<ShardList>),
                    // Displayed server and *selected* server must not drift
                    // apart, or Connect's "select a server first" contradicts
                    // the row on screen.
                    server_select::commit_remembered_shard
                        .run_if(in_state(SceneState::IntroV2))
                        .run_if(resource_exists::<ShardList>),
                ),
            )
            .add_systems(
                Update,
                (
                    chrome::update_info_text,
                    // the bars are spawned once for the scene, so the art
                    // follows the state (#371: create declares RED bars)
                    chrome::update_chrome_art,
                    fade::on_fade_to_black,
                    net::on_gateway_login_response,
                    net::poll_agent_login,
                    net::on_agent_login_response,
                    net::enter_presses_connect.run_if(in_state(IntroV2State::LoginForm)),
                    captcha::on_captcha_challenge,
                    captcha::on_captcha_confirm_response,
                    // The modal is the only thing the screen takes input for
                    // while it is up: caret into its one field, Enter confirms.
                    captcha::focus_captcha_input,
                    captcha::confirm_captcha_on_enter,
                )
                    .run_if(in_state(SceneState::IntroV2)),
            )
            .add_systems(
                Update,
                // the window follows the challenge, also when it goes with the scene
                captcha::follow_the_challenge
                    .run_if(resource_changed_or_removed::<captcha::CaptchaImageV2>),
            )
            // The gateway connect runs off-thread, so a failure can land after
            // the login form is shown — surface it as info text when it does.
            .add_systems(
                Update,
                net::surface_gateway_error
                    .run_if(in_state(SceneState::IntroV2))
                    .run_if(
                        resource_changed::<crate::plugins::net::gateway::GatewayConnectionStatus>,
                    ),
            )
            .add_systems(
                Update,
                fade::on_fade_timer_finished
                    .run_if(in_state(SceneState::IntroV2))
                    .run_if(resource_exists::<fade::FadeToBlackTimer>),
            )
            // Optional developer fast-login (config `dev_fast_login.enabled`):
            // drives the same packet flow as the manual UI, from config instead
            // of the widgets. Its one-shot guards are cleared on scene entry so
            // a second visit is not wedged by the first one's state.
            .init_resource::<dev_fast_login::FastLoginProgress>()
            .add_systems(
                OnEnter(SceneState::IntroV2),
                dev_fast_login::reset_progress.run_if(dev_fast_login::enabled),
            )
            .add_systems(
                Update,
                dev_fast_login::skip_splash
                    .run_if(in_state(IntroV2State::Splash))
                    .run_if(dev_fast_login::enabled),
            )
            .add_systems(
                Update,
                dev_fast_login::send_login
                    .run_if(in_state(IntroV2State::LoginForm))
                    // The answer of the gateway is lost before the login window is there.
                    .run_if(any_with_component::<login_form::ConnectButton>)
                    .run_if(dev_fast_login::enabled),
            )
            .add_systems(
                Update,
                dev_fast_login::answer_captcha
                    .run_if(in_state(SceneState::IntroV2))
                    .run_if(dev_fast_login::enabled),
            )
            .add_systems(
                Update,
                dev_fast_login::join_first_character
                    .run_if(in_state(IntroV2State::CharacterList))
                    .run_if(dev_fast_login::enabled),
            )
            .add_systems(
                OnExit(SceneState::IntroV2),
                (
                    disable_camera::<CinematicCamera>,
                    // when the scene is left from the region board
                    character_select::despawn_selection_ui,
                    character_select::despawn_lineup,
                    despawn_cinematic_camera::<CinematicCamera2>,
                    cleanup,
                    login_window::close_login,
                    server_select::close_server_select,
                ),
            );
    }
}

/// Grabs the UI camera (spawned by the old, always-registered `UiPlugin`) so
/// v2 roots render on the same 2d camera as the rest of the UI.
fn ui_camera(cam_query: &Query<Entity, With<Camera2d>>) -> Option<Entity> {
    let camera = cam_query.iter().next();
    if camera.is_none() {
        warn!("no 2d camera found");
    }
    camera
}

fn spawn_chrome(
    mut commands: Commands,
    assets: Res<IntroV2Assets>,
    fonts: Res<crate::assets::FontAssets>,
    cam_query: Query<Entity, With<Camera2d>>,
) {
    let Some(camera) = ui_camera(&cam_query) else {
        return;
    };

    commands
        .spawn_scene(fade::fade_screen())
        .insert((UiTargetCamera(camera), IntroV2Ui));
    commands
        .spawn_scene(chrome::header(&assets))
        .insert((UiTargetCamera(camera), IntroV2Ui));
    commands
        .spawn_scene(chrome::footer(&assets))
        .insert((UiTargetCamera(camera), IntroV2Ui));
    commands
        .spawn(chrome::info_text(&fonts))
        .insert((UiTargetCamera(camera), IntroV2Ui));
    commands
        .spawn_scene(splash::splash_logo(&assets))
        .insert((UiTargetCamera(camera), IntroV2Ui));
    // the font of the windows the window service builds in the intro
    commands.insert_resource(WindowLook {
        font: TextFont {
            font: fonts.nine.clone().into(),
            ..default()
        },
        scale: 1.0,
    });
}

/// The stock client's own startup options, which name the intro script
/// (`IntroName`) and its track (`IntroBGM`). Archive-relative, inside Media.pk2.
const OPTION_TXT: &str = "config/option.txt";

/// Resolve the cutscene the intro plays, preferring the user's own data over
/// anything we could ship.
///
/// Idea: the camera path is SRO data, so no `.intro` is committed and a release
/// download has none — but the script it is transcribed from sits in the user's
/// own `Media.pk2`, and `IntroScene::from_camera_script` is already the whole
/// converter. So we read it at startup instead of requiring a hand-run tool
/// (#569). Three sources, in order of how explicit the user was:
///
/// 1. `assets/intros/<name>.intro` on disk — a hand-authored or pre-converted
///    path wins, which is what keeps `make cutscene convert` meaningful.
/// 2. the camera script in Media.pk2, named either by `scenes.intro_location`
///    or, failing that, by the client's own `config/option.txt`.
/// 3. neither — fall through to the failing asset load so `load_scene_data`
///    reports it with something actionable.
fn init_scene_data(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    config: Res<ClientConfig>,
    media: Option<Res<MediaArchive>>,
    mut intro_scenes: ResMut<Assets<IntroSceneAsset>>,
) {
    let char_select_scene: Handle<CharSelectScene> = asset_server.load(format!(
        "char_selects/{}.selection",
        config.scenes.char_select_location
    ));
    commands.insert_resource(DesiredCharSelectSceneV2(char_select_scene));

    // What the user's own client would play, when we can read it.
    let option = media.as_ref().and_then(|media| {
        let bytes = media.0.read_file_bytes(Path::new(OPTION_TXT))?;
        IntroOption::from_option_txt(&decode_textdata(&bytes))
    });

    let configured = config.scenes.intro_location.trim();
    let name = if configured.is_empty() {
        option.as_ref().map(IntroOption::name).unwrap_or("intro")
    } else {
        configured
    };

    // 1. An `.intro` on disk is an explicit override.
    let override_path = Path::new("assets/intros").join(format!("{name}.intro"));
    if override_path.is_file() {
        info!("intro cutscene: {}", override_path.display());
        let handle = asset_server.load(format!("intros/{name}.intro"));
        commands.insert_resource(DesiredIntroSceneV2(handle));
        return;
    }

    // 2. Derive it from the user's own archive. `scenes.intro_location` names a
    // script directly; option.txt's own path is the fallback, which is also what
    // covers a configured name that is not in this archive.
    let candidates = [
        (!configured.is_empty()).then(|| format!("script/intro/{configured}.txt")),
        option.as_ref().map(|o| o.script.clone()),
    ];
    let music = option
        .as_ref()
        .map(|o| o.music.as_str())
        .unwrap_or(DEFAULT_INTRO_BGM);
    for script in candidates.iter().flatten() {
        let Some(media) = media.as_ref() else { break };
        let Some(bytes) = media.0.read_file_bytes(Path::new(script)) else {
            continue;
        };
        match IntroScene::from_camera_script(name, music, &decode_textdata(&bytes)) {
            Ok(scene) => {
                info!("intro cutscene: {script} from Media.pk2 (music {music})");
                commands.insert_resource(DesiredIntroSceneV2(
                    intro_scenes.add(IntroSceneAsset(scene)),
                ));
                return;
            }
            // A script that is present but unreadable is worth saying out loud;
            // the loop still tries the next candidate.
            Err(err) => error!("cannot convert {script}: {err}"),
        }
    }

    // 3. Nothing resolved. The failing load keeps `load_scene_data`'s reporting
    // in one place rather than duplicating the message here.
    commands.insert_resource(DesiredIntroSceneV2(
        asset_server.load(format!("intros/{name}.intro")),
    ));
}

fn load_scene_data(
    desired_intro_scene: Res<DesiredIntroSceneV2>,
    desired_select_scene: Res<DesiredCharSelectSceneV2>,
    intro_scene_assets: Res<Assets<IntroSceneAsset>>,
    select_scene_assets: Res<Assets<CharSelectScene>>,
    mut commands: Commands,
    mut next_state: ResMut<NextState<IntroV2State>>,
    mut origin: ResMut<WorldOrigin>,
    mut terrain: Query<&mut Transform, With<Terrain>>,
    asset_server: Res<AssetServer>,
    mut reported: Local<bool>,
) {
    let Some(IntroSceneAsset(intro_scene)) = intro_scene_assets.get(&desired_intro_scene.0) else {
        // Reaching here means every source in `init_scene_data` came up empty:
        // no `.intro` on disk, and no camera script we could read from the
        // user's own archive. That is a real misconfiguration rather than the
        // normal state of a fresh checkout, so say which of the two to fix.
        if !*reported && asset_server.load_state(&desired_intro_scene.0).is_failed() {
            *reported = true;
            let name = desired_intro_scene
                .0
                .path()
                .and_then(|p| {
                    p.path()
                        .file_stem()
                        .map(|s| s.to_string_lossy().to_string())
                })
                .unwrap_or_else(|| "<name>".to_string());
            error!(
                "no intro cutscene for `{name}`. Camera paths are the original's data, so \
                 openroad ships none and reads yours instead: it looks for \
                 `script/intro/{name}.txt` in your Media.pk2, falling back to whatever \
                 `config/option.txt` names. Neither was readable.\n  \
                 - check `scenes.intro_location` in config.yaml names a script your \
                 Media.pk2 actually has (leave it empty to follow your own option.txt)\n  \
                 - or supply a converted path at `assets/intros/{name}.intro`"
            );
        }
        return;
    };
    let Some(select_scene) = select_scene_assets.get(&desired_select_scene.0) else {
        return;
    };

    // Anchor the floating world origin on the cinematic's flight path so the
    // camera and the harbor terrain live at small render-space coordinates
    // (see `world_origin`). Must happen before the camera tween is built.
    if let Some(anchor) = intro_scene.start_anchor() {
        set_world_origin(anchor, &mut origin, &mut terrain);
    }

    commands.insert_resource(ActiveIntroSceneV2(intro_scene.clone()));
    commands.insert_resource(ActiveCharSelectSceneV2(select_scene.clone()));
    next_state.set(IntroV2State::Splash);
}

/// Re-anchor the floating world origin on the intro cinematic (used when
/// coming back from character selection, whose enter moved the origin).
fn set_origin_to_intro(
    intro_scene_data: Res<ActiveIntroSceneV2>,
    mut origin: ResMut<WorldOrigin>,
    mut terrain: Query<&mut Transform, With<Terrain>>,
) {
    if let Some(anchor) = intro_scene_data.0.start_anchor() {
        set_world_origin(anchor, &mut origin, &mut terrain);
    }
}

fn start_camera_animation(
    mut cam_query: Query<Entity, With<CinematicCamera>>,
    intro_scene_data: Res<ActiveIntroSceneV2>,
    origin: Res<WorldOrigin>,
    mut commands: Commands,
) {
    let Ok(entity) = cam_query.single_mut() else {
        return;
    };

    commands
        .entity(entity)
        .insert(TweenAnim::new(camera_anim(&intro_scene_data.0, origin.0)));
}

/// Despawns everything the intro v2 scene created when it is left. The
/// character-selection cleanup (previews, agent connection, camera 2) runs
/// via `OnExit(IntroV2State::CharacterList)` when the sub-state is removed.
fn cleanup(
    mut commands: Commands,
    ui_query: Query<Entity, With<IntroV2Ui>>,
    music_query: Query<Entity, With<BackgroundMusicV2>>,
) {
    for entity in ui_query.iter().chain(music_query.iter()) {
        commands.entity(entity).despawn();
    }
    commands.remove_resource::<fade::FadeToBlackTimer>();
    commands.remove_resource::<captcha::CaptchaImageV2>();
}

fn start_background_audio(
    intro_scene_data: Res<ActiveIntroSceneV2>,
    asset_server: Res<AssetServer>,
    options: Res<GameOptions>,
    mut commands: Commands,
    query: Query<Entity, With<BackgroundMusicV2>>,
) {
    if !query.is_empty() {
        return;
    }

    // Spawned even when BGM is off — muted is a *paused sink*, not a missing
    // entity, so turning BGM on mid-scene starts the track instead of doing
    // nothing until the next scene load (#647).
    let music = Sound::new(
        asset_server.load(intro_scene_data.0.music()),
        Channel::Music,
    );
    if let Some(mut music) = spawn_sound(&mut commands, &options.audio, music) {
        music.insert((BackgroundMusicV2, Name::from("Background Music V2")));
    }
}

/// Turns the **literal** two-character `\n` that textdata rows carry into a
/// real newline; a Bevy `Text` node renders the backslash itself.
///
/// Deliberately not folded into `ClientUiStrings::get_or`: that accessor is
/// used all over the client, and the resinfo corpus unescapes at *parse* time
/// (`assets::resinfo::interface_text`) — textdata rows do not.
pub(super) fn unescape_newlines(text: &str) -> String {
    text.replace("\\n", "\n")
}

/// Replaces the `%d` placeholders of a textdata string, in order, with
/// `values`. Extra placeholders are left as-is rather than dropped, so a
/// template with more fields than we can fill stays recognisable.
pub(crate) fn fill_placeholders(template: &str, values: &[u32]) -> String {
    let mut out = String::with_capacity(template.len() + 8);
    let mut rest = template;
    let mut values = values.iter();
    while let Some(at) = rest.find("%d") {
        out.push_str(&rest[..at]);
        match values.next() {
            Some(v) => out.push_str(&v.to_string()),
            None => out.push_str("%d"),
        }
        rest = &rest[at + 2..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod test {
    use super::*;

    /// `%d` is filled in order. A template with more placeholders than values
    /// keeps the surplus, so a row we cannot fully fill still reads as the
    /// original's sentence instead of losing a field.
    #[test]
    fn placeholders_are_filled_in_order_and_surplus_ones_survive() {
        assert_eq!(
            fill_placeholders("%d days %d hours", &[7, 3]),
            "7 days 3 hours"
        );
        assert_eq!(fill_placeholders("%d/%d", &[5]), "5/%d");
        assert_eq!(fill_placeholders("no fields", &[1]), "no fields");
        assert_eq!(fill_placeholders("%d", &[]), "%d");
    }

    /// textdata rows store their line breaks as the two characters `\` `n`.
    /// Unlike the resinfo corpus, which unescapes while parsing, nothing
    /// unescapes them on the way in, so the sentence renders as one run-on
    /// line unless the caller does it.
    #[test]
    fn a_literal_backslash_n_becomes_a_real_newline() {
        let shown = unescape_newlines("first\\nsecond");
        assert_eq!(shown.lines().count(), 2);
        assert!(!shown.contains("\\n"), "no escapes may survive");
    }

    /// #645, ownership half: character creation lives *inside* the intro scene.
    /// The state graph is what makes creation share the terrain,
    /// cinematic camera and agent connection — promoting
    /// `CharacterCreate` to its own `SceneState` would tear all three down on
    /// entry. Pinned here so the promotion cannot happen silently; the
    /// rationale and its citations sit on the variant itself.
    #[test]
    fn character_create_is_a_sub_state_of_the_intro_scene() {
        let mut app = App::new();
        app.add_plugins(bevy::state::app::StatesPlugin)
            .init_state::<SceneState>()
            .add_sub_state::<IntroV2State>();

        // outside the intro scene the whole create sub-flow does not exist
        app.update();
        assert!(app.world().get_resource::<State<IntroV2State>>().is_none());

        app.world_mut()
            .resource_mut::<NextState<SceneState>>()
            .set(SceneState::IntroV2);
        app.update();
        assert!(app.world().get_resource::<State<IntroV2State>>().is_some());

        // ... and CharacterCreate is reachable without leaving SceneState::IntroV2
        app.world_mut()
            .resource_mut::<NextState<IntroV2State>>()
            .set(IntroV2State::CharacterCreate);
        app.update();
        assert_eq!(
            *app.world().resource::<State<IntroV2State>>().get(),
            IntroV2State::CharacterCreate
        );
        assert_eq!(
            *app.world().resource::<State<SceneState>>().get(),
            SceneState::IntroV2
        );

        // leaving the intro scene removes creation with it
        app.world_mut()
            .resource_mut::<NextState<SceneState>>()
            .set(SceneState::Loading);
        app.update();
        assert!(app.world().get_resource::<State<IntroV2State>>().is_none());
    }
}
