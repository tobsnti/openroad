//! How full the bag is, and what is new in it (`hud.bag_news`).
//!
//! Idea: no packet says "this is new". The bag is compared with itself from one change to the
//! next: an item is new where its model fills another place and the character holds more pieces
//! of it than before. What is only moved, split, put on or taken off adds no pieces.

use std::collections::BTreeSet;

use bevy::prelude::*;

use crate::plugins::config::ClientConfig;
use crate::plugins::hud::inventory::model::InventoryState;
use crate::plugins::hud::inventory::ui::InventoryGridCell;
use crate::plugins::hud::inventory::wear::bag_slot;
use crate::plugins::net::inventory::{stack_count, Inventory, BAG_FIRST_SLOT};
use crate::plugins::player::Player;

/// What a place holds: the model and the number of its pieces.
type Held = Option<(u32, u32)>;

/// The bag as it was last seen, and the slots whose item nobody has looked at yet.
#[derive(Resource, Default)]
pub struct BagNews {
    /// The slots of the character, and behind them those of the costumes.
    held: Vec<Held>,
    /// How many of `held` are no costumes.
    size: usize,
    unseen: BTreeSet<u8>,
}

impl BagNews {
    /// The places of the bag that are taken, and all of them.
    fn taken(&self) -> (usize, usize) {
        let bag = self.held[..self.size].iter().skip(BAG_FIRST_SLOT.into());
        (bag.clone().flatten().count(), bag.len())
    }
}

/// The caption of the window, and the word that it starts with.
#[derive(Component)]
pub struct BagTitle(pub String);

/// The dot on an item that is new, as a child of its cell: in the lower right corner, which the
/// count and the `+N` leave free.
#[derive(Component)]
#[require(
    Node = dot(),
    BackgroundColor = BackgroundColor(DOT),
    BorderColor = BorderColor::all(Color::BLACK),
    Visibility = Visibility::Hidden,
    Pickable = Pickable::IGNORE
)]
pub struct NewDot;

const DOT: Color = Color::srgb_u8(255, 110, 60);

/// The picture ends 4 of the 36 units of a cell before its edge.
fn dot() -> Node {
    Node {
        position_type: PositionType::Absolute,
        right: percent(14),
        bottom: percent(14),
        width: percent(20),
        height: percent(20),
        border: UiRect::all(px(1)),
        border_radius: BorderRadius::MAX,
        ..default()
    }
}

/// The slots of `now` whose item is new: those that came in since `before`, and those of `unseen`
/// that still lie there or have gone to another place.
fn unseen_after(unseen: &BTreeSet<u8>, before: &[Held], now: &[Held]) -> BTreeSet<u8> {
    let model = |held: &[Held], slot: usize| held.get(slot).copied().flatten().map(|(id, _)| id);
    let pieces = |held: &[Held], id: u32| -> u32 {
        let of_it = held.iter().flatten().filter(|(other, _)| *other == id);
        of_it.map(|(_, pieces)| pieces).sum()
    };
    let has_gone = |id: u32| {
        let mut places = unseen.iter().map(|slot| usize::from(*slot));
        places.any(|slot| model(before, slot) == Some(id) && model(now, slot) != Some(id))
    };
    let is_new = |slot: &u8| {
        let place = usize::from(*slot);
        let Some(id) = model(now, place) else {
            return false;
        };
        if model(before, place) == Some(id) {
            return unseen.contains(slot);
        }
        pieces(now, id) > pieces(before, id) || has_gone(id)
    };
    (BAG_FIRST_SLOT..=u8::MAX).filter(is_new).collect()
}

/// Notes what comes into the bag, and what the pointer was over. A character that enters the
/// world brings its whole bag, and nothing of it is new.
pub fn watch_the_bag(
    inventories: Query<Ref<Inventory>, With<Player>>,
    state: Res<InventoryState>,
    mut news: ResMut<BagNews>,
) {
    let Ok(inventory) = inventories.single() else {
        return;
    };
    if inventory.is_changed() {
        let slots = inventory.slots.iter().chain(&inventory.avatar_slots);
        let held: Vec<Held> = slots
            .map(|item| {
                let item = item.as_ref()?;
                Some((item.ref_id, stack_count(item).unwrap_or(1).into()))
            })
            .collect();
        let size = inventory.slots.len();
        let mut unseen = if !inventory.is_added() {
            unseen_after(&news.unseen, &news.held, &held)
        } else if news.held == held {
            news.unseen.clone()
        } else {
            BTreeSet::new()
        };
        unseen.retain(|slot| usize::from(*slot) < size);
        *news = BagNews { held, size, unseen };
    }
    let looked_at = state.hovered_slot.filter(|_| state.open);
    if let Some(slot) = looked_at.filter(|slot| news.unseen.contains(slot)) {
        news.unseen.remove(&slot);
    }
}

pub fn show_news(
    news: Res<BagNews>,
    state: Res<InventoryState>,
    config: Option<Res<ClientConfig>>,
    fresh: Query<(), Added<BagTitle>>,
    cells: Query<(&InventoryGridCell, &Children)>,
    mut dots: Query<&mut Visibility, With<NewDot>>,
    mut titles: Query<(&BagTitle, &mut Text)>,
) {
    let stepped = config.as_ref().is_some_and(|config| config.is_changed());
    if !(news.is_changed() || state.is_changed() || stepped || !fresh.is_empty()) {
        return;
    }
    let on = config.is_none_or(|config| config.hud.bag_news);
    for (cell, children) in &cells {
        let slot = bag_slot(cell, state.active_page);
        let shown = match on && news.unseen.contains(&slot) {
            true => Visibility::Inherited,
            false => Visibility::Hidden,
        };
        for child in children {
            if let Ok(mut dot) = dots.get_mut(*child) {
                dot.set_if_neq(shown);
            }
        }
    }
    let (taken, all) = news.taken();
    for (BagTitle(word), mut text) in &mut titles {
        text.0 = match on && all > 0 {
            true => format!("{word} {taken}/{all}"),
            false => word.clone(),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::config::tests::example_config;
    use crate::plugins::hud::store::ui::testing::stack;

    /// A character with nothing on and `bag` in its bag.
    fn held(bag: &[Held]) -> Vec<Held> {
        let worn = vec![None; BAG_FIRST_SLOT.into()];
        [worn, bag.to_vec()].concat()
    }

    fn after(unseen: &[u8], before: &[Held], now: &[Held]) -> Vec<u8> {
        let unseen = unseen.iter().copied().collect();
        let unseen = unseen_after(&unseen, &held(before), &held(now));
        unseen.into_iter().collect()
    }

    const SWORD: Held = Some((5, 1));

    #[test]
    fn what_comes_in_is_new() {
        assert_eq!(after(&[], &[None, None], &[None, SWORD]), [14]);
        // a second sword, and a stack where the first one is full
        assert_eq!(after(&[], &[SWORD, None], &[SWORD, SWORD]), [14]);
        assert_eq!(
            after(&[], &[Some((4, 50)), None], &[Some((4, 50)), Some((4, 3))]),
            [14]
        );
        // the bag grows
        assert_eq!(after(&[], &[SWORD], &[SWORD, Some((6, 1))]), [14]);
    }

    #[test]
    fn what_is_moved_split_or_filled_up_is_not() {
        assert!(after(&[], &[SWORD, None], &[None, SWORD]).is_empty());
        let (whole, half) = (Some((4, 50)), Some((4, 25)));
        assert!(after(&[], &[whole, None], &[half, half]).is_empty());
        assert!(after(&[], &[half, None], &[whole, None]).is_empty());
        // taken off
        let (mut worn, mut off) = (held(&[None]), held(&[SWORD]));
        worn[6] = SWORD;
        off[6] = None;
        assert!(unseen_after(&BTreeSet::new(), &worn, &off).is_empty());
    }

    #[test]
    fn the_dot_goes_with_its_item() {
        assert_eq!(after(&[13], &[SWORD, None], &[SWORD, None]), [13]);
        assert_eq!(after(&[13], &[SWORD, None], &[None, SWORD]), [14]);
        assert!(after(&[13], &[SWORD, None], &[None, None]).is_empty());
    }

    fn bag(items: &[(u8, u32)], size: u8) -> Inventory {
        let mut bag = Inventory {
            slots: vec![None; (BAG_FIRST_SLOT + size).into()],
            ..default()
        };
        for &(slot, ref_id) in items {
            let mut item = stack(ref_id, 1);
            item.slot = slot;
            bag.place(item);
        }
        bag
    }

    /// The window of a bag of four places with one cell, the place 14.
    fn app() -> (App, Entity, Entity, Entity) {
        let mut app = App::new();
        app.init_resource::<BagNews>()
            .init_resource::<InventoryState>()
            .insert_resource(example_config())
            .add_systems(Update, (watch_the_bag, show_news).chain());
        let world = app.world_mut();
        world.resource_mut::<InventoryState>().open = true;
        let player = world.spawn((Player, bag(&[(13, 4)], 4))).id();
        let title = world.spawn((BagTitle("Bag".into()), Text::default())).id();
        let dot = world.spawn(NewDot).id();
        world.spawn(InventoryGridCell { index: 1 }).add_child(dot);
        app.update();
        (app, player, title, dot)
    }

    #[test]
    fn a_dot_lies_there_until_the_pointer_was_over_it() {
        let (mut app, player, title, dot) = app();
        let shown = |app: &App| {
            let text = app.world().get::<Text>(title).unwrap().0.clone();
            let dot = *app.world().get::<Visibility>(dot).unwrap();
            (text, dot == Visibility::Inherited)
        };
        assert_eq!(shown(&app), ("Bag 1/4".into(), false));

        let mut inventory = app.world_mut().get_mut::<Inventory>(player).unwrap();
        *inventory = bag(&[(13, 4), (14, 5)], 4);
        app.update();
        assert_eq!(shown(&app), ("Bag 2/4".into(), true));

        app.world_mut()
            .resource_mut::<InventoryState>()
            .hovered_slot = Some(14);
        app.update();
        assert_eq!(shown(&app), ("Bag 2/4".into(), false));

        app.world_mut().resource_mut::<ClientConfig>().hud.bag_news = false;
        app.update();
        assert_eq!(shown(&app), ("Bag".into(), false));
    }

    /// Another character comes with another bag, and the same one comes back with its own.
    #[test]
    fn who_enters_the_world_finds_nothing_new() {
        let (mut app, player, _, dot) = app();
        let enter = |app: &mut App, with: Inventory| {
            let mut player = app.world_mut().entity_mut(player);
            // what only replaces another is changed, not added
            player.remove::<Inventory>().insert(with);
            app.update();
            *app.world().get::<Visibility>(dot).unwrap() == Visibility::Inherited
        };
        assert!(!enter(&mut app, bag(&[(14, 5)], 4)));
        let mut inventory = app.world_mut().get_mut::<Inventory>(player).unwrap();
        *inventory = bag(&[(14, 6)], 4);
        app.update();
        assert!(enter(&mut app, bag(&[(14, 6)], 4)));
        assert!(!enter(&mut app, bag(&[(14, 7)], 4)));
    }
}
