//! Item hover tooltip.
//!
//! Its rows are those of the original's `GDR_HELPBUBBLEWND`
//! (`ginterface.txt:337`, `CIFHelperBubbleWindow`), which says there what an
//! item is: `FontIndex` 0, 18 high, and the bubble as wide as the widest of
//! them [F OpenVSRO, e404152d5]. The chrome, the colors, the bold name and the
//! `hovered_slot` trigger are an **openroad design**.
//!
//! Idea: a single hidden panel (own root, above the window) is rebuilt when
//! `InventoryState.hovered_slot` changes and follows the cursor clamped to
//! the window. While Shift is held, a panel of the same rows stands beside it for each
//! piece worn in the slot the item goes into ([`worn_beside`]). What the item's `variance`
//! and its plus make of its stats is [`white_texts`]'s.

use bevy::prelude::*;
use bevy::text::LineHeight;
use bevy::ui::UiTargetCamera;

use packets::agent::character_data::{
    EquipmentData, InventoryItem, ItemTypeData, COS_STATE_DEAD, COS_STATE_NEVER_SUMMONED,
    COS_STATE_SUMMONED, COS_STATE_UNSUMMONED,
};
use packets::agent::pet::CosKind;

use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::textdata::characterdata::CharacterDataRow;
use crate::assets::textdata::itemdata::{ItemDataRow, SealTier};
use crate::assets::textdata::job::{rank_name_key, JobType, RankNameSet};
use crate::assets::textdata::magicoption::{MagicOptionRow, REPAIRS};
use crate::assets::FontAssets;
use crate::core::keys::{FixedKey, FixedKeys};
use crate::features::devil_spirit::DEVIL_SPIRIT;
use crate::plugins::hud::consignment::details::PointedGood;
use crate::plugins::hud::cos::info::rent_text;
use crate::plugins::hud::cos::state::CosState;
use crate::plugins::hud::inventory::avatar::{self, CostumeKind};
use crate::plugins::hud::inventory::model::InventoryState;
use crate::plugins::hud::inventory::ui::{
    equip_criteria, equip_slots, EquipCriteria, EquipSlotCell, InventoryGridCell, Wearer, MASTERIES,
};
use crate::plugins::hud::inventory::white_values::{white_texts, DURABILITY};
use crate::plugins::hud::item_waits::ItemWaits;
use crate::plugins::hud::layer;
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::hud::storage::model::StorageHoveredItem;
use crate::plugins::hud::store::model::StoreHover;
use crate::plugins::hud::store::ui::priced;
use crate::plugins::net::inventory::{max_durability, Inventory, BAG_FIRST_SLOT, SLOTS_PER_PAGE};
use crate::plugins::player::Player;
use crate::plugins::textdata::{
    ClientCharacterData, ClientItemData, ClientMagicOptions, ClientTextNames, ClientUiStrings,
    Tables,
};

mod devil_spirit;
mod item_set;

#[derive(Component)]
pub struct InventoryTooltipRoot;

/// The row of the panels of what is worn, beside the tooltip.
#[derive(Component)]
pub struct WornTooltipRoot;

const ROW_H: f32 = 18.0;
/// Cursor offset and screen margin of the tooltip.
const CURSOR_OFFSET: f32 = 18.0;
const SCREEN_MARGIN: f32 = 4.0;
/// Between the panels that stand side by side.
const PANEL_GAP: f32 = 4.0;

pub const NAME_COLOR: Color = Color::srgb(1.0, 0.85, 0.32);
const TEXT_COLOR: Color = Color::srgb(0.92, 0.92, 0.92);
const DIM_COLOR: Color = Color::srgb(0.65, 0.65, 0.65);
/// The blue of magic ("blue") options — also the name color of an item that
/// carries any.
const MAGIC_COLOR: Color = Color::srgb(0.5, 0.7, 1.0);
/// The "Dead" line on a COS scroll's tooltip.
///
/// Red, and deliberately **not** the same colour as the slot icon's wash
/// (`DEAD_PET_TINT` in `inventory/ui.rs`, which stays blue): the tint is a
/// state wash over artwork, this is a warning in a list of facts about the
/// item. The two are independent — do not "keep them in step".
const DEAD_PET_COLOR: Color = Color::srgb(0.95, 0.35, 0.35);
/// The heading of a block of lines in a hint, in the colour of the original
/// [F OpenVSRO, e404152d5: CIFSlotWithHelp::AppendCosItemHelp].
const HEADING_COLOR: Color = Color::srgb(0.937, 0.855, 0.643);
/// A fact about the item that works **against** the player: a requirement this
/// character does not meet, or a drawback among its magic options.
///
/// Shares [`DEAD_PET_COLOR`]'s red because it is the same category of line —
/// "this is the reason it will not do what you want" — but it is a separate
/// constant on purpose: the dead-pet line is per-*pet* state that clears when
/// the pet is revived, while these are per-*character* and per-*item* facts.
/// Merging them would tie a future change to one to the other.
const WARN_COLOR: Color = Color::srgb(0.95, 0.35, 0.35);

/// The look of a panel, for the tooltip itself and for those of what is worn.
fn panel_look() -> impl Bundle {
    let node = Node {
        flex_direction: FlexDirection::Column,
        padding: UiRect::all(Val::Px(6.0 * hud_scale())),
        border: UiRect::all(Val::Px(1.0)),
        ..default()
    };
    (
        node,
        BackgroundColor(Color::srgba(0.0, 0.0, 0.05, 0.88)),
        BorderColor::all(Color::srgb(0.45, 0.4, 0.25)),
        Pickable::IGNORE,
    )
}

pub fn spawn_tooltip(commands: &mut Commands, _asset_server: &AssetServer, camera: Entity) {
    let hidden = (Visibility::Hidden, layer::TOOLTIP, UiTargetCamera(camera));
    // the panels keep their own heights, and their upper edges are level
    let place = Node {
        position_type: PositionType::Absolute,
        align_items: AlignItems::FlexStart,
        column_gap: Val::Px(PANEL_GAP),
        ..default()
    };
    let name = Name::from("Inventory Tooltip");
    commands
        .spawn((InventoryTooltipRoot, name, place.clone(), hidden.clone()))
        .insert(Pickable::IGNORE);
    let name = Name::from("Worn Tooltip");
    commands
        .spawn((WornTooltipRoot, name, place, hidden))
        .insert(Pickable::IGNORE);
}

// --- Hover observers (attached to every slot cell by ui.rs) -----------------

pub fn on_slot_over(
    over: On<PointerOver>,
    grid: Query<&InventoryGridCell>,
    equip: Query<&EquipSlotCell>,
    mut state: ResMut<InventoryState>,
) {
    let slot = if let Ok(cell) = grid.get(over.entity) {
        BAG_FIRST_SLOT + state.active_page * SLOTS_PER_PAGE + cell.index
    } else if let Ok(cell) = equip.get(over.entity) {
        cell.slot
    } else {
        return;
    };
    if state.hovered_slot != Some(slot) {
        state.hovered_slot = Some(slot);
    }
}

pub fn on_slot_out(
    out: On<PointerOut>,
    grid: Query<&InventoryGridCell>,
    equip: Query<&EquipSlotCell>,
    mut state: ResMut<InventoryState>,
) {
    let slot = if let Ok(cell) = grid.get(out.entity) {
        BAG_FIRST_SLOT + state.active_page * SLOTS_PER_PAGE + cell.index
    } else if let Ok(cell) = equip.get(out.entity) {
        cell.slot
    } else {
        return;
    };
    if state.hovered_slot == Some(slot) {
        state.hovered_slot = None;
    }
}

// --- Content ----------------------------------------------------------------

/// Rebuild the tooltip lines when the hovered slot changes; hidden when
/// nothing (or an empty slot) is hovered, or while dragging.
///
/// Serves many windows: the inventory publishes its hovered slot in
/// [`InventoryState`]; the storages, the bag of a COS, a trade and a stall
/// publish the hovered item itself in [`StorageHoveredItem`] (through
/// `HoverTeller`), the NPC shop publishes a good or a sold item in
/// [`StoreHover`], and the window of the consigned goods one of those in
/// [`PointedGood`] (none of the latter three has Over/Out observers — all poll
/// `Hovered`). The inventory wins when several are hovered, since it draws on
/// top. A good is a catalog row rather than a real item and renders the reduced
/// block (see [`catalog_tooltip_lines`]), in the shop with its prices below.
///
/// Holding Shift compares: what is worn in the place of the item is told beside it.
#[allow(clippy::too_many_arguments)]
pub fn refresh_tooltip(
    state: Res<InventoryState>,
    hovered_storage: Res<StorageHoveredItem>,
    hovered_store: Res<StoreHover>,
    pointed_good: Res<PointedGood>,
    inventories: Query<&Inventory, With<Player>>,
    changed: Query<(), (With<Player>, Changed<Inventory>)>,
    wearer: Wearer,
    cos_state: Res<CosState>,
    tables: Res<Tables>,
    fonts: Res<FontAssets>,
    (waits, time): (Res<ItemWaits>, Res<Time>),
    keys: FixedKeys,
    mut told: Local<(Option<u64>, bool)>,
    mut roots: Query<(Entity, &mut Visibility), With<InventoryTooltipRoot>>,
    mut worn_roots: Query<
        (Entity, &mut Visibility),
        (With<WornTooltipRoot>, Without<InventoryTooltipRoot>),
    >,
    mut commands: Commands,
) {
    let ui_strings = &tables.ui_strings;
    let item_data = &tables.item_data;
    let char_data = &tables.character_data;
    let own = inventories.single().ok();
    let item = own
        .filter(|_| state.open && state.drag.is_none())
        .and_then(|own| match (state.hovered_slot, state.hovered_costume) {
            (Some(slot), _) => own.get(slot),
            (None, Some(kind)) => avatar::worn(own, item_data, kind),
            (None, None) => None,
        })
        .or(hovered_storage.0.as_ref())
        .or(match &*hovered_store {
            StoreHover::Sold(item) => Some(item),
            _ => None,
        })
        .or(match &*pointed_good {
            PointedGood::Known(item) => Some(item),
            _ => None,
        });
    let ref_id = match (item, &*hovered_store, &*pointed_good) {
        (Some(item), ..) => Some(item.ref_id),
        (None, StoreHover::Good { ref_id, .. }, _) | (None, _, PointedGood::Kind(ref_id)) => {
            Some(*ref_id)
        }
        _ => None,
    };
    let row = ref_id.and_then(|ref_id| item_data.get(&(ref_id as i32)));
    let reuse = row.and_then(|row| waits.told(row, time.elapsed()));
    let compares = keys.held(FixedKey::Shift);
    if !state.is_changed()
        && !hovered_storage.is_changed()
        && !hovered_store.is_changed()
        && !pointed_good.is_changed()
        && changed.is_empty()
        && (reuse, compares) == *told
    {
        return;
    }
    *told = (reuse, compares);
    let (Ok((root, mut visibility)), Ok((worn_root, mut worn_visibility))) =
        (roots.single_mut(), worn_roots.single_mut())
    else {
        return;
    };
    // The requirement lines are reddened for the criteria *this* character
    // fails, through the same evaluator the slot wash uses — see
    // `ui::equip_criteria`.
    let empty_inventory = Inventory::default();
    let inventory = inventories.single().unwrap_or(&empty_inventory);
    let profile = wearer.profile();
    let pets = PetContext {
        cos: &cos_state,
        char_data: &char_data,
        player_level: profile.level,
    };
    let criteria = |row: Option<&ItemDataRow>| {
        row.map(|row| equip_criteria(row, profile, &item_data, inventory))
            .unwrap_or(EquipCriteria::MET)
    };
    let mut lines = match (item, &*hovered_store, &*pointed_good) {
        (Some(item), ..) => {
            // Rarity probe. Seal grade is derived purely from the code-name
            // suffix — there is no rarity column and no wire field — so when a
            // Seal item does not glow in the bag, the only question is what its
            // itemdata row actually says. One hover at `RUST_LOG=client=debug`
            // answers it without a capture.
            if let Some(row) = row {
                debug!(
                    "item probe: ref {} code {:?} rare {} seal {:?} icon {:?}",
                    item.ref_id,
                    row.code_name(),
                    row.is_rare(),
                    row.seal_tier(),
                    row.icon_path(),
                );
            }
            tooltip_lines(item, row, &tables, criteria(row), pets, reuse, inventory)
        }
        (None, StoreHover::Good { ref_id, prices }, _) => {
            let mut lines =
                catalog_tooltip_lines(*ref_id, row, &tables, criteria(row), pets, reuse);
            let title = ui_strings.get_or("UIIT_STT_PRICE", "Price");
            lines.push((String::new(), TEXT_COLOR));
            lines.push((format!("<{title}>"), NAME_COLOR));
            let price_lines = prices.iter().map(|price| (priced(price), TEXT_COLOR));
            lines.extend(price_lines);
            lines
        }
        (None, _, PointedGood::Kind(ref_id)) => {
            catalog_tooltip_lines(*ref_id, row, &tables, criteria(row), pets, reuse)
        }
        (None, ..) => {
            *visibility = Visibility::Hidden;
            *worn_visibility = Visibility::Hidden;
            return;
        }
    };
    let of_its_set = |row: Option<&ItemDataRow>| {
        row.and_then(|row| item_set::lines(row, inventory, &tables))
            .unwrap_or_default()
    };
    lines.extend(of_its_set(row));

    let compared = row.filter(|_| compares);
    let worn = compared.map(|row| worn_beside(row, item, inventory, item_data));
    let mut panels = Vec::new();
    for worn in worn.unwrap_or_default() {
        let row = item_data.get(&(worn.ref_id as i32));
        let mut lines = tooltip_lines(worn, row, &tables, criteria(row), pets, None, inventory);
        // no string of the data says it of a single item
        lines.insert(1, ("Worn".to_string(), HEADING_COLOR));
        lines.extend(of_its_set(row));
        panels.push(lines);
    }
    *worn_visibility = if panels.is_empty() {
        Visibility::Hidden
    } else {
        Visibility::Inherited
    };
    spawn_panels(&mut commands, worn_root, panels, &fonts);
    spawn_panels(&mut commands, root, vec![lines], &fonts);
    *visibility = Visibility::Inherited;
}

/// What the player wears where an item like `row` goes: the costume of its kind, or what is in its
/// slot, for a ring in both. `pointed` itself is not among them.
fn worn_beside<'a>(
    row: &ItemDataRow,
    pointed: Option<&InventoryItem>,
    own: &'a Inventory,
    item_data: &ClientItemData,
) -> Vec<&'a InventoryItem> {
    let costume = CostumeKind::of(row.type_ids());
    let costume = costume.and_then(|kind| avatar::worn(own, item_data, kind));
    let slots = row.type_ids().and_then(equip_slots).unwrap_or_default();
    let pieces = slots.iter().filter_map(|slot| own.get(*slot));
    let is_pointed = |item: &InventoryItem| pointed.is_some_and(|it| std::ptr::eq(it, item));
    let worn = costume.into_iter().chain(pieces);
    worn.filter(|item| !is_pointed(item)).collect()
}

/// Fills `root` anew with a panel for each block of lines.
fn spawn_panels(
    commands: &mut Commands,
    root: Entity,
    panels: Vec<Vec<(String, Color)>>,
    fonts: &FontAssets,
) {
    let s = hud_scale();
    let mut root = commands.entity(root);
    root.despawn_related::<Children>();
    root.with_children(|root| {
        for lines in panels {
            root.spawn(panel_look()).with_children(|panel| {
                for (i, (text, color)) in lines.into_iter().enumerate() {
                    // The first line is the item name. Its bold comes from the UI face's
                    // own `wght` axis rather than a second font file — Arimo is variable,
                    // so one face covers both weights (see `BUNDLED_FALLBACK_FACE`).
                    let weight = if i == 0 {
                        FontWeight::BOLD
                    } else {
                        FontWeight::NORMAL
                    };
                    panel.spawn((
                        Text::new(text),
                        TextFont {
                            font: fonts.two.clone().into(),
                            font_size: FontSize::Px(text_px(font_index_px(0), s)),
                            weight,
                            ..default()
                        },
                        LineHeight::Px(ROW_H * s),
                        TextLayout::no_wrap(),
                        TextColor(color),
                        Node {
                            height: Val::Px(ROW_H * s),
                            ..default()
                        },
                        Pickable::IGNORE,
                    ));
                }
            });
        }
    });
}

/// Where the tooltip goes for a pointer at `cursor`, and beside it the panels of what is worn, if
/// they show: both on one side of the pointer, the tooltip next to it, and all in the `window`.
fn places(window: Vec2, cursor: Vec2, size: Vec2, worn: Option<Vec2>) -> (Vec2, Vec2) {
    let beside = worn.map_or(0.0, |worn| worn.x + PANEL_GAP);
    let height = worn.map_or(size.y, |worn| worn.y.max(size.y));
    let room = (window - Vec2::new(size.x + beside, height) - SCREEN_MARGIN).max(Vec2::ZERO);
    let y = (cursor.y + CURSOR_OFFSET).min(room.y);
    // prefer left of the cursor (the vanilla tooltip side for a
    // right-anchored window), fall back to the right
    let left = cursor.x - CURSOR_OFFSET - size.x - beside;
    let (x, worn_x) = if left >= 0.0 {
        (left + beside, left)
    } else {
        let x = (cursor.x + CURSOR_OFFSET).min(room.x);
        (x, x + size.x + PANEL_GAP)
    };
    (Vec2::new(x, y), Vec2::new(worn_x, y))
}

/// Follow the cursor while visible, clamped into the window. Its size is known one frame after it
/// shows, so for that frame it stands above the window.
pub fn position_tooltip(
    mut was_shown: Local<bool>,
    screen: sro_ui::screen::UiScreen,
    mut roots: Query<(&mut Node, &ComputedNode, &Visibility), With<InventoryTooltipRoot>>,
    mut worn_roots: Query<
        (&mut Node, &ComputedNode, &Visibility),
        (With<WornTooltipRoot>, Without<InventoryTooltipRoot>),
    >,
) {
    let (Some(window), Some(cursor)) = (screen.size(), screen.cursor()) else {
        return;
    };
    let (Ok((mut node, computed, visibility)), Ok((mut worn_node, worn_computed, worn_visibility))) =
        (roots.single_mut(), worn_roots.single_mut())
    else {
        return;
    };
    let is_shown = *visibility != Visibility::Hidden;
    let is_new = !std::mem::replace(&mut *was_shown, is_shown);
    if !is_shown {
        return;
    }
    let size = |computed: &ComputedNode| computed.size * computed.inverse_scale_factor;
    let worn = (*worn_visibility != Visibility::Hidden).then(|| size(worn_computed));
    let (at, worn_at) = if is_new {
        let above = Vec2::new(0.0, -2.0 * window.y);
        (above, above)
    } else {
        places(window, cursor, size(computed), worn)
    };
    for (node, at) in [(&mut node, at), (&mut worn_node, worn_at)] {
        node.left = Val::Px(at.x);
        node.top = Val::Px(at.y);
    }
}

/// The colour of a requirement line: neutral when this character meets it,
/// warning red when it does not.
///
/// The line itself does not change — the original states requirements as plain
/// facts and so do we. Only which of them are the *reason* the item is greyed
/// out is new information, and colour is what carries it without adding a
/// sentence.
fn criteria_color(met: bool) -> Color {
    if met {
        TEXT_COLOR
    } else {
        WARN_COLOR
    }
}

/// The garment ↔ protector/armor mixing rule has no line of its own to redden
/// — unlike sex and level it is a fact about the pieces *already worn*, not
/// about this item — so a failure gets its own line rather than silently
/// leaving the tooltip agreeing with an item the wash says is unusable.
fn armor_mix_line(criteria: EquipCriteria) -> Option<(String, Color)> {
    (!criteria.family_ok).then(|| {
        (
            "Cannot be worn with your current armor".to_string(),
            WARN_COLOR,
        )
    })
}

/// What a suit takes of the level of its job, as the title of that level in the words of the
/// suit's country. It is red until the character has come so far in its own job.
///
/// There is no line for an item of no country, as in the original [F OpenVSRO, e404152d5].
fn job_grade_line(
    row: &ItemDataRow,
    criteria: EquipCriteria,
    ui_strings: &ClientUiStrings,
) -> Option<(String, Color)> {
    let (job, level) = row.job_level()?;
    let set = match row.country()? {
        0 => RankNameSet::Chinese,
        1 => RankNameSet::European,
        _ => return None,
    };
    let key = rank_name_key(JobType::from_wire(job)?, u8::try_from(level).ok()?, set)?;
    let number = level.to_string();
    let title = ui_strings.get_or(&key, &number);
    let label = ui_strings.get_or("UIIT_STT_CHAR_JOBGRADE", "Job level");
    Some((format!("{label}: {title}"), criteria_color(criteria.job_ok)))
}

/// What an item takes of the masteries it names, a line for each: `Mastery level: <name> Mastery
/// <level>`, in the colour of the test of its own [F OpenVSRO, e404152d5].
fn mastery_lines(
    row: &ItemDataRow,
    criteria: EquipCriteria,
    names: &ClientTextNames,
    ui_strings: &ClientUiStrings,
) -> Vec<(String, Color)> {
    let label = ui_strings.get_or("PARAM_MASTERY_LEVEL", "Mastery level");
    let word = ui_strings.get_or("PARAM_MASTERY", "Mastery");
    let named = MASTERIES.iter().zip(criteria.masteries);
    named
        .filter_map(|(&(id, key, english), met)| {
            let (_, level) = row.requirements().find(|(kind, _)| *kind == id)?;
            let name = names.name(key).unwrap_or(english);
            let line = format!("{label}: {name} {word} {level}");
            Some((line, criteria_color(met?)))
        })
        .collect()
}

/// What the arms for pets, for mounts and for transformations need: where the kind and the
/// level of an animal come from, and the level of the player to judge them by.
///
/// Together rather than three more parameters: `tooltip_lines` was already at six.
#[derive(Clone, Copy)]
pub struct PetContext<'a> {
    pub cos: &'a CosState,
    pub char_data: &'a ClientCharacterData,
    pub player_level: u32,
}

impl PetContext<'_> {
    /// The level of the pet a bag slot's scroll belongs to.
    ///
    /// Three routes, in this order, because no single one covers every state:
    ///
    /// 1. **The live roster, matched on ref.** `0x30C8`'s growth block carries
    ///    the pet's own level (`CosGrowth::level`), which is authoritative.
    /// 2. **The active pet, when the slot says summoned but no ref matched.**
    ///    A growth pet has one characterdata row *per level*, so its
    ///    `ref_obj_id` changes as it levels — and `Inventory::set_cos_state`
    ///    rewrites only the slot's `state`, never its `cos_ref_id`. A summoned
    ///    pet that has levelled since the last `0x3013` therefore holds a stale
    ///    ref in the bag, and route 1 misses it.
    /// 3. **Characterdata.** The only route for an unsummoned or dead pet,
    ///    where no `Cos` exists at all: the scroll's `cos_ref_id` names the
    ///    growth stage, and that row's `Lvl` is the level.
    fn level(&self, cos_ref_id: Option<u32>, summoned: bool) -> Option<u32> {
        let ref_id = cos_ref_id?;
        self.cos
            .cos
            .iter()
            .find(|cos| cos.ref_obj_id == ref_id)
            .and_then(|cos| cos.level)
            .or_else(|| summoned.then(|| self.cos.active_pet()?.level).flatten())
            .map(u32::from)
            .or_else(|| {
                self.char_data
                    .get(&(ref_id as i32))
                    .and_then(|row| row.level())
            })
    }
}

/// What the scroll of a pet says of the pet, as the original does
/// [F OpenVSRO, e404152d5: CIFSlotWithHelp::AppendCosItemHelp]: an attack pet has a block of
/// its own, a rented grab pet says how its rent stands, and a scroll that has called no pet yet
/// says what its rent will be.
fn pet_lines(
    row: &ItemDataRow,
    state: u8,
    name: Option<&str>,
    cos_ref_id: Option<u32>,
    rent_seconds: Option<u32>,
    pets: PetContext<'_>,
    ui_strings: &ClientUiStrings,
) -> Vec<(String, Color)> {
    // The minutes that the first call rents it for; -1 for a scroll that is not rented.
    let rented = row.param(1).filter(|minutes| *minutes != -1);
    let pet = cos_ref_id.and_then(|id| pets.char_data.get(&(id as i32)));
    let Some(pet) = pet else {
        return match rented {
            Some(minutes) if state == COS_STATE_NEVER_SUMMONED => {
                let day = ui_strings.get_or("PARAM_DAY", "Day");
                let mut lines = rent_lines(state, None, ui_strings);
                lines.extend(rent_block(
                    format!("{}{day}", minutes / 60 / 24),
                    ui_strings,
                ));
                lines
            }
            _ => Vec::new(),
        };
    };
    match pet.cos_kind() {
        Some(CosKind::GrowthPet) => {
            let level = pets.level(cos_ref_id, state == COS_STATE_SUMMONED);
            attack_pet_lines(state, name, level, pets.player_level, ui_strings)
        }
        Some(CosKind::GrabPet) if rented.is_some() => rent_lines(state, rent_seconds, ui_strings),
        _ => Vec::new(),
    }
}

/// The block of an attack pet: under its heading its name, its level (red above the level of
/// the player) and whether it is dead.
fn attack_pet_lines(
    state: u8,
    name: Option<&str>,
    level: Option<u32>,
    player_level: u32,
    ui_strings: &ClientUiStrings,
) -> Vec<(String, Color)> {
    let info = ui_strings.get_or("UIIT_STT_COSNEWUI_TOOLTIP_PETINFO", "Pet information");
    let name = name
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| ui_strings.get_or("UIIT_STT_COSNEWUI_TITLE", "No name"));
    let label = ui_strings.get_or("UIIT_STT_COSNEWUI_TOOLTIP_PETNAME", "Pet name");
    let mut lines = vec![
        (info.to_string(), HEADING_COLOR),
        (format!("{label} : {name}"), TEXT_COLOR),
    ];
    if let Some(level) = level {
        let label = ui_strings.get_or("UIIT_STT_COSNEWUI_TOOLTIP_PETLEVEL", "Pet level");
        let color = if player_level < level {
            WARN_COLOR
        } else {
            TEXT_COLOR
        };
        lines.push((format!("{label} : {level}"), color));
    }
    let (word, color) = if state == COS_STATE_DEAD {
        let dead = ui_strings.get_or("UIIT_STT_COSNEWUI_TOOLTIP_PETSTATE_DEAD", "Dead");
        (dead, DEAD_PET_COLOR)
    } else {
        let normal = ui_strings.get_or("UIIT_STT_COSNEWUI_TOOLTIP_PETSTATE_NORMAL", "Normal");
        (normal, TEXT_COLOR)
    };
    let label = ui_strings.get_or("UIIT_STT_COSNEWUI_TOOLTIP_PETSTATE", "Pet condition");
    lines.push((format!("{label} : {word}"), color));
    lines
}

/// How the rent of a grab pet stands: not begun, over, or the time that is left under its
/// heading. Nothing in any other state.
fn rent_lines(state: u8, left: Option<u32>, ui_strings: &ClientUiStrings) -> Vec<(String, Color)> {
    match state {
        COS_STATE_NEVER_SUMMONED => {
            let begins = ui_strings.get_or(
                "UIIT_STT_COSNEWUI_ITEM_BEFORESUM",
                "The rental time starts with the first summons.",
            );
            vec![(begins.to_string(), TEXT_COLOR)]
        }
        COS_STATE_DEAD => {
            let over = ui_strings.get_or(
                "UIIT_STT_COSNEWUI_ITEM_EXPIRERENT",
                "The pet's rental time is over.",
            );
            vec![(over.to_string(), TEXT_COLOR)]
        }
        COS_STATE_SUMMONED | COS_STATE_UNSUMMONED => match left {
            Some(left) => rent_block(rent_text(left, ui_strings), ui_strings).into(),
            None => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// The heading of the rent and, under it, what it says.
fn rent_block(under: String, ui_strings: &ClientUiStrings) -> [(String, Color); 2] {
    let heading = ui_strings.get_or("UIIT_STT_COSNEWUI_RENTTIME", "Rental period");
    [(heading.to_string(), HEADING_COLOR), (under, TEXT_COLOR)]
}

/// The animal that a scroll for a mount or a beast of burden calls: the one of its code or, when it
/// lists stages, the one of the last stage that the player's level has come to, and of the first
/// at the least. A stage counts only with a comma behind it, so the last number of a list is none
/// [F OpenVSRO, e404152d5: CItemData::CollectReferences, CIFSlotWithHelp::AppendPetHelp].
fn called_animal<'a>(row: &ItemDataRow, pets: PetContext<'a>) -> Option<&'a CharacterDataRow> {
    let code = row.param_desc(1)?;
    let named = |name: &str| -> Option<&'a CharacterDataRow> {
        let table = pets.char_data.data()?;
        table.values().find(|animal| animal.code_name() == name)
    };
    let Some(levels) = row.param_desc(2) else {
        return named(code);
    };
    let (counted, _) = levels.rsplit_once(',')?;
    let stages: Vec<_> = counted
        .split(',')
        .filter_map(|stage| {
            let level: u8 = stage.parse().ok()?;
            Some((level, named(&format!("{code}_{level}"))?))
        })
        .collect();
    let reached = stages
        .iter()
        .rev()
        .find(|(level, _)| u32::from(*level) <= pets.player_level);
    reached.or(stages.first()).map(|(_, animal)| *animal)
}

/// What the scroll for a mount or a beast of burden says of the animal it calls: what it is, its
/// HP and its pace, and of a beast of burden how much its bag holds
/// [F OpenVSRO, e404152d5: CIFSlotWithHelp::AppendPetHelp].
fn mount_scroll_lines(
    row: &ItemDataRow,
    pets: PetContext<'_>,
    ui_strings: &ClientUiStrings,
) -> Vec<(String, Color)> {
    if !row.is_cos_summon_scroll() {
        return Vec::new();
    }
    let Some(animal) = called_animal(row, pets) else {
        return Vec::new();
    };
    let (key, english) = match animal.cos_kind() {
        Some(CosKind::Vehicle) => ("SN_TAB_VEHICLE", "Vehicle"),
        Some(CosKind::Transport) => ("SN_TAB_CART", "Trans"),
        _ => return Vec::new(),
    };
    let summon = ui_strings.get_or("UIIT_STT_ITEM_SUMMON", "Summon item");
    let kind = ui_strings.get_or(key, english);
    let hp = ui_strings.get_or("PARAM_HP", "HP");
    let speed = ui_strings.get_or("PARAM_HSTE", "Moving speed");
    // A whole number of metres is told with the word of the unit, a fraction with a plain "m".
    let tenths = animal.run_speed().unwrap_or_default() as i32;
    let pace = if tenths % 10 == 0 {
        let unit = ui_strings.get_or("UIIT_STT_DISTANCE_UNIT", "m");
        format!("{} {unit}", tenths / 10)
    } else {
        format!("{:.1} m", f64::from(tenths) / 10.0)
    };
    let mut lines = vec![
        (format!("{summon}: {kind}"), HEADING_COLOR),
        (
            format!("{hp} {}", animal.max_hp().unwrap_or_default()),
            TEXT_COLOR,
        ),
        (format!("{speed} {pace}"), TEXT_COLOR),
    ];
    if animal.cos_kind() == Some(CosKind::Transport) {
        let slots = ui_strings.get_or("UIIT_STT_SLOT_AMOUNT", "Maximum number of slots");
        let room = animal.inventory_size().unwrap_or_default();
        lines.push((format!("{slots} {room}"), TEXT_COLOR));
    }
    lines
}

/// What the scroll of a transformation says of the monster it makes its user look like
/// [F OpenVSRO, e404152d5: CIFSlotWithHelp::AppendSpecialConsumableHelp].
fn monster_line(
    monster_ref_id: u32,
    pets: PetContext<'_>,
    names: &ClientTextNames,
    ui_strings: &ClientUiStrings,
) -> Option<(String, Color)> {
    let monster = pets.char_data.get(&(monster_ref_id as i32))?;
    let name = names.name(monster.name_key()?)?;
    let label = ui_strings.get_or("UIIT_STT_MONSTER", "Monster");
    Some((format!("{label} : {name}"), TEXT_COLOR))
}

fn tooltip_lines(
    item: &InventoryItem,
    row: Option<&ItemDataRow>,
    tables: &Tables,
    criteria: EquipCriteria,
    pets: PetContext<'_>,
    reuse: Option<u64>,
    own: &Inventory,
) -> Vec<(String, Color)> {
    let (names, ui_strings) = (&tables.text_names, &tables.ui_strings);
    let mut lines: Vec<(String, Color)> = Vec::new();

    let plus = match &item.data {
        ItemTypeData::Equipment(eq) => eq.opt_level,
        _ => 0,
    };
    let base_name = row
        .and_then(|row| {
            let of_grade = devil_spirit::name(row, plus, names);
            of_grade.or_else(|| names.name(row.name_key()?))
        })
        .map(String::from)
        .or_else(|| row.map(|row| row.code_name().clone()))
        .unwrap_or_else(|| format!("Item #{}", item.ref_id));
    let name = match plus {
        0 => base_name,
        _ => format!("{base_name} (+{plus})"),
    };
    // Name color precedence: gold for Seal-grade ("rare") items, else blue for
    // items carrying magic ("blue") options, else white.
    let name_color = if row.is_some_and(|row| row.is_rare()) {
        NAME_COLOR
    } else if has_magic_options(&item.data) {
        MAGIC_COLOR
    } else {
        TEXT_COLOR
    };
    lines.push((name, name_color));

    let Some(row) = row else {
        return lines;
    };

    if let Some(sort) = sort_of_item(row) {
        lines.push((format!("Sort of item: {sort}"), TEXT_COLOR));
    }
    if let Some(sex) = row.gender() {
        lines.push((format!("Sex: {sex}"), criteria_color(criteria.sex_ok)));
    }
    if let Some(degree) = row.degree() {
        if row.type_ids().is_some_and(|(_, tid2, _, _)| tid2 == 1) {
            lines.push((format!("Degree: {degree} degrees"), TEXT_COLOR));
        }
    }
    lines.push((String::new(), TEXT_COLOR));

    match &item.data {
        ItemTypeData::Equipment(_) if row.type_ids() == Some(DEVIL_SPIRIT) => {
            lines.extend(devil_spirit::lines(item.ref_id, row, Some(item), tables));
        }
        ItemTypeData::Equipment(eq) => {
            let of_its_set = item_set::plus(item, row, own, tables);
            let eq = EquipmentData {
                opt_level: eq.opt_level.saturating_add(of_its_set),
                ..eq.clone()
            };
            equipment_lines(&mut lines, row, &eq, &tables.magic_options, ui_strings)
        }
        ItemTypeData::Expendable { stack_count, .. }
        | ItemTypeData::TradeGood { stack_count, .. } => {
            let max = row.max_stack().unwrap_or(*stack_count as u32);
            lines.push((format!("Stack: {stack_count} / {max}"), TEXT_COLOR));
            if let ItemTypeData::Expendable {
                assimilation_prob: Some(percent),
                ..
            } = item.data
            {
                let what = ui_strings.get_or("PARAM_ATTR_ASSIMILATION", "Attribute Assimilation");
                let probability = ui_strings.get_or("UIIT_STT_PROBABILITY", "Probability");
                lines.push((format!("{what} {probability}: {percent}%"), TEXT_COLOR));
            }
            lines.extend(mount_scroll_lines(row, pets, ui_strings));
        }
        ItemTypeData::MagicCube { elixir_count } => {
            lines.push((format!("Contains {elixir_count} elixirs"), TEXT_COLOR));
        }
        ItemTypeData::CosPet {
            state,
            name,
            cos_ref_id,
            rent_seconds,
            ..
        } => lines.extend(pet_lines(
            row,
            *state,
            name.as_deref(),
            *cos_ref_id,
            *rent_seconds,
            pets,
            ui_strings,
        )),
        ItemTypeData::TransformScroll { mask_ref_id } => {
            lines.extend(monster_line(*mask_ref_id, pets, names, ui_strings));
        }
        ItemTypeData::Unknown => {}
    }
    lines.extend(reuse.map(|seconds| reuse_line(seconds, ui_strings)));

    // A blank line sets the requirement/origin footer off from the stats.
    if !lines.last().is_some_and(|(text, _)| text.is_empty()) {
        lines.push((String::new(), TEXT_COLOR));
    }
    if let Some(level) = row.required_level() {
        lines.push((
            format!("Required level {level}"),
            criteria_color(criteria.level_ok),
        ));
    }
    lines.extend(job_grade_line(row, criteria, ui_strings));
    lines.extend(mastery_lines(row, criteria, names, ui_strings));
    if let Some(line) = armor_mix_line(criteria) {
        lines.push(line);
    }
    match row.country() {
        Some(0) => lines.push(("Chinese".to_string(), DIM_COLOR)),
        Some(1) => lines.push(("European".to_string(), DIM_COLOR)),
        _ => {}
    }
    // drop a trailing spacer line if nothing followed the stats
    while lines.last().is_some_and(|(text, _)| text.is_empty()) {
        lines.pop();
    }
    // Seal-grade footer: a gold "Seal of …" line at the very bottom, set off
    // from the stats by a blank line.
    if let Some(seal) = seal_tier_name(row) {
        lines.push((String::new(), TEXT_COLOR));
        lines.push((seal.to_string(), NAME_COLOR));
    }
    lines
}

/// How many seconds are left until an item can be used again, or how long that always takes.
fn reuse_line(seconds: u64, ui_strings: &ClientUiStrings) -> (String, Color) {
    let time = ui_strings.get_or("UIIT_STT_ITEM_FORMAT_COOLTIME", "Reuse time");
    let second = ui_strings.get_or("PARAM_SECOND", "Second");
    (format!("{time} {seconds} {second}"), TEXT_COLOR)
}

/// Tooltip lines for a CATALOG row — a shop good, which is an item *type* and
/// not an instance.
///
/// It reads like the item that the player gets for it: a shop sells every piece of
/// equipment without a plus, with a variance of 0 (all 453 of them in the user's
/// `refscrapofpackageitem.txt`) and with its whole durability.
fn catalog_tooltip_lines(
    ref_id: u32,
    row: Option<&ItemDataRow>,
    tables: &Tables,
    criteria: EquipCriteria,
    pets: PetContext<'_>,
    reuse: Option<u64>,
) -> Vec<(String, Color)> {
    let (names, ui_strings) = (&tables.text_names, &tables.ui_strings);
    let mut lines: Vec<(String, Color)> = Vec::new();

    let name = row
        .and_then(|row| row.name_key())
        .and_then(|key| names.name(key))
        .map(String::from)
        .or_else(|| row.map(|row| row.code_name().clone()))
        .unwrap_or_else(|| format!("Item #{ref_id}"));
    let name_color = if row.is_some_and(|row| row.is_rare()) {
        NAME_COLOR
    } else {
        TEXT_COLOR
    };
    lines.push((name, name_color));

    let Some(row) = row else {
        return lines;
    };

    if let Some(sort) = sort_of_item(row) {
        lines.push((format!("Sort of item: {sort}"), TEXT_COLOR));
    }
    if let Some(sex) = row.gender() {
        lines.push((format!("Sex: {sex}"), criteria_color(criteria.sex_ok)));
    }
    if let Some(degree) = row.degree() {
        if row.type_ids().is_some_and(|(_, tid2, _, _)| tid2 == 1) {
            lines.push((format!("Degree: {degree} degrees"), TEXT_COLOR));
        }
    }

    let before_stats = lines.len();
    white_lines(&mut lines, row, (0, 0), None, ui_strings);
    if row.type_ids() == Some(DEVIL_SPIRIT) {
        lines.extend(devil_spirit::lines(ref_id, row, None, tables));
    }
    lines.extend(mount_scroll_lines(row, pets, ui_strings));
    lines.extend(reuse.map(|seconds| reuse_line(seconds, ui_strings)));
    if lines.len() > before_stats {
        lines.insert(before_stats, (String::new(), TEXT_COLOR));
    }

    if let Some(level) = row.required_level() {
        lines.push((String::new(), TEXT_COLOR));
        lines.push((
            format!("Required level {level}"),
            criteria_color(criteria.level_ok),
        ));
    }
    lines.extend(job_grade_line(row, criteria, ui_strings));
    lines.extend(mastery_lines(row, criteria, names, ui_strings));
    if let Some(line) = armor_mix_line(criteria) {
        lines.push(line);
    }
    match row.country() {
        Some(0) => lines.push(("Chinese".to_string(), DIM_COLOR)),
        Some(1) => lines.push(("European".to_string(), DIM_COLOR)),
        _ => {}
    }
    while lines.last().is_some_and(|(text, _)| text.is_empty()) {
        lines.pop();
    }
    if let Some(seal) = seal_tier_name(row) {
        lines.push((String::new(), TEXT_COLOR));
        lines.push((seal.to_string(), NAME_COLOR));
    }
    lines
}

/// The Seal-grade footer label for a rare item. The suffix table itself lives
/// on [`ItemDataRow::seal_tier`] so the inventory slot's glow reads the same
/// grade this line prints.
fn seal_tier_name(row: &ItemDataRow) -> Option<&'static str> {
    row.seal_tier().map(SealTier::label)
}

/// Whether an item carries any magic ("blue") options — drives the blue name.
fn has_magic_options(data: &ItemTypeData) -> bool {
    match data {
        ItemTypeData::Equipment(eq) => !eq.mag_params.is_empty(),
        ItemTypeData::Expendable { mag_params, .. } => !mag_params.is_empty(),
        _ => false,
    }
}

/// The white values of a piece of equipment with a variance and a plus, how much of its
/// `durability` is left and how much it can have, both that of its kind if `None`, and
/// how far a weapon reaches.
fn white_lines(
    lines: &mut Vec<(String, Color)>,
    row: &ItemDataRow,
    (variance, plus): (u64, u8),
    durability: Option<(u32, u32)>,
    ui_strings: &ClientUiStrings,
) {
    for white in white_texts(row, variance, plus, ui_strings) {
        let roll = white.roll * 100.0;
        if white.stone != DURABILITY {
            let line = format!("{} {} (+{roll:.0}%)", white.label, white.value);
            lines.push((line, TEXT_COLOR));
            continue;
        }
        let points = durability.map_or_else(
            || format!("{0}/{0}", white.value),
            |(left, most)| format!("{left}/{most}"),
        );
        let line = format!("{} {points} (+{roll:.0}%)", white.label);
        lines.push((line, TEXT_COLOR));
        if let Some(distance) = row.attack_distance() {
            let label = ui_strings.get_or("PARAM_RANGE", "Attack distance");
            lines.push((format!("{label} {distance:.1} m"), TEXT_COLOR));
        }
    }
}

/// The line of a blue value. One that helps in alchemy tells how often it still does; of
/// the repairs the original shows one less [F OpenVSRO, e404152d5].
fn blue_line(option: &MagicOptionRow, value: u32, ui_strings: &ClientUiStrings) -> String {
    let line = option.format(value);
    let Some((tag, _)) = option.counted() else {
        return line;
    };
    let left = value.saturating_sub((tag == REPAIRS).into());
    let times = ui_strings.get_or("UIIT_STT_COUNT", "times");
    format!("{line} ({left} {times})")
}

fn equipment_lines(
    lines: &mut Vec<(String, Color)>,
    row: &ItemDataRow,
    eq: &EquipmentData,
    magic_options: &ClientMagicOptions,
    ui_strings: &ClientUiStrings,
) {
    let rolls = (eq.variance, eq.opt_level);
    let most = max_durability(row, eq, magic_options);
    let durability = most.map(|most| (eq.durability, most));
    white_lines(lines, row, rolls, durability, ui_strings);
    lines.extend(blue_lines(eq, magic_options, ui_strings));
    lines.push((String::new(), TEXT_COLOR));
}

/// Blue "magic options": one decoded line each, falling back to the raw id
/// so an unmapped option is still visible rather than silently dropped.
///
/// A drawback among them (`is_penalty`) is drawn in the warning red instead
/// of the blue. Not-repairable items carry it next to a very large
/// `MATTR_DUR` bonus, and in one uniform blue the block reads as all
/// upside — which is precisely backwards for the one line that says the
/// item is consumable in the long run.
fn blue_lines(
    eq: &EquipmentData,
    magic_options: &ClientMagicOptions,
    ui_strings: &ClientUiStrings,
) -> Vec<(String, Color)> {
    let lines = eq.mag_params.iter().map(|param| {
        let Some(info) = magic_options.get(param.kind) else {
            return (format!("Magic option #{}", param.kind), MAGIC_COLOR);
        };
        let color = match info.is_penalty() {
            true => WARN_COLOR,
            false => MAGIC_COLOR,
        };
        (blue_line(info, param.value, ui_strings), color)
    });
    lines.collect()
}

/// The vanilla "Sort of item" label from the item's type ids.
fn sort_of_item(row: &ItemDataRow) -> Option<&'static str> {
    let (tid1, tid2, tid3, tid4) = row.type_ids()?;
    if tid1 != 3 {
        return None;
    }
    Some(match (tid2, tid3, tid4) {
        (1, 6, 2) => "Sword",
        (1, 6, 3) => "Blade",
        (1, 6, 4) => "Spear",
        (1, 6, 5) => "Glaive",
        (1, 6, 6) => "Bow",
        (1, 6, 7) => "One-handed sword",
        (1, 6, 8) => "Two-handed sword",
        (1, 6, 9) => "Dual axe",
        (1, 6, 10) => "Warlock rod",
        (1, 6, 11) => "Staff",
        (1, 6, 12) => "Crossbow",
        (1, 6, 13) => "Dagger",
        (1, 6, 14) => "Harp",
        (1, 6, 15) => "Cleric rod",
        (1, 6, _) => "Weapon",
        (1, 1, _) | (1, 9, _) => "Garment",
        (1, 2, _) | (1, 10, _) => "Protector",
        (1, 3, _) | (1, 11, _) => "Armor",
        (1, 4, _) => "Shield",
        (1, 5, 1) | (1, 12, 1) => "Earring",
        (1, 5, 2) | (1, 12, 2) => "Necklace",
        (1, 5, 3) | (1, 12, 3) => "Ring",
        (1, 7, _) => "Job equipment",
        (1, 14, _) => "Devil's Spirit",
        (1, _, _) => "Equipment",
        (2, 1, _) => "Pet",
        (2, _, _) => "Summon",
        (3, 1, _) => "Potion",
        (3, 2, _) => "Cure",
        (3, 3, _) => "Scroll",
        (3, 4, _) => "Ammunition",
        (3, 5, _) => "Gold",
        (3, _, _) => "Consumable",
        _ => return None,
    })
}

#[cfg(test)]
mod test {
    use std::time::Duration;

    use super::*;
    use crate::assets::textdata::characterdata::CharacterData;
    use crate::assets::textdata::itemdata::Waiting;
    use crate::assets::textdata::magicoption::MagicOptionData;
    use crate::assets::textdata::names::TextdataNames;
    use crate::assets::textdata::shops::ShopCurrency;
    use crate::plugins::hud::inventory::white_values::test::armour;
    use crate::plugins::hud::underbar::model::PlayerProgress;
    use crate::plugins::net::character_info::CharacterInfo;
    use crate::plugins::skills::book::SkillBook;
    use crate::plugins::textdata::ClientItemData;
    use packets::agent::character_data::{JobInfo, MagicParam, RentInfo};
    use packets::agent::pet::{CosBody, CosGrowth, CosKind};

    /// A summoned growth pet at `ref_obj_id`/`level`, shaped like the captured
    /// Grey Wolf (see `hud::cos::info`'s own `wolf` fixture).
    fn summoned_wolf(ref_obj_id: u32, level: u8) -> crate::plugins::hud::cos::state::Cos {
        crate::plugins::hud::cos::state::Cos {
            unique_id: 0x0002_6cd1,
            ref_obj_id,
            kind: CosKind::GrowthPet,
            body: CosBody {
                hp: 360,
                mp: 0,
                growth: Some(CosGrowth {
                    exp: 0,
                    level,
                    hgp: 9492,
                }),
                settings: Some(0),
                name: Some(String::new()),
                inventory_size: 0,
                items: Vec::new(),
                owner: None,
                summon_slot: None,
            },
            hgp: Some(9492),
            exp: 0,
            level: Some(level),
        }
    }

    fn roster(cos: Vec<crate::plugins::hud::cos::state::Cos>) -> CosState {
        CosState { cos }
    }

    /// The row of a scroll that rents its pet for `minutes`; -1 for one that does not.
    fn scroll(minutes: &str) -> ItemDataRow {
        let mut fields = vec![String::from("0"); 161];
        fields[118] = minutes.into();
        crate::assets::textdata::test_row(fields)
    }

    /// The characterdata of pets, each as (ref id, TypeID4, level).
    fn pet_rows(pets: &[(i32, &str, &str)]) -> ClientCharacterData {
        let rows = pets.iter().map(|&(ref_id, tid4, level)| {
            let mut fields = vec![String::from("0"); 105];
            for (column, value) in [(9, "1"), (10, "2"), (11, "3"), (12, tid4), (57, level)] {
                fields[column] = value.into();
            }
            (ref_id, crate::assets::textdata::test_row(fields))
        });
        ClientCharacterData::from_table(CharacterData(rows.collect()))
    }

    /// What the scroll `row`, with the pet `(state, name, ref id, rent left)` in it, says to a
    /// player of level `player_level`.
    fn pet_hint(
        row: &ItemDataRow,
        (state, name, ref_id, left): (u8, Option<&str>, Option<u32>, Option<u32>),
        char_data: &ClientCharacterData,
        player_level: u32,
    ) -> Vec<(String, Color)> {
        let cos = roster(vec![]);
        let pets = PetContext {
            cos: &cos,
            char_data,
            player_level,
        };
        let words = ClientUiStrings::default();
        pet_lines(row, state, name, ref_id, left, pets, &words)
    }

    /// Beside a ring stand those of both hands, beside a worn one that of the other, and beside an
    /// earring the one that is worn.
    #[test]
    fn what_is_worn_in_the_place_of_an_item_stands_beside_it() {
        use crate::plugins::net::inventory::test::equipment;

        let jewel = |sort: &str| -> ItemDataRow {
            let mut fields = vec![String::from("0"); 161];
            for (column, value) in [(9, "3"), (10, "1"), (11, "5"), (12, sort)] {
                fields[column] = value.into();
            }
            crate::assets::textdata::test_row(fields)
        };
        let mut own = Inventory {
            slots: vec![None; 14],
            ..Default::default()
        };
        for slot in [9, 11, 12, 13] {
            own.slots[usize::from(slot)] = Some(equipment(slot, 0));
        }
        let items = ClientItemData::default();
        let beside = |sort, pointed| -> Vec<u8> {
            let worn = worn_beside(&jewel(sort), own.get(pointed), &own, &items);
            worn.into_iter().map(|item| item.slot).collect()
        };
        assert_eq!(beside("3", 13), [11, 12]);
        assert_eq!(beside("3", 11), [12]);
        assert_eq!(beside("1", 13), [9]);
        assert_eq!(beside("1", 9), [0; 0]);
        assert_eq!(beside("2", 13), [0; 0]);
    }

    /// Both stand on one side of the pointer and in the window, the tooltip next to the pointer.
    #[test]
    fn the_panels_stand_side_by_side_in_the_window() {
        let window = Vec2::new(1000.0, 600.0);
        let (size, worn) = (Vec2::new(200.0, 300.0), Vec2::new(150.0, 400.0));
        let at = |x, y| places(window, Vec2::new(x, y), size, Some(worn));
        let left = (Vec2::new(582.0, 118.0), Vec2::new(428.0, 118.0));
        assert_eq!(at(800.0, 100.0), left);
        let right = (Vec2::new(118.0, 196.0), Vec2::new(322.0, 196.0));
        assert_eq!(at(100.0, 590.0), right);
        let alone = places(window, Vec2::new(300.0, 100.0), size, None).0;
        assert_eq!(alone, Vec2::new(82.0, 118.0));
    }

    #[test]
    fn a_new_tooltip_is_not_seen_until_its_size_is_known() {
        let mut app = App::new();
        app.init_resource::<bevy::ui::UiScale>()
            .add_systems(Update, position_tooltip);
        let mut window = Window {
            resolution: (1000, 600).into(),
            ..default()
        };
        window.set_cursor_position(Some(Vec2::new(300.0, 100.0)));
        let world = app.world_mut();
        world.spawn((window, bevy::window::PrimaryWindow));
        world.spawn((WornTooltipRoot, Node::default(), Visibility::Hidden));
        let size = ComputedNode {
            size: Vec2::new(200.0, 300.0),
            inverse_scale_factor: 1.0,
            ..default()
        };
        let shown = (Node::default(), size, Visibility::Inherited);
        let root = world.spawn((InventoryTooltipRoot, shown)).id();
        let mut top = || {
            app.update();
            app.world().get::<Node>(root).unwrap().top
        };
        assert_eq!(top(), Val::Px(-1200.0));
        assert_eq!(top(), Val::Px(118.0));
    }

    fn line(text: &str, color: Color) -> (String, Color) {
        (text.to_string(), color)
    }

    /// In turn: out, put away and dead. Only a dead pet says so, and in red.
    #[test]
    fn an_attack_pet_is_normal_until_it_is_dead() {
        let pets = pet_rows(&[(6106, "3", "1")]);
        let condition = |state| {
            let hint = pet_hint(
                &scroll("-1"),
                (state, Some("Rex"), Some(6106), None),
                &pets,
                50,
            );
            hint.last().cloned()
        };
        let normal = line("Pet condition : Normal", TEXT_COLOR);
        let dead = line("Pet condition : Dead", DEAD_PET_COLOR);
        let states = [COS_STATE_SUMMONED, COS_STATE_UNSUMMONED, COS_STATE_DEAD];
        let told = states.map(condition);
        assert_eq!(told, [Some(normal.clone()), Some(normal), Some(dead)]);
    }

    /// The block of an attack pet from the top: its level is red above the player's own, and
    /// a pet without a name has the word for that.
    #[test]
    fn an_attack_pet_tells_its_name_and_a_level_that_is_red_above_the_players() {
        let pets = pet_rows(&[(6107, "3", "2")]);
        let hint = |name, player| {
            let item = (COS_STATE_SUMMONED, name, Some(6107), None);
            pet_hint(&scroll("-1"), item, &pets, player)
        };
        let lines = hint(Some("Rex"), 2);
        let words: Vec<_> = lines.iter().map(|(text, _)| text.as_str()).collect();
        let block = [
            "Pet information",
            "Pet name : Rex",
            "Pet level : 2",
            "Pet condition : Normal",
        ];
        assert_eq!(words, block);
        assert_eq!(lines[0].1, HEADING_COLOR);
        assert_eq!(hint(Some("Rex"), 1)[2].1, WARN_COLOR);
        assert_eq!(hint(None, 2)[1].0, "Pet name : No name");
    }

    /// A rented grab pet says how its rent stands: not begun, running (out or away), over.
    /// A grab pet that is not rented says nothing of it.
    #[test]
    fn a_rented_grab_pet_tells_how_its_rent_stands() {
        let pets = pet_rows(&[(7493, "4", "1")]);
        let told = |minutes, state, left| {
            let item = (state, Some("Myowon"), Some(7493), left);
            pet_hint(&scroll(minutes), item, &pets, 50)
        };
        let begins = line("The rental time starts with the first summons.", TEXT_COLOR);
        assert_eq!(told("40320", COS_STATE_NEVER_SUMMONED, None), [begins]);
        let running = [
            line("Rental period", HEADING_COLOR),
            line("1Day 1Hour 1Minute", TEXT_COLOR),
        ];
        assert_eq!(told("40320", COS_STATE_SUMMONED, Some(90_061)), running);
        assert_eq!(told("40320", COS_STATE_UNSUMMONED, Some(90_061)), running);
        let over = line("The pet's rental time is over.", TEXT_COLOR);
        assert_eq!(told("40320", COS_STATE_DEAD, Some(0)), [over]);
        assert!(told("-1", COS_STATE_UNSUMMONED, Some(90_061)).is_empty());
    }

    /// A scroll that has called no pet yet says when its rent begins, and for how many days.
    #[test]
    fn a_scroll_that_called_no_pet_yet_tells_the_days_of_its_rent() {
        let nothing = (COS_STATE_NEVER_SUMMONED, None, None, None);
        let none = ClientCharacterData::default();
        let lines = pet_hint(&scroll("4320"), nothing, &none, 50);
        let begins = line("The rental time starts with the first summons.", TEXT_COLOR);
        let days = [
            begins,
            line("Rental period", HEADING_COLOR),
            line("3Day", TEXT_COLOR),
        ];
        assert_eq!(lines, days);
        assert!(pet_hint(&scroll("-1"), nothing, &none, 50).is_empty());
    }

    /// The row of a scroll for a mount or a beast of burden that calls the animal `code`, with the
    /// stages of its levels or "xxx" for none.
    fn animal_scroll(code: &str, stages: &str) -> ItemDataRow {
        let mut fields = vec![String::from("0"); 161];
        for (column, value) in [(9, "3"), (10, "3"), (11, "3"), (12, "2")] {
            fields[column] = value.into();
        }
        fields[119] = code.into();
        fields[121] = stages.into();
        crate::assets::textdata::test_row(fields)
    }

    /// The characterdata of animals that a scroll calls, each as (ref id, code name, TypeID4,
    /// MaxHP, Speed2, InventorySize).
    fn animal_rows(animals: &[(i32, &str, &str, &str, &str, &str)]) -> ClientCharacterData {
        let rows = animals
            .iter()
            .map(|&(ref_id, code, tid4, hp, speed, slots)| {
                let mut fields = vec![String::from("0"); 105];
                for (column, value) in [(9, "1"), (10, "2"), (11, "3"), (12, tid4)] {
                    fields[column] = value.into();
                }
                for (column, value) in [(2, code), (47, speed), (59, hp), (61, slots)] {
                    fields[column] = value.into();
                }
                (ref_id, crate::assets::textdata::test_row(fields))
            });
        ClientCharacterData::from_table(CharacterData(rows.collect()))
    }

    /// The scroll of a mount tells what the animal is, its HP and its pace; one of a beast of
    /// burden adds the room in its bag. A pace that is no whole number of metres has a decimal.
    #[test]
    fn a_scroll_of_a_mount_tells_its_hp_and_its_pace() {
        let animals = animal_rows(&[
            (2137, "COS_C_HORSE1", "1", "983", "90", "0"),
            (2183, "COS_T_DONKEY", "2", "3933", "36", "32"),
        ]);
        let told = |code| {
            let cos = roster(vec![]);
            let pets = PetContext {
                cos: &cos,
                char_data: &animals,
                player_level: 50,
            };
            let words = ClientUiStrings::default();
            let lines = mount_scroll_lines(&animal_scroll(code, "xxx"), pets, &words);
            lines.into_iter().map(|(line, _)| line).collect::<Vec<_>>()
        };
        let horse = ["Summon item: Vehicle", "HP 983", "Moving speed 9 m"];
        assert_eq!(told("COS_C_HORSE1"), horse);
        let donkey = [
            "Summon item: Trans",
            "HP 3933",
            "Moving speed 3.6 m",
            "Maximum number of slots 32",
        ];
        assert_eq!(told("COS_T_DONKEY"), donkey);
    }

    /// A scroll with stages calls the animal of the last stage that the player's level has come
    /// to, and of the first at the least. The last number of the list is no stage.
    #[test]
    fn a_scroll_with_stages_calls_the_mount_that_the_players_level_reaches() {
        let stages = animal_rows(&[
            (1, "COS_C_OSTRICH_5", "1", "100", "90", "0"),
            (2, "COS_C_OSTRICH_10", "1", "200", "90", "0"),
            (3, "COS_C_OSTRICH_20", "1", "300", "90", "0"),
            (4, "COS_C_OSTRICH_30", "1", "400", "90", "0"),
        ]);
        let scroll = animal_scroll("COS_C_OSTRICH", "5,10,20,30");
        let hp_at = |level| {
            let cos = roster(vec![]);
            let pets = PetContext {
                cos: &cos,
                char_data: &stages,
                player_level: level,
            };
            let lines = mount_scroll_lines(&scroll, pets, &ClientUiStrings::default());
            lines[1].0.clone()
        };
        assert_eq!([1, 12, 99].map(hp_at), ["HP 100", "HP 200", "HP 300"]);
    }

    /// The scroll of a transformation says which monster its user looks like.
    #[test]
    fn a_transformation_scroll_names_the_monster_it_shows() {
        let mut fields = vec![String::from("0"); 105];
        fields[5] = "SN_MOB_TIGERWOMAN".into();
        let row: CharacterDataRow = crate::assets::textdata::test_row(fields);
        let monsters = ClientCharacterData::from_table(CharacterData([(1910, row)].into()));
        let names = ClientTextNames::from_table(TextdataNames(
            [("SN_MOB_TIGERWOMAN".to_string(), "Tiger Woman".to_string())].into(),
        ));
        let cos = roster(vec![]);
        let pets = PetContext {
            cos: &cos,
            char_data: &monsters,
            player_level: 1,
        };
        let words = ClientUiStrings::default();
        let told = monster_line(1910, pets, &names, &words);
        assert_eq!(told, Some(line("Monster : Tiger Woman", TEXT_COLOR)));
        assert_eq!(monster_line(7, pets, &names, &words), None);
    }

    /// A horse for sale tells what it is and how fast, as the scroll of it does in the bag.
    #[test]
    fn a_horse_for_sale_tells_its_hp_and_its_pace() {
        let (mut app, root) = tooltip_app(None);
        let scroll = animal_scroll("COS_C_HORSE1", "xxx");
        let mut tables = app.world_mut().resource_mut::<Tables>();
        tables.item_data = ClientItemData::from_data(crate::assets::textdata::itemdata::ItemData(
            [(107, scroll)].into(),
        ));
        tables.character_data = animal_rows(&[(2137, "COS_C_HORSE1", "1", "983", "90", "0")]);
        *app.world_mut().resource_mut::<StoreHover>() = StoreHover::Good {
            ref_id: 107,
            prices: Vec::new(),
        };
        app.update();
        let kind = color_of(&app, root, "Summon item: Vehicle");
        let pace = color_of(&app, root, "Moving speed 9 m");
        assert_eq!([kind, pace], [HEADING_COLOR, TEXT_COLOR]);
    }

    /// Route 1: the slot's ref matches a pet on the roster, so the wire's own
    /// level is used.
    #[test]
    fn a_summoned_pets_level_comes_from_the_live_roster() {
        let cos = roster(vec![summoned_wolf(6138, 33)]);
        let char_data = ClientCharacterData::default();
        let pets = PetContext {
            cos: &cos,
            char_data: &char_data,
            player_level: 1,
        };
        assert_eq!(pets.level(Some(6138), true), Some(33));
    }

    /// Route 2: the bag slot's `cos_ref_id` is stale, because a growth pet gets
    /// a new characterdata row on every level and `set_cos_state` never rewrites
    /// the slot's ref. The active pet answers instead of the tooltip going
    /// blank — this is the case that made the level "missing" in the first
    /// place, for exactly the pet that had levelled.
    #[test]
    fn a_stale_slot_ref_still_finds_the_summoned_pet() {
        let cos = roster(vec![summoned_wolf(6138, 33)]);
        let char_data = ClientCharacterData::default();
        let pets = PetContext {
            cos: &cos,
            char_data: &char_data,
            player_level: 1,
        };
        // 6134 is the level-29 row the slot was last told about.
        assert_eq!(pets.level(Some(6134), true), Some(33));
    }

    /// ...but only while it is summoned. An unsummoned scroll must not borrow
    /// some other pet's level, and with no characterdata it has no answer.
    #[test]
    fn an_unsummoned_scroll_does_not_borrow_the_active_pets_level() {
        let cos = roster(vec![summoned_wolf(6138, 33)]);
        let char_data = ClientCharacterData::default();
        let pets = PetContext {
            cos: &cos,
            char_data: &char_data,
            player_level: 1,
        };
        assert_eq!(pets.level(Some(6134), false), None);
    }

    /// A scroll that has never been summoned carries no ref at all.
    #[test]
    fn a_never_summoned_scroll_has_no_level() {
        let cos = roster(vec![]);
        let char_data = ClientCharacterData::default();
        let pets = PetContext {
            cos: &cos,
            char_data: &char_data,
            player_level: 1,
        };
        assert_eq!(pets.level(None, false), None);
    }

    /// The hover→tooltip wire, end to end from the state the picking backend
    /// writes (`InventoryState.hovered_slot`) to the panel's visibility.
    ///
    /// #428 reported the popup gone in live play and two static passes found
    /// no defect in this path, so pin the path itself: every early return in
    /// [`refresh_tooltip`] (no root, closed window, empty slot, drag in
    /// progress) silently produces exactly the reported symptom.
    fn tooltip_app(hovered: Option<u8>) -> (App, Entity) {
        let mut app = App::new();
        let mut slots = vec![None; 45];
        slots[13] = Some(InventoryItem {
            slot: 13,
            rent: RentInfo::default(),
            ref_id: 4, // ITEM_ETC_HP_POTION_01
            data: ItemTypeData::Expendable {
                stack_count: 50,
                assimilation_prob: None,
                mag_params: vec![],
            },
        });
        app.insert_resource(InventoryState {
            open: true,
            hovered_slot: hovered,
            ..default()
        })
        .init_resource::<StorageHoveredItem>()
        .init_resource::<StoreHover>()
        .init_resource::<PointedGood>()
        .init_resource::<CosState>()
        .init_resource::<ItemWaits>()
        .init_resource::<Time>()
        .init_resource::<crate::plugins::textdata::Tables>()
        .init_resource::<PlayerProgress>()
        .insert_resource(FontAssets {
            one: Handle::default(),
            two: Handle::default(),
            three: Handle::default(),
            nine: Handle::default(),
        })
        .add_systems(Update, refresh_tooltip);
        app.world_mut().spawn((
            Player,
            Inventory {
                slots,
                avatar_slots: vec![None; 5],
                gold: 0,
            },
        ));
        app.world_mut().spawn((WornTooltipRoot, Visibility::Hidden));
        let root = app
            .world_mut()
            .spawn((InventoryTooltipRoot, Visibility::Hidden))
            .id();
        (app, root)
    }

    fn tooltip_state(app: &App, root: Entity) -> (Visibility, usize) {
        let entity = app.world().entity(root);
        let visibility = *entity.get::<Visibility>().unwrap();
        let lines = panel(app.world(), root).map_or(0, |lines| lines.len());
        (visibility, lines)
    }

    /// The lines of the first panel in `root`.
    fn panel(world: &World, root: Entity) -> Option<&Children> {
        let panels = world.get::<Children>(root)?;
        world.get::<Children>(*panels.first()?)
    }

    /// The worn ring is told beside another one for as long as Shift is held.
    #[test]
    fn shift_tells_what_is_worn_beside_the_tooltip() {
        use crate::plugins::net::inventory::test::equipment;

        let (mut app, _) = tooltip_app(Some(13));
        app.init_resource::<ButtonInput<KeyCode>>();
        let mut columns = vec![String::from("0"); 161];
        for (column, value) in [(9, "3"), (10, "1"), (11, "5"), (12, "3")] {
            columns[column] = value.into();
        }
        let ring = crate::assets::textdata::test_row(columns);
        let items = crate::assets::textdata::itemdata::ItemData([(1, ring)].into());
        app.world_mut().resource_mut::<Tables>().item_data = ClientItemData::from_data(items);
        let world = app.world_mut();
        let mut owns = world.query::<&mut Inventory>();
        let mut own = owns.single_mut(world).unwrap();
        for slot in [11, 13] {
            own.slots[usize::from(slot)] = Some(equipment(slot, 0));
        }
        let mut worn = world.query_filtered::<Entity, With<WornTooltipRoot>>();
        let worn = worn.single(world).unwrap();

        app.update();
        assert_eq!(tooltip_state(&app, worn).0, Visibility::Hidden);
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.press(KeyCode::ShiftLeft);
        app.update();
        assert_eq!(tooltip_state(&app, worn).0, Visibility::Inherited);
        assert_eq!(color_of(&app, worn, "Worn"), HEADING_COLOR);
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.release(KeyCode::ShiftLeft);
        app.update();
        assert_eq!(tooltip_state(&app, worn).0, Visibility::Hidden);
    }

    #[test]
    fn hovering_a_filled_slot_shows_the_tooltip_and_leaving_it_hides_it() {
        let (mut app, root) = tooltip_app(Some(13));
        app.update();
        let (visibility, lines) = tooltip_state(&app, root);
        assert_eq!(visibility, Visibility::Inherited, "tooltip stayed hidden");
        assert!(lines > 0, "tooltip has no text lines");

        // Leaving the slot (what on_slot_out writes) hides it again.
        app.world_mut()
            .resource_mut::<InventoryState>()
            .hovered_slot = None;
        app.update();
        assert_eq!(tooltip_state(&app, root).0, Visibility::Hidden);
    }

    /// As large as the words of the windows, and never two lines in one row.
    #[test]
    fn the_rows_are_those_of_the_originals_bubble() {
        let (mut app, _) = tooltip_app(Some(13));
        app.update();
        let size = FontSize::Px(text_px(font_index_px(0), hud_scale()));
        let mut rows = app.world_mut().query::<(&TextFont, &TextLayout)>();
        assert!(rows.iter(app.world()).count() > 0);
        for (font, layout) in rows.iter(app.world()) {
            assert_eq!(font.font_size, size);
            assert_eq!(layout.linebreak, bevy::text::LineBreak::NoWrap);
        }
    }

    /// An empty slot and a closed window are hovers that must NOT paint a
    /// tooltip — the same code path, so they guard the assertion above from
    /// passing for the wrong reason.
    #[test]
    fn an_empty_slot_or_a_closed_window_shows_no_tooltip() {
        let (mut app, root) = tooltip_app(Some(14)); // empty slot
        app.update();
        assert_eq!(tooltip_state(&app, root).0, Visibility::Hidden);

        let (mut app, root) = tooltip_app(Some(13));
        app.world_mut().resource_mut::<InventoryState>().open = false;
        app.update();
        assert_eq!(tooltip_state(&app, root).0, Visibility::Hidden);
    }

    /// The storage window has no hover observers of its own: it publishes the
    /// hovered item directly, and the same panel renders it (#428's path is
    /// shared, so a break here breaks both windows).
    #[test]
    fn a_storage_hover_paints_the_same_panel() {
        let (mut app, root) = tooltip_app(None);
        app.world_mut().resource_mut::<StorageHoveredItem>().0 = Some(InventoryItem {
            slot: 0,
            rent: RentInfo::default(),
            ref_id: 4,
            data: ItemTypeData::Expendable {
                stack_count: 1,
                assimilation_prob: None,
                mag_params: vec![],
            },
        });
        app.update();
        let (visibility, lines) = tooltip_state(&app, root);
        assert_eq!(visibility, Visibility::Inherited);
        assert!(lines > 0);
    }

    /// How often a stone changes a value that it is not for.
    #[test]
    fn a_stone_tells_how_likely_it_assimilates() {
        let (mut app, root) = tooltip_app(None);
        let mut columns = vec![String::from("0"); 161];
        for (column, value) in [(9, 3), (10, 3), (11, 11), (12, 1)] {
            columns[column] = value.to_string();
        }
        let stone = crate::assets::textdata::test_row(columns);
        let items = crate::assets::textdata::itemdata::ItemData([(4, stone)].into());
        let mut tables = app.world_mut().resource_mut::<Tables>();
        tables.item_data = ClientItemData::from_data(items);
        app.world_mut().resource_mut::<StorageHoveredItem>().0 = Some(InventoryItem {
            slot: 0,
            rent: RentInfo::default(),
            ref_id: 4,
            data: ItemTypeData::Expendable {
                stack_count: 1,
                assimilation_prob: Some(20),
                mag_params: vec![],
            },
        });
        app.update();
        let world = app.world();
        let mut lines = panel(world, root).unwrap()[..].iter();
        let told = "Attribute Assimilation Probability: 20%";
        assert!(lines.any(|line| world.get::<Text>(*line).unwrap().0 == told));
    }

    /// The seconds until its next use run down under the pointer, and afterwards it tells again
    /// how long that takes.
    #[test]
    fn a_repair_kit_counts_down() {
        let (mut app, root) = tooltip_app(Some(13));
        let mut columns = vec![String::from("0"); 161];
        for (column, value) in [(9, "3"), (10, "3"), (11, "1"), (12, "10")] {
            columns[column] = value.into();
        }
        columns[118] = String::from("20000");
        columns[119] = String::from("COOLTIME:0x000000C9");
        let kit = crate::assets::textdata::test_row(columns);
        let items = crate::assets::textdata::itemdata::ItemData([(4, kit)].into());
        let mut tables = app.world_mut().resource_mut::<Tables>();
        tables.item_data = ClientItemData::from_data(items);
        app.update();
        assert_eq!(color_of(&app, root, "Reuse time 20 Second"), TEXT_COLOR);

        let whole = Duration::from_secs(20);
        let mut waits = app.world_mut().resource_mut::<ItemWaits>();
        waits.begin(Waiting::Group(0xC9), whole, whole, Duration::ZERO);
        for (passed, left) in [(5, 15), (14, 1), (1, 20)] {
            let mut time = app.world_mut().resource_mut::<Time>();
            time.advance_by(Duration::from_secs(passed));
            app.update();
            let line = format!("Reuse time {left} Second");
            assert_eq!(color_of(&app, root, &line), TEXT_COLOR);
        }
    }

    /// The panel stays up while the merchant tells all of a good that so far
    /// had only a kind, and it goes with the pointer.
    #[test]
    fn a_consigned_good_paints_the_same_panel() {
        let (mut app, root) = tooltip_app(None);
        let potion = InventoryItem {
            slot: 0,
            rent: RentInfo::default(),
            ref_id: 4,
            data: ItemTypeData::Expendable {
                stack_count: 1,
                assimilation_prob: None,
                mag_params: vec![],
            },
        };
        for (pointed, visibility) in [
            (PointedGood::Kind(4), Visibility::Inherited),
            (PointedGood::Known(potion), Visibility::Inherited),
            (PointedGood::None, Visibility::Hidden),
        ] {
            *app.world_mut().resource_mut::<PointedGood>() = pointed;
            app.update();
            assert_eq!(tooltip_state(&app, root).0, visibility);
        }
    }

    /// Nothing else in the shop window says what a good costs, so its tooltip
    /// names every price, each on a line of its own.
    #[test]
    fn the_tooltip_of_a_good_ends_with_its_prices() {
        let (mut app, root) = tooltip_app(None);
        *app.world_mut().resource_mut::<StoreHover>() = StoreHover::Good {
            ref_id: 4,
            prices: vec![
                (ShopCurrency::Gold, 2_700_000),
                (ShopCurrency::HonorPoints, 1000),
            ],
        };
        app.update();
        assert_eq!(tooltip_state(&app, root).0, Visibility::Inherited);
        let world = app.world();
        let lines: Vec<&str> = panel(world, root).unwrap()[..]
            .iter()
            .map(|line| world.get::<Text>(*line).unwrap().as_str())
            .collect();
        let prices = ["<Price>", "2700000 Gold", "1000 Honor Points"];
        assert_eq!(lines[0], "Item #4");
        assert_eq!(lines[2..], prices);
    }

    /// The level that an item asks for is red until the character has it. One
    /// gained in the game counts: the character came into it at another.
    #[test]
    fn the_required_level_goes_by_the_level_of_now() {
        let (mut app, root) = tooltip_app(None);
        let mut columns = vec![String::from("0"); 161];
        for (column, value) in [(9, 3), (10, 1), (11, 6), (12, 2), (33, 5)] {
            columns[column] = value.to_string();
        }
        let sword = crate::assets::textdata::test_row(columns);
        app.world_mut()
            .resource_mut::<crate::plugins::textdata::Tables>()
            .item_data = ClientItemData::from_data(crate::assets::textdata::itemdata::ItemData(
            [(107, sword)].into(),
        ));
        let color_at = |level| {
            app.world_mut().resource_mut::<PlayerProgress>().level = level;
            *app.world_mut().resource_mut::<StoreHover>() = StoreHover::Good {
                ref_id: 107,
                prices: Vec::new(),
            };
            app.update();
            let world = app.world();
            let required = panel(world, root).unwrap()[..]
                .iter()
                .find(|line| world.get::<Text>(**line).unwrap().0 == "Required level 5");
            world.get::<TextColor>(*required.unwrap()).unwrap().0
        };
        assert_eq!([4, 5].map(color_at), [WARN_COLOR, TEXT_COLOR]);
    }

    /// A suit tells what it takes of the level of its job, in the words of its country, and the
    /// line is red until the character has come so far in its own job.
    #[test]
    fn a_suit_tells_the_level_of_its_job_it_takes() {
        for (country, title) in [(0, "Thief"), (1, "Outlaw")] {
            let (mut app, root) = tooltip_app(None);
            let mut columns = vec![String::from("0"); 161];
            let suit = [
                (9, 3),
                (10, 1),
                (11, 7),
                (12, 2),
                (14, country),
                (33, 20),
                (34, 3),
                (35, 3),
            ];
            for (column, value) in suit {
                columns[column] = value.to_string();
            }
            let suit = crate::assets::textdata::test_row(columns);
            let mut tables = app.world_mut().resource_mut::<Tables>();
            tables.item_data = ClientItemData::from_data(
                crate::assets::textdata::itemdata::ItemData([(107, suit)].into()),
            );
            tables.ui_strings = ClientUiStrings::from_rows(&[
                ("UIIT_STT_CHAR_JOBGRADE", "Job level"),
                ("UIIT_STT_CLASS_THIEF_3", "Thief"),
                ("UIIT_STT_CLASS_EU_THIEF_3", "Outlaw"),
            ]);
            let mut players = app.world_mut().query_filtered::<Entity, With<Player>>();
            let player = players.single(app.world()).unwrap();
            let color_at = |job_level| {
                let job = JobInfo {
                    job_name: String::new(),
                    job_type: 2,
                    job_level,
                    job_exp: 0,
                    job_contribution: 0,
                    job_reward: 0,
                };
                let info = CharacterInfo {
                    job: Some(job),
                    ..default()
                };
                app.world_mut().entity_mut(player).insert(info);
                *app.world_mut().resource_mut::<StoreHover>() = StoreHover::Good {
                    ref_id: 107,
                    prices: Vec::new(),
                };
                app.update();
                color_of(&app, root, &format!("Job level: {title}"))
            };
            assert_eq!([2, 3].map(color_at), [WARN_COLOR, TEXT_COLOR]);
        }
    }

    /// A European armour names the masteries it is for, and a line is red unless the character has
    /// learned that mastery to the level asked: the line of level 0 too, which the server lets
    /// anybody wear.
    #[test]
    fn an_armour_tells_the_masteries_it_is_for() {
        let (mut app, root) = tooltip_app(None);
        let mut columns = vec![String::from("0"); 161];
        let kind = [(9, 3), (10, 1), (11, 10), (12, 3), (14, 1), (33, 1)];
        let asked = [(34, 513), (35, 20), (36, 515), (37, 20), (38, 518), (39, 0)];
        for (column, value) in kind.into_iter().chain(asked) {
            columns[column] = value.to_string();
        }
        let light = crate::assets::textdata::test_row(columns);
        app.world_mut().resource_mut::<Tables>().item_data = ClientItemData::from_data(
            crate::assets::textdata::itemdata::ItemData([(107, light)].into()),
        );
        let mut book = SkillBook::default();
        book.masteries.insert(515, 20);
        app.insert_resource(book);
        *app.world_mut().resource_mut::<StoreHover>() = StoreHover::Good {
            ref_id: 107,
            prices: Vec::new(),
        };
        app.update();
        let line = |(name, level): (&str, u32)| {
            color_of(
                &app,
                root,
                &format!("Mastery level: {name} Mastery {level}"),
            )
        };
        let colors = [("Warrior", 20), ("Rogue", 20), ("Cleric", 0)].map(line);
        assert_eq!(colors, [WARN_COLOR, TEXT_COLOR, WARN_COLOR]);
    }

    /// The colour of the line of the panel that says `text`.
    fn color_of(app: &App, root: Entity, text: &str) -> Color {
        let world = app.world();
        let line = panel(world, root).unwrap()[..]
            .iter()
            .find(|line| world.get::<Text>(**line).unwrap().0 == text);
        world.get::<TextColor>(*line.unwrap()).unwrap().0
    }

    /// 10 percent of the 44 points of its kind are 4 more.
    #[test]
    fn the_durability_of_an_item_goes_by_its_blue_values() {
        let (items, mut armour) = armour();
        armour.mag_params = vec![MagicParam {
            kind: 80,
            value: 10,
        }];
        let mut longer = ["0"; 49];
        (longer[0], longer[1], longer[2]) = ("1", "80", "MATTR_DUR");
        let longer = MagicOptionData::parse(&longer.join("\t")).unwrap();
        let mut lines = Vec::new();
        equipment_lines(
            &mut lines,
            &items[&1403],
            &armour,
            &ClientMagicOptions::from_data(longer),
            &ClientUiStrings::default(),
        );
        let durability = "Durability 44/48 (+6%)";
        assert!(lines.iter().any(|(line, _)| line == durability));
    }

    #[test]
    fn what_helps_in_alchemy_tells_how_often_it_still_does() {
        let options = ClientMagicOptions::of(&[
            (11, "MATTR_STR", *b"\0str"),
            (53, "MATTR_SOLID", *b"soli"),
            (234, "MATTR_REPAIR", *b"\0rep"),
        ]);
        let line = |id| {
            let option = options.get(id).unwrap();
            blue_line(option, 3, &ClientUiStrings::default())
        };
        assert_eq!(line(11), "STR +3");
        assert_eq!(line(53), "Steady (3 times)");
        assert_eq!(line(234), "Available Number of Repair (2 times)");
    }

    #[test]
    fn an_item_shows_what_its_variance_and_its_plus_make_of_it() {
        let (items, armour) = armour();
        let mut lines = Vec::new();
        equipment_lines(
            &mut lines,
            &items[&1403],
            &armour,
            &ClientMagicOptions::default(),
            &ClientUiStrings::default(),
        );
        let lines: Vec<&str> = lines.iter().map(|(line, _)| line.as_str()).collect();
        assert_eq!(
            lines,
            [
                "Phy. def. pwr. 2.6 (+10%)",
                "Mag. def. pwr. 4.5 (+26%)",
                "Parry rate 5 (+26%)",
                "Durability 44/44 (+6%)",
                "Phy. reinforce 5.0 % (+32%)",
                "Mag. reinforce 8.6 % (+48%)",
                ""
            ]
        );
    }
}
