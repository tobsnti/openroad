//! Headless smoke test: every HUD window opens and closes without a panic.
//!
//! `make ci` starts the app headless, but without game data and without a
//! login, so no HUD window opens there and two crash classes reach a player
//! unseen: a system taking a resource nobody registered (Bevy's parameter
//! validation panics the schedule) and a spawn whose bundle carries one
//! component twice (H-6, "Bundle … has duplicate components"). Both fire only
//! when the systems really run. So this builds the real [`HudPlugin`] on
//! `MinimalPlugins` — no window, no renderer, no PK2 — beside what the game
//! registers outside the HUD before any data arrives, enters `GameWorld`, and
//! opens each window the way the game does: mostly through the `open` flag its
//! own toggle flips.
//!
//! Everything [`hud_app`] adds must be something the game always has. A window
//! that needs more than that is the finding, not a gap in this fixture.

use std::io::Read;
use std::net::TcpStream;

use bevy::camera::{NormalizedRenderTarget, RenderTarget};
use bevy::ecs::entity::EntityHashMap;
use bevy::ecs::error::{BevyError, ErrorContext, FallbackErrorHandler, Severity};
use bevy::ecs::observer::ObservedBy;
use bevy::ecs::system::RunSystemOnce;
use bevy::input::keyboard::{Key, KeyboardInput, NativeKey};
use bevy::input::mouse::MouseButtonInput;
use bevy::input::{ButtonState, InputPlugin};
use bevy::input_focus::InputFocus;
use bevy::picking::backend::HitData;
use bevy::picking::events::Pointer;
use bevy::picking::hover::{update_is_hovered, HoverMap};
use bevy::picking::pointer::{Location, PointerId, PointerLocation};
use bevy::prelude::*;
use bevy::scene::ScenePlugin;
use bevy::state::app::StatesPlugin;
use bevy::text::EditableText;
use bevy::ui::{RelativeCursorPosition, UiGlobalTransform, VisualBox};
use bevy::ui_widgets::{Activate, Button, ButtonPlugin, TextInput};
use bevy::window::PrimaryWindow;
use packets::agent::character_data::{InventoryItem, ItemTypeData};
use packets::agent::ingame::GameReset;
use packets::agent::quest::{QuestGatheringBegin, TalkMenu};
use sro_ui::bind::WindowSpec;
use sro_ui::windows::{WindowLook, WindowRoot};

use super::academy::AcademyWindowState;
use super::action::{ActionOrder, ACTION_COMMAND_FREE_PVP};
use super::alchemy::{grant::GrantWindow, model::AlchemyState};
use super::buff_viewer::fill_viewers;
use super::community::letter_sub::LetterSubRoot;
use super::community::model::{CommunityPage, CommunityState, LetterSubWindow, Receivers};
use super::community::notice_write::{GuildNoticeWrite, GuildNoticeWriteRoot, NoticeOf};
use super::consignment::model::Consignment;
use super::context_menu::{ContextMenuOwner, ContextMenuRoot};
use super::cos::unsummon_confirm::CosUnsummonConfirm;
use super::exchange::model::{ExchangeSession, ExchangeState};
use super::exchange::ui::ExchangeWindowRoot;
use super::focus::{HudDialog, HudWindow};
use super::free_pvp::FreePvpState;
use super::game_window::ChromeDragTarget;
use super::guild_storage::model::{GuildStorageSession, GuildStorageState};
use super::inventory::drop_item::{DropConfirm, DropPrompt};
use super::inventory::model::InventoryState;
use super::inventory::ui::InventoryRoot;
use super::minimap::{spawn_minimap, MinimapState};
use super::npc_dialog::model::{DialogPage, NpcDialogState};
use super::party_matching::dialogs::MatchDialogRoot;
use super::party_matching::model::{MatchDialog, PartyMatchState};
use super::pet_mini_info::spawn_pet_mini_info;
use super::petition::{PendingPetition, Question};
use super::player_mini_info::{spawn_mini_info, PlayerVitals};
use super::quest_reward::QuestRewardState;
use super::quest_reward_confirm::QuestRewardConfirmState;
use super::scale::{hud_scale, text_px};
use super::stall::model::{StallState, StallTradingState};
use super::stall::owner::OpenStallCommand;
use super::stall::stock::{StockModal, StockTarget};
use super::stall::wording::StallWording;
use super::stall_network::model::{StallNetwork, ToggleStallNetwork};
use super::storage::model::{StorageSession, StorageState};
use super::store::model::{RepairConfirm, RepairOp, RepairPrompt, StoreSession, StoreState};
use super::store::ui::RepairConfirmRoot;
use super::system_message::model::{SystemMessageLog, SYSTEM_MESSAGE_HISTORY_CAP};
use super::system_message::ui::{Chrome, LayoutPending, Lines, SystemMessageWindow};
use super::target_window::{bind_target_effects, wire_target_window, TargetWindow, TwRarityRow};
use super::toast::{ShowToast, Toast, ToastKind};
use super::underbar::model::{PlayerProgress, QuickSlots};
use super::underbar::ui::spawn_underbar;
use super::HudPlugin;
use crate::assets::bms::BmsAsset;
use crate::assets::bsr::resource::SroResource;
use crate::assets::dof::DofAsset;
use crate::assets::nvm::NvmAsset;
use crate::assets::resinfo::interface_text::{font_index_px, InterfaceText, InterfaceTextAsset};
use crate::assets::twodt::TwoDtAsset;
use crate::assets::FontAssets;
use crate::core::chat::ChatCommandUsed;
use crate::core::hands::hands_are_free;
use crate::features::FeaturePlugins;
use crate::net::connection::{AgentConnection, SilkroadConnection};
use crate::plugins::camera::CameraRig;
use crate::plugins::combat::action_slot::{ActionRefused, ActionSlot};
use crate::plugins::combat::{AttackOrder, DamagePopup, LocalAttackLanded, PickupOrder};
use crate::plugins::config::ClientConfig;
use crate::plugins::cos::{pet::PetCommand, ActiveCosList, CosCommand, CosStatus, RiderState};
use crate::plugins::cursor::interactions::entity_select::{HoveredEntity, SelectedEntity};
use crate::plugins::cursor::interactions::npcs::TalkStarted;
use crate::plugins::cursor::pointer_over_ui;
use crate::plugins::error_text::{refusals_told, Refusal};
use crate::plugins::gm::GmState;
use crate::plugins::nav::ring::Ring;
use crate::plugins::net::entities::{NetworkId, RemoteEntity};
use crate::plugins::net::inventory::Inventory;
use crate::plugins::net::plugin::NetworkCorePlugin;
use crate::plugins::player::{Player, PlayerCommands, PlayerMoveOrder};
use crate::plugins::settings::options::GameOptions;
use crate::plugins::skills::book::{SkillBook, SkillGroupIndex};
use crate::plugins::skills::cast::{CastRequest, SkillCooldowns};
use crate::plugins::skills::status::{ActiveBuffs, BuffInstance};
use crate::plugins::skills::EquippedWeapon;
use crate::plugins::textdata::{Tables, TextdataPlugin};
use crate::plugins::ui_v2::choice_confirm::{ChoiceConfirmState, ChoiceConfirmed};
use crate::plugins::world_origin::WorldOrigin;
use crate::scenes::SceneState;

/// Panics with the failing system named and the inner panic attached. Bevy's
/// own handler resumes a system's panic as it came, which names no system (a
/// spawn whose commands panic, H-6, stays anonymous) and, from a worker thread,
/// prints where the test harness does not capture it. Below `Panic` the game
/// only logs; staying quiet there also keeps these tests out of `game_scene`'s
/// capture of the `log` crate.
pub(crate) fn panic_naming_the_system(mut error: BevyError, ctx: ErrorContext) {
    if error.severity() != Severity::Panic {
        return;
    }
    let inner = error.take_payload().and_then(|payload| {
        payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|text| text.to_string()))
    });
    panic!("{ctx}: {error}{}", inner.unwrap_or_default());
}

/// An app that lays its UI out, on a screen of `size` pixels, with the camera of
/// that screen. [`hud_app`] runs the HUD's systems but has no layout.
pub(crate) fn layout_app(size: UVec2) -> (App, Entity) {
    use bevy::camera::{ComputedCameraValues, RenderTargetInfo, Viewport};

    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        bevy::image::ImagePlugin::default(),
        bevy::transform::TransformPlugin,
        bevy::camera::visibility::VisibilityPlugin,
        bevy::text::TextPlugin,
        bevy::window::WindowPlugin {
            primary_window: None,
            exit_condition: bevy::window::ExitCondition::DontExit,
            ..default()
        },
        InputPlugin,
        bevy::picking::DefaultPickingPlugins,
        bevy::ui::UiPlugin,
    ))
    .init_asset::<bevy::image::TextureAtlasLayout>()
    .init_asset::<Mesh>()
    .init_asset::<bevy::mesh::skinning::SkinnedMeshInverseBindposes>();
    let camera = app
        .world_mut()
        .spawn((
            Camera2d,
            Camera {
                computed: ComputedCameraValues {
                    target_info: Some(RenderTargetInfo {
                        physical_size: size,
                        scale_factor: 1.0,
                    }),
                    ..default()
                },
                viewport: Some(Viewport {
                    physical_size: size,
                    ..default()
                }),
                ..default()
            },
        ))
        .id();
    (app, camera)
}

/// One frame with `key_code` going down or up, as the window reports it.
pub(super) fn key(app: &mut App, key_code: KeyCode, state: ButtonState) {
    app.world_mut().write_message(KeyboardInput {
        key_code,
        logical_key: Key::Unidentified(NativeKey::Unidentified),
        state,
        text: None,
        repeat: false,
        window: Entity::PLACEHOLDER,
    });
    app.update();
}

/// The HUD as the game runs it, one frame into `GameWorld`.
pub(crate) fn hud_app() -> App {
    let mut config = ClientConfig::from_file(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../config.example")
            .to_str()
            .expect("the example path is utf-8"),
    )
    .expect("config.example.yaml matches ClientConfig");
    // `hud::scale`'s test asserts on the process-global HUD scale. An invalid
    // value is refused by `set_hud_scale`, so these tests never write it.
    config.hud.hud_scale = 0.0;
    // a test writes no files
    config.network_settings.packet_dump = false;

    let mut app = App::new();
    // the DefaultPlugins members the HUD reaches, minus window and renderer
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        StatesPlugin,
        InputPlugin,
        ScenePlugin,
    ));
    app.insert_resource(FallbackErrorHandler(panic_naming_the_system))
        // RenderPlugin, ImagePlugin, MeshPlugin, TextPlugin and SroAssetStructsPlugin
        .init_asset::<bevy::shader::Shader>()
        .init_asset::<Image>()
        .init_asset::<Mesh>()
        .init_asset::<Font>()
        // AudioPlugin
        .init_asset::<AudioSource>()
        .init_asset::<TwoDtAsset>()
        .init_asset::<DofAsset>()
        .init_asset::<SroResource>()
        .init_asset::<InterfaceTextAsset>()
        // what the ray to the ground looks at
        .init_asset::<BmsAsset>()
        .init_asset::<NvmAsset>()
        // InputDispatchPlugin
        .init_resource::<InputFocus>()
        // PickingPlugin
        .init_resource::<HoverMap>()
        // UiPlugin: `hud::window_positions` measures the screen in UI pixels
        .init_resource::<bevy::ui::UiScale>()
        // main.rs inserts the config before any plugin is built
        .insert_resource(config)
        // SceneManagerPlugin; the fonts are its `Loading` collection
        .init_state::<SceneState>()
        .init_resource::<WorldOrigin>()
        .insert_resource(FontAssets {
            one: default(),
            two: default(),
            three: default(),
            nine: default(),
        })
        // SettingsPlugin, CursorPlugin, GmPlugin
        .init_resource::<GameOptions>()
        .init_resource::<HoveredEntity>()
        .init_resource::<SelectedEntity>()
        .init_resource::<GmState>()
        .add_message::<TalkStarted>()
        .add_message::<ChatCommandUsed>()
        // CameraPlugin
        .init_resource::<CameraRig>()
        // SkillsPlugin and CombatPlugin
        .init_resource::<SkillBook>()
        .init_resource::<SkillGroupIndex>()
        .init_resource::<EquippedWeapon>()
        .init_resource::<SkillCooldowns>()
        .add_message::<CastRequest>()
        .add_message::<AttackOrder>()
        .add_message::<PickupOrder>()
        .init_resource::<ActionSlot>()
        .add_message::<ActionRefused>()
        .add_message::<DamagePopup>()
        .add_message::<LocalAttackLanded>()
        // PlayerPlugin and NavPlugin
        .init_resource::<PlayerCommands>()
        .init_resource::<Ring>()
        .add_message::<PlayerMoveOrder>()
        // cos::CosPlugin
        .init_resource::<ActiveCosList>()
        .init_resource::<RiderState>()
        .add_message::<CosCommand>()
        .add_message::<PetCommand>()
        // UiV2Plugin
        .add_plugins(ButtonPlugin)
        .init_resource::<ChoiceConfirmState>()
        .add_message::<ChoiceConfirmed>()
        // Both run headless already (the netcheck harness and the tables'
        // empty defaults), so they come in whole rather than copied out.
        .add_plugins((NetworkCorePlugin, TextdataPlugin, HudPlugin))
        // the features, whose state the HUD's windows show
        .add_plugins(FeaturePlugins);
    // CameraPlugin's persistent UI camera, which every window attaches to
    app.world_mut().spawn(Camera2d);
    app.world_mut()
        .resource_mut::<NextState<SceneState>>()
        .set(SceneState::GameWorld);
    app.update();
    assert!(
        !shown_roots(&mut app).is_empty(),
        "entering GameWorld spawned no HUD at all"
    );
    app
}

/// Put a tree in the place of the player's own `file`, which a window has asked for. Its
/// controls have a name and an `ID` and no more.
pub(crate) fn plant_tree(app: &mut App, file: &str, controls: &[(&str, i32)]) {
    let controls = controls.iter().map(|(name, id)| {
        format!("{name}:CIFStatic\n{{\nID=INTEGER,\"{id}\"\nRect=RECT,\"0,0,9,9\"\n}}\n")
    });
    let controls: String = controls.collect();
    let text = format!("Section = Create,\"0\",\"0\"\n{{\n{controls}}}");
    let text = InterfaceText::from(text.lines().map(str::to_string).collect::<Vec<_>>());
    let handle = app
        .world()
        .resource::<AssetServer>()
        .get_handle::<InterfaceTextAsset>(format!("media://resinfo/{file}"))
        .expect("the window asks for its file");
    app.world_mut()
        .resource_mut::<Assets<InterfaceTextAsset>>()
        .insert(&handle, text.into())
        .expect("the handle is alive");
}

/// A click of the left button on `entity`.
pub(crate) fn click(app: &mut App, entity: Entity) {
    click_with(app, entity, PointerButton::Primary);
}

/// A click of `button` on `entity`, as picking reports it: a frame with the button
/// down, then one with the click.
pub(crate) fn click_with(app: &mut App, entity: Entity, button: PointerButton) {
    use bevy::camera::NormalizedRenderTarget;
    use bevy::picking::events::{Pointer, PointerClick, PointerPress};
    use bevy::picking::pointer::Location;

    let somewhere = Location {
        target: NormalizedRenderTarget::None {
            width: 1,
            height: 1,
        },
        position: Vec2::ZERO,
    };
    let pointer = Pointer::new(PointerId::Mouse, somewhere);
    let hit = HitData::new(entity, 0.0, None, None);
    app.world_mut().trigger(PointerPress {
        entity,
        pointer: pointer.clone(),
        button,
        hit: hit.clone(),
        count: 1,
    });
    app.update();
    app.world_mut().trigger(PointerClick {
        entity,
        pointer,
        button,
        hit,
        duration: std::time::Duration::ZERO,
        count: 1,
    });
    app.update();
}

/// The bodies of the `opcode` frames that have reached the server since the last
/// look. The app sends a packet with the frame it was queued in, so a test that has
/// run a frame finds it at the other end.
pub(crate) fn reached(server: &mut TcpStream, opcode: u16) -> Vec<Vec<u8>> {
    let wait = std::time::Duration::from_millis(50);
    server.set_read_timeout(Some(wait)).expect("a timeout");
    let mut wire = Vec::new();
    // The timeout ends it: the connection stays open.
    let _ = server.read_to_end(&mut wire);
    let mut bodies = Vec::new();
    let mut rest = wire.as_slice();
    // size, opcode, count, crc, body
    while let [low, high, code_low, code_high, _, _, tail @ ..] = rest {
        let size = u16::from_le_bytes([*low, *high]);
        let (body, tail) = tail.split_at(usize::from(size));
        if u16::from_le_bytes([*code_low, *code_high]) == opcode {
            bodies.push(body.to_vec());
        }
        rest = tail;
    }
    bodies
}

/// An app that runs bevy's text fields: what [`type_text`] types goes into the one
/// with the focus.
///
/// The plugin list is the minimum that makes bevy's own text-input observers
/// runnable headless: Bevy fails parameter validation rather than skipping a
/// system, so every `Res` and message they take has to be here.
pub(crate) fn typing_app() -> App {
    use bevy::app::TaskPoolPlugin;
    use bevy::clipboard::ClipboardPlugin;
    use bevy::input_focus::{InputDispatchPlugin, InputFocusVisible};
    use bevy::picking::events::{PointerRelease, PointerState};
    use bevy::text::{apply_text_edits, FontCx, LayoutCx};
    use bevy::time::TimePlugin;
    use bevy::ui::UiScale;
    use bevy::ui_widgets::TextInputPlugin;
    use bevy::window::Ime;

    let mut app = App::new();
    app.add_plugins((
        TaskPoolPlugin::default(),
        TimePlugin,
        AssetPlugin::default(),
        ScenePlugin,
        InputPlugin,
        InputDispatchPlugin,
        ClipboardPlugin,
        TextInputPlugin,
    ))
    .add_message::<Ime>()
    .add_message::<PointerRelease>()
    .init_resource::<InputFocus>()
    .init_resource::<InputFocusVisible>()
    .init_resource::<PointerState>()
    .init_resource::<UiScale>()
    .init_resource::<FontCx>()
    .init_resource::<LayoutCx>()
    .add_systems(PostUpdate, apply_text_edits);
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    app
}

/// `text` typed on the keyboard, a key a frame.
pub(crate) fn type_text(app: &mut App, text: &str) {
    use bevy::input::keyboard::NativeKeyCode;

    for typed in text.chars().map(String::from) {
        let (key_code, logical_key) = match typed.as_str() {
            "\n" => (KeyCode::Enter, Key::Enter),
            typed => (
                KeyCode::Unidentified(NativeKeyCode::Unidentified),
                Key::Character(typed.into()),
            ),
        };
        for state in [ButtonState::Pressed, ButtonState::Released] {
            app.world_mut().write_message(KeyboardInput {
                key_code,
                logical_key: logical_key.clone(),
                state,
                text: Some(typed.as_str().into()),
                repeat: false,
                window: Entity::PLACEHOLDER,
            });
        }
        app.update();
    }
}

/// UI roots that are laid out, what a player sees as open surfaces: the name and
/// the layer of each.
fn shown_roots(app: &mut App) -> Vec<(String, i32)> {
    let mut roots = app
        .world_mut()
        .query_filtered::<(&Node, Option<&Name>, Option<&GlobalZIndex>), Without<ChildOf>>();
    roots
        .iter(app.world())
        .filter(|(node, ..)| node.display != Display::None)
        .map(|(_, name, layer)| {
            (
                name.map_or(String::new(), |name| name.to_string()),
                layer.map_or(0, |layer| layer.0),
            )
        })
        .collect()
}

/// What stands on the screen all the time. The chat window does too, but it is
/// built from the player's data, which a test does not have. The target window is
/// on the same layer, but only while something is selected.
const STANDING: [&str; 3] = ["Minimap", "Player Mini Info", "Underbar"];

/// What a player uses in vain: what waits for a press and is no [`Button`], which
/// alone reports one, and a field that is no [`TextInput`], which alone takes a
/// key. The window each is in, and what it is.
fn deaf(app: &mut App) -> Vec<(String, String)> {
    let mut waiting = app
        .world_mut()
        .query_filtered::<(Entity, &ObservedBy), Without<Button>>();
    let mut fields = app
        .world_mut()
        .query_filtered::<Entity, (With<EditableText>, Without<TextInput>)>();
    let world = app.world();
    let press = world.event_key::<Activate>();
    let waits = |observer: &Entity| {
        let observer = world.get::<Observer>(*observer);
        let watched = observer.map_or(&[][..], |observer| observer.descriptor().event_keys());
        press.is_some_and(|press| watched.contains(&press))
    };
    let waiting = waiting.iter(world);
    let waiting = waiting.filter(|(_, observers)| observers.get().iter().any(waits));
    let waiting = waiting.map(|(entity, _)| {
        let picture = world.get::<ImageNode>(entity);
        let picture = picture.and_then(|picture| picture.image.path());
        (entity, picture.map(ToString::to_string).unwrap_or_default())
    });
    let fields = fields.iter(world);
    let fields = fields.map(|entity| (entity, "a text field".to_string()));
    let deaf = waiting.chain(fields);
    deaf.map(|(entity, what)| {
        let ways_up = std::iter::successors(Some(entity), |at| {
            world.get::<ChildOf>(*at).map(ChildOf::parent)
        });
        let window = ways_up.last().and_then(|root| world.get::<Name>(root));
        (window.map(Name::to_string).unwrap_or_default(), what)
    })
    .collect()
}

/// Whether the ground of a box is stretched. Its art has a pattern, and the
/// original repeats it.
fn stretches_a_ground(app: &mut App) -> bool {
    let mut pictures = app.world_mut().query::<&ImageNode>();
    pictures.iter(app.world()).any(|picture| {
        let art = picture.image.path().map(|art| art.path());
        art.is_some_and(|art| art.ends_with("com_bg_tile_b.ddj"))
            && matches!(picture.image_mode, NodeImageMode::Stretch)
    })
}

/// The picture that the padding of its own node pushes in, if there is one. The padding is meant for
/// what the node holds.
pub(crate) fn squeezed_picture(app: &mut App) -> Option<String> {
    let mut pictures = app.world_mut().query::<(&Node, &ImageNode)>();
    let (_, squeezed) = pictures.iter(app.world()).find(|(node, picture)| {
        node.padding != UiRect::ZERO && picture.visual_box != VisualBox::BorderBox
    })?;
    let path = squeezed.image.path();
    Some(path.map(ToString::to_string).unwrap_or_default())
}

/// The words under `roots` that a player cannot read or that do not stand where they were put. The
/// original writes in 12 and in 11, never smaller. And a line that may not break is as wide as its
/// words, so there is no right or middle of it: its box has to place it.
fn misset_words(app: &mut App, roots: &[(String, i32)]) -> Vec<String> {
    let smallest = text_px(font_index_px(1), hud_scale());
    let mut words = app
        .world_mut()
        .query::<(Entity, &Text, &TextFont, &TextLayout)>();
    let world = app.world();
    let misset = words.iter(world).filter(|(entity, _, font, layout)| {
        let small = matches!(font.font_size, FontSize::Px(size) if size < smallest);
        let adrift = layout.linebreak == LineBreak::NoWrap && layout.justify != Justify::Left;
        let ways_up = std::iter::successors(Some(*entity), |at| {
            world.get::<ChildOf>(*at).map(ChildOf::parent)
        });
        let root = ways_up.last().and_then(|root| world.get::<Name>(root));
        let root = root.map(Name::as_str);
        (small || adrift) && roots.iter().any(|(name, _)| Some(name.as_str()) == root)
    });
    misset.map(|(_, words, ..)| words.0.clone()).collect()
}

/// Open a window, give it three frames, close it, give it one more. It must
/// show something while open, or the test opened nothing. All it shows must lie
/// over what stands on the screen all the time, or that takes its clicks. And
/// nothing in it may be [`deaf`], [push a picture in](squeezed_picture) or
/// [stretch its ground](stretches_a_ground). A question that Enter answers is one
/// Escape takes back, or the key closes the window behind it.
fn open_and_close(window: &str, set_open: impl Fn(&mut World, bool)) {
    let mut app = hud_app();
    app.update();
    let before = shown_roots(&mut app);
    set_open(app.world_mut(), true);
    for _ in 0..3 {
        app.update();
    }
    let mut opened = shown_roots(&mut app);
    opened.retain(|(name, _)| !before.iter().any(|(there, _)| there == name));
    assert!(!opened.is_empty(), "opening `{window}` showed nothing");
    for standing in STANDING {
        let (_, under) = before
            .iter()
            .find(|(name, _)| name == standing)
            .unwrap_or_else(|| panic!("`{standing}` does not stand on the screen"));
        for (name, layer) in &opened {
            assert!(
                layer > under,
                "`{name}` of `{window}` opens under `{standing}`"
            );
        }
    }
    let deaf = deaf(&mut app);
    assert!(deaf.is_empty(), "`{window}` is deaf there: {deaf:?}");
    assert!(
        !stretches_a_ground(&mut app),
        "`{window}` stretches the ground of a box"
    );
    assert_eq!(squeezed_picture(&mut app), None, "`{window}` pushes it in");
    let mut questions = app
        .world_mut()
        .query_filtered::<(), (With<HudDialog>, Without<HudWindow>)>();
    assert_eq!(
        questions.iter(app.world()).count(),
        0,
        "Escape does not take back the question of `{window}`"
    );
    let misset = misset_words(&mut app, &opened);
    assert!(
        misset.is_empty(),
        "`{window}` has these words too small, or on one line and not to the left: {misset:?}"
    );
    set_open(app.world_mut(), false);
    app.update();
}

/// The same for a box that belongs to a window and only opens over it.
fn open_and_close_over<Root: Component>(window: &str, set_open: impl Fn(&mut World, bool)) {
    open_and_close(window, |world, open| {
        let boxes = world.query::<&Root>().iter(world).count();
        assert_eq!(
            boxes,
            usize::from(!open),
            "`{window}` stands from open to close"
        );
        set_open(world, open);
    });
}

/// One test per window, named after it, opened through its state's `open`.
macro_rules! open_flag {
    ($($window:ident: $state:ty,)*) => {$(
        #[test]
        fn $window() {
            open_and_close(stringify!($window), |world, open| {
                world.resource_mut::<$state>().open = open;
            });
        }
    )*};
}

// Not here, though they carry `open` too: the enchant box, the stall network and
// the world map draw only from PK2 data (their `.2dt`, `worldmap_mapinfo`). The boxes
// of `message_box.rs` do too (`ifmessagebox.txt`) and have tests of their own.
open_flag! {
    academy: super::academy::AcademyWindowState,
    action: super::action::ActionWindowState,
    alchemy: super::alchemy::model::AlchemyState,
    auto_potion: super::autopotion::model::AutoPotionState,
    character_info: super::character_info::model::CharacterInfoState,
    collection: super::collection::CollectionWindowState,
    community: super::community::model::CommunityState,
    cos: super::cos::model::CosWindowState,
    game_guide: super::game_guide::GameGuideWindowState,
    inventory: super::inventory::model::InventoryState,
    item_mall: super::item_mall::ItemMallState,
    party: super::party::model::PartyWindowState,
    party_matching: super::party_matching::model::PartyMatchState,
    quest: super::quest::model::QuestWindowState,
    skill_window: super::skill_window::model::SkillWindowState,
    stall: super::stall::model::StallState,
}

/// One's own stall has buttons that a visitor's does not.
#[test]
fn own_stall() {
    open_and_close("own_stall", |world, open| {
        *world.resource_mut::<StallState>() = StallState {
            open,
            owner: true,
            trading: StallTradingState::Modifying,
            ..default()
        };
    });
}

/// The unsummon confirm asks the yes/no box, which reads its rects from the
/// player's resinfo. There is no PK2 here, so opening it takes the error path:
/// no panic, no box, and the request still standing — the box was asked for and
/// refused to invent one.
#[test]
fn cos_unsummon_confirm_without_its_resinfo() {
    let mut app = hud_app();
    let world = app.world_mut();
    world.resource_mut::<ActiveCosList>().0.push(CosStatus {
        unique_id: 7,
        ref_id: 1,
        kind: packets::agent::pet::CosKind::Transport,
        name: None,
        hp: 1,
        hp_max: 1,
        local_only: true,
    });
    world.resource_mut::<CosUnsummonConfirm>().pending = Some(7);
    for _ in 0..3 {
        app.update();
    }
    let world = app.world_mut();
    let yes = super::message_box::testing::control(world, super::yes_no::testing::YES);
    assert_eq!(yes, None, "drawn without its resinfo");
    assert_eq!(world.resource::<CosUnsummonConfirm>().pending, Some(7));
}

/// The reward picker opens on a quest id, as 0x3514 opens it. Any id: the tables
/// are empty. Without PK2 it is the shell alone.
#[test]
fn quest_reward() {
    open_and_close("quest_reward", |world, open| {
        world.resource_mut::<QuestRewardState>().quest = open.then_some(1);
    });
}

/// The confirm box belongs to the picker and only opens over it.
#[test]
fn quest_reward_confirm() {
    open_and_close("quest_reward_confirm", |world, open| {
        world.resource_mut::<QuestRewardState>().quest = open.then_some(1);
        world.resource_mut::<QuestRewardConfirmState>().open = open;
    });
}

#[test]
fn guild_notice() {
    open_and_close_over::<GuildNoticeWriteRoot>("guild_notice", |world, open| {
        world.resource_mut::<CommunityState>().open = open;
        world.resource_mut::<GuildNoticeWrite>().0 = open.then_some(NoticeOf::Guild);
    });
}

#[test]
fn academy_notice() {
    open_and_close_over::<GuildNoticeWriteRoot>("academy_notice", |world, open| {
        world.resource_mut::<AcademyWindowState>().open = open;
        world.resource_mut::<GuildNoticeWrite>().0 = open.then_some(NoticeOf::Academy);
    });
}

#[test]
fn letter() {
    open_and_close_over::<LetterSubRoot>("letter", |world, open| {
        let mut community = world.resource_mut::<CommunityState>();
        community.open = open;
        community.page = CommunityPage::Letter;
        community.letter_sub = if open {
            LetterSubWindow::Write {
                to: Receivers::One(String::new()),
                text: String::new(),
            }
        } else {
            LetterSubWindow::None
        };
    });
}

/// The form a party is advertised with.
#[test]
fn party_form() {
    open_and_close_over::<MatchDialogRoot>("party_form", |world, open| {
        let mut board = world.resource_mut::<PartyMatchState>();
        board.open = open;
        board.dialog = if open {
            MatchDialog::Register { editing: None }
        } else {
            MatchDialog::None
        };
    });
}

/// A question about what the player wishes to do.
#[test]
fn petition() {
    open_and_close("petition", |world, open| {
        world.resource_mut::<PendingPetition>().0 = open.then_some(Question::DeleteLetter);
    });
}

/// Whether an item goes to the ground, where anyone may take it.
#[test]
fn drop_confirm() {
    open_and_close("drop_confirm", |world, open| {
        world.resource_mut::<DropConfirm>().prompt = open.then(|| DropPrompt {
            slot: 13,
            name: String::new(),
        });
    });
}

/// Whether to pay for the repair of all that is worn. It takes an open shop, and
/// a shop takes a talk.
#[test]
fn repair_confirm() {
    open_and_close_over::<RepairConfirmRoot>("repair_confirm", |world, open| {
        if !open {
            world.resource_mut::<RepairConfirm>().prompt = None;
            return;
        }
        let npc = world.spawn(NetworkId(7)).id();
        world.insert_resource(SelectedEntity(Some(npc)));
        world.insert_resource(NpcDialogState::Open {
            npc,
            page: DialogPage::Options,
            offers: Vec::new(),
        });
        world.resource_mut::<StoreState>().session = Some(StoreSession {
            npc,
            npc_id: 7,
            title: String::new(),
            layout: default(),
            tab: 0,
            page: 0,
        });
        world.resource_mut::<RepairConfirm>().prompt = Some(RepairPrompt {
            op: RepairOp::All,
            message: String::new(),
            cost: 1,
        });
    });
}

/// A right-click that did not drag opens the target menu on a selected player
/// and first closes whatever popup was open. Over the UI it does neither: the
/// click belongs to the window under it, as a potion's right-click in the
/// inventory does, or a party slot's, which opens the party's own menu (K32).
/// So every case starts with the quick-party board's menu open, as the press
/// on its slot opens it.
#[test]
fn a_right_click_on_the_ui_leaves_the_popups_to_the_ui() {
    for (over_ui, selected, want) in [
        (true, false, (1, ContextMenuOwner::QuickParty)),
        (true, true, (1, ContextMenuOwner::QuickParty)),
        (false, true, (1, ContextMenuOwner::Target)),
    ] {
        let mut app = hud_app();
        let world = app.world_mut();
        world.spawn(ContextMenuRoot);
        *world.resource_mut::<ContextMenuOwner>() = ContextMenuOwner::QuickParty;
        if selected {
            let player = world.spawn(RemoteEntity::Player).id();
            world.resource_mut::<SelectedEntity>().0 = Some(player);
        }
        let mut window = Window::default();
        window.set_cursor_position(Some(Vec2::new(400.0, 300.0)));
        let window = world.spawn((window, PrimaryWindow)).id();
        if over_ui {
            let node = world.spawn(Node::default()).id();
            let mut hits = EntityHashMap::default();
            hits.insert(node, HitData::new(window, 0.0, None, None));
            world
                .resource_mut::<HoverMap>()
                .insert(PointerId::Mouse, hits);
        }
        for state in [ButtonState::Pressed, ButtonState::Released] {
            app.world_mut().write_message(MouseButtonInput {
                button: MouseButton::Right,
                state,
                window,
            });
            app.update();
        }
        let mut roots = app.world_mut().query::<&ContextMenuRoot>();
        let open = roots.iter(app.world()).count();
        assert_eq!(
            (open, *app.world().resource::<ContextMenuOwner>()),
            want,
            "over the UI: {over_ui}, a player selected: {selected}"
        );
    }
}

/// An NPC the player talks to. What is open at it closes with the talk.
fn talk(world: &mut World, page: DialogPage) -> Entity {
    let npc = world.spawn(NetworkId(7)).id();
    world.insert_resource(SelectedEntity(Some(npc)));
    world.insert_resource(NpcDialogState::Open {
        npc,
        page,
        offers: Vec::new(),
    });
    npc
}

fn end_the_talk(world: &mut World) {
    world.resource_mut::<SelectedEntity>().0 = None;
}

type Change = fn(&mut World);

/// What keeps the hands of the player busy: its name, how it begins and how it ends.
const HOLDS: [(&str, Change, Change); 10] = [
    (
        "trade",
        |world| world.resource_mut::<ExchangeState>().session = Some(default()),
        |world| world.resource_mut::<ExchangeState>().session = None,
    ),
    (
        "stall",
        |world| world.resource_mut::<StallState>().open = true,
        |world| world.resource_mut::<StallState>().open = false,
    ),
    (
        "stall network",
        |world| world.resource_mut::<StallNetwork>().open = true,
        |world| world.resource_mut::<StallNetwork>().open = false,
    ),
    (
        "alchemy",
        |world| world.resource_mut::<AlchemyState>().open = true,
        |world| world.resource_mut::<AlchemyState>().open = false,
    ),
    (
        "magic options",
        |world| {
            let npc = talk(world, DialogPage::Options);
            let stay = DespawnOnExit(SceneState::GameWorld);
            world.spawn((GrantWindow::default(), stay, ChildOf(npc)));
        },
        |world| {
            let npc = world.resource::<SelectedEntity>().0.expect("the smith");
            world.despawn(npc);
        },
    ),
    (
        "talk",
        |world| {
            let text = String::new();
            talk(world, DialogPage::Menu(TalkMenu::Confirm { text }));
        },
        end_the_talk,
    ),
    (
        "store",
        |world| {
            let npc = talk(world, DialogPage::Options);
            world.resource_mut::<StoreState>().session = Some(StoreSession {
                npc,
                npc_id: 7,
                title: String::new(),
                layout: default(),
                tab: 0,
                page: 0,
            });
        },
        end_the_talk,
    ),
    (
        "storage",
        |world| {
            let npc = talk(world, DialogPage::Options);
            world.resource_mut::<StorageState>().session = Some(StorageSession {
                npc,
                npc_id: 7,
                title: String::new(),
            });
        },
        end_the_talk,
    ),
    (
        "guild storage",
        |world| {
            let npc = talk(world, DialogPage::Options);
            let session = GuildStorageSession { npc, npc_id: 7 };
            world.resource_mut::<GuildStorageState>().session = Some(session);
        },
        end_the_talk,
    ),
    (
        "consignment",
        |world| {
            let npc = talk(world, DialogPage::Options);
            world.resource_mut::<Consignment>().open(npc);
        },
        end_the_talk,
    ),
];

/// A message that nobody reads goes with the next fixed step. Each frame here is longer than one.
fn hands_app() -> App {
    let frame = std::time::Duration::from_millis(20);
    let mut app = hud_app();
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(frame));
    app
}

/// A few frames on, whether the hands are free.
fn free_after_a_while(app: &mut App) -> bool {
    for _ in 0..3 {
        app.update();
    }
    let free = app.world_mut().run_system_once(hands_are_free);
    free.expect("the condition runs")
}

/// An order of the action window waits for free hands, and is not made up for.
#[test]
fn the_hands_are_busy_from_its_begin_to_its_end() {
    for (what, begin, end) in HOLDS {
        let mut app = hands_app();
        let carried_out = |app: &mut App| {
            app.world_mut()
                .write_message(ActionOrder(ACTION_COMMAND_FREE_PVP));
            let free = free_after_a_while(app);
            (free, app.world().resource::<FreePvpState>().open)
        };
        begin(app.world_mut());
        app.update();
        assert_eq!(carried_out(&mut app), (false, false), "{what}");
        end(app.world_mut());
        assert!(free_after_a_while(&mut app), "{what} holds them on");
        assert_eq!(carried_out(&mut app), (true, true), "{what}");
    }
}

/// Nor does a stall, the stall network or the alchemy window open.
#[test]
fn busy_hands_open_nothing_else() {
    for (what, begin, end) in HOLDS {
        if ["stall network", "alchemy"].contains(&what) {
            // They would close.
            continue;
        }
        let mut app = hands_app();
        let opened = |app: &mut App| {
            app.world_mut().write_message(ToggleStallNetwork);
            key(app, KeyCode::KeyY, ButtonState::Pressed);
            let told = refusals_told(app);
            key(app, KeyCode::KeyY, ButtonState::Released);
            let alchemy = std::mem::take(&mut app.world_mut().resource_mut::<AlchemyState>().open);
            free_after_a_while(app);
            let title = None;
            app.world_mut().write_message(OpenStallCommand { title });
            app.update();
            let asks = app.world().resource::<StallWording>().0.is_some();
            (told, alchemy, asks)
        };
        begin(app.world_mut());
        app.update();
        assert_eq!(opened(&mut app), (Vec::new(), false, false), "{what}");
        end(app.world_mut());
        assert!(free_after_a_while(&mut app), "{what} holds them on");
        // The network opens in a town alone, and says so.
        let not_in_a_town = vec![Refusal::Stall(0x3C49)];
        assert_eq!(opened(&mut app), (not_in_a_town, true, true), "{what}");
    }
}

/// Nobody closes a window whose scene is gone.
#[test]
fn who_leaves_the_world_has_the_hands_free() {
    for (what, begin, _) in HOLDS {
        let mut app = hud_app();
        begin(app.world_mut());
        assert!(!free_after_a_while(&mut app), "{what}");
        let mut next = app.world_mut().resource_mut::<NextState<SceneState>>();
        next.set(SceneState::IntroV2);
        assert!(free_after_a_while(&mut app), "{what} holds them on");
    }
}

/// These end only by a word of the server, which has none for who is taken elsewhere.
#[test]
fn who_is_taken_elsewhere_has_the_hands_free() {
    let gathers: Change = |world| {
        let gathering = QuestGatheringBegin {
            quest: 1,
            seconds: 60,
        };
        world.write_message(gathering);
    };
    let [(_, trades, _), (_, sells, _), ..] = HOLDS;
    for begin in [trades, sells, gathers] {
        let mut app = hud_app();
        begin(app.world_mut());
        assert!(!free_after_a_while(&mut app));
        app.world_mut().write_message(GameReset { region: 0x61A7 });
        assert!(free_after_a_while(&mut app));
    }
}

/// Opcode and body of every frame the HUD sent.
#[derive(Resource, Default)]
struct Sent(Vec<(u16, Vec<u8>)>);

/// An item let go goes to the window under the pointer, or back to the bag if that window
/// does not take it. Only over the world does the game ask to throw it away.
#[test]
fn an_item_let_go_goes_to_what_is_under_the_pointer() {
    for (under, want) in [
        (
            Some("Stall Window"),
            (Some(StockTarget::Inventory(13)), None, None),
        ),
        (Some("Exchange Window"), (None, None, Some(vec![4, 13]))),
        (Some("Minimap"), (None, None, None)),
        (None, (None, Some(13), None)),
    ] {
        let mut app = hud_app();
        // PickingPlugin
        app.add_systems(PreUpdate, update_is_hovered);
        // off the queue before `PostUpdate` writes it to the socket
        app.init_resource::<Sent>().add_systems(
            SpawnScene,
            |connections: Query<&SilkroadConnection>, mut sent: ResMut<Sent>| {
                let queued = connections.iter().flat_map(SilkroadConnection::queued);
                sent.0.extend(queued);
            },
        );
        let (connection, _peer) = SilkroadConnection::loopback();
        let world = app.world_mut();
        world.spawn((connection, AgentConnection));
        world.resource_mut::<ExchangeState>().session = Some(default());
        *world.resource_mut::<StallState>() = StallState {
            open: true,
            owner: true,
            trading: StallTradingState::Modifying,
            ..default()
        };
        world.resource_mut::<InventoryState>().open = true;
        let mut slots = vec![None; 45];
        slots[13] = Some(InventoryItem {
            slot: 13,
            rent: default(),
            ref_id: 42,
            data: ItemTypeData::MagicCube { elixir_count: 1 },
        });
        world.spawn((Player, Inventory { slots, ..default() }));
        let window = world.spawn((Window::default(), PrimaryWindow)).id();
        let left = |state| MouseButtonInput {
            button: MouseButton::Left,
            state,
            window,
        };
        world.write_message(left(ButtonState::Pressed));
        for _ in 0..3 {
            app.update();
        }

        let mut roots = app
            .world_mut()
            .query_filtered::<(Entity, &Name), Without<ChildOf>>();
        let hits: EntityHashMap<HitData> = roots
            .iter(app.world())
            .filter(|(_, name)| Some(name.as_str()) == under)
            .map(|(root, _)| (root, HitData::new(window, 0.0, None, None)))
            .collect();
        assert_eq!(hits.is_empty(), under.is_none(), "no root named {under:?}");
        let world = app.world_mut();
        world
            .resource_mut::<HoverMap>()
            .insert(PointerId::Mouse, hits);
        world.resource_mut::<InventoryState>().drag = Some(13);
        world.write_message(left(ButtonState::Released));
        app.update();

        let world = app.world();
        let price = world.resource::<StockModal>().prompt.as_ref();
        let throw = world.resource::<DropConfirm>().prompt.as_ref();
        let mut sent = world.resource::<Sent>().0.iter();
        let moved = sent.find(|(opcode, _)| *opcode == 0x7034);
        assert_eq!(
            (
                price.map(|asked| asked.target),
                throw.map(|asked| asked.slot),
                moved.map(|(_, body)| body.clone()),
            ),
            want,
            "let go over {under:?}"
        );
        let carried = world.resource::<InventoryState>().drag;
        assert_eq!(carried, None, "still carried over {under:?}");
    }
}

/// The one button of a trade says what it does, and the word to wait comes with our approval.
#[test]
fn a_trade_asks_for_the_approval_before_it_waits() {
    for (own_confirmed, own_approved, caption) in [
        (false, false, "Confirm"),
        (true, false, "Approve"),
        (true, true, "Approve"),
    ] {
        let mut app = hud_app();
        let session = ExchangeSession {
            own_confirmed,
            partner_confirmed: true,
            own_approved,
            ..default()
        };
        app.world_mut().resource_mut::<ExchangeState>().session = Some(session);
        app.update();
        app.update();
        let world = app.world_mut();
        let mut windows = world.query_filtered::<Entity, With<ExchangeWindowRoot>>();
        let window = windows.single(world).expect("the trade");
        let mut children = world.query::<&Children>();
        let parts: Vec<_> = children.query(world).iter_descendants(window).collect();
        let texts = parts.into_iter().filter_map(|part| world.get::<Text>(part));
        let said = Vec::from_iter(texts.map(|text| text.0.as_str()));
        let captions = said.iter().filter(|s| ["Confirm", "Approve"].contains(s));
        assert_eq!(Vec::from_iter(captions), [&caption]);
        let waits = said.contains(&"The other player has yet to agree.");
        assert_eq!(waits, own_approved);
    }
}

/// The bag opens behind the trade window, and its title bar brings it to the front. There it
/// stays when the trade window is built anew.
#[test]
fn a_window_taken_by_its_title_bar_comes_to_the_front() {
    fn place<R: Component>(app: &mut App) -> (Entity, i32) {
        let mut roots = app
            .world_mut()
            .query_filtered::<(Entity, &ZIndex), With<R>>();
        let (root, z) = roots.single(app.world()).expect("one root");
        (root, z.0)
    }
    let mut app = hud_app();
    let world = app.world_mut();
    world.resource_mut::<ExchangeState>().session = Some(default());
    world.resource_mut::<InventoryState>().open = true;
    for _ in 0..3 {
        app.update();
    }
    let (trade, in_front) = place::<ExchangeWindowRoot>(&mut app);
    let (bag, behind) = place::<InventoryRoot>(&mut app);
    assert!(behind < in_front);

    let mut bars = app.world_mut().query::<(Entity, &ChromeDragTarget)>();
    let mut bars = bars.iter(app.world());
    let (entity, _) = bars.find(|(_, bar)| bar.0 == bag).expect("a title bar");
    let somewhere = Location {
        target: NormalizedRenderTarget::None {
            width: 1,
            height: 1,
        },
        position: Vec2::ZERO,
    };
    let world = app.world_mut();
    world.trigger(PointerPress {
        entity,
        pointer: Pointer::new(PointerId::Mouse, somewhere),
        button: PointerButton::Primary,
        hit: HitData::new(entity, 0.0, None, None),
        count: 1,
    });
    world.resource_mut::<ExchangeState>().set_changed();
    app.update();
    let (built_anew, behind) = place::<ExchangeWindowRoot>(&mut app);
    assert_ne!(built_anew, trade);
    assert!(behind < place::<InventoryRoot>(&mut app).1);
}

/// The system messages draw a line of the log once the window's file has loaded and drop the
/// oldest rows with the log. Without the pointer the frame hides, unless the player switched the
/// autohide off.
#[test]
fn a_system_message_is_drawn() {
    let mut app = hud_app();
    // The player's own file is not here. These are its text box and its size button.
    let file = InterfaceText::from(
        r#"Section = Create,"0","0"
{
GDR_SYETEM_MESSAGE_SIZE_BTN:CIFButton
{
DDJ=STRING,"interface\\chattingwnd\\chat_zoom.ddj"
ID=INTEGER,"15"
Rect=RECT,"337,265,0,0"
}
GDR_SYETEM_MESSAGE_TEXTBOX:CIFTextBox
{
ID=INTEGER,"19"
Rect=RECT,"10,15,316,252"
}
}"#
        .lines()
        .map(str::to_string)
        .collect::<Vec<_>>(),
    );
    let handle = app
        .world()
        .resource::<AssetServer>()
        .get_handle::<InterfaceTextAsset>("media://resinfo/ifsystemmessage.txt")
        .expect("the window asks for its file");
    app.world_mut()
        .resource_mut::<Assets<InterfaceTextAsset>>()
        .insert(&handle, file.into())
        .expect("the handle is alive");
    // Without the archive the load has failed already, and the window gave its file up.
    let mut windows = app
        .world_mut()
        .query_filtered::<Entity, With<SystemMessageWindow>>();
    let window = windows.single(app.world()).expect("one window");
    app.world_mut().entity_mut(window).insert(LayoutPending);

    let push = |app: &mut App, text: &str| {
        app.world_mut()
            .resource_mut::<SystemMessageLog>()
            .tell(text);
    };
    push(&mut app, "[250]gold gained.");
    app.update();
    let mut texts = app.world_mut().query::<&Text>();
    assert!(texts
        .iter(app.world())
        .any(|text| text.0 == "[250]gold gained."));

    for _ in 0..SYSTEM_MESSAGE_HISTORY_CAP {
        push(&mut app, "one more");
    }
    app.update();
    let mut columns = app.world_mut().query_filtered::<&Children, With<Lines>>();
    let rows = columns.single(app.world()).expect("one column").len();
    assert_eq!(rows, SYSTEM_MESSAGE_HISTORY_CAP);
    assert!(!texts
        .iter(app.world())
        .any(|text| text.0 == "[250]gold gained."));

    for (cursor_over, autohide, want) in [
        (false, true, Visibility::Hidden),
        (true, true, Visibility::Inherited),
        (false, false, Visibility::Inherited),
    ] {
        app.world_mut()
            .resource_mut::<GameOptions>()
            .gameplay
            .toggles
            .insert(2008, autohide);
        let mut windows = app
            .world_mut()
            .query_filtered::<&mut RelativeCursorPosition, With<SystemMessageWindow>>();
        windows
            .single_mut(app.world_mut())
            .expect("one window")
            .cursor_over = cursor_over;
        app.update();
        let mut chrome = app
            .world_mut()
            .query_filtered::<&Visibility, With<Chrome>>();
        assert_eq!(
            chrome.single(app.world()).expect("the size button"),
            &want,
            "under the pointer: {cursor_over}, autohide: {autohide}"
        );
    }
}

/// A root without art of its own only places its children, and a click between them belongs to the
/// world or to the window under it. With every window closed the roots shown are the surfaces that
/// stand on the screen all the time.
#[test]
fn a_standing_surface_takes_no_click_where_it_draws_nothing() {
    let mut app = hud_app();
    let mut roots = app.world_mut().query_filtered::<(
        NameOrEntity,
        &Node,
        &Visibility,
        &BackgroundColor,
        Option<&Pickable>,
    ), (Without<ChildOf>, Without<ImageNode>)>();
    let catchers: Vec<String> = roots
        .iter(app.world())
        .filter(|(_, node, visibility, background, pickable)| {
            node.display != Display::None
                && **visibility != Visibility::Hidden
                && background.0.is_fully_transparent()
                && pickable.is_none_or(|pickable| pickable.should_block_lower)
        })
        .map(|(name, ..)| name.to_string())
        .collect();
    assert!(catchers.is_empty(), "these take the click: {catchers:?}");
}

/// The other way round, what a standing surface draws is its own: a click on it must not walk the
/// character. The pointer goes to the middle of every picture, also of those shown only at times.
#[test]
fn a_standing_surface_takes_the_click_where_it_draws() {
    let size = UVec2::new(1600, 900);
    let (mut app, camera) = layout_app(size);
    app.add_plugins(ScenePlugin)
        .init_resource::<MinimapState>()
        .init_resource::<PlayerProgress>()
        .init_resource::<PlayerVitals>()
        .init_resource::<QuickSlots>()
        .init_resource::<Tables>()
        .init_resource::<WindowLook>()
        .insert_resource(FontAssets {
            one: default(),
            two: default(),
            three: default(),
            nine: default(),
        })
        .add_observer(wire_target_window)
        .add_systems(Startup, (spawn_mini_info, spawn_minimap, spawn_underbar))
        .add_systems(
            Update,
            (
                spawn_pet_mini_info,
                (bind_target_effects, fill_viewers).chain(),
            ),
        );
    let world = app.world_mut();
    world.entity_mut(camera).insert(RenderTarget::None { size });
    let buff = BuffInstance {
        codename: String::new(),
        timer: Timer::default(),
        loop_effects: Vec::new(),
        icon: Some("media://icon/buff.ddj".to_string()),
        instance_id: None,
        skill_id: None,
        partner: None,
    };
    let target = (RemoteEntity::Monster, ActiveBuffs(vec![buff]));
    let target = world.spawn(target).id();
    world.insert_resource(SelectedEntity(Some(target)));
    // the window itself is built from the player's data, which a test does not have
    let plate = Node {
        position_type: PositionType::Absolute,
        width: px(196),
        height: px(51),
        ..default()
    };
    world.spawn((WindowRoot(TargetWindow::ID), plate));
    app.update();
    app.update();

    // the class of a monster stands only on the taller plate, which the window has not here
    let world = app.world_mut();
    let mut hidden = world.query_filtered::<&mut Visibility, Without<TwRarityRow>>();
    for mut visibility in hidden.iter_mut(world) {
        *visibility = Visibility::Inherited;
    }
    app.update();

    let world = app.world_mut();
    let mut pictures = world.query::<(
        &ImageNode,
        &UiGlobalTransform,
        &ComputedNode,
        &InheritedVisibility,
    )>();
    let places: Vec<(String, Vec2)> = pictures
        .iter(world)
        .filter(|(_, _, node, shown)| shown.get() && node.size() != Vec2::ZERO)
        .map(|(picture, transform, ..)| {
            (format!("{:?}", picture.image.path()), transform.translation)
        })
        .collect();
    let is_buff = |(art, _): &(String, Vec2)| art.contains("buff.ddj");
    assert!(places.iter().any(is_buff), "the buff of the target shows");

    let mut taken = |position: Vec2| {
        let world = app.world_mut();
        let target = NormalizedRenderTarget::None {
            width: size.x,
            height: size.y,
        };
        let mut pointers = world.query::<&mut PointerLocation>();
        *pointers.single_mut(world).expect("one mouse") =
            PointerLocation::new(Location { target, position });
        app.update();
        app.world_mut()
            .run_system_cached(pointer_over_ui)
            .expect("pointer_over_ui failed")
    };
    assert!(!taken(size.as_vec2() / 2.0), "nothing stands in the middle");
    let through: Vec<String> = places
        .into_iter()
        .filter(|(_, place)| !taken(*place))
        .map(|(picture, _)| picture)
        .collect();
    assert!(through.is_empty(), "a click goes through {through:?}");
}

/// A toast takes the place of the one its instance showed before, also within a frame, and leaves
/// the other instances alone.
#[test]
fn a_new_toast_takes_the_place_of_the_one_before() {
    let mut app = hud_app();
    let mut toasts = app.world_mut().query_filtered::<&Text, With<Toast>>();
    let mut shown_after = |messages: &[(ToastKind, &str)]| {
        for &(kind, text) in messages {
            app.world_mut().write_message(ShowToast::new(kind, text));
        }
        app.update();
        let mut shown: Vec<String> = toasts
            .iter(app.world())
            .map(|text| text.0.clone())
            .collect();
        shown.sort_unstable();
        shown
    };

    let (server, refusal) = (ToastKind::Notice, ToastKind::Warning);
    let shown = shown_after(&[
        (server, "a notice"),
        (refusal, "first"),
        (refusal, "second"),
    ]);
    assert_eq!(shown, ["a notice", "second"]);
    assert_eq!(shown_after(&[(refusal, "third")]), ["a notice", "third"]);
}
