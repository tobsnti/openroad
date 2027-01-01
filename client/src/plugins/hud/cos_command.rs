//! The COS command bar: the strip of commands for one summon, which folds away.
//!
//! The one layout about it, `resinfo/ifcoscommand.txt`, has only the tab and its
//! toggle. The original adds the cells in code, since each kind of summon has its
//! own; which ones, in what order, with what art and at what place is all from there
//! [F OpenVSRO, e404152d5: CIFCOSCommand::SetPet, CIFCOSCommand::AddCommandButton,
//! CIFCOSCommand::ArrangeCommandButtons].
//!
//! The bar acts on one summon at a time: [`CosBarSubject`], which the status stack
//! switches.
//!
//! A cell can also be dragged to a quickslot ([`SlotAction::Companion`]). The slot keeps
//! the cell's number and no summon: it does what that cell does for the summon the bar
//! acts on, and shows the face the cell has for it, grayed where the summon lacks it
//! [F OpenVSRO, e404152d5: CNIFUnderMenuBar::UseShortcutSlot,
//! CIFSlotWithHelp::RefreshSlotIconFromPlayer].

use bevy::ecs::system::SystemParam;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::UiTargetCamera;
use bevy::ui_widgets::{Activate, Button};

use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::FontAssets;
use crate::core::chat::{words_of, Case, ChatAppExt, ChatCommand, ChatCommandUsed};
use crate::core::keys::{KeyAction, KeyActionPressed, KeyAppExt};
use crate::plugins::cos::pet::PetCommand;
use crate::plugins::cos::{ActiveCosList, CosCommand, CosStatus, RiderState};
use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
use crate::plugins::foes::Foes;
use crate::plugins::hud::cos::model::{CosPage, CosWindowState};
use crate::plugins::hud::cos::state::CosState;
use crate::plugins::hud::cos::unsummon_confirm::CosUnsummonConfirm;
use crate::plugins::hud::layer;
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::hud::underbar::carry::Carry;
use crate::plugins::hud::underbar::model::{QuickSlots, SlotAction};
use crate::plugins::hud::underbar::ui::{
    refresh_underbar, UbSlotCell, UbSlotIcon, UbSpecialSlotCell, BAR_W as UNDERBAR_W,
};
use crate::plugins::net::entities::NetworkId;
use crate::plugins::options_input_tab::key_caption;
use crate::plugins::settings::keymap::{
    KEY_COS_AI_TYPE, KEY_COS_ATTACK, KEY_COS_FOLLOW, KEY_COS_INFO, KEY_COS_RELEASE, KEY_COS_RIDE,
};
use crate::plugins::settings::options::GameOptions;
use crate::plugins::textdata::Tables;
use crate::plugins::ui_v2::style::ImageButtonStyle;
use packets::agent::pet::{AttackPetSettings, CosKind};
use sro_textdata::media_path;
use sro_ui::tooltip::{Tooltip, TooltipSource};

// --- Layout -------------------------------------------------------------------

/// `GDR_COSCMD_BOARD:CIFStatic` — `Rect="0,11,36,28"`, art `am_ctrl_tab.ddj`
/// (36×28, an exact match). It is behind the last cell.
const TAB_RECT: (f32, f32, f32, f32) = (0.0, 11.0, 36.0, 28.0);
/// `GDR_COSCMD_OPENCLOSE:CIFButton` — `Rect="5,16,16,16"`, art
/// `am_ctrl_close.ddj` (16×16, an exact match).
const TOGGLE_RECT: (f32, f32, f32, f32) = (5.0, 16.0, 16.0, 16.0);
const BAR_H: f32 = TAB_RECT.1 + TAB_RECT.3;

/// How far the bar's upper edge is over the lower edge of the screen.
const BAR_TOP: f32 = 96.0;
/// Where a bar without cells would start in the underbar, and how much further left it
/// starts with each cell.
const BAR_LEFT: f32 = 653.0;
const BAR_STEP: f32 = 31.0;

/// All plates are 36 tall, and in each the icon is 5 below the upper edge.
const PLATE_H: f32 = 36.0;
const ICON: f32 = 28.0;
const ICON_Y: f32 = 5.0;

/// What a cell lies on. The next one starts `advance` further, which is less than the
/// art is wide: its last columns are clear.
#[derive(Clone, Copy)]
struct Plate {
    art: &'static str,
    width: f32,
    advance: f32,
    icon_x: f32,
}

const FIRST: Plate = Plate {
    art: "am_ctrl_window_end",
    width: 36.0,
    advance: 33.0,
    icon_x: 4.0,
};
const INNER: Plate = Plate {
    art: "am_ctrl_window_middle",
    width: 32.0,
    advance: 31.0,
    icon_x: 2.0,
};
const LAST: Plate = Plate {
    width: 34.0,
    advance: 34.0,
    ..INNER
};

/// The plates of a bar with so many cells, from the left.
fn plates(cells: usize) -> impl Iterator<Item = Plate> {
    (1..=cells).map(move |cell| match cell {
        _ if cell == cells => LAST,
        1 => FIRST,
        _ => INNER,
    })
}

/// Both blocks of `resinfo/ifcoscommand.txt` carry `FontIndex=0`.
const CAPTION_FONT_SIZE: f32 = font_index_px(0);

const TAB_DDJ: &str = "media://interface/animal/am_ctrl_tab.ddj";
const TOGGLE_CLOSE: &str = "media://interface/animal/am_ctrl_close.ddj";
const TOGGLE_CLOSE_FOCUS: &str = "media://interface/animal/am_ctrl_close_focus.ddj";
const TOGGLE_CLOSE_PRESS: &str = "media://interface/animal/am_ctrl_close_press.ddj";
const TOGGLE_OPEN: &str = "media://interface/animal/am_ctrl_open.ddj";

/// What a cell shows: an icon of `icon/action/`, and the hint with a `%s` for the key.
#[derive(Clone, Copy)]
struct Face {
    icon: &'static str,
    hint: &'static str,
    english: &'static str,
}

/// One command cell.
#[derive(Clone, Copy)]
struct CommandSlot {
    /// What a quickslot keeps the cell by: 0 information, 1 ride, 2 attack, 3 follow, 4 recall,
    /// 5 release, 6 stance [F OpenVSRO, e404152d5: CIFCOSCommand::ExecuteCommand].
    command: u8,
    action: CosBarButton,
    /// The option id of the key that does the same.
    key: u16,
    face: Face,
    /// The face while the summon is ridden, or while it is offensive.
    other: Option<Face>,
    /// The art of the cell where its summon cannot do what it stands for [F OpenVSRO,
    /// e404152d5: CIFCOSCommand::GetCommandIconPath].
    disabled: &'static str,
}

const INFO: CommandSlot = CommandSlot {
    command: 0,
    action: CosBarButton::Info,
    key: KEY_COS_INFO,
    face: Face {
        icon: "cos_cmd_coswindow",
        hint: "UIIT_STT_TOGGLE_CONTENTS_MENU_COS_INFO",
        english: "Information  ( %s )",
    },
    other: None,
    disabled: "cos_cmd_coswindow_disable",
};

const MOUNT: CommandSlot = CommandSlot {
    command: 1,
    action: CosBarButton::BoardToggle,
    key: KEY_COS_RIDE,
    face: Face {
        icon: "cos_cmd_embark",
        hint: "UIIT_STT_TOGGLE_CONTENTS_MENU_COS_MOUNT",
        english: "Mount  ( %s )",
    },
    other: Some(Face {
        icon: "cos_cmd_disembark",
        hint: "UIIT_STT_TOGGLE_CONTENTS_MENU_COS_DISMOUNT",
        english: "Dismount  ( %s )",
    }),
    disabled: "cos_cmd_embark_disable",
};

/// A pet has the cell too, though nobody rides it.
const NO_MOUNT: CommandSlot = CommandSlot {
    action: CosBarButton::Disabled,
    face: Face {
        icon: MOUNT.disabled,
        ..MOUNT.face
    },
    other: None,
    ..MOUNT
};

/// Calls a pet back into its item.
const RECALL: CommandSlot = CommandSlot {
    command: 4,
    action: CosBarButton::Unsummon,
    key: KEY_COS_RELEASE,
    face: Face {
        icon: "cos_cmd_unsummon",
        hint: "UIIT_STT_TOGGLE_CONTENTS_MENU_COS_UNSOMMON",
        english: "Termination ( %s )",
    },
    other: None,
    disabled: "cos_cmd_unsummon_disable",
};

/// Lets a summon go for good.
const RELEASE: CommandSlot = CommandSlot {
    command: 5,
    face: Face {
        icon: "cos_cmd_ai_destruction",
        hint: "UIIT_STT_TOGGLE_CONTENTS_MENU_COS_UNSUMMON",
        ..RECALL.face
    },
    disabled: "cos_cmd_ai_destruction_disable",
    ..RECALL
};

const FOLLOW: CommandSlot = CommandSlot {
    command: 3,
    action: CosBarButton::Follow,
    key: KEY_COS_FOLLOW,
    face: Face {
        icon: "cos_cmd_follower",
        hint: "UIIT_STT_TOGGLE_CONTENTS_MENU_COS_FOLLOW",
        english: "Following  ( %s )",
    },
    other: None,
    disabled: "cos_cmd_follower_disable",
};

const ATTACK: CommandSlot = CommandSlot {
    command: 2,
    action: CosBarButton::Attack,
    key: KEY_COS_ATTACK,
    face: Face {
        icon: "cos_cmd_skill_page",
        hint: "UIIT_STT_TOGGLE_CONTENTS_MENU_COS_ATTACK",
        english: "Attack  ( %s )",
    },
    other: None,
    disabled: "cos_cmd_skill_page_disable",
};

/// One cell for both modes. It shows the one the pet is in.
const AI_MODE: CommandSlot = CommandSlot {
    command: 6,
    action: CosBarButton::AiMode,
    key: KEY_COS_AI_TYPE,
    face: Face {
        icon: "cos_cmd_defensive",
        hint: "UIIT_STT_TOGGLE_CONTENTS_MENU_COS_AI_DEFENDER",
        english: "Defensive  ( %s )",
    },
    other: Some(Face {
        icon: "cos_cmd_aggressive",
        hint: "UIIT_STT_TOGGLE_CONTENTS_MENU_COS_AI_ATTACKER",
        english: "Offensive  ( %s )",
    }),
    disabled: "cos_cmd_aggressive_disable",
};

impl CommandSlot {
    /// What the cell shows while its summon is ridden, or offensive.
    fn face_while(&self, mounted: bool, offensive: bool) -> Face {
        let other = match self.action {
            CosBarButton::BoardToggle => mounted,
            CosBarButton::AiMode => offensive,
            _ => false,
        };
        self.other.filter(|_| other).unwrap_or(self.face)
    }

    /// What it shows where the summon cannot do what it stands for.
    fn grayed(&self) -> Face {
        Face {
            icon: self.disabled,
            ..self.face
        }
    }

    /// The hint of `face`, with the name of the key that does the same.
    fn hint(&self, face: Face, options: &GameOptions, tables: &Tables) -> String {
        let key = options.key_for(self.key).map(key_caption);
        let text = tables.ui_strings.get_or(face.hint, face.english);
        text.replace("%s", &key.unwrap_or_default())
    }
}

/// The cells for a COS of `kind`, from the left.
fn slots_for(kind: CosKind) -> &'static [CommandSlot] {
    match kind {
        CosKind::Vehicle | CosKind::Transport => &[INFO, MOUNT, RELEASE],
        CosKind::GrabPet => &[INFO, NO_MOUNT, RECALL, FOLLOW],
        CosKind::GrowthPet => &[INFO, NO_MOUNT, RECALL, FOLLOW, ATTACK, AI_MODE],
        CosKind::Fellow => &[RELEASE],
        // Its owner is not told of one (0x30C8), so it has no bar.
        CosKind::Captured | CosKind::Follower | CosKind::Assaulter => &[],
    }
}

/// The cell a COS of `kind` has for the command `command`.
fn cell_of(kind: CosKind, command: u8) -> Option<&'static CommandSlot> {
    slots_for(kind).iter().find(|slot| slot.command == command)
}

/// The cell for `command` of whichever kind has it: the horse has those that a pet has not.
fn any_cell(command: u8) -> Option<&'static CommandSlot> {
    [CosKind::Vehicle, CosKind::GrowthPet]
        .into_iter()
        .find_map(|kind| cell_of(kind, command))
}

/// The art of a quickslot with the command `command`, when it is not known which summon is out.
pub fn companion_art(command: u8) -> Option<String> {
    any_cell(command).map(|slot| art_path(slot.face))
}

/// What a quickslot with `command` shows while the summon is `shown` (its kind, whether it is
/// ridden, whether it is offensive): the face of the cell that the bar has for it, and the
/// gray one where there is no summon or it has no such cell [F OpenVSRO, e404152d5:
/// CIFSlotWithHelp::RefreshSlotIconFromPlayer]. Nothing for a number no cell has.
fn slot_face(
    command: u8,
    shown: Option<(CosKind, bool, bool)>,
) -> Option<(&'static CommandSlot, Face)> {
    let own = shown.and_then(|(kind, mounted, offensive)| {
        let slot = cell_of(kind, command)?;
        Some((slot, slot.face_while(mounted, offensive)))
    });
    own.or_else(|| any_cell(command).map(|slot| (slot, slot.grayed())))
}

fn art_path(face: Face) -> String {
    media_path(&format!("icon/action/{}.ddj", face.icon))
}

fn icon_art(asset_server: &AssetServer, face: Face) -> Handle<Image> {
    asset_server.load(art_path(face))
}

// --- Components ---------------------------------------------------------------

/// Which summon the bar is showing commands for.
///
/// Deliberately **not** [`SelectedEntity`]: that is the one global world
/// selection, and the Attack cell needs it to mean *the victim*. If the bar
/// keyed off it, clicking your pet to reach its Attack cell would make the pet
/// its own target. The status stack sets both — this one to switch the bar,
/// `SelectedEntity` because clicking a slot also selects the creature.
#[derive(Resource, Default)]
pub struct CosBarSubject(pub Option<CosKind>);

/// The summon that the bar acts on: the one of the chosen kind, of mercenaries the first.
/// Until one is chosen it is the newest.
pub fn bar_subject(subject: &CosBarSubject, list: &ActiveCosList) -> Option<CosStatus> {
    let chosen = list.0.iter().find(|cos| Some(cos.kind) == subject.0);
    chosen.or(list.0.last()).cloned()
}

/// Whether the summon the bar shows is ridden, and whether it is offensive: what the faces of
/// its cells follow.
fn cell_state(
    status: Option<&CosStatus>,
    rider: &RiderState,
    state: Option<&CosState>,
) -> (bool, bool) {
    let mounted = status.is_some_and(|status| rider.0 == Some(status.unique_id));
    let cos = status.and_then(|status| state?.get(status.unique_id));
    let offensive = cos.is_some_and(|cos| AttackPetSettings(cos.settings()).is_offensive());
    (mounted, offensive)
}

/// The summon the bar acts on, for what only needs to know how its cells look.
#[derive(SystemParam)]
pub struct BarLook<'w> {
    subject: Res<'w, CosBarSubject>,
    list: Res<'w, ActiveCosList>,
    rider: Res<'w, RiderState>,
    state: Option<Res<'w, CosState>>,
}

impl BarLook<'_> {
    /// The kind of that summon, whether it is ridden, whether it is offensive.
    fn shown(&self) -> Option<(CosKind, bool, bool)> {
        let status = bar_subject(&self.subject, &self.list)?;
        let state = self.state.as_deref();
        let (mounted, offensive) = cell_state(Some(&status), &self.rider, state);
        Some((status.kind, mounted, offensive))
    }
}

#[derive(Component, Clone, Default)]
pub struct CosCommandBar;
/// The kind the bar's cells were built for, so a subject change of a
/// *different* kind rebuilds them and one of the same kind does not.
#[derive(Component, Clone, Copy)]
pub struct CosBarKind(pub CosKind);
/// The strip holding the plate + cells; hidden when the bar is folded away.
#[derive(Component, Clone, Default)]
pub struct CosBarStrip;
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CosBarButton {
    BoardToggle,
    Follow,
    Unsummon,
    /// Open and close the COS window.
    Info,
    /// The one AI-mode switch (0x7420) — sends whichever mode the pet is not in.
    AiMode,
    /// Send the pet at the selected target (0x70C5 action 2).
    Attack,
    /// The cell of a command that the kind does not have.
    Disabled,
}
#[derive(Component)]
pub struct CosBarCell(&'static CommandSlot);
/// Hover caption target.
#[derive(Component, Clone, Default)]
pub struct CosBarCaption;
/// Fold state of the bar (the vanilla tab toggle).
#[derive(Component, Clone, Copy)]
pub struct CosBarFolded(pub bool);
/// The toggle button, whose art follows [`CosBarFolded`].
#[derive(Component, Clone, Default)]
pub struct CosBarToggle;

// --- Spawn / despawn ----------------------------------------------------------

/// Build the bar when the first summon appears, drop it when the last goes.
pub fn sync_cos_command_bar(
    list: Res<ActiveCosList>,
    subject: Res<CosBarSubject>,
    bars: Query<(Entity, &CosBarKind), With<CosCommandBar>>,
    cam_query: Query<Entity, With<Camera2d>>,
    asset_server: Res<AssetServer>,
    fonts: Option<Res<FontAssets>>,
    mut commands: Commands,
) {
    let bar = bars.single();
    let Some(status) = bar_subject(&subject, &list) else {
        if let Ok((bar, _)) = bar {
            commands.entity(bar).despawn();
        }
        return;
    };
    // The cells are per kind, so the bar is rebuilt when the subject's kind
    // changes — switching between two horses keeps it, switching from a horse
    // to an attack pet does not.
    match bar {
        Ok((_, built_for)) if built_for.0 == status.kind => return,
        Ok((bar, _)) => commands.entity(bar).despawn(),
        Err(_) => {}
    }
    let (Some(camera), Some(fonts)) = (cam_query.iter().next(), fonts) else {
        return;
    };

    let slots = slots_for(status.kind);
    let s = hud_scale();
    let cells_w: f32 = plates(slots.len()).map(|plate| plate.advance).sum();
    let left = BAR_LEFT - BAR_STEP * slots.len() as f32;

    // The underbar is a full-width `bottom: 0` row that centres a fixed
    // 800-wide body, so the bar mirrors that exactly rather than anchoring to
    // the viewport's right edge — only then do the two stay aligned at any
    // window width.
    commands
        .spawn((
            CosCommandBar,
            CosBarKind(status.kind),
            CosBarFolded(false),
            Name::from("COS Command Bar"),
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                bottom: Val::Px((BAR_TOP - BAR_H) * s),
                width: Val::Percent(100.0),
                height: Val::Px(BAR_H * s),
                justify_content: JustifyContent::Center,
                ..default()
            },
            layer::STANDING_POPUP,
            Pickable::IGNORE,
            UiTargetCamera(camera),
        ))
        .with_children(|centred| {
            // The underbar-sized body the bar is positioned within.
            centred
                .spawn((
                    Node {
                        width: Val::Px(UNDERBAR_W * s),
                        height: Val::Percent(100.0),
                        ..default()
                    },
                    Pickable::IGNORE,
                ))
                .with_children(|body| {
                    body.spawn((abs((left, 0.0, cells_w, BAR_H), s), Pickable::IGNORE))
                        .with_children(|bar| {
                            spawn_cells(bar, slots, &asset_server, s);
                            spawn_hint(bar, &fonts, s);
                        });
                    let tab = (left + cells_w, 0.0, TAB_RECT.2, BAR_H);
                    body.spawn((abs(tab, s), Pickable::IGNORE))
                        .with_children(|tab| spawn_tab(tab, &asset_server, s));
                });
        });
}

fn spawn_cells(
    bar: &mut ChildSpawnerCommands,
    slots: &'static [CommandSlot],
    asset_server: &AssetServer,
    s: f32,
) {
    let whole = Node {
        width: Val::Percent(100.0),
        height: Val::Percent(100.0),
        ..default()
    };
    bar.spawn((CosBarStrip, whole, Pickable::IGNORE))
        .with_children(|strip| {
            let mut x = 0.0;
            for (slot, plate) in slots.iter().zip(plates(slots.len())) {
                let art = format!("media://interface/animal/{}.ddj", plate.art);
                strip.spawn((
                    ImageNode {
                        image: asset_server.load(art),
                        image_mode: NodeImageMode::Stretch,
                        ..default()
                    },
                    abs((x, 0.0, plate.width, PLATE_H), s),
                    Pickable::IGNORE,
                ));
                strip
                    .spawn((
                        CosBarCell(slot),
                        Button,
                        Hovered::default(),
                        ImageNode {
                            image: icon_art(asset_server, slot.face),
                            image_mode: NodeImageMode::Stretch,
                            ..default()
                        },
                        abs((x + plate.icon_x, ICON_Y, ICON, ICON), s),
                    ))
                    .observe(on_bar_button)
                    .observe(on_cell_drag);
                x += plate.advance;
            }
        });
}

/// The hint of the cell under the pointer, in one line over the middle of the bar.
fn spawn_hint(bar: &mut ChildSpawnerCommands, fonts: &FontAssets, s: f32) {
    bar.spawn((
        Node {
            position_type: PositionType::Absolute,
            bottom: Val::Px((BAR_H + 2.0) * s),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            ..default()
        },
        Pickable::IGNORE,
    ))
    .with_children(|row| {
        row.spawn((
            CosBarCaption,
            Text::default(),
            TextFont {
                font: fonts.nine.clone().into(),
                font_size: FontSize::Px(text_px(CAPTION_FONT_SIZE, s)),
                ..default()
            },
            TextColor(Color::WHITE),
            TextLayout::new(Justify::Center, LineBreak::NoWrap),
            Pickable::IGNORE,
        ));
    });
}

/// The tab behind the cells, with the toggle on it.
fn spawn_tab(tab: &mut ChildSpawnerCommands, asset_server: &AssetServer, s: f32) {
    tab.spawn((
        ImageNode {
            image: asset_server.load(TAB_DDJ),
            image_mode: NodeImageMode::Stretch,
            ..default()
        },
        abs(TAB_RECT, s),
        Pickable::IGNORE,
    ));
    tab.spawn((
        CosBarToggle,
        Button,
        Hovered::default(),
        ImageNode {
            image: asset_server.load(TOGGLE_CLOSE),
            image_mode: NodeImageMode::Stretch,
            ..default()
        },
        ImageButtonStyle {
            normal: asset_server.load(TOGGLE_CLOSE),
            hover: asset_server.load(TOGGLE_CLOSE_FOCUS),
            press: asset_server.load(TOGGLE_CLOSE_PRESS),
            // Media ships no `_disable` variant for the bar toggle
            // (unlike the command icons), and the toggle is never
            // disabled — it folds the bar, which is always allowed.
            disable: asset_server.load(TOGGLE_CLOSE),
        },
        abs(TOGGLE_RECT, s),
    ))
    .observe(on_toggle);
}

/// Absolutely positioned node from an `(x, y, w, h)` rect at scale `s`.
fn abs(rect: (f32, f32, f32, f32), s: f32) -> Node {
    let (l, t, w, h) = crate::plugins::hud::game_window::scaled(rect, s);
    Node {
        position_type: PositionType::Absolute,
        left: Val::Px(l),
        top: Val::Px(t),
        width: Val::Px(w),
        height: Val::Px(h),
        ..default()
    }
}

// --- Behavior -----------------------------------------------------------------

/// Fold the strip away, leaving the tab — the vanilla open/close toggle.
fn on_toggle(
    _: On<Activate>,
    mut bars: Query<&mut CosBarFolded>,
    mut strips: Query<&mut Visibility, With<CosBarStrip>>,
) {
    let Ok(mut folded) = bars.single_mut() else {
        return;
    };
    folded.0 = !folded.0;
    for mut visibility in strips.iter_mut() {
        *visibility = if folded.0 {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        };
    }
}

/// The commands for the summon whose bar is up, `UIIT_KEY_COS_*` in
/// textuisystem.
const PET_COMMANDS: [(&str, CosOrder); 9] = [
    ("/attack", CosOrder::Attack),              // L2025 _ATTACK
    ("/charm", CosOrder::Charm),                // L2026 _CHARM
    ("/unsummon", CosOrder::Recall),            // L2027 _RETURN
    ("/board", CosOrder::Ride),                 // L2028 _RIDING
    ("/dismount", CosOrder::Ride),              // L2029 _DISMOUNT
    ("/vanish", CosOrder::Release),             // L2030 _LEAVEOUT
    ("/follow", CosOrder::Follow),              // L2031 _FOLLOW
    ("/offensive", CosOrder::Offensive(true)),  // L2032 _AGGRESSIVE
    ("/defensive", CosOrder::Offensive(false)), // L2033 _DEFENSIVE
];
const PET_WORDS: [&str; 9] = words_of(&PET_COMMANDS);
pub(crate) const PET_COMMAND: ChatCommand = ChatCommand {
    words: &PET_WORDS,
    case: Case::Exact,
};

/// A pet command typed in the chat, as the order it stands for.
pub(crate) fn pet_by_chat(
    mut used: MessageReader<ChatCommandUsed>,
    mut orders: MessageWriter<CosOrder>,
) {
    for order in used.read().filter_map(|used| used.of(&PET_COMMANDS)) {
        orders.write(order);
    }
}

/// What is told the summon the bar shows from elsewhere: by a chat command, by its slot.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub enum CosOrder {
    /// Open or shut its window.
    Window,
    Ride,
    Attack,
    Follow,
    /// Call a pet back into its item.
    Recall,
    /// Let a horse or a transport go for good.
    Release,
    /// Attack what comes near, or only what attacks.
    Offensive(bool),
    /// Have a pet do its trick.
    Charm,
}

impl CosOrder {
    /// The cell that does it, if there is one and a summon of `kind` hears the order.
    fn cell(self, kind: CosKind, offensive: bool) -> Option<CosBarButton> {
        let pet = kind.is_pet();
        match self {
            CosOrder::Window => Some(CosBarButton::Info),
            CosOrder::Ride => Some(CosBarButton::BoardToggle),
            CosOrder::Attack => Some(CosBarButton::Attack),
            CosOrder::Follow => Some(CosBarButton::Follow),
            CosOrder::Recall => pet.then_some(CosBarButton::Unsummon),
            CosOrder::Release => (!pet).then_some(CosBarButton::Unsummon),
            // The cell switches the mode, so it is left alone where it is right.
            CosOrder::Offensive(mode) => (mode != offensive).then_some(CosBarButton::AiMode),
            CosOrder::Charm => None,
        }
    }
}

/// What a cell acts with. The cell, its key and its chat command all go through
/// [`CosBar::press`], as they go one way in the original
/// [F OpenVSRO, e404152d5: CIFCOSCommand::ExecuteCommand].
#[derive(SystemParam)]
pub struct CosBar<'w, 's> {
    subject: Res<'w, CosBarSubject>,
    list: Res<'w, ActiveCosList>,
    rider: Res<'w, RiderState>,
    state: Option<Res<'w, CosState>>,
    selected: Option<Res<'w, SelectedEntity>>,
    ids: Query<'w, 's, &'static NetworkId>,
    foes: Foes<'w, 's>,
    commands_out: MessageWriter<'w, CosCommand>,
    pet_out: MessageWriter<'w, PetCommand>,
    window: Option<ResMut<'w, CosWindowState>>,
    confirm: Option<ResMut<'w, CosUnsummonConfirm>>,
}

impl CosBar<'_, '_> {
    /// The summon the bar shows, and whether it is in offensive mode.
    fn shown(&self) -> Option<(CosStatus, bool)> {
        let status = bar_subject(&self.subject, &self.list)?;
        let state = self.state.as_ref();
        let offensive = state
            .and_then(|state| state.get(status.unique_id))
            .is_some_and(|cos| AttackPetSettings(cos.settings()).is_offensive());
        Some((status, offensive))
    }

    /// Whom the pet is sent at: the selected one, if its owner may attack it. Of any other the
    /// player reads nothing [F OpenVSRO, e404152d5].
    fn victim(&self) -> Option<u32> {
        let selected = self.selected.as_ref()?.0?;
        let id = self.ids.get(selected).ok()?;
        self.foes.contains(selected).then_some(id.0)
    }

    /// Does what `action` stands for, if the bar has that cell: PgDn on a horse
    /// must not send a pet's mode.
    fn press(&mut self, action: CosBarButton) {
        let Some((status, offensive)) = self.shown() else {
            return;
        };
        let mut cells = slots_for(status.kind).iter();
        if !cells.any(|slot| slot.action == action) {
            return;
        }
        let mut ctx = DispatchCtx {
            mounted: self.rider.0 == Some(status.unique_id),
            victim: self.victim(),
            offensive,
            subject: Some(status),
            window: self.window.as_deref_mut(),
        };
        dispatch(
            action,
            &mut ctx,
            &mut self.commands_out,
            &mut self.pet_out,
            self.confirm.as_deref_mut(),
        );
    }

    /// Does what the cell with the number `command` does, if the shown summon has one.
    /// A horse has no cell for recalling, nor a pet for releasing: the number tells them
    /// apart where the cells' action does not [F OpenVSRO, e404152d5:
    /// CNIFUnderMenuBar::UseShortcutSlot].
    fn press_command(&mut self, command: u8) {
        let Some((status, _)) = self.shown() else {
            return;
        };
        if let Some(slot) = cell_of(status.kind, command) {
            self.press(slot.action);
        }
    }
}

fn on_bar_button(activate: On<Activate>, cells: Query<&CosBarCell>, mut bar: CosBar) {
    if let Ok(cell) = cells.get(activate.entity) {
        bar.press(cell.0.action);
    }
}

/// A cell dragged off the bar is carried to a quickslot, where it is the command for whichever
/// summon is out [F OpenVSRO, e404152d5: CNIFUnderMenuBar::DefaultReject]. It stays while the
/// pointer is on the cell, so that a click may move a little.
fn on_cell_drag(
    mut drag: On<PointerDrag>,
    cells: Query<(&CosBarCell, &Hovered)>,
    mut carry: Carry,
) {
    drag.propagate(false);
    let Ok((cell, hovered)) = cells.get(drag.entity) else {
        return;
    };
    if drag.button != PointerButton::Primary || hovered.get() || carry.holds_something() {
        return;
    }
    let command = cell.0.command;
    carry.lift(
        SlotAction::Companion { command },
        None,
        drag.pointer.position,
    );
}

/// Everything a cell needs to act.
///
/// A struct rather than more parameters because the Attack cell broke the old
/// shape: `dispatch` used to resolve a single COS uid and act on it, but an
/// attack carries *two* ids — the pet and its victim.
pub struct DispatchCtx<'a> {
    /// The COS the bar is showing — every cell acts on this one, since the
    /// cells themselves were chosen for its kind.
    pub subject: Option<CosStatus>,
    /// Whom the Attack cell sends the pet at ([`CosBar::victim`]).
    pub victim: Option<u32>,
    /// Whether the subject is currently in offensive mode — the AI cell sends
    /// the *other* mode. Read from `CosState`'s settings word by the caller,
    /// which is where the authoritative 0xB420 value lands.
    pub offensive: bool,
    pub mounted: bool,
    /// The COS *window* is another plugin's resource — the bar stands alone in
    /// tests and in the headless harness, and a missing window means only that
    /// the Info cell has nothing to open.
    pub window: Option<&'a mut CosWindowState>,
}

fn dispatch(
    action: CosBarButton,
    ctx: &mut DispatchCtx,
    commands_out: &mut MessageWriter<CosCommand>,
    pet_out: &mut MessageWriter<PetCommand>,
    confirm: Option<&mut CosUnsummonConfirm>,
) {
    let Some(status) = ctx.subject.clone() else {
        return;
    };
    let uid = status.unique_id;
    let rider_mounted = ctx.mounted;
    match action {
        CosBarButton::BoardToggle => {
            if rider_mounted {
                commands_out.write(CosCommand::Dismount);
            } else {
                commands_out.write(CosCommand::Board(uid));
            }
        }
        CosBarButton::Follow => {
            commands_out.write(CosCommand::Follow(uid));
        }
        CosBarButton::Unsummon => match confirm {
            // What a transport carries lies on the ground without it, so the
            // question comes first (see `cos::unsummon_confirm`).
            Some(confirm) if status.kind == CosKind::Transport => confirm.pending = Some(uid),
            _ => {
                commands_out.write(CosCommand::Unsummon(uid));
            }
        },
        CosBarButton::AiMode => {
            // One switch: send whichever mode the pet is not already in. The
            // caller supplies the current mode through the cell's icon state,
            // so the toggle reads it back off the status entry.
            pet_out.write(PetCommand::SetAiMode {
                unique_id: uid,
                offensive: !ctx.offensive,
            });
        }
        CosBarButton::Attack => {
            if let Some(target_unique_id) = ctx.victim {
                pet_out.write(PetCommand::Attack {
                    unique_id: uid,
                    target_unique_id,
                });
            }
        }
        CosBarButton::Info => {
            if let Some(window) = ctx.window.as_deref_mut() {
                window.open = !window.open;
                window.page = if CosPage::Inventory.is_for(status.kind) {
                    CosPage::Inventory
                } else {
                    CosPage::Info
                };
            }
        }
        CosBarButton::Disabled => {}
    }
}

/// The keys that the cells' hints name, and the cell each one presses.
const COS_KEYS: [(u16, CosBarButton); 6] = [
    (KEY_COS_INFO, CosBarButton::Info),
    (KEY_COS_RIDE, CosBarButton::BoardToggle),
    (KEY_COS_RELEASE, CosBarButton::Unsummon),
    // One key for both faces of the switch, as in vanilla: `dispatch`
    // sends whichever mode the pet is not already in.
    (KEY_COS_AI_TYPE, CosBarButton::AiMode),
    (KEY_COS_ATTACK, CosBarButton::Attack),
    (KEY_COS_FOLLOW, CosBarButton::Follow),
];

fn add_cos_keys(app: &mut App) -> &mut App {
    for (option, _) in COS_KEYS {
        app.add_key_action(KeyAction { option });
    }
    app
}

pub fn cos_command_hotkeys(mut presses: MessageReader<KeyActionPressed>, mut bar: CosBar) {
    for press in presses.read() {
        if let Some(&(_, action)) = COS_KEYS.iter().find(|(option, _)| press.option == *option) {
            bar.press(action);
        }
    }
}

/// A quickslot that holds the command with this number was used. The slot is for the summon
/// the bar acts on, as the bar's own cell is [F OpenVSRO, e404152d5:
/// CNIFUnderMenuBar::UseShortcutSlot, CIFCOSManager::RelayToActiveCOSControl].
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompanionOrder(pub u8);

pub fn on_companion_order(mut orders: MessageReader<CompanionOrder>, mut bar: CosBar) {
    for CompanionOrder(command) in orders.read().copied() {
        bar.press_command(command);
    }
}

pub fn on_cos_order(mut orders: MessageReader<CosOrder>, mut bar: CosBar) {
    for order in orders.read() {
        let Some((status, offensive)) = bar.shown() else {
            continue;
        };
        if let Some(action) = order.cell(status.kind, offensive) {
            bar.press(action);
        }
        if *order == CosOrder::Charm && status.kind.is_pet() {
            let trick = CosCommand::Charm(status.unique_id);
            bar.commands_out.write(trick);
        }
    }
}

// --- Per-frame refresh ---------------------------------------------------------

/// The cells' faces, the toggle's open/close art, and the hint.
pub fn update_cos_command_bar(
    rider: Res<RiderState>,
    list: Res<ActiveCosList>,
    subject: Res<CosBarSubject>,
    state: Option<Res<CosState>>,
    options: Res<GameOptions>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    bars: Query<&CosBarFolded>,
    mut cells: Query<(&CosBarCell, &Hovered, &mut ImageNode), Without<CosBarToggle>>,
    mut toggles: Query<(&mut ImageNode, &mut ImageButtonStyle), With<CosBarToggle>>,
    mut captions: Query<&mut Text, With<CosBarCaption>>,
) {
    let status = bar_subject(&subject, &list);
    let (mounted, offensive) = cell_state(status.as_ref(), &rider, state.as_deref());

    let mut hint = String::new();
    for (CosBarCell(slot), hovered, mut icon) in &mut cells {
        let face = slot.face_while(mounted, offensive);
        let wanted = icon_art(&asset_server, face);
        if icon.image != wanted {
            icon.image = wanted;
        }
        if hovered.get() {
            hint = slot.hint(face, &options, &tables);
        }
    }

    if let (Ok(folded), Ok((mut icon, mut style))) = (bars.single(), toggles.single_mut()) {
        let (normal, hover, press) = if folded.0 {
            (TOGGLE_OPEN, TOGGLE_OPEN, TOGGLE_OPEN)
        } else {
            (TOGGLE_CLOSE, TOGGLE_CLOSE_FOCUS, TOGGLE_CLOSE_PRESS)
        };
        let wanted: Handle<Image> = asset_server.load(normal);
        if style.normal != wanted {
            style.normal = wanted.clone();
            style.hover = asset_server.load(hover);
            style.press = asset_server.load(press);
            icon.image = wanted;
        }
    }

    if let Ok(mut text) = captions.single_mut() {
        if text.0 != hint {
            text.0 = hint;
        }
    }
}

/// The quickslots that hold a command show what the bar shows for it: the face of the cell for
/// the summon the bar acts on, the gray one where there is none or it has no such cell, and the
/// cell's hint [F OpenVSRO, e404152d5: CIFSlotWithHelp::RefreshSlotIconFromPlayer]. It runs
/// each frame: the summon changes, is ridden or switches its mode, and none of that touches
/// the slots.
///
/// After the refresh of the bar, which gives such a slot the art of its command before it is
/// known which summon is out.
pub fn show_companion_slots(
    quickslots: Res<QuickSlots>,
    look: BarLook,
    (options, tables, asset_server): (Res<GameOptions>, Res<Tables>, Res<AssetServer>),
    cells: Query<(Entity, &UbSlotCell, &Children, Option<&TooltipSource>)>,
    special: Query<(Entity, &Children, Option<&TooltipSource>), With<UbSpecialSlotCell>>,
    mut icons: Query<&mut ImageNode, With<UbSlotIcon>>,
    mut commands: Commands,
) {
    let shown = look.shown();
    let on_cells = cells
        .iter()
        .map(|(cell, column, children, tip)| (cell, quickslots.visible(column.0), children, tip));
    let on_special = special
        .iter()
        .map(|(cell, children, tip)| (cell, quickslots.special, children, tip));
    for (cell, action, children, tip) in on_cells.chain(on_special) {
        let face = match action {
            Some(SlotAction::Companion { command }) => slot_face(command, shown),
            _ => None,
        };
        let Some((slot, face)) = face else {
            if tip.is_some() {
                commands.entity(cell).remove::<TooltipSource>();
            }
            continue;
        };
        let wanted = icon_art(&asset_server, face);
        for child in children.iter() {
            if let Ok(mut icon) = icons.get_mut(child) {
                if icon.image != wanted {
                    icon.image = wanted.clone();
                }
            }
        }
        let hint = TooltipSource(Tooltip::plain(slot.hint(face, &options, &tables)));
        if tip != Some(&hint) {
            commands.entity(cell).insert(hint);
        }
    }
}

/// Self-registration for the COS command bar (#558). The bar is a child of the
/// status stack's anchor but its own widget, so it registers its own systems;
/// it needs no spawn/cleanup pair because [`sync_cos_command_bar`] builds and
/// tears the bar down from the active-summon list.
pub struct CosCommandPlugin;

impl Plugin for CosCommandPlugin {
    fn build(&self, app: &mut App) {
        add_cos_keys(app)
            .init_resource::<CosBarSubject>()
            .add_message::<CosOrder>()
            .add_message::<CompanionOrder>()
            .add_chat_command(PET_COMMAND)
            .add_systems(
                Update,
                (
                    sync_cos_command_bar,
                    update_cos_command_bar,
                    cos_command_hotkeys,
                    (pet_by_chat, on_cos_order).chain(),
                    on_companion_order,
                    show_companion_slots.after(refresh_underbar),
                )
                    .run_if(crate::scenes::in_playable_world),
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::cos::CosStatus;
    use crate::plugins::net::entities::{DisplayName, NetworkEntities, RemoteEntity};
    use crate::plugins::net::party::tests::core;
    use crate::plugins::net::party::PartyRoster;
    use crate::plugins::siege_sides::tests::at_peace;
    use packets::agent::pet::CosKind;

    fn horse() -> CosStatus {
        CosStatus {
            unique_id: 7,
            ref_id: 2137,
            kind: CosKind::Vehicle,
            name: Some("Horse".into()),
            hp: 100,
            hp_max: 100,
            local_only: true,
        }
    }

    fn pet_status(kind: CosKind) -> CosStatus {
        CosStatus {
            unique_id: 11,
            ref_id: 4242,
            kind,
            name: Some("Nuri".into()),
            hp: 360,
            hp_max: 360,
            local_only: true,
        }
    }

    /// The bar starts further left with each cell, so that the tab behind them stays.
    #[test]
    fn the_tab_stays_where_it_is() {
        for cells in [3, 4, 6] {
            let start = BAR_LEFT - BAR_STEP * cells as f32;
            let width: f32 = plates(cells).map(|plate| plate.advance).sum();
            assert_eq!(start + width, 658.0, "{cells} cells");
        }
    }

    /// Fire one cell against a hand-built context and report what came out.
    fn fire(
        subject: Option<CosStatus>,
        victim: Option<u32>,
        action: CosBarButton,
    ) -> (usize, Vec<PetCommand>) {
        let mut app = App::new();
        app.add_message::<CosCommand>().add_message::<PetCommand>();

        let mut system = IntoSystem::into_system(
            move |mut out: MessageWriter<CosCommand>, mut pet_out: MessageWriter<PetCommand>| {
                let mut ctx = DispatchCtx {
                    subject: subject.clone(),
                    victim,
                    offensive: false,
                    mounted: false,
                    window: None,
                };
                dispatch(action, &mut ctx, &mut out, &mut pet_out, None);
            },
        );
        system.initialize(app.world_mut());
        system.run((), app.world_mut()).unwrap();
        let cos = app
            .world_mut()
            .resource_mut::<Messages<CosCommand>>()
            .drain()
            .count();
        let pet = app
            .world_mut()
            .resource_mut::<Messages<PetCommand>>()
            .drain()
            .collect::<Vec<_>>();
        (cos, pet)
    }

    /// The Attack cell carries two ids, and the second one is guarded: the
    /// status stack sets `SelectedEntity` when you click a COS slot, so
    /// without the guard, selecting your pet to reach its Attack cell would
    /// aim the pet at itself.
    #[test]
    fn attack_needs_a_victim_and_sends_both_ids() {
        let pet = pet_status(CosKind::GrowthPet);

        let (_, sent) = fire(Some(pet.clone()), Some(909), CosBarButton::Attack);
        assert!(matches!(
            sent.as_slice(),
            [PetCommand::Attack {
                unique_id: 11,
                target_unique_id: 909
            }]
        ));

        // No legal victim: the pet must not fall back to some previously-selected
        // target.
        let (_, sent) = fire(Some(pet), None, CosBarButton::Attack);
        assert!(sent.is_empty());

        // And with no summon at all nothing dispatches.
        let (cos, sent) = fire(None, Some(909), CosBarButton::Attack);
        assert_eq!((cos, sent.len()), (0, 0));
    }

    /// A pet is sent at whom its owner may attack with a click of its own: at a monster, at
    /// another player with Alt held only, and never at one of its party.
    #[test]
    fn a_pet_is_sent_at_whom_its_owner_may_attack() {
        let sent = |selected: RemoteEntity, alt: bool, comrade: bool| {
            said(CosKind::GrowthPet, |world| {
                let who = world.resource::<SelectedEntity>().0.unwrap();
                let name = DisplayName("Ben".into());
                world.entity_mut(who).insert((selected, name));
                if alt {
                    let mut keys = world.resource_mut::<ButtonInput<KeyCode>>();
                    keys.press(KeyCode::AltLeft);
                }
                if comrade {
                    let mut party = world.resource_mut::<PartyRoster>();
                    party.members = vec![core(2, "Ben", 25_000)];
                }
                world.write_message(CosOrder::Attack);
            })
        };
        let attack = "Attack { unique_id: 11, target_unique_id: 909 }";
        assert_eq!(sent(RemoteEntity::Monster, false, false), attack);
        assert_eq!(sent(RemoteEntity::Player, false, false), "");
        assert_eq!(sent(RemoteEntity::Player, true, false), attack);
        assert_eq!(sent(RemoteEntity::Player, true, true), "");
    }

    /// Every cell acts on the bar's own subject, since the cells were chosen
    /// for that subject's kind.
    #[test]
    fn cells_act_on_the_bars_subject() {
        assert_eq!(fire(Some(horse()), None, CosBarButton::Unsummon).0, 1);
        assert_eq!(fire(Some(horse()), None, CosBarButton::BoardToggle).0, 1);
        assert_eq!(fire(Some(horse()), None, CosBarButton::Disabled).0, 0);
        assert_eq!(fire(None, None, CosBarButton::Unsummon).0, 0);

        // The AI switch sends the mode the pet is *not* in.
        let (_, sent) = fire(
            Some(pet_status(CosKind::GrowthPet)),
            None,
            CosBarButton::AiMode,
        );
        assert!(matches!(
            sent.as_slice(),
            [PetCommand::SetAiMode {
                unique_id: 11,
                offensive: true
            }]
        ));
    }

    /// The bar acts on the summon of the chosen kind, and without one of that kind on the
    /// newest.
    #[test]
    fn the_bar_acts_on_the_chosen_kind_and_else_on_the_newest() {
        let mut list = ActiveCosList::default();
        list.0 = vec![horse(), pet_status(CosKind::GrowthPet)];
        let acts_on = |chosen, list| bar_subject(&CosBarSubject(chosen), list).map(|cos| cos.kind);
        for (chosen, kind) in [
            (None, CosKind::GrowthPet),
            (Some(CosKind::Vehicle), CosKind::Vehicle),
            (Some(CosKind::GrabPet), CosKind::GrowthPet),
        ] {
            assert_eq!(acts_on(chosen, &list), Some(kind), "{chosen:?}");
        }
        assert_eq!(acts_on(None, &ActiveCosList::default()), None);
    }

    /// What reaches the network, is asked first or opens, when `act` is done with
    /// a summon of `kind` out and a monster selected.
    fn said(kind: CosKind, act: impl FnOnce(&mut World)) -> String {
        let mut app = App::new();
        at_peace(&mut app);
        add_cos_keys(&mut app)
            .init_resource::<CosBarSubject>()
            .init_resource::<NetworkEntities>()
            .init_resource::<RiderState>()
            .init_resource::<GameOptions>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<CosUnsummonConfirm>()
            .init_resource::<CosWindowState>()
            .add_message::<CosCommand>()
            .add_message::<PetCommand>()
            .add_message::<CosOrder>()
            .add_message::<CompanionOrder>()
            .insert_resource(ActiveCosList(vec![pet_status(kind)]))
            .add_systems(
                Update,
                (cos_command_hotkeys, on_cos_order, on_companion_order),
            );
        let world = app.world_mut();
        let monster = world.spawn((RemoteEntity::Monster, NetworkId(909))).id();
        world.insert_resource(SelectedEntity(Some(monster)));
        act(world);
        app.update();

        let world = app.world_mut();
        let asked = world.resource::<CosUnsummonConfirm>().pending;
        let mut said: Vec<String> = asked.iter().map(|id| format!("asked: {id}")).collect();
        let window = world.resource::<CosWindowState>();
        said.extend(window.open.then(|| format!("open: {:?}", window.page)));
        let mut sent = world.resource_mut::<Messages<CosCommand>>();
        said.extend(sent.drain().map(|command| format!("{command:?}")));
        let mut sent = world.resource_mut::<Messages<PetCommand>>();
        said.extend(sent.drain().map(|command| format!("{command:?}")));
        said.join(", ")
    }

    /// PgUp asks for a transport as its cell does, and for nothing else. No key
    /// does what the bar has no cell for.
    #[test]
    fn a_key_does_what_its_cell_does() {
        for (key, kind, want) in [
            (KeyCode::PageUp, CosKind::Transport, "asked: 11"),
            (KeyCode::PageUp, CosKind::Vehicle, "Unsummon(11)"),
            (KeyCode::PageUp, CosKind::GrowthPet, "Unsummon(11)"),
            (KeyCode::Home, CosKind::Vehicle, "Board(11)"),
            (KeyCode::Home, CosKind::GrowthPet, ""),
            (KeyCode::PageDown, CosKind::Vehicle, ""),
            (KeyCode::Insert, CosKind::Transport, "open: Inventory"),
            (KeyCode::Insert, CosKind::Vehicle, "open: Info"),
            (KeyCode::Insert, CosKind::Fellow, ""),
        ] {
            let press = |world: &mut World| world.resource_mut::<ButtonInput<KeyCode>>().press(key);
            assert_eq!(said(kind, press), want, "{key:?} {kind:?}");
        }
    }

    /// An order is for the kinds that hear it in the original: only a pet is
    /// called back, only a horse or a transport is let go.
    #[test]
    fn an_order_reaches_the_kinds_that_hear_it() {
        use CosKind::{GrabPet, GrowthPet, Transport, Vehicle};

        for (order, kind, want) in [
            (CosOrder::Window, GrowthPet, "open: Info"),
            (CosOrder::Ride, Vehicle, "Board(11)"),
            (CosOrder::Ride, GrowthPet, ""),
            (
                CosOrder::Attack,
                GrowthPet,
                "Attack { unique_id: 11, target_unique_id: 909 }",
            ),
            (CosOrder::Attack, GrabPet, ""),
            (CosOrder::Follow, GrabPet, "Follow(11)"),
            (CosOrder::Follow, Vehicle, ""),
            (CosOrder::Recall, GrabPet, "Unsummon(11)"),
            (CosOrder::Recall, Vehicle, ""),
            (CosOrder::Release, Vehicle, "Unsummon(11)"),
            (CosOrder::Release, Transport, "asked: 11"),
            (CosOrder::Release, GrowthPet, ""),
            (
                CosOrder::Offensive(true),
                GrowthPet,
                "SetAiMode { unique_id: 11, offensive: true }",
            ),
            // It is defensive already, and the cell would switch it.
            (CosOrder::Offensive(false), GrowthPet, ""),
            (CosOrder::Offensive(true), Vehicle, ""),
            (CosOrder::Charm, GrabPet, "Charm(11)"),
            (CosOrder::Charm, Vehicle, ""),
        ] {
            let tell = |world: &mut World| {
                world.write_message(order);
            };
            assert_eq!(said(kind, tell), want, "{order:?} {kind:?}");
        }
    }

    /// A slot with a command does what the cell with its number does, for the summons that
    /// have the cell: a horse is not called back, nor is a pet let go.
    #[test]
    fn a_slot_does_what_the_cell_of_its_command_does() {
        use CosKind::{Fellow, GrabPet, GrowthPet, Transport, Vehicle};

        for (command, kind, want) in [
            (0, Vehicle, "open: Info"),
            (0, Transport, "open: Inventory"),
            (0, Fellow, ""),
            (1, Vehicle, "Board(11)"),
            (1, GrowthPet, ""),
            (
                2,
                GrowthPet,
                "Attack { unique_id: 11, target_unique_id: 909 }",
            ),
            (2, GrabPet, ""),
            (3, GrabPet, "Follow(11)"),
            (3, Vehicle, ""),
            (4, GrabPet, "Unsummon(11)"),
            (4, Vehicle, ""),
            (5, Vehicle, "Unsummon(11)"),
            (5, Transport, "asked: 11"),
            (5, GrowthPet, ""),
            (6, GrowthPet, "SetAiMode { unique_id: 11, offensive: true }"),
            (6, Vehicle, ""),
            (7, Vehicle, ""),
        ] {
            let tell = |world: &mut World| {
                world.write_message(CompanionOrder(command));
            };
            assert_eq!(said(kind, tell), want, "{command} {kind:?}");
        }
    }

    /// Every cell can be put on a slot, and a number no cell has cannot.
    #[test]
    fn a_slot_has_art_for_each_cell_and_none_for_a_number_without() {
        for command in 0..=6 {
            assert!(companion_art(command).is_some(), "{command}");
        }
        assert_eq!(companion_art(7), None);
    }

    /// A slot shows the cell of the summon that is out, in the face the cell has, and grays
    /// what that summon lacks, or all of it when none is out.
    #[test]
    fn a_slot_shows_the_cell_of_the_summon_out_and_grays_what_it_lacks() {
        use CosKind::{GrowthPet, Vehicle};

        let icon = |command, shown| slot_face(command, shown).map(|(_, face)| face.icon);
        let on_foot = Some((Vehicle, false, false));
        let riding = Some((Vehicle, true, false));
        let pet = |offensive| Some((GrowthPet, false, offensive));
        assert_eq!(icon(1, on_foot), Some("cos_cmd_embark"));
        assert_eq!(icon(1, riding), Some("cos_cmd_disembark"));
        assert_eq!(icon(6, pet(false)), Some("cos_cmd_defensive"));
        assert_eq!(icon(6, pet(true)), Some("cos_cmd_aggressive"));
        // A pet has the cell for riding, though nobody rides it.
        assert_eq!(icon(1, pet(false)), Some("cos_cmd_embark_disable"));
        // A horse has no cell for attacking, and with none out no kind has a cell.
        assert_eq!(icon(2, on_foot), Some("cos_cmd_skill_page_disable"));
        assert_eq!(icon(0, None), Some("cos_cmd_coswindow_disable"));
        assert_eq!(icon(6, None), Some("cos_cmd_aggressive_disable"));
        assert_eq!(icon(7, on_foot), None);
    }

    /// A slot with a command follows the summon the bar acts on, in its face and its hint,
    /// and has no hint once the command is gone from it.
    #[test]
    fn a_slot_with_a_command_follows_the_summon_that_is_out() {
        bevy::tasks::IoTaskPool::get_or_init(bevy::tasks::TaskPool::new);
        let mut quickslots = QuickSlots::default();
        quickslots.slots[0] = Some(SlotAction::Companion { command: 1 });
        let mut app = App::new();
        app.add_plugins(bevy::asset::AssetPlugin::default())
            .init_asset::<Image>()
            .insert_resource(quickslots)
            .init_resource::<CosBarSubject>()
            .init_resource::<RiderState>()
            .init_resource::<Tables>()
            .init_resource::<GameOptions>()
            .insert_resource(ActiveCosList(vec![horse()]))
            .add_systems(Update, show_companion_slots);
        let cell = app.world_mut().spawn(UbSlotCell(0)).id();
        let icon = (UbSlotIcon, ImageNode::default(), ChildOf(cell));
        let icon = app.world_mut().spawn(icon).id();

        let server = app.world().resource::<AssetServer>().clone();
        let shown = |app: &mut App| {
            app.update();
            let world = app.world();
            let art = world.get::<ImageNode>(icon).unwrap().image.clone();
            let hint = world.get::<TooltipSource>(cell).map(|hint| hint.0.clone());
            (art, hint)
        };
        let want = |face: Face, hint: &str| (icon_art(&server, face), Some(Tooltip::plain(hint)));

        assert_eq!(shown(&mut app), want(MOUNT.face, "Mount  ( Home )"));
        app.insert_resource(RiderState(Some(horse().unique_id)));
        let dismount = MOUNT.other.unwrap();
        assert_eq!(shown(&mut app), want(dismount, "Dismount  ( Home )"));
        app.world_mut().resource_mut::<ActiveCosList>().0.clear();
        assert_eq!(shown(&mut app), want(MOUNT.grayed(), "Mount  ( Home )"));
        app.world_mut().resource_mut::<QuickSlots>().slots[0] = None;
        app.update();
        assert!(app.world().get::<TooltipSource>(cell).is_none());
    }

    /// A cell dragged off the bar goes with the pointer as the command it has, once the pointer
    /// has left it: until then it is a click that moved a little.
    #[test]
    fn a_cell_leaves_the_bar_with_the_pointer_as_its_command() {
        use crate::plugins::hud::inventory::ui::DragGhost;
        use crate::plugins::hud::underbar::carry::SlotDrag;
        use bevy::camera::{ImageRenderTarget, NormalizedRenderTarget};
        use bevy::picking::pointer::{Location, PointerId};

        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>()
        .init_resource::<Tables>()
        .init_resource::<SlotDrag>();
        app.world_mut().spawn(Camera2d);
        let cell = app
            .world_mut()
            .spawn(CosBarCell(&FOLLOW))
            .observe(on_cell_drag)
            .id();
        let mut drag = |hovered| {
            let target = ImageRenderTarget {
                handle: Handle::default(),
                scale_factor: 1.0,
            };
            let location = Location {
                target: NormalizedRenderTarget::Image(target),
                position: Vec2::ZERO,
            };
            app.world_mut().entity_mut(cell).insert(Hovered(hovered));
            app.world_mut().trigger(PointerDrag {
                entity: cell,
                pointer: Pointer::new(PointerId::Mouse, location),
                button: PointerButton::Primary,
                distance: Vec2::X,
                delta: Vec2::X,
            });
            app.world_mut().flush();
            let mut ghosts = app.world_mut().query::<&DragGhost>();
            let ghosts = ghosts.iter(app.world()).count();
            (app.world().resource::<SlotDrag>().action, ghosts)
        };
        assert_eq!(drag(true), (None, 0), "still a click");
        assert_eq!(drag(false), (Some(SlotAction::Companion { command: 3 }), 1));
    }

    /// The hint names the key. Query disjointness is only proven at system init,
    /// too, and a miss is a first-frame panic in GameWorld.
    #[test]
    fn the_hint_tells_what_the_cell_does_and_its_key() {
        bevy::tasks::IoTaskPool::get_or_init(bevy::tasks::TaskPool::new);
        let mut app = App::new();
        at_peace(&mut app);
        add_cos_keys(&mut app)
            .add_plugins(bevy::asset::AssetPlugin::default())
            .init_asset::<Image>()
            .init_resource::<CosBarSubject>()
            .init_resource::<NetworkEntities>()
            .init_resource::<GameOptions>()
            .init_resource::<ButtonInput<KeyCode>>()
            .insert_resource(ActiveCosList(vec![horse()]))
            .insert_resource(RiderState(Some(horse().unique_id)))
            .insert_resource(FontAssets {
                one: Handle::default(),
                two: Handle::default(),
                three: Handle::default(),
                nine: Handle::default(),
            })
            .add_message::<CosCommand>()
            // `PetCommand` is the COS plugin's message; the bar is registered
            // separately, so the harness supplies it the way the app does.
            .add_message::<PetCommand>()
            .add_systems(
                Update,
                (
                    sync_cos_command_bar,
                    update_cos_command_bar,
                    cos_command_hotkeys,
                ),
            );
        app.world_mut().spawn(Camera2d);
        app.update();

        let world = app.world_mut();
        let mut cells = world.query::<(Entity, &CosBarCell)>();
        let mut cells = cells.iter(world);
        let mount = cells.find(|(_, cell)| cell.0.action == CosBarButton::BoardToggle);
        let mount = mount.unwrap().0;
        world.entity_mut(mount).insert(Hovered(true));
        app.update();
        let world = app.world_mut();
        let mut hint = world.query_filtered::<&Text, With<CosBarCaption>>();
        assert_eq!(hint.single(world).unwrap().0, "Dismount  ( Home )");
    }
}
