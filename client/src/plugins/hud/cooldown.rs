//! The clock over what cannot be used again yet: a skill ([`SkillCooldowns`]) or an item
//! ([`ItemWaits`]), on the quickslots, in the skill window and in the bag. On a quickslot the
//! time that is left stands in the middle of it.
//!
//! **The sweep is the original's own art, one frame per draw.**
//! `interface/skill/skill_delay.ddj` is a 256x256 sheet that tiles as a 16x16
//! grid of 16x16-px frames; 236 of the 256 cells carry ink (0..=235) and their
//! opaque-pixel counts fall monotonically 256 -> 12, i.e. frame 0 is a full
//! black disc and frame 235 a 2 px sliver at twelve o'clock
//! (`docs/re/ui/hud-cooldown.md` §3, measured from the file). So the animation
//! is an *index*, not a shader: the remaining fraction of the whole wait
//! picks one of the 236 frames, and `ImageNode::rect`
//! samples it out of the sheet — bevy's documented one-off alternative to a
//! `TextureAtlas`, which keeps this to two fields on an existing node instead
//! of a new atlas asset.
//!
//! Deviation: the sheet's frames are 16x16 while the surfaces they cover are
//! 28 px (skill window) and 32 px (slots), so the frame is stretched to the
//! icon instead of drawn at its authored size — a 16 px disc centred on a 32 px
//! icon would leave the icon's corners uncovered, which is the one thing a
//! cooldown overlay must not do.

use std::time::Duration;

use bevy::prelude::*;

use sro_textdata::media_path;

use crate::features::devil_spirit::skills::SpiritSkill;
use crate::plugins::hud::game_window::art_piece;
use crate::plugins::hud::inventory::model::InventoryState;
use crate::plugins::hud::inventory::ui::InventoryGridCell;
use crate::plugins::hud::item_waits::ItemWaits;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::skill_window::ui::SkillCell;
use crate::plugins::hud::slot::{over_slot, stretched};
use crate::plugins::hud::underbar::model::{QuickSlots, SlotAction};
use crate::plugins::hud::underbar::ui::{UbSlotCell, UbSpecialSlotCell};
use crate::plugins::net::inventory::{Inventory, BAG_FIRST_SLOT, SLOTS_PER_PAGE};
use crate::plugins::player::Player;
use crate::plugins::skills::cast::SkillCooldowns;
use crate::plugins::textdata::Tables;

/// The original's cooldown sweep sheet (256x256, 16x16 frames of 16x16 px).
pub const WEDGE_ART: &str = "media://interface/skill/skill_delay.ddj";
/// Frames per row/column in that sheet.
const WEDGE_GRID: usize = 16;
/// One frame's edge, in source pixels.
const WEDGE_FRAME_PX: f32 = 16.0;
/// Cells 0..=235 carry ink; the remaining 20 are fully transparent.
pub const WEDGE_FRAMES: usize = 236;

/// Which sweep frame shows `fraction` of the cooldown still to run.
///
/// Frame 0 is the full disc, so a just-started cooldown (`1.0`) is 0 and a
/// nearly-finished one (`0.0`) is the last inked frame, 235.
pub fn wedge_frame(fraction_remaining: f32) -> usize {
    // NaN (a zero-length delay divided into itself) is treated as "just
    // started": the full disc is the safe end of the ramp, since it can only
    // ever be too cautious for one frame.
    let fraction = if fraction_remaining.is_nan() {
        1.0
    } else {
        fraction_remaining.clamp(0.0, 1.0)
    };
    let last = WEDGE_FRAMES - 1;
    (((1.0 - fraction) * last as f32).round() as usize).min(last)
}

/// The source rect of sweep frame `index`, row-major in the 16x16 grid.
pub fn wedge_rect(index: usize) -> Rect {
    let index = index.min(WEDGE_FRAMES - 1);
    let x = (index % WEDGE_GRID) as f32 * WEDGE_FRAME_PX;
    let y = (index / WEDGE_GRID) as f32 * WEDGE_FRAME_PX;
    Rect::new(x, y, x + WEDGE_FRAME_PX, y + WEDGE_FRAME_PX)
}

/// The clock over an icon, as a child of what holds the icon: what is left of a wait and of how
/// much, `None` when nothing waits.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[require(Node = over_slot(), Visibility = Visibility::Hidden, Pickable = Pickable::IGNORE)]
pub struct Clock(Option<(Duration, Duration)>);

/// The seconds that are left, on the clock of a quickslot.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[require(Node = over_slot(), ImageNode = stretched(), Pickable = Pickable::IGNORE)]
pub struct Countdown(u64);

/// A clock that stands still.
pub fn clock(asset_server: &AssetServer) -> impl Bundle {
    let face = ImageNode {
        image: asset_server.load(WEDGE_ART),
        rect: Some(wedge_rect(0)),
        ..stretched()
    };
    (Clock::default(), face)
}

/// Sets the clocks by what waits.
#[allow(clippy::too_many_arguments)]
fn set_clocks(
    time: Res<Time>,
    skills: Res<SkillCooldowns>,
    items: Res<ItemWaits>,
    tables: Res<Tables>,
    quickslots: Res<QuickSlots>,
    bag: Res<InventoryState>,
    inventories: Query<&Inventory, With<Player>>,
    slots: Query<(&UbSlotCell, &Children)>,
    special_slots: Query<&Children, With<UbSpecialSlotCell>>,
    skill_cells: Query<(&SkillCell, &Children)>,
    spirit_skills: Query<(&SpiritSkill, &Children)>,
    bag_cells: Query<(&InventoryGridCell, &Children)>,
    mut clocks: Query<&mut Clock>,
) {
    let mut set = |children: &Children, left| {
        for child in children {
            if let Ok(mut clock) = clocks.get_mut(*child) {
                clock.set_if_neq(Clock(left));
            }
        }
    };
    let skill = |ref_id: u32| {
        let left = skills.0.get(&ref_id)? - time.elapsed_secs_f64();
        let left = Duration::try_from_secs_f64(left).ok()?;
        let row = tables.skill_data.get(&(ref_id as i32));
        let whole = row.map_or(left, |row| {
            Duration::from_millis(row.reuse_delay_ms().into())
        });
        (!left.is_zero()).then_some((left, whole))
    };
    let item = |ref_id: u32| {
        let row = tables.item_data.get(&(ref_id as i32))?;
        items.on(row, time.elapsed())
    };
    let action = |action| match action {
        Some(SlotAction::Skill { ref_id }) => skill(ref_id),
        Some(SlotAction::Item { ref_id }) => item(ref_id),
        _ => None,
    };

    for (cell, children) in &slots {
        set(children, action(quickslots.visible(cell.0)));
    }
    for children in &special_slots {
        set(children, action(quickslots.special));
    }
    // A cell that is not learned shows the gray art and has nothing to wait for.
    for (cell, children) in &skill_cells {
        set(children, cell.learned_id.and_then(|id| skill(id as u32)));
    }
    for (place, children) in &spirit_skills {
        set(children, place.skill.and_then(skill));
    }
    let inventory = inventories.single().ok();
    for (cell, children) in &bag_cells {
        let slot = BAG_FIRST_SLOT + bag.active_page * SLOTS_PER_PAGE + cell.index;
        let lying = inventory.and_then(|inventory| inventory.get(slot));
        set(children, lying.and_then(|lying| item(lying.ref_id)));
    }
}

/// Draws the clocks that have moved.
fn draw_clocks(
    mut clocks: Query<(&Clock, &mut ImageNode, &mut Visibility, Option<&Children>), Changed<Clock>>,
    mut countdowns: Query<&mut Countdown>,
) {
    for (clock, mut face, mut visibility, children) in &mut clocks {
        let Some((left, whole)) = clock.0 else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        visibility.set_if_neq(Visibility::Inherited);
        face.rect = Some(wedge_rect(wedge_frame(left.div_duration_f32(whole))));
        for child in children.into_iter().flatten() {
            if let Ok(mut countdown) = countdowns.get_mut(*child) {
                countdown.set_if_neq(Countdown(left.as_secs()));
            }
        }
    }
}

/// What a countdown shows of so many seconds: the hours, the minutes or the seconds, never two
/// of them, and the shade behind it. All of it is the original's
/// `[F OpenVSRO, e404152d5: CIFSlotWithHelp::RenderCooldown]`.
fn shown(seconds: u64) -> (u64, Color, &'static str) {
    match seconds {
        3_601.. => (seconds / 3_600, Color::srgb_u8(0, 12, 169), "int_effect"),
        61.. => (seconds / 60, Color::srgb_u8(225, 231, 0), "icon_effect"),
        _ => (seconds, Color::WHITE, "icon_effect"),
    }
}

/// Writes the countdowns that have changed, in the middle of their slots.
fn write_countdowns(
    mut countdowns: Query<(Entity, &Countdown, &mut ImageNode), Changed<Countdown>>,
    asset_server: Res<AssetServer>,
    mut digits: Local<Vec<Handle<Image>>>,
    mut commands: Commands,
) {
    // Held, so that none is read again from the archive when it is its turn.
    if digits.is_empty() {
        let path = |digit| media_path(&format!("effect/icon/cool_time_{digit}.ddj"));
        *digits = (0..10)
            .map(|digit| asset_server.load(path(digit)))
            .collect();
    }
    for (entity, countdown, mut shade) in &mut countdowns {
        let (number, color, art) = shown(countdown.0);
        shade.image = asset_server.load(media_path(&format!("effect/icon/{art}.ddj")));
        let number: Vec<usize> = number
            .to_string()
            .bytes()
            .map(|digit| usize::from(digit - b'0'))
            .collect();
        let first = 16.0 - 4.0 * number.len() as f32;
        let mut middle = commands.entity(entity);
        middle.despawn_children().with_children(|middle| {
            for (place, digit) in number.into_iter().enumerate() {
                let rect = (first + 8.0 * place as f32, 10.0, 8.0, 12.0);
                let art = digits[digit].clone();
                middle
                    .spawn(art_piece(art, NodeImageMode::Stretch, rect, hud_scale()))
                    .entry::<ImageNode>()
                    .and_modify(move |mut art| art.color = color);
            }
        });
    }
}

pub struct CooldownPlugin;

impl Plugin for CooldownPlugin {
    fn build(&self, app: &mut App) {
        let clocks = (set_clocks, draw_clocks, write_countdowns);
        app.add_systems(Update, clocks.chain().run_if(super::hud_scenes));
    }
}

#[cfg(test)]
mod test {
    use packets::agent::character_data::{InventoryItem, ItemTypeData};

    use super::*;
    use crate::assets::textdata::itemdata::{ItemData, Waiting};
    use crate::assets::textdata::test_row;
    use crate::plugins::hud::window_smoke::hud_app;
    use crate::plugins::textdata::ClientItemData;

    /// A scroll that waits for another minute and a half says so on its quickslot, and in the bag
    /// only its clock runs.
    #[test]
    fn a_waiting_item_shows_it_wherever_it_is() {
        const SCROLL: u32 = 42;
        let mut columns = vec![String::from("0"); 161];
        for (column, value) in [(1, "42"), (9, "3"), (10, "3"), (11, "9"), (118, "300000")] {
            columns[column] = value.to_owned();
        }
        columns[119] = String::from("COOLTIME:0x00000000");
        let rows = [(SCROLL as i32, test_row(columns))].into();

        let mut app = hud_app();
        let world = app.world_mut();
        world.resource_mut::<Tables>().item_data = ClientItemData::from_data(ItemData(rows));
        let on_the_bar = SlotAction::Item { ref_id: SCROLL };
        world.resource_mut::<QuickSlots>().slots[0] = Some(on_the_bar);
        let mut slots = vec![None; 45];
        slots[13] = Some(InventoryItem {
            slot: 13,
            rent: default(),
            ref_id: SCROLL,
            data: ItemTypeData::MagicCube { elixir_count: 1 },
        });
        world.spawn((Player, Inventory { slots, ..default() }));
        let now = world.resource::<Time>().elapsed();
        let [whole, left] = [300, 90].map(Duration::from_secs);
        let mut waits = world.resource_mut::<ItemWaits>();
        waits.begin(Waiting::Item(SCROLL), whole, left, now);
        app.update();

        let world = app.world_mut();
        let mut clocks = world.query::<(&Visibility, &ChildOf, &Clock)>();
        let cells: Vec<Entity> = clocks
            .iter(world)
            .filter(|(visibility, ..)| **visibility == Visibility::Inherited)
            .map(|(_, cell, _)| cell.parent())
            .collect();
        assert_eq!(cells.len(), 2);
        let on_bar = |cell: &Entity| {
            world
                .get::<UbSlotCell>(*cell)
                .is_some_and(|cell| cell.0 == 0)
        };
        assert!(cells.iter().any(on_bar));
        let in_bag = |cell: &Entity| world.get::<InventoryGridCell>(*cell).is_some();
        assert!(cells.iter().any(in_bag));

        let mut countdowns = world.query::<(&Countdown, &Children)>();
        let mut running = countdowns
            .iter(world)
            .filter(|(countdown, _)| countdown.0 > 0);
        let (_, digits) = running.next().expect("the number on the quickslot");
        assert!(running.next().is_none());
        let [digit] = digits[..] else {
            panic!("the minutes that are left have one digit");
        };
        let yellow = Color::srgb_u8(225, 231, 0);
        assert_eq!(world.get::<ImageNode>(digit).unwrap().color, yellow);
    }

    /// #369: the sweep is an index into the original's own 236-frame sheet, so
    /// the two ends have to land exactly — frame 0 is the full disc (nothing of
    /// the cooldown has run) and frame 235 the last sliver (it is about to end).
    /// A fraction outside 0..=1 (a replayed cooldown longer than the table's
    /// delay, say) must clamp rather than index past the inked cells.
    #[test]
    fn wedge_frames_run_from_the_full_disc_to_the_last_sliver() {
        assert_eq!(wedge_frame(1.0), 0);
        assert_eq!(wedge_frame(0.0), WEDGE_FRAMES - 1);
        // half-way is 117.5 of 235, and `round` takes it away from zero
        assert_eq!(wedge_frame(0.5), 118);
        assert_eq!(wedge_frame(2.0), 0, "over 100% remaining clamps to full");
        assert_eq!(wedge_frame(-1.0), WEDGE_FRAMES - 1);
        assert_eq!(wedge_frame(f32::NAN), 0, "NaN shows the full disc");

        // as time runs down the frame index only ever rises
        let mut previous = 0;
        for step in 0..=100 {
            let fraction = 1.0 - step as f32 / 100.0;
            let frame = wedge_frame(fraction);
            assert!(frame >= previous, "frame went backwards at {fraction}");
            assert!(frame < WEDGE_FRAMES);
            previous = frame;
        }
    }

    /// The frames are read out of a 256x256 sheet as a row-major 16x16 grid of
    /// 16x16 cells; an off-by-one here samples a neighbouring frame, which looks
    /// like a jittering clock rather than a crash.
    #[test]
    fn wedge_rects_tile_the_sheet_row_major() {
        assert_eq!(wedge_rect(0), Rect::new(0.0, 0.0, 16.0, 16.0));
        assert_eq!(wedge_rect(15), Rect::new(240.0, 0.0, 256.0, 16.0));
        assert_eq!(wedge_rect(16), Rect::new(0.0, 16.0, 16.0, 32.0));
        // the last inked cell: 235 = row 14, column 11
        assert_eq!(
            wedge_rect(WEDGE_FRAMES - 1),
            Rect::new(176.0, 224.0, 192.0, 240.0)
        );
        // and nothing ever samples outside the sheet
        for index in 0..WEDGE_FRAMES {
            let rect = wedge_rect(index);
            assert!(rect.max.x <= 256.0 && rect.max.y <= 256.0);
            assert_eq!(rect.max - rect.min, Vec2::splat(WEDGE_FRAME_PX));
        }
        // an out-of-range index is pinned to the last inked frame rather than
        // sampling one of the 20 empty cells
        assert_eq!(wedge_rect(WEDGE_FRAMES), wedge_rect(WEDGE_FRAMES - 1));
    }
}
