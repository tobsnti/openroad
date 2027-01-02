//! Target window — the HUD window shown at the top while an entity is
//! click-selected.
//!
//! The window service builds it from `iftargetwindowex.txt` (the row of
//! `CIFTargetWindow` in `class_layouts.tsv`, layer `standing`): the plates
//! `CIFTargetWindowCommonEnemy` (196x51) for regular targets,
//! `CIFTargetWindowSpecialMob` (196x78, the same art plus a translucent lower
//! strip) for monsters with a rarity class and `CIFTargetWindowPlayer` (196x36)
//! for players, and the close button. One plate is shown at a time. Over them
//! lie the gem, the HP gauge and the name of `iftw_commonenemy.txt`: the gem
//! shows the level gap for monsters (`tw_gem_npc`/`tw_gem_player`/`tw_gem_animal`
//! otherwise), the gauge live [`EntityVitals`] for monsters and for the COS that
//! show theirs ([`has_gauge`]; characterdata max, 0x3057 updates) and the static
//! gold `tw_hp_npc` for NPCs. The player plate carries
//! no gauge at all — none in `iftw_player.txt`, no trough in its art, and remote
//! player HP is not on the wire — so it shows none. The special plate's strip
//! shows a centered `tw_icon_*` + class label (Normal/Champion/Giant/... — the
//! per-spawn rarity byte). Selection ends on despawn, the X button, or Esc (see
//! `toggle_system_window`'s priority), and the window closes with it.
//!
//! Ours (`hud.target_percent`): what is left of the life in percent, on the gauge of a monster
//! and, as the plate of a player has no gauge, behind the name of a member of the party
//! ([`update_target_percent`]).
//!
//! A player in the suit of a job has a page of its own, as in the original [F OpenVSRO,
//! e404152d5]: the window's plate `GDR_TW_JOB_PLAYERWND` (196x58) and over it the controls of
//! `iftw_jobplayer_trijob2.txt`, read from the player's own file once it has loaded. The window
//! grows to the plate and hides the gem and the name of the other pages; the page says the race
//! of the player, its alias, the picture and the title of its job and its level in it, which the
//! answer to the selection (0xB045) tells.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::text::LineHeight;
use bevy::ui_widgets::Activate;
use sro_layout::tree::{Art, IRect, LayoutNode};
use sro_ui::bind::{Bind, LayoutRef, WindowSpec};
use sro_ui::command::{UiCtl, WindowId};
use sro_ui::fit::CutText;
use sro_ui::gauge::GaugeParts;
use sro_ui::skin::ImageButtonStyle;
use sro_ui::windows::{UiAppExt, WindowLook, WindowRoot, Windows};

use packets::agent::job::Job;
use packets::agent::pet::CosKind;
use packets::agent::prelude::SelectEntityResponse;

use crate::assets::resinfo::interface_text::{font_index_px, InterfaceTextAsset};
use crate::assets::textdata::job::{rank_name_key, JobType, RankNameSet};
use crate::assets::FontAssets;
use crate::plugins::config::ClientConfig;
use crate::plugins::cos::CosEntity;
use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
use crate::plugins::foes::WornSuit;
use crate::plugins::hud::buff_viewer::{BuffViewer, Grid};
use crate::plugins::hud::file_window::FileWindows;
use crate::plugins::hud::game_window::scaled;
use crate::plugins::hud::gauge::Glide;
use crate::plugins::hud::layout::{control_by_id, section_with, HudLayouts};
use crate::plugins::hud::magic_state_board::Bearer;
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::scale::text_px;
use crate::plugins::net::entities::{
    CharacterRef, DisplayName, EntityVitals, Gate, MonsterRarity, NetworkEntities, RemoteEntity,
};
use crate::plugins::net::party::PartyRoster;
use crate::plugins::player::structure::SiegeStructure;
use crate::plugins::textdata::{ClientUiStrings, Tables};

// --- Layout -------------------------------------------------------------------
//
// The window service builds the plates and the close button from
// `iftargetwindowex.txt`, which holds the four plates of the `#else` branch of
// `iftargetwindow.txt` and no `#ifdef`: the 2009 branch that `define.txt` picks
// gives its plates rects that do not match their UVs (236x51 over a 236x36
// cut), and whether the original loads this file is [U]. The row of
// `CIFTargetWindow` in `class_layouts.tsv` names it.

const PLATE_COMMON: &str = "GDR_TW_COMMONENEMY";
const PLATE_SPECIAL: &str = "GDR_TW_SPECIALMOBWND";
const PLATE_PLAYER: &str = "GDR_TW_PLAYERWND";
/// The file of the window itself, and its close button.
const WINDOW_FILE: &str = "iftargetwindowex.txt";
const CLOSE: &str = "GDR_TW_CLOSE";
const CLOSE_DDJ: &str = "media://interface/ifcommon/com_windowclose.ddj";
/// The page of an enemy: its gem, its gauge and its name, found by their `ID`
/// as the original does [F OpenVSRO, e404152d5].
const ENEMY_FILE: &str = "iftw_commonenemy.txt";
const ENEMY_CONTROL: &str = "GDR_TWCE_TEXT_ID";
const NAME_ID: i32 = 0;
const GAUGE_ID: i32 = 1;
const GEM_ID: i32 = 10;
/// Centered `[icon] Class` row on the special frame's translucent lower strip
/// (the strip spans rows ~52..72 of the art).
const RARITY_ROW: (f32, f32, f32, f32) = (0.0, 54.0, 196.0, 16.0);
/// The name of the target and the class of a monster carry `FontIndex=0` in every
/// `resinfo/iftw_*.txt`.
const NAME_FONT_SIZE: f32 = font_index_px(0);
const ICON_SIZE: f32 = 16.0;
/// How far before the close button the field of the name ends. **Ours**: in the file, and wider
/// still in the original, it goes on under the button [F OpenVSRO, e404152d5].
const NAME_GAP: i32 = 2;
/// The font of the number on a gauge and the height of its box, those of `GDR_PMI_TXT_HP` in
/// `ifplayerminiinfo.txt`.
const PERCENT_FONT_INDEX: i32 = 1;
const PERCENT_HEIGHT: i32 = 12;

/// What works on the target stands under its plate, `GDR_TW_BUFF`
/// [F OpenVSRO, e404152d5: CIFTargetWindow::SetTarget, CIFTargetWindow::SetTargetStatusIcons].
const EFFECTS: Grid = Grid {
    columns: 8,
    pitch: 23.0,
    picture: 20.0,
    rows: None,
};
const EFFECTS_GAP: f32 = 1.0;

/// The mark of a race, China and Europe, 24x24 (`GetKindredIconPath`, not the small one)
/// [F OpenVSRO, e404152d5].
const KINDRED_DDJ: [&str; 2] = [
    "media://interface/ifcommon/com_kindred_china.ddj",
    "media://interface/ifcommon/com_kindred_europe.ddj",
];

// --- Components / assets ------------------------------------------------------

/// The target window, open while something is selected.
pub struct TargetWindow;

impl WindowSpec for TargetWindow {
    const ID: WindowId = WindowId("target");
    const LAYOUT: LayoutRef = LayoutRef::Class("CIFTargetWindow");
    type Zustand = SelectedEntity;

    fn bind(_: &SelectedEntity, _: &mut Bind) {}
}

#[derive(Component, Clone, Default)]
pub struct TargetWindowRoot;
/// One of the plates, by its key; the one of the target is shown.
#[derive(Component)]
pub struct TwPlate(&'static str);
/// The window has its page of an enemy.
#[derive(Component)]
pub struct EnemyPageMade;
#[derive(Component, Clone, Default)]
pub struct TwNameText;
#[derive(Component, Clone, Default)]
pub struct TwGemIcon;
#[derive(Component, Clone, Default)]
pub struct TwRarityRow;
#[derive(Component, Clone, Default)]
pub struct TwRarityIcon;
#[derive(Component, Clone, Default)]
pub struct TwRarityText;
#[derive(Component, Clone, Default)]
pub struct TwCloseButton;
#[derive(Component, Clone, Default)]
pub struct TwBarFill;
/// The percent of a monster, on the gauge.
#[derive(Component)]
struct TwGaugePercent;
/// The percent of a member of the party, the end of the line of the name.
#[derive(Component)]
struct TwNamePercent;
/// The [`BuffViewer`] of the target.
#[derive(Component, Clone, Default)]
pub struct TwBuffRow;

/// How far a player in the suit of a job has come in it, as the answer to its selection told
/// [F OpenVSRO, e404152d5]. It stays on the player until a later answer says otherwise.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct JobLevel(pub u8);

/// The window has had its page of a player in a suit built, or will not get one.
#[derive(Component)]
pub struct PageMade;

/// The page of a player in a suit: the controls that say something, over the plate
/// `GDR_TW_JOB_PLAYERWND` that the window shows for it.
#[derive(Component)]
pub struct TwJobPage {
    kindred: Entity,
    icon: Entity,
    alias: Option<Entity>,
    title: Option<Entity>,
    grade: Option<Entity>,
}

/// Pre-loaded target window art.
#[derive(Resource)]
pub struct TargetWindowAssets {
    hp: Handle<Image>,
    hp_npc: Handle<Image>,
    gem_npc: Handle<Image>,
    gem_player: Handle<Image>,
    gem_animal: Handle<Image>,
    /// weak2, weak1, normal, strong1, strong2 (level gap ascending).
    gems: [Handle<Image>; 5],
    /// normal, champion, giant, elite, titan, unique.
    icons: [Handle<Image>; 6],
    /// China and Europe, as [`KINDRED_DDJ`].
    kindred: [Handle<Image>; 2],
    /// The picture of a job, by its byte on the wire less one: merchant, thief, hunter.
    jobs: [Handle<Image>; 3],
}

impl TargetWindowAssets {
    fn load(asset_server: &AssetServer) -> Self {
        let tw = |name: &str| asset_server.load(format!("media://interface/targetwindow/{name}"));
        Self {
            hp: tw("tw_hp.ddj"),
            hp_npc: tw("tw_hp_npc.ddj"),
            gem_npc: tw("tw_gem_npc.ddj"),
            gem_player: tw("tw_gem_player.ddj"),
            gem_animal: tw("tw_gem_animal.ddj"),
            gems: [
                tw("tw_gem_weak2.ddj"),
                tw("tw_gem_weak1.ddj"),
                tw("tw_gem_normal.ddj"),
                tw("tw_gem_strong1.ddj"),
                tw("tw_gem_strong2.ddj"),
            ],
            icons: [
                tw("tw_icon_normal.ddj"),
                tw("tw_icon_champion.ddj"),
                tw("tw_icon_giant.ddj"),
                tw("tw_icon_elite.ddj"),
                tw("tw_icon_titan.ddj"),
                tw("tw_icon_unique.ddj"),
            ],
            kindred: KINDRED_DDJ.map(|path| asset_server.load(path)),
            jobs: ["merchant", "thief", "hunter"].map(|job| tw(&format!("tw_job_{job}.ddj"))),
        }
    }

    /// The gem for a `target level - player level` gap (thresholds per the
    /// vanilla behavior): ≤-9 weak2, -8..-3 weak1, -2..2 normal, 3..8 strong1,
    /// ≥9 strong2.
    fn gem(&self, diff: i32) -> &Handle<Image> {
        let index = match diff {
            i32::MIN..=-9 => 0,
            -8..=-3 => 1,
            -2..=2 => 2,
            3..=8 => 3,
            _ => 4,
        };
        &self.gems[index]
    }

    /// The rarity badge for a spawn rarity class (party bit already masked;
    /// enum per skrillax's `EntityRarity`): 1 champion, 3/8 unique, 4 giant,
    /// 5 titan, 6/7 elite.
    fn icon(&self, kind: u8) -> &Handle<Image> {
        let index = match kind {
            1 => 1,
            4 => 2,
            6 | 7 => 3,
            5 => 4,
            3 | 8 => 5,
            _ => 0,
        };
        &self.icons[index]
    }

    /// The mark of the race of a country of the original, 0 China and 1 Europe; none for another.
    fn kindred(&self, country: Option<u32>) -> Option<&Handle<Image>> {
        self.kindred.get(usize::try_from(country?).ok()?)
    }

    fn job(&self, job: Job) -> &Handle<Image> {
        &self.jobs[job as usize - 1]
    }
}

/// Display label for a rarity class (masked), from the string table's six
/// `UIIT_STT_MOB_*` keys (`textuisystem.txt:693-698`). Note that the shipped
/// data itself collides: `_ELITE` (697) and `_STRONG` (698) both read "Elite",
/// so class 7 is *not* "Strong".
///
/// The normal class is named by `UIIT_CTL_WARENETWORK_DETAIL_NORMAL`, and a party monster
/// has `UIIT_STT_PARTYMOB_TARGET` ("(Party)") appended with no space, whatever its class,
/// the normal one too [F OpenVSRO, e404152d5: CIFTargetWindowSpecialMob::SetTargetObject].
/// Only the English of those two, for where no textdata is loaded, is ours.
fn rarity_label(strings: &ClientUiStrings, kind: u8, party: bool) -> String {
    let name = match kind {
        1 => strings.get_or("UIIT_STT_MOB_CHAMPION", "Champion"),
        3 | 8 => strings.get_or("UIIT_STT_MOB_UNIQUE", "Unique"),
        4 => strings.get_or("UIIT_STT_MOB_GIANT", "Giant"),
        5 => strings.get_or("UIIT_STT_MOB_TITAN", "Titan"),
        6 => strings.get_or("UIIT_STT_MOB_ELITE", "Elite"),
        7 => strings.get_or("UIIT_STT_MOB_STRONG", "Elite"),
        _ => strings.get_or("UIIT_CTL_WARENETWORK_DETAIL_NORMAL", "Normal"),
    };
    let suffix = if party {
        strings.get_or("UIIT_STT_PARTYMOB_TARGET", "(Party)")
    } else {
        ""
    };
    format!("{name}{suffix}")
}

/// The atlas crop for a target. Players get their own short plate; monsters keep
/// the rarity-strip frame when they carry a class, otherwise the plain enemy
/// frame. NPCs stay on the enemy frame: which variant the original uses for an
/// NPC is unresolved, and it is entangled with the 196-vs-236 frame-width
/// question. A player in the suit of a job has the plate of
/// a player here as well, under the page of its own that covers it ([`TwJobPage`]).
fn plate_for(kind: &RemoteEntity, has_rarity: bool, cos: Option<&CosEntity>) -> &'static str {
    match has_gauge(kind, cos) {
        false => PLATE_PLAYER,
        true if has_rarity => PLATE_SPECIAL,
        true => PLATE_COMMON,
    }
}

/// Whether the target has a gauge, and with it the plate of an enemy. A player has none, and
/// neither has a pet or a mercenary, but a mount, a transport and who goes along on a quest do
/// [F OpenVSRO, 4999d7a2b].
fn has_gauge(kind: &RemoteEntity, cos: Option<&CosEntity>) -> bool {
    match cos {
        Some(cos) => !cos.kind.is_pet() && cos.kind != CosKind::Fellow,
        None => !matches!(kind, RemoteEntity::Player),
    }
}

/// The bar on the gauge of a target and how full it is: red for a life, and for an NPC the golden
/// one, which is always full.
fn bar_of<'a>(
    assets: &'a TargetWindowAssets,
    kind: &RemoteEntity,
    cos: Option<&CosEntity>,
    vitals: Option<&EntityVitals>,
) -> Option<(&'a Handle<Image>, f32)> {
    let art = match kind {
        _ if !has_gauge(kind, cos) => return None,
        RemoteEntity::Npc if cos.is_none() => &assets.hp_npc,
        _ => &assets.hp,
    };
    Some((art, vitals.map_or(1.0, EntityVitals::fill)))
}

// --- Spawn / cleanup ----------------------------------------------------------

/// The art the window switches between. The window itself opens with a
/// selection ([`open_target_window`]).
pub fn spawn_target_window(mut commands: Commands, asset_server: Res<AssetServer>) {
    commands.insert_resource(TargetWindowAssets::load(&asset_server));
}

/// Open while something is selected; its close button and Escape close it and
/// end the selection ([`wire_close_button`]). A gate that one goes through has none
/// [F OpenVSRO, e404152d5]. The gate of a fortress is a structure with a life and has one.
pub fn open_target_window(
    selected: Res<SelectedEntity>,
    targets: Query<(), (With<RemoteEntity>, Without<Gate>)>,
    mut windows: Windows,
) {
    // on a change only: a window whose file did not load is not asked for again in every frame
    if !selected.is_changed() {
        return;
    }
    let wanted = selected.0.is_some_and(|entity| targets.contains(entity));
    let open = windows.is_open(TargetWindow::ID);
    if wanted && !open {
        windows.open(TargetWindow::ID);
    } else if !wanted && open {
        windows.close(TargetWindow::ID);
    }
}

/// The window was built: its plates and its close button are marked, and the
/// class of a monster and the effects on the target are added. The page of an
/// enemy comes from a file of its own ([`build_enemy_page`]).
pub fn wire_target_window(
    add: On<Add<WindowRoot>>,
    roots: Query<&WindowRoot>,
    controls: Query<(Entity, &UiCtl)>,
    mut nodes: Query<&mut Node>,
    look: Res<WindowLook>,
    fonts: Res<FontAssets>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let root = add.entity;
    if !matches!(roots.get(root), Ok(WindowRoot(id)) if *id == TargetWindow::ID) {
        return;
    }
    commands
        .entity(root)
        .insert((TargetWindowRoot, Name::new("Target Window")));
    // The register puts the window at x 442 of the 1024-wide design space,
    // near its middle; on a wider screen it stays in the middle, as before
    // ([`update_target_window`] keeps it there as its plate changes).
    if let Ok(mut node) = nodes.get_mut(root) {
        node.left = percent(50.0);
    }
    let plates = [PLATE_COMMON, PLATE_SPECIAL, PLATE_PLAYER, PLATE];
    for (entity, ctl) in &controls {
        if ctl.0.window != TargetWindow::ID {
            continue;
        }
        let key = ctl.0.key.0.as_str();
        if key == CLOSE {
            // The data names no art: the original's close button draws its own
            // cross [F OpenVSRO, e404152d5: CIFMainFrame::OnCreate]. It is first
            // in the file, so under the plates unless lifted.
            let image = asset_server.load(CLOSE_DDJ);
            let style = ImageButtonStyle::from_base(&asset_server, CLOSE_DDJ, image.clone());
            let art = ImageNode {
                image,
                image_mode: NodeImageMode::Stretch,
                ..default()
            };
            let mut close = commands.entity(entity);
            close.insert((TwCloseButton, ZIndex(1), art));
            if let Some(style) = style {
                close.insert(style);
            }
        } else if let Some(plate) = plates.into_iter().find(|plate| *plate == key) {
            commands
                .entity(entity)
                .insert((TwPlate(plate), Visibility::Hidden));
        }
    }

    let s = look.scale;
    // centered "[icon] Class" row on the special plate's lower strip
    let (left, top, width, height) = scaled(RARITY_ROW, s);
    let row = Node {
        position_type: PositionType::Absolute,
        left: px(left),
        top: px(top),
        width: px(width),
        height: px(height),
        flex_direction: FlexDirection::Row,
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        column_gap: px(3.0 * s),
        ..default()
    };
    let row = (TwRarityRow, row, Visibility::Hidden, Pickable::IGNORE);
    let row = commands.spawn((row, ChildOf(root))).id();
    let icon = ImageNode {
        image_mode: NodeImageMode::Stretch,
        ..default()
    };
    let size = Node {
        width: px(ICON_SIZE * s),
        height: px(ICON_SIZE * s),
        ..default()
    };
    commands.spawn((TwRarityIcon, icon, size, Pickable::IGNORE, ChildOf(row)));
    let font = TextFont {
        font: fonts.nine.clone().into(),
        font_size: FontSize::Px(text_px(NAME_FONT_SIZE, s)),
        ..default()
    };
    let text = (TwRarityText, Text::default(), font, TextColor(Color::WHITE));
    commands.spawn((text, Pickable::IGNORE, ChildOf(row)));

    let effects = Node {
        position_type: PositionType::Absolute,
        left: px(0.0),
        top: percent(100.0),
        margin: UiRect::top(px(EFFECTS_GAP * s)),
        ..default()
    };
    let viewer = BuffViewer::new(EFFECTS, s);
    commands.spawn((TwBuffRow, viewer, effects, Pickable::IGNORE, ChildOf(root)));
}

/// The gem, the gauge and the name of `iftw_commonenemy.txt`, over the plates.
/// A file that does not load leaves the window without them.
fn build_enemy_page(
    mut windows: FileWindows,
    layouts: Res<HudLayouts>,
    files: Res<Assets<InterfaceTextAsset>>,
    look: Res<WindowLook>,
    roots: Query<Entity, (With<TargetWindowRoot>, Without<EnemyPageMade>)>,
) {
    let Ok(root) = roots.single() else {
        return;
    };
    let Some(page) = layouts.get(ENEMY_FILE, &files) else {
        if layouts.failed(ENEMY_FILE, &windows.asset_server) {
            warn!("target window: {ENEMY_FILE} did not load; the window has no name and no gauge");
            windows.commands.entity(root).insert(EnemyPageMade);
        }
        return;
    };
    windows.commands.entity(root).insert(EnemyPageMade);
    let section = section_with(page, ENEMY_CONTROL);
    let [gem, gauge, name] = [GEM_ID, GAUGE_ID, NAME_ID]
        .map(|id| section.and_then(|section| control_by_id(section, id)));
    let (Some(gem), Some(gauge), Some(name)) = (gem, gauge, name) else {
        warn!("target window: {ENEMY_FILE} lacks the gem, the gauge or the name");
        return;
    };
    let (gem, _) = windows.spawn(&LayoutNode::from_element(gem), root);
    let art = ImageNode {
        image_mode: NodeImageMode::Stretch,
        ..default()
    };
    windows.commands.entity(gem).insert((TwGemIcon, art));
    let gauge = LayoutNode::from_element(gauge);
    let (fill, _) = windows.spawn(&gauge, root);
    windows.commands.entity(fill).insert(TwBarFill);
    if let (_, Some(percent)) = windows.spawn(&percent_label(gauge), root) {
        // the gauge is lower than the digits, so they also lie on the art around it
        let shadow = TextShadow {
            offset: Vec2::splat(look.scale),
            color: Color::BLACK,
        };
        windows
            .commands
            .entity(percent)
            .insert((TwGaugePercent, shadow));
    }
    let mut name = LayoutNode::from_element(name);
    let window = layouts.get(WINDOW_FILE, &files);
    let window = window.and_then(|window| section_with(window, CLOSE));
    if let Some(close) = window.and_then(|window| window.structs.iter().find(|e| e.name == CLOSE)) {
        let end = LayoutNode::from_element(close).rect.x - NAME_GAP;
        name.rect.w = name.rect.w.min(end - name.rect.x);
    }
    if let (_, Some(name)) = windows.spawn(&name, root) {
        let size = text_px(NAME_FONT_SIZE, look.scale);
        let font = TextFont {
            font_size: FontSize::Px(size),
            ..windows.font()
        };
        let percent = (TextSpan::default(), font, LineHeight::Px(size));
        let mut name = windows.commands.entity(name);
        name.insert(TwNameText).with_child((TwNamePercent, percent));
    }
}

/// The label for the number on `gauge`: as wide as it, and in its middle, as the numbers of the
/// player's own gauges. This gauge is lower than a line, so the digits fill the frame that the
/// plate draws around it.
fn percent_label(gauge: LayoutNode) -> LayoutNode {
    let rect = IRect {
        y: gauge.rect.y + (gauge.rect.h - PERCENT_HEIGHT) / 2,
        h: PERCENT_HEIGHT,
        ..gauge.rect
    };
    LayoutNode {
        name: "Target Percent".into(),
        class: "CIFStatic".into(),
        rect,
        art: Art::None,
        font_index: PERCENT_FONT_INDEX,
        halign: 1,
        valign: 1,
        ..gauge
    }
}

/// Attach the close behavior to a freshly built X button.
pub fn wire_close_button(fresh: Query<Entity, Added<TwCloseButton>>, mut commands: Commands) {
    for entity in fresh.iter() {
        commands
            .entity(entity)
            .observe(|_: On<Activate>, mut selected: ResMut<SelectedEntity>| {
                selected.0 = None;
            });
    }
}

pub fn cleanup_target_window(mut windows: Windows, mut commands: Commands) {
    windows.close(TargetWindow::ID);
    commands.remove_resource::<TargetWindowAssets>();
}

// --- Update -------------------------------------------------------------------

fn shown_as(shown: bool) -> Visibility {
    match shown {
        true => Visibility::Inherited,
        false => Visibility::Hidden,
    }
}

/// Drive the window from the selection: the plate of the target, its name, gem,
/// and class, refreshed in place. All writes compare first, so a still
/// target costs a handful of equality checks.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn update_target_window(
    selected: Res<SelectedEntity>,
    assets: Option<Res<TargetWindowAssets>>,
    player_vitals: Res<PlayerVitals>,
    tables: Res<Tables>,
    targets: Query<(
        &DisplayName,
        &RemoteEntity,
        Option<&MonsterRarity>,
        Option<&CharacterRef>,
        Option<&CosEntity>,
        Option<&WornSuit>,
    )>,
    mut root: Query<&mut Node, (With<TargetWindowRoot>, Without<TwPlate>)>,
    mut plates: Query<(&TwPlate, &Node, &mut Visibility), Without<TargetWindowRoot>>,
    names: Query<(Entity, Option<&CutText>), With<TwNameText>>,
    mut gems: Query<&mut ImageNode, (With<TwGemIcon>, Without<TwRarityIcon>)>,
    mut rarity_rows: Query<&mut Visibility, (With<TwRarityRow>, Without<TwPlate>)>,
    mut rarity_icons: Query<&mut ImageNode, (With<TwRarityIcon>, Without<TwGemIcon>)>,
    mut rarity_texts: Query<&mut Text, With<TwRarityText>>,
    jobs: Query<(), With<TwJobPage>>,
    mut commands: Commands,
) {
    let char_data = Some(&tables.character_data);
    let ui_strings = &tables.ui_strings;
    let Some(assets) = assets else {
        return;
    };

    let Some((name, kind, rarity, char_ref, cos, suit)) =
        selected.0.and_then(|entity| targets.get(entity).ok())
    else {
        return;
    };

    // --- Plate: monsters with a class get the taller strip plate, players
    // their own short one; the window takes the size of the plate shown ---
    let rarity = rarity.filter(|_| matches!(kind, RemoteEntity::Monster));
    // a player in a suit has the taller plate of its page, once the page is built
    let wanted = match suit_of(kind, suit).is_some() && !jobs.is_empty() {
        true => PLATE,
        false => plate_for(kind, rarity.is_some(), cos),
    };
    let mut size = None;
    for (plate, node, mut visibility) in &mut plates {
        let shown = plate.0 == wanted;
        if shown {
            size = Some((node.width, node.height));
        }
        visibility.set_if_neq(shown_as(shown));
    }
    // the middle of the window stays in the middle of the screen
    if let (Ok(mut node), Some((Val::Px(w), height))) = (root.single_mut(), size) {
        let (width, left) = (px(w), px(-w / 2.0));
        if node.width != width || node.height != height || node.margin.left != left {
            node.width = width;
            node.height = height;
            node.margin.left = left;
        }
    }

    // --- Name ---
    if let Ok((text, shown)) = names.single() {
        if shown.is_none_or(|shown| shown.0 != name.0) {
            commands.entity(text).insert(CutText(name.0.clone()));
        }
    }

    // --- Ring gem: level gap for monsters, kind gem for NPCs/players ---
    let target_level = char_ref
        .and_then(|r| char_data.as_ref()?.get(&(r.0 as i32))?.level())
        .filter(|_| matches!(kind, RemoteEntity::Monster));
    if let Ok(mut gem) = gems.single_mut() {
        let wanted = match kind {
            // The NPC gem announces a dialog, and no COS has one. Theirs is this, with a gauge
            // and without [F OpenVSRO, 4999d7a2b].
            _ if cos.is_some() => &assets.gem_animal,
            RemoteEntity::Player => &assets.gem_player,
            RemoteEntity::Npc => &assets.gem_npc,
            _ => target_level.map_or(&assets.gems[2], |level| {
                assets.gem(level as i32 - player_vitals.level as i32)
            }),
        };
        if gem.image != *wanted {
            gem.image = wanted.clone();
        }
    }

    // --- Class strip: "[icon] Normal/Champion/Giant/..." (monsters only) ---
    if let Ok(mut row_visibility) = rarity_rows.single_mut() {
        match rarity {
            Some(r) => {
                if let Ok(mut icon) = rarity_icons.single_mut() {
                    let wanted = assets.icon(r.kind());
                    if icon.image != *wanted {
                        icon.image = wanted.clone();
                    }
                }
                if let Ok(mut text) = rarity_texts.single_mut() {
                    let label = rarity_label(&ui_strings, r.kind(), r.party());
                    if text.0 != label {
                        text.0 = label;
                    }
                }
                row_visibility.set_if_neq(Visibility::Inherited);
            }
            None => {
                row_visibility.set_if_neq(Visibility::Hidden);
            }
        }
    }
}

/// The gauge: a monster has its life on it, an NPC is static and shows it full. It glides with
/// `hud.gauge_glide`, but not from one target to the next.
fn update_target_gauge(
    selected: Res<SelectedEntity>,
    assets: Option<Res<TargetWindowAssets>>,
    config: Option<Res<ClientConfig>>,
    targets: Query<(&RemoteEntity, Option<&EntityVitals>, Option<&CosEntity>)>,
    mut tracks: Query<(Entity, &GaugeParts, &mut Visibility), With<TwBarFill>>,
    mut gauges: Query<&mut Glide>,
    kids: Query<&Children>,
    mut arts: Query<&mut ImageNode>,
    mut commands: Commands,
) {
    let target = selected.0.and_then(|target| targets.get(target).ok());
    let (Some(assets), Some((kind, vitals, cos)), Ok((track, parts, mut visibility))) =
        (assets, target, tracks.single_mut())
    else {
        return;
    };
    // The player plate has no gauge at all — no gauge control in
    // `iftw_player.txt`, no trough in the art — and remote player HP is not
    // on the wire either, so it is hidden rather than drawn full.
    let bar = bar_of(&assets, kind, cos, vitals);
    visibility.set_if_neq(shown_as(bar.is_some()));
    let Some((art, share)) = bar else {
        return;
    };
    // of the bar and of the pale one under it
    for part in kids.iter_descendants(track) {
        if let Ok(mut image) = arts.get_mut(part) {
            if image.image != *art {
                image.image = art.clone();
            }
        }
    }
    let glides = config.is_some_and(|config| config.hud.gauge_glide);
    // a life that is told late is no loss either
    let whose = selected.0.filter(|_| vitals.is_some()).map(Entity::to_bits);
    match gauges.get_mut(parts.crop()) {
        Ok(mut gauge) => {
            gauge.set_if_neq(gauge.follow(whose, share, glides));
        }
        Err(_) => {
            commands.entity(parts.crop()).insert(Glide::at(share));
        }
    }
}

/// What is left of the life of a target in percent, where the client knows it: of a monster by the
/// maximum of its row and class, of a member of the party by the tens that the party is told. Who
/// lives has one percent at least.
fn percent_left(
    kind: &RemoteEntity,
    name: &str,
    vitals: Option<&EntityVitals>,
    roster: Option<&PartyRoster>,
) -> Option<u64> {
    match kind {
        RemoteEntity::Monster => {
            let EntityVitals { hp, max_hp } = *vitals.filter(|vitals| vitals.max_hp > 0)?;
            let cut_off = u64::from(hp) * 100 / u64::from(max_hp);
            Some(cut_off.clamp(u64::from(hp > 0), 100))
        }
        RemoteEntity::Player => {
            let mut members = roster?.members.iter();
            let member = members.find(|member| member.name.as_deref() == Some(name))?;
            Some(u64::from(member.hp_mp()?.hp_percent()).min(100))
        }
        _ => None,
    }
}

/// Writes the percent of the target (`hud.target_percent`), and nothing where it is not known.
fn update_target_percent(
    selected: Res<SelectedEntity>,
    config: Option<Res<ClientConfig>>,
    roster: Option<Res<PartyRoster>>,
    targets: Query<(&RemoteEntity, &DisplayName, Option<&EntityVitals>)>,
    mut on_gauge: Query<&mut Text, With<TwGaugePercent>>,
    mut behind_name: Query<&mut TextSpan, With<TwNamePercent>>,
) {
    let on = config.is_none_or(|config| config.hud.target_percent);
    let target = selected.0.filter(|_| on);
    let (mut gauge, mut name) = (String::new(), String::new());
    if let Some((kind, called, vitals)) = target.and_then(|target| targets.get(target).ok()) {
        if let Some(percent) = percent_left(kind, &called.0, vitals, roster.as_deref()) {
            match kind {
                RemoteEntity::Player => name = format!(" {percent}%"),
                _ => gauge = format!("{percent}%"),
            }
        }
    }
    for mut text in &mut on_gauge {
        if text.0 != gauge {
            text.0.clone_from(&gauge);
        }
    }
    for mut span in &mut behind_name {
        if span.0 != name {
            span.0.clone_from(&name);
        }
    }
}

/// Whose effects stand under the plate: those of a player, a monster or a pet. A structure and
/// somebody to talk to have no viewer
/// [F OpenVSRO, e404152d5: CIFTargetWindow::SetTarget].
pub fn bind_target_effects(
    selected: Res<SelectedEntity>,
    targets: Query<(&RemoteEntity, Has<CosEntity>, Has<SiegeStructure>)>,
    mut viewers: Query<&mut BuffViewer, With<TwBuffRow>>,
) {
    let has_viewer = |&body: &Entity| {
        targets.get(body).is_ok_and(|(kind, is_cos, is_structure)| {
            let fights = matches!(kind, RemoteEntity::Player | RemoteEntity::Monster);
            is_cos || fights && !is_structure
        })
    };
    let bearer = selected.0.filter(has_viewer).map(|body| Bearer {
        body,
        is_own_pet: false,
    });
    for mut viewer in &mut viewers {
        viewer.bearer = bearer;
    }
}

// --- The page of a player in the suit of a job --------------------------------

/// The plate is one of the window's own ([`TargetWindow`]), and the controls lie
/// in `iftw_jobplayer_trijob2.txt` [V PK2]. The page finds them by their `ID`, as
/// the original does [F OpenVSRO, e404152d5].
const PLATE: &str = "GDR_TW_JOB_PLAYERWND";
const PAGE_FILE: &str = "iftw_jobplayer_trijob2.txt";
/// A control of the page, to find its section by.
const PAGE_CONTROL: &str = "GDR_TWJP_JOB_ALIAS";
const ALIAS: i32 = 1;
const JOB_ICON: i32 = 10;
const JOB_TITLE: i32 = 11;
const JOB_GRADE: i32 = 12;
const KINDRED: i32 = 20;

/// The job whose suit the target wears, if it is a player. A pet that wears the suit of its owner
/// has no page of its own [F OpenVSRO, e404152d5].
fn suit_of(kind: &RemoteEntity, suit: Option<&WornSuit>) -> Option<Job> {
    suit.filter(|_| matches!(kind, RemoteEntity::Player))
        .map(|suit| suit.0)
}

fn request_page_layouts(mut layouts: ResMut<HudLayouts>, asset_server: Res<AssetServer>) {
    for file in [ENEMY_FILE, PAGE_FILE] {
        layouts.request(&asset_server, file);
    }
}

/// The level in its job that the selection of a player in a suit tells. A later answer that tells of
/// none takes it away again.
fn remember_job_level(
    mut responses: MessageReader<SelectEntityResponse>,
    index: Res<NetworkEntities>,
    mut commands: Commands,
) {
    for response in responses.read() {
        let Some(entity) = index.get(response.unique_id) else {
            continue;
        };
        match response.player_job() {
            Some((_, level)) => commands.entity(entity).try_insert(JobLevel(level)),
            None => commands.entity(entity).try_remove::<JobLevel>(),
        };
    }
}

/// Builds the page when its file has loaded. A file that does not load leaves the window as it
/// is, where a player in a suit has the plate of any player.
fn build_job_page(
    mut windows: FileWindows,
    layouts: Res<HudLayouts>,
    files: Res<Assets<InterfaceTextAsset>>,
    roots: Query<Entity, (With<TargetWindowRoot>, Without<PageMade>)>,
) {
    let Ok(root) = roots.single() else {
        return;
    };
    let Some(page) = layouts.get(PAGE_FILE, &files) else {
        if layouts.failed(PAGE_FILE, &windows.asset_server) {
            warn!("target window: {PAGE_FILE} did not load; a player in a suit has the plate of any player");
            windows.commands.entity(root).insert(PageMade);
        }
        return;
    };
    windows.commands.entity(root).insert(PageMade);
    let section = section_with(page, PAGE_CONTROL);
    let controls = [KINDRED, JOB_ICON, ALIAS, JOB_TITLE, JOB_GRADE]
        .map(|id| section.and_then(|section| control_by_id(section, id)));
    let [Some(kindred), Some(icon), Some(alias), Some(title), Some(grade)] = controls else {
        warn!("target window: {PAGE_FILE} lacks the controls of the page of a player in a suit");
        return;
    };

    // after the plates, so over them; the close button is lifted over all
    let node = (
        Name::new("Target Window Job Page"),
        Node {
            position_type: PositionType::Absolute,
            left: px(0.0),
            top: px(0.0),
            ..default()
        },
        Visibility::Hidden,
        Pickable::IGNORE,
        ChildOf(root),
    );
    let host = windows.commands.spawn(node).id();
    let [(kindred, _), (icon, _)] =
        [kindred, icon].map(|control| windows.spawn(&LayoutNode::from_element(control), host));
    for picture in [kindred, icon] {
        let art = ImageNode {
            image_mode: NodeImageMode::Stretch,
            ..default()
        };
        windows
            .commands
            .entity(picture)
            .insert((art, Visibility::Hidden));
    }
    let [alias, title, grade] = [alias, title, grade]
        .map(|control| windows.spawn(&LayoutNode::from_element(control), host).1);
    let page = TwJobPage {
        kindred,
        icon,
        alias,
        title,
        grade,
    };
    windows.commands.entity(host).insert(page);
}

/// What the page says now, to write it when it changes and not in every frame.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Told {
    page: Entity,
    job: Job,
    level: Option<u8>,
    country: Option<u32>,
    alias: String,
}

/// What `update_job_page` writes.
#[derive(SystemParam)]
struct PageParts<'w, 's> {
    visibilities: Query<'w, 's, &'static mut Visibility>,
    texts: Query<'w, 's, &'static mut Text>,
    images: Query<'w, 's, &'static mut ImageNode>,
    /// What the pages of the others have in the place of the page of a player in a suit.
    others: Query<'w, 's, Entity, Or<(With<TwGemIcon>, With<TwNameText>)>>,
}

impl PageParts<'_, '_> {
    fn show(&mut self, entity: Entity, shown: bool) {
        let wanted = match shown {
            true => Visibility::Inherited,
            false => Visibility::Hidden,
        };
        if let Ok(mut visibility) = self.visibilities.get_mut(entity) {
            visibility.set_if_neq(wanted);
        }
    }

    fn say(&mut self, entity: Option<Entity>, words: &str) {
        let text = entity.and_then(|entity| self.texts.get_mut(entity).ok());
        if let Some(mut text) = text.filter(|text| text.0 != words) {
            text.0 = words.to_owned();
        }
    }

    fn picture(&mut self, entity: Entity, art: Option<&Handle<Image>>) {
        if let (Some(art), Ok(mut image)) = (art, self.images.get_mut(entity)) {
            if image.image != *art {
                image.image = art.clone();
            }
        }
        self.show(entity, art.is_some());
    }
}

/// The title of a level of a job in the words of the country of the player, the Chinese ones for 0
/// and the European ones for 1 and none for another [F OpenVSRO, e404152d5].
fn job_title(strings: &ClientUiStrings, job: Job, level: u8, country: Option<u32>) -> String {
    let set = match country {
        Some(0) => RankNameSet::Chinese,
        Some(1) => RankNameSet::European,
        _ => return String::new(),
    };
    let key = JobType::from_wire(job as u8).and_then(|job| rank_name_key(job, level, set));
    let title = key.and_then(|key| strings.get(&key));
    title.unwrap_or_default().to_owned()
}

fn job_grade(strings: &ClientUiStrings, level: u8) -> String {
    format!("{level} {}", strings.get_or("UIIT_STT_GRADE", "Grade"))
}

/// Shows the page for a selected player in a suit, and says its race, alias, job and level.
/// Everywhere else the page is away, and the gem and the name are back.
#[allow(clippy::type_complexity)]
fn update_job_page(
    selected: Res<SelectedEntity>,
    assets: Option<Res<TargetWindowAssets>>,
    tables: Res<Tables>,
    targets: Query<(
        &RemoteEntity,
        &DisplayName,
        Option<&WornSuit>,
        Option<&JobLevel>,
        Option<&CharacterRef>,
    )>,
    pages: Query<(Entity, &TwJobPage)>,
    mut parts: PageParts,
    mut told: Local<Option<Told>>,
) {
    let (Ok((page_entity, page)), Some(assets)) = (pages.single(), assets) else {
        return;
    };
    let wanted = selected.0.and_then(|entity| {
        let (kind, name, suit, level, character) = targets.get(entity).ok()?;
        let country = character
            .and_then(|character| tables.character_data.get(&(character.0 as i32))?.country());
        Some(Told {
            page: page_entity,
            job: suit_of(kind, suit)?,
            level: level.map(|level| level.0),
            country,
            alias: name.0.clone(),
        })
    });
    if *told == wanted {
        return;
    }
    parts.show(page_entity, wanted.is_some());
    let others: Vec<_> = parts.others.iter().collect();
    for other in others {
        parts.show(other, wanted.is_none());
    }
    if let Some(now) = &wanted {
        let strings = &tables.ui_strings;
        parts.picture(page.kindred, assets.kindred(now.country));
        parts.picture(page.icon, Some(assets.job(now.job)));
        parts.say(page.alias, &format!("*{}", now.alias));
        let title = now
            .level
            .map(|level| job_title(strings, now.job, level, now.country));
        parts.say(page.title, title.as_deref().unwrap_or_default());
        let grade = now.level.map(|level| job_grade(strings, level));
        parts.say(page.grade, grade.as_deref().unwrap_or_default());
    }
    *told = wanted;
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::entity_spawn::Pass;
    use packets::agent::party::PartyMemberCore;

    use super::*;
    use crate::assets::textdata::characterdata::{CharacterData, CharacterDataRow, StructureKind};
    use crate::plugins::hud::window_smoke::{hud_app, plant_tree};
    use crate::plugins::net::entities::{NetworkEntitiesPlugin, NetworkId};
    use crate::plugins::textdata::ClientCharacterData;

    /// The strip with the class is what the taller plate has more, so a click on it does not
    /// reach the world.
    #[test]
    fn the_class_of_a_monster_stands_on_its_plate() {
        // the plates of `iftargetwindowex.txt`: the common one 51 high, the special one 78
        let (_, top, _, height) = RARITY_ROW;
        assert!(51.0 <= top && top + height <= 78.0);
    }

    /// Every player and every NPC used to render with the monster frame, because
    /// the selection only looked at whether a rarity component was present.
    #[test]
    fn players_get_the_player_plate_and_monsters_keep_theirs() {
        assert_eq!(plate_for(&RemoteEntity::Player, false, None), PLATE_PLAYER);
        // Rarity is attached to every spawn from a characterdata fallback, so a
        // player carrying one must still not get the monster strip plate.
        assert_eq!(plate_for(&RemoteEntity::Player, true, None), PLATE_PLAYER);
        assert_eq!(plate_for(&RemoteEntity::Monster, true, None), PLATE_SPECIAL);
        assert_eq!(plate_for(&RemoteEntity::Monster, false, None), PLATE_COMMON);
        // NPCs stay on the enemy plate for now.
        assert_eq!(plate_for(&RemoteEntity::Npc, false, None), PLATE_COMMON);
    }

    /// ShinMoo can die on the way, so who leads him sees how much life he has left. A shopkeeper
    /// keeps the full one of an NPC, and a pet and a mercenary have none.
    #[test]
    fn who_goes_along_on_a_quest_shows_its_life() {
        let (app, ..) = page_app();
        let assets = app.world().resource::<TargetWindowAssets>();
        let hurt = EntityVitals {
            hp: 30,
            max_hp: 100,
        };
        for (kind, plate, bar) in [
            (CosKind::Follower, PLATE_COMMON, Some((&assets.hp, 0.3))),
            (CosKind::Assaulter, PLATE_COMMON, Some((&assets.hp, 0.3))),
            (CosKind::GrowthPet, PLATE_PLAYER, None),
            (CosKind::GrabPet, PLATE_PLAYER, None),
            (CosKind::Fellow, PLATE_PLAYER, None),
        ] {
            let owner_uid = Some(7);
            let cos = CosEntity { kind, owner_uid };
            let cos = Some(&cos);
            let shown = bar_of(assets, &RemoteEntity::Npc, cos, Some(&hurt));
            assert_eq!(shown, bar, "{kind:?}");
            assert_eq!(plate_for(&RemoteEntity::Npc, false, cos), plate);
        }
        let shopkeeper = bar_of(assets, &RemoteEntity::Npc, None, None);
        assert_eq!(shopkeeper, Some((&assets.hp_npc, 1.0)));
    }

    /// A monster has its percent on the gauge and a member of the party behind the name; a player
    /// who is in no party with us, and a monster whose maximum is not known, have none.
    #[test]
    fn the_percent_stands_where_the_life_is_known() {
        let mut app = App::new();
        app.init_resource::<SelectedEntity>()
            .add_systems(Update, update_target_percent);
        let member = PartyMemberCore {
            name: Some("Fox".into()),
            // the HP in the low nibble, one more than its tens
            hp_mp: Some(0xA9),
            ..default()
        };
        app.insert_resource(PartyRoster {
            members: vec![member],
            ..default()
        });
        let world = app.world_mut();
        world.spawn((TwGaugePercent, Text::default()));
        world.spawn((TwNamePercent, TextSpan::default()));
        let called = |name: &str| DisplayName(name.into());
        let life = |hp| EntityVitals { hp, max_hp: 1000 };
        let monster = RemoteEntity::Monster;
        let targets = [
            world.spawn((monster, called("Ghost"), life(1000))).id(),
            world.spawn((monster, called("Ghost"), life(629))).id(),
            world.spawn((monster, called("Ghost"), life(1))).id(),
            world.spawn((monster, called("Ghost"), life(0))).id(),
            world.spawn((monster, called("Fox"))).id(),
            world.spawn((RemoteEntity::Player, called("Fox"))).id(),
            world.spawn((RemoteEntity::Player, called("Owl"))).id(),
        ];
        let said = targets.map(|target| {
            app.world_mut().resource_mut::<SelectedEntity>().0 = Some(target);
            app.update();
            let world = app.world_mut();
            let mut gauge = world.query_filtered::<&Text, With<TwGaugePercent>>();
            let gauge = gauge.single(world).unwrap().0.clone();
            let mut name = world.query_filtered::<&TextSpan, With<TwNamePercent>>();
            (gauge, name.single(world).unwrap().0.clone())
        });
        let said = said.each_ref().map(|(g, n)| (g.as_str(), n.as_str()));
        let nothing = ("", "");
        let monsters = [("100%", ""), ("62%", ""), ("1%", ""), ("0%", "")];
        assert_eq!(said[..4], monsters);
        assert_eq!(said[4..], [nothing, ("", " 80%"), nothing]);
    }

    /// `UIIT_STT_MOB_STRONG` (class 7) reads "Elite" in the shipped data, the
    /// same as `_ELITE` (class 6). We printed "Strong", which no key supplies.
    #[test]
    fn rarity_labels_follow_the_string_table() {
        let strings = ClientUiStrings::default(); // no table loaded -> fallbacks
        assert_eq!(rarity_label(&strings, 6, false), "Elite");
        assert_eq!(rarity_label(&strings, 7, false), "Elite");
        assert_eq!(rarity_label(&strings, 1, false), "Champion");
        assert_eq!(rarity_label(&strings, 3, false), "Unique");
        assert_eq!(rarity_label(&strings, 8, false), "Unique");
        assert_eq!(rarity_label(&strings, 4, false), "Giant");
        assert_eq!(rarity_label(&strings, 5, false), "Titan");
        assert_eq!(rarity_label(&strings, 0, false), "Normal");
        assert_eq!(rarity_label(&strings, 1, true), "Champion(Party)");
    }

    /// A normal party monster shows its class and the suffix too, and the words are the data's.
    #[test]
    fn a_normal_party_monster_is_named_by_the_data() {
        let strings = ClientUiStrings::from_rows(&[
            ("UIIT_CTL_WARENETWORK_DETAIL_NORMAL", "General"),
            ("UIIT_STT_PARTYMOB_TARGET", "(Group)"),
        ]);
        assert_eq!(rarity_label(&strings, 0, true), "General(Group)");
        assert_eq!(rarity_label(&strings, 0, false), "General");
    }

    /// A player, a monster and a pet have a viewer of their effects, and a structure and somebody to
    /// talk to have none.
    #[test]
    fn who_fights_has_a_viewer_and_a_structure_and_a_shopkeeper_have_none() {
        let mut app = App::new();
        app.init_resource::<SelectedEntity>()
            .add_systems(Update, bind_target_effects);
        let world = app.world_mut();
        world.spawn((TwBuffRow, BuffViewer::default()));
        let [player, monster, shopkeeper] = [
            RemoteEntity::Player,
            RemoteEntity::Monster,
            RemoteEntity::Npc,
        ]
        .map(|kind| world.spawn(kind).id());
        let pet = CosEntity {
            kind: CosKind::GrowthPet,
            owner_uid: None,
        };
        let pet = world.spawn((RemoteEntity::Npc, pet)).id();
        let gate = SiegeStructure::new(46, 0, StructureKind::Gate);
        let gate = world.spawn((RemoteEntity::Monster, gate)).id();
        let mut bearer_with = |selected: Option<Entity>| {
            app.world_mut().resource_mut::<SelectedEntity>().0 = selected;
            app.update();
            let world = app.world_mut();
            let mut viewers = world.query::<&BuffViewer>();
            let bearer = viewers.single(world).expect("one viewer").bearer;
            bearer.map(|bearer| bearer.body)
        };
        for who in [player, monster, pet] {
            assert_eq!(bearer_with(Some(who)), Some(who));
        }
        for who in [Some(shopkeeper), Some(gate), None] {
            assert_eq!(bearer_with(who), None);
        }
    }

    /// A player in the suit of a thief, of level 4 in its job, and a monster, and the page of a window
    /// that has them selected one after the other.
    fn page_app() -> (App, Entity, Entity) {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>()
        .init_resource::<SelectedEntity>()
        .init_resource::<Tables>()
        .add_systems(Update, update_job_page);
        let assets = TargetWindowAssets::load(app.world().resource::<AssetServer>());
        app.insert_resource(assets);
        let row = crate::assets::textdata::test_row::<CharacterDataRow>(vec!["0".into(); 105]);
        let mut tables = app.world_mut().resource_mut::<Tables>();
        tables.character_data =
            ClientCharacterData::from_table(CharacterData([(1907, row)].into()));
        tables.ui_strings = ClientUiStrings::from_rows(&[
            ("UIIT_STT_CLASS_THIEF_4", "Silkroad Thief"),
            ("UIIT_STT_GRADE", "Level"),
        ]);

        let world = app.world_mut();
        let [kindred, icon] = [(); 2].map(|()| {
            let hidden = (ImageNode::default(), Visibility::Hidden);
            world.spawn(hidden).id()
        });
        let [alias, title, grade] = [(); 3].map(|()| world.spawn(Text::default()).id());
        let page = TwJobPage {
            kindred,
            icon,
            alias: Some(alias),
            title: Some(title),
            grade: Some(grade),
        };
        world.spawn((page, Visibility::Hidden));
        world.spawn((TwGemIcon, Visibility::Inherited));
        world.spawn((TwNameText, Visibility::Inherited));
        let who = (DisplayName("Fox".into()), CharacterRef(1907));
        let thief = (RemoteEntity::Player, WornSuit(Job::Thief), JobLevel(4));
        let thief = world.spawn((who.clone(), thief)).id();
        let monster = world.spawn((who, RemoteEntity::Monster)).id();
        (app, thief, monster)
    }

    /// What the page and the plate of the others show.
    fn on_show(app: &mut App) -> (Visibility, [Visibility; 2]) {
        let world = app.world_mut();
        let mut pages = world.query_filtered::<&Visibility, With<TwJobPage>>();
        let mut others =
            world.query_filtered::<&Visibility, Or<(With<TwGemIcon>, With<TwNameText>)>>();
        let page = *pages.single(world).unwrap();
        let others: Vec<_> = others.iter(world).copied().collect();
        let others: [Visibility; 2] = others.try_into().unwrap();
        (page, others)
    }

    /// A player in a suit that is selected has the page: its race, its alias with the star, the
    /// picture and the title of its job and its level in it. Nothing else has it, and the gem and
    /// the name come back.
    #[test]
    fn a_player_in_a_suit_has_a_page_of_its_own() {
        let (mut app, thief, monster) = page_app();
        app.update();
        assert_eq!(on_show(&mut app).0, Visibility::Hidden);

        app.world_mut().resource_mut::<SelectedEntity>().0 = Some(thief);
        app.update();
        let hidden = Visibility::Hidden;
        assert_eq!(on_show(&mut app), (Visibility::Inherited, [hidden; 2]));
        let world = app.world_mut();
        let mut pages = world.query::<&TwJobPage>();
        let page = pages.single(world).unwrap();
        let said = |entity: Option<Entity>| world.get::<Text>(entity.unwrap()).unwrap().0.clone();
        let words = [page.alias, page.title, page.grade].map(said);
        assert_eq!(words, ["*Fox", "Silkroad Thief", "4 Level"]);
        let assets = world.resource::<TargetWindowAssets>();
        let art = |entity| world.get::<ImageNode>(entity).unwrap().image.clone();
        assert_eq!(art(page.kindred), assets.kindred[0]);
        assert_eq!(art(page.icon), assets.jobs[1]);

        app.world_mut().resource_mut::<SelectedEntity>().0 = Some(monster);
        app.update();
        assert_eq!(on_show(&mut app), (hidden, [Visibility::Inherited; 2]));
    }

    /// The answer to the selection of a player tells its level in its job, and a later one that tells
    /// of none takes it away.
    #[test]
    fn the_selection_of_a_player_in_a_suit_tells_its_level_in_the_job() {
        let mut app = App::new();
        app.add_plugins(NetworkEntitiesPlugin)
            .add_systems(Update, remember_job_level);
        let player = app.world_mut().spawn(NetworkId(7)).id();
        let level = |app: &App| app.world().get::<JobLevel>(player).copied();
        app.world_mut()
            .write_message(SelectEntityResponse::player(7, 2, Some(9)));
        app.update();
        assert_eq!(level(&app), Some(JobLevel(9)));

        app.world_mut()
            .write_message(SelectEntityResponse::player(7, 4, None));
        app.update();
        assert_eq!(level(&app), None);
    }

    /// The real HUD opens the window for a selected player and builds the page over the window's
    /// plate of the page, and a player in a suit has the level that the answer to its selection tells.
    #[test]
    fn the_page_is_built_from_the_files_and_says_the_level_of_the_answer() {
        let mut app = hud_app();
        let controls = [
            ("GDR_TWJP_KINDRED_MARK", KINDRED),
            ("GDR_TWJP_JOB_ALIAS", ALIAS),
            ("GDR_TWJP_JOB_ICON", JOB_ICON),
            ("GDR_TWJP_JOB_GRADENAME", JOB_TITLE),
            ("GDR_TWJP_JOB_GRADE", JOB_GRADE),
        ];
        plant_tree(&mut app, PAGE_FILE, &controls);
        let hunter = (NetworkId(7), RemoteEntity::Player, WornSuit(Job::Hunter));
        let hunter = app
            .world_mut()
            .spawn((hunter, DisplayName("Owl".into())))
            .id();
        app.world_mut().resource_mut::<SelectedEntity>().0 = Some(hunter);
        app.update();
        app.update();
        let plates = [PLATE_COMMON, PLATE_SPECIAL, PLATE_PLAYER, PLATE, CLOSE].map(|key| (key, 1));
        plant_tree(&mut app, "iftargetwindowex.txt", &plates);
        plant_tree(&mut app, "ginterface.txt", &[]);
        // the window asks once a selection changes, and its load may have failed by now
        app.world_mut()
            .resource_mut::<SelectedEntity>()
            .set_changed();
        let answer = SelectEntityResponse::player(7, 3, Some(6));
        app.world_mut().write_message(answer);
        for _ in 0..5 {
            app.update();
        }
        let world = app.world_mut();
        let mut pages = world.query::<&TwJobPage>();
        let page = pages.single(world).expect("the page is built");
        let said = |entity: Option<Entity>| world.get::<Text>(entity.unwrap()).unwrap().0.clone();
        assert_eq!([page.alias, page.grade].map(said), ["*Owl", "6 Grade"]);
        let mut plates = world.query::<(&TwPlate, &Visibility)>();
        let shown = plates
            .iter(world)
            .filter(|(_, shown)| **shown != Visibility::Hidden);
        let shown: Vec<_> = shown.map(|(plate, _)| plate.0).collect();
        assert_eq!(
            shown,
            [PLATE],
            "a player in a suit has the plate of its page"
        );
    }

    /// A click from one target straight on the next keeps the window: it is not
    /// closed and built again, only what it shows changes.
    #[test]
    fn the_next_target_keeps_the_window() {
        let mut app = hud_app();
        let [a, b] = [1, 2].map(|id| {
            let target = (NetworkId(id), RemoteEntity::Monster);
            app.world_mut().spawn(target).id()
        });
        app.world_mut().resource_mut::<SelectedEntity>().0 = Some(a);
        app.update();
        app.update();
        let plates = [PLATE_COMMON, PLATE_SPECIAL, PLATE_PLAYER, PLATE, CLOSE].map(|key| (key, 1));
        plant_tree(&mut app, "iftargetwindowex.txt", &plates);
        plant_tree(&mut app, "ginterface.txt", &[]);
        // the window asks once a selection changes, and its load may have failed by now
        let root_for = |app: &mut App, target| {
            app.world_mut().resource_mut::<SelectedEntity>().0 = Some(target);
            for _ in 0..5 {
                app.update();
            }
            let world = app.world_mut();
            let mut roots = world.query_filtered::<Entity, With<TargetWindowRoot>>();
            roots.single(world).expect("the window stands")
        };
        let first = root_for(&mut app, a);
        assert_eq!(root_for(&mut app, b), first);
    }

    /// The gate of a town has no window, and the gate of a fortress, which is struck, has one
    /// [F OpenVSRO, e404152d5].
    #[test]
    fn only_a_gate_with_a_life_has_a_window() {
        let mut app = hud_app();
        let town_gate = Gate {
            pass: Pass::EVERYBODY,
            opened_with: 0,
        };
        let town_gate = (NetworkId(1), RemoteEntity::Npc, town_gate);
        let town_gate = app.world_mut().spawn(town_gate).id();
        let fortress_gate = SiegeStructure::new(46, 0, StructureKind::Gate);
        let fortress_gate = (NetworkId(2), RemoteEntity::Monster, fortress_gate);
        let fortress_gate = app.world_mut().spawn(fortress_gate).id();
        let has_window = |app: &mut App, target| {
            let world = app.world_mut();
            world.resource_mut::<SelectedEntity>().0 = Some(target);
            // no whole frame: without the file of its layout the window would close in it
            world.run_system_once(open_target_window).unwrap();
            let asked = |windows: Windows| windows.is_open(TargetWindow::ID);
            world.run_system_once(asked).unwrap()
        };
        assert!(!has_window(&mut app, town_gate));
        assert!(has_window(&mut app, fortress_gate));
        assert!(!has_window(&mut app, town_gate));
    }

    /// `update_target_window` now writes `Visibility` through three queries that
    /// Bevy only proves disjoint at system-init time, so run it once in an `App`:
    /// a missing `Without` is a B0001 panic on the first frame in `GameWorld`,
    /// which no unit test on the helpers would catch.
    #[test]
    fn the_update_system_has_no_conflicting_queries() {
        let mut app = App::new();
        app.init_resource::<SelectedEntity>()
            .init_resource::<PlayerVitals>()
            .init_resource::<crate::plugins::textdata::Tables>()
            .add_systems(Update, (update_target_window, update_target_gauge));
        app.update();
    }
}

/// Self-registration for the target window (#558). The HUD registry holds one line per
/// window, so two windows landing in the same lap no longer collide on it.
pub struct TargetWindowPlugin;

impl Plugin for TargetWindowPlugin {
    fn build(&self, app: &mut App) {
        use crate::scenes::SceneState;

        app.add_window::<TargetWindow>()
            .add_observer(wire_target_window)
            .add_systems(
                OnEnter(SceneState::GameWorld),
                (spawn_target_window, request_page_layouts),
            )
            .add_systems(OnExit(SceneState::GameWorld), cleanup_target_window)
            .add_systems(
                Update,
                (
                    open_target_window,
                    build_enemy_page,
                    wire_close_button,
                    update_target_window,
                    update_target_gauge,
                    update_target_percent,
                    bind_target_effects,
                    (remember_job_level, build_job_page, update_job_page).chain(),
                )
                    .run_if(super::hud_scenes),
            );
    }
}
