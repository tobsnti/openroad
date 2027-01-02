//! Locked items (`hud.item_locks`): what the player locks with Ctrl and a right-click cannot be
//! sold, dropped, taken apart or put into the stall until it is unlocked.
//!
//! Idea: a lock lives in the client alone, by character and slot in the player's options, and
//! whoever would give the item away asks [`ItemLocks`]. No packet names an item beyond its slot,
//! so the bag is compared with itself from change to change, and a lock follows what it was put
//! on. What a window would take out of the hand goes back to its slot before the window sees it.

use std::collections::BTreeMap;

use bevy::ecs::system::SystemParam;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use packets::agent::character_data::{InventoryItem, ItemTypeData};

use super::drop_item::let_go;
use super::model::InventoryState;
use super::ui::{end_carry, DragGhost, EquipSlotCell, InventoryGridCell};
use super::wear::bag_slot;
use crate::core::keys::{FixedKey, FixedKeys};
use crate::plugins::config::ClientConfig;
use crate::plugins::hud::consignment::ui::ConsignmentWindow;
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::stall::ui::StallWindowRoot;
use crate::plugins::hud::store::ui::StoreWindowRoot;
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::net::inventory::{stack_count, Inventory};
use crate::plugins::player::Player;
use crate::plugins::settings::options::{GameOptions, LockedItem};

pub const IS_LOCKED: &str = "This item is locked. Ctrl and a right-click unlock it.";

type Locks = BTreeMap<u8, LockedItem>;

/// What a slot holds, and how many pieces of it.
type Held = Option<(LockedItem, u16)>;

fn held(item: &InventoryItem) -> (LockedItem, u16) {
    let (plus, variance) = match &item.data {
        ItemTypeData::Equipment(equipment) => (equipment.opt_level, equipment.variance),
        _ => (0, 0),
    };
    let item_id = LockedItem {
        ref_id: item.ref_id,
        plus,
        variance,
    };
    (item_id, stack_count(item).unwrap_or(1))
}

/// Asked before an item is given away.
#[derive(SystemParam)]
pub struct ItemLocks<'w> {
    options: Res<'w, GameOptions>,
    vitals: Res<'w, PlayerVitals>,
    config: Option<Res<'w, ClientConfig>>,
}

impl ItemLocks<'_> {
    pub fn holds(&self, slot: u8) -> bool {
        let locks = self.options.item_locks.get(&self.vitals.name);
        are_on(self.config.as_deref()) && locks.is_some_and(|locks| locks.contains_key(&slot))
    }
}

fn are_on(config: Option<&ClientConfig>) -> bool {
    config.is_none_or(|config| config.hud.item_locks)
}

/// Lock what lies in this slot, or unlock it.
#[derive(Message, Clone, Copy, Debug)]
pub struct TurnLock(u8);

/// Ctrl, for the press of a slot.
#[derive(SystemParam)]
pub struct LockHand<'w, 's> {
    keys: FixedKeys<'w, 's>,
    config: Option<Res<'w, ClientConfig>>,
    turns: MessageWriter<'w, TurnLock>,
}

impl LockHand<'_, '_> {
    /// Whether a right-click on `slot` turns its lock, and so does nothing else.
    pub fn takes(&mut self, slot: u8) -> bool {
        let locks = are_on(self.config.as_deref()) && self.keys.held(FixedKey::Ctrl);
        if locks {
            self.turns.write(TurnLock(slot));
        }
        locks
    }
}

/// The locks once the bag went from `before` to `now`. A lock stays with an item that still lies
/// there, goes along to the place that has changed and holds the item now, and stays on one that
/// was only enhanced. It is gone with its item.
fn follow(locks: &Locks, before: &[Held], now: &[Held]) -> Locks {
    let at = |bag: &[Held], slot: u8| bag.get(usize::from(slot)).copied().flatten();
    let holds = |slot: u8, item: LockedItem| at(now, slot).is_some_and(|(held, _)| held == item);
    let (mut followed, moved): (Locks, Locks) =
        locks.iter().partition(|(slot, item)| holds(**slot, **item));
    for (slot, item) in moved {
        let mut places = (0..now.len()).filter_map(|to| u8::try_from(to).ok());
        let to = places.find(|to| {
            holds(*to, item) && at(before, *to) != at(now, *to) && !followed.contains_key(to)
        });
        let here = at(now, slot).map(|(held, _)| held);
        let enhanced = here.filter(|held| held.ref_id == item.ref_id);
        if let Some((slot, item)) = to
            .map(|to| (to, item))
            .or(enhanced.map(|held| (slot, held)))
        {
            followed.insert(slot, item);
        }
    }
    followed
}

/// Keeps the locks of the character with their items, and turns those the player clicks.
pub fn keep_locks(
    inventories: Query<Ref<Inventory>, With<Player>>,
    vitals: Res<PlayerVitals>,
    mut turns: MessageReader<TurnLock>,
    mut before: Local<Vec<Held>>,
    mut options: ResMut<GameOptions>,
    mut log: ResMut<SystemMessageLog>,
) {
    let Ok(inventory) = inventories.single() else {
        return;
    };
    if vitals.name.is_empty() {
        return;
    }
    let kept = options.item_locks.get(&vitals.name);
    let mut locks = kept.cloned().unwrap_or_default();
    if inventory.is_changed() || vitals.is_changed() {
        let slots = inventory.slots.iter();
        let now: Vec<Held> = slots.map(|item| item.as_ref().map(held)).collect();
        locks = follow(&locks, &before, &now);
        *before = now;
    }
    for TurnLock(slot) in turns.read() {
        let Some(item) = inventory.get(*slot) else {
            continue;
        };
        if locks.remove(slot).is_some() {
            log.tell("The item is unlocked.");
        } else {
            locks.insert(*slot, held(item).0);
            log.tell(
                "The item is locked: it cannot be sold, dropped, taken apart or put into the \
                 stall. Ctrl and a right-click unlock it.",
            );
        }
    }
    if kept.is_some_and(|kept| *kept != locks) || kept.is_none() && !locks.is_empty() {
        options.item_locks.insert(vitals.name.clone(), locks);
    }
}

/// The windows that sell what is let go over them.
type SellingWindows = Or<(
    With<StoreWindowRoot>,
    With<StallWindowRoot>,
    With<ConsignmentWindow>,
)>;

/// A locked item let go over a window that would sell it goes back to its slot. It runs before
/// `Update`, where those windows look at the hand.
pub fn put_locked_back(
    mouse: Res<ButtonInput<MouseButton>>,
    windows: Query<&Hovered, SellingWindows>,
    ghosts: Query<Entity, With<DragGhost>>,
    locks: ItemLocks,
    mut state: ResMut<InventoryState>,
    mut log: ResMut<SystemMessageLog>,
    mut commands: Commands,
) {
    let is_locked = state.drag.is_some_and(|slot| locks.holds(slot));
    if is_locked && let_go(&mouse) && windows.iter().any(|hovered| hovered.get()) {
        end_carry(&mut state, &ghosts, &mut commands);
        log.tell(IS_LOCKED);
    }
}

/// The padlock on a locked item, as a child of its cell: in the lower left corner, which the
/// count and the `+N` leave free.
#[derive(Component)]
#[require(Node = corner(), Visibility = Visibility::Hidden, Pickable = Pickable::IGNORE)]
pub struct LockMark;

const BRASS: Color = Color::srgb_u8(255, 217, 83);

fn corner() -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: percent(9),
        bottom: percent(9),
        width: percent(36),
        height: percent(48),
        ..default()
    }
}

/// The bow of the padlock, and its body with the keyhole below. Black around and inside the bow
/// sets it off from any picture.
pub fn spawn_mark(cell: &mut ChildSpawnerCommands) {
    let part = |left: i32, top: i32, width: i32, height: i32| Node {
        position_type: PositionType::Absolute,
        left: percent(left),
        top: percent(top),
        width: percent(width),
        height: percent(height),
        ..default()
    };
    let rim = Outline::new(px(1), Val::ZERO, Color::BLACK);
    cell.spawn(LockMark).with_children(|mark| {
        mark.spawn((
            Node {
                border: UiRect::all(px(2)),
                border_radius: BorderRadius::top(percent(50)),
                ..part(14, 0, 72, 62)
            },
            BackgroundColor(Color::BLACK),
            BorderColor::all(BRASS),
            rim,
            Pickable::IGNORE,
        ));
        mark.spawn((
            part(0, 45, 100, 55),
            BackgroundColor(BRASS),
            rim,
            Pickable::IGNORE,
        ));
        mark.spawn((
            part(42, 60, 16, 24),
            BackgroundColor(Color::BLACK),
            Pickable::IGNORE,
        ));
    });
}

/// Shows the padlocks of the page that is open, and of what the character wears.
pub fn show_locks(
    locks: ItemLocks,
    state: Res<InventoryState>,
    bag: Query<(&InventoryGridCell, &Children)>,
    worn: Query<(&EquipSlotCell, &Children)>,
    mut marks: Query<&mut Visibility, With<LockMark>>,
) {
    let bag = bag
        .iter()
        .map(|(cell, children)| (bag_slot(cell, state.active_page), children));
    let worn = worn.iter().map(|(cell, children)| (cell.slot, children));
    for (slot, children) in bag.chain(worn) {
        let shown = match locks.holds(slot) {
            true => Visibility::Inherited,
            false => Visibility::Hidden,
        };
        for child in children {
            if let Ok(mut mark) = marks.get_mut(*child) {
                mark.set_if_neq(shown);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::config::tests::example_config;
    use crate::plugins::hud::store::ui::testing::stack;

    fn item(ref_id: u32, plus: u8) -> LockedItem {
        LockedItem {
            ref_id,
            plus,
            variance: 0,
        }
    }

    const SWORD: Held = Some((
        LockedItem {
            ref_id: 5,
            plus: 0,
            variance: 0,
        },
        1,
    ));

    /// Where the lock is that lay on slot 0.
    fn after(before: &[Held], now: &[Held]) -> Option<u8> {
        let locks = Locks::from([(0, before[0].expect("an item").0)]);
        let locks = follow(&locks, before, now);
        for (slot, item) in &locks {
            assert_eq!(now[usize::from(*slot)].map(|(held, _)| held), Some(*item));
        }
        locks.into_keys().next()
    }

    #[test]
    fn a_lock_goes_with_its_item() {
        let better = Some((item(5, 3), 1));
        assert_eq!(after(&[SWORD, None], &[SWORD, better]), Some(0));
        assert_eq!(after(&[SWORD, None], &[None, SWORD]), Some(1));
        // it changes places with another sword, or moves past one just like it
        assert_eq!(after(&[SWORD, better], &[better, SWORD]), Some(1));
        assert_eq!(after(&[SWORD, SWORD, None], &[None, SWORD, SWORD]), Some(2));
        // enhanced, and gone for good
        assert_eq!(after(&[SWORD, SWORD], &[better, SWORD]), Some(0));
        assert_eq!(after(&[SWORD, SWORD], &[None, SWORD]), None);
    }

    #[test]
    fn a_locked_stack_keeps_its_lock() {
        let of = |pieces| Some((item(4, 0), pieces));
        assert_eq!(after(&[of(9), None], &[of(5), of(4)]), Some(0));
        assert_eq!(after(&[of(9), of(3)], &[None, of(12)]), Some(1));
    }

    /// Two of the locks change places.
    #[test]
    fn no_two_locks_end_on_one_item() {
        let (one, other) = ((item(5, 0), 1), (item(6, 0), 1));
        let locks = Locks::from([(0, one.0), (1, other.0)]);
        let now = follow(&locks, &[Some(one), Some(other)], &[Some(other), Some(one)]);
        assert_eq!(now, Locks::from([(0, other.0), (1, one.0)]));
    }

    /// Ahri with a stack in slot 13, in hand over the window of a shop.
    fn app() -> App {
        let mut app = App::new();
        app.init_resource::<GameOptions>()
            .init_resource::<InventoryState>()
            .init_resource::<SystemMessageLog>()
            .init_resource::<ButtonInput<MouseButton>>()
            .insert_resource(PlayerVitals {
                name: "Ahri".into(),
                ..default()
            })
            .insert_resource(example_config())
            .add_message::<TurnLock>()
            .add_systems(PreUpdate, put_locked_back)
            .add_systems(Update, keep_locks);
        let mut slots = vec![None; 14];
        slots[13] = Some(stack(7, 5));
        let world = app.world_mut();
        world.spawn((Player, Inventory { slots, ..default() }));
        world.spawn((StoreWindowRoot, Hovered(true)));
        app
    }

    /// Lets the item go over the shop, and returns whether it is still in hand for it to take.
    fn is_taken(app: &mut App) -> bool {
        let world = app.world_mut();
        world.resource_mut::<InventoryState>().drag = Some(13);
        let mut mouse = world.resource_mut::<ButtonInput<MouseButton>>();
        mouse.press(MouseButton::Left);
        app.update();
        app.world().resource::<InventoryState>().drag.is_some()
    }

    #[test]
    fn a_shop_takes_no_locked_item() {
        let mut app = app();
        assert!(is_taken(&mut app));
        for taken in [false, true] {
            app.world_mut().write_message(TurnLock(13));
            app.update();
            assert_eq!(is_taken(&mut app), taken);
        }
    }

    /// Every character has its own, and without the key there are none.
    #[test]
    fn locks_are_kept_by_character() {
        let mut app = app();
        app.world_mut().write_message(TurnLock(13));
        app.update();
        let kept = app.world().resource::<GameOptions>().item_locks.clone();
        assert_eq!(kept["Ahri"], Locks::from([(13, item(7, 0))]));

        app.world_mut().resource_mut::<PlayerVitals>().name = "Bear".into();
        assert!(is_taken(&mut app));
        app.world_mut().resource_mut::<PlayerVitals>().name = "Ahri".into();
        assert!(!is_taken(&mut app));
        let mut config = app.world_mut().resource_mut::<ClientConfig>();
        config.hud.item_locks = false;
        assert!(is_taken(&mut app));
    }
}
