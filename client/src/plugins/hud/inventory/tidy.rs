//! The button that tidies the bag: stacks of one item are put together, and the rest is ordered by
//! kind and grade. The original has none.
//!
//! Idea: it moves the items as the player would, with the same request (0x7034), one after the
//! other. The next move is worked out from the bag as it is once the server has confirmed the one
//! before, so nothing is planned ahead, and what comes in meanwhile finds its place too. Whatever
//! else the player does, a fight or a refusal ends it, and the bag stays as far as it got.

use std::cmp::Reverse;

use bevy::ecs::system::SystemParam;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};
use packets::agent::character_data::{InventoryItem, ItemTypeData};
use packets::agent::inventory::{InventoryOperationResponse, InventoryOperationResult};
use sro_textdata::media_path;

use crate::assets::FontAssets;
use crate::core::hands::{hands_are_free, Hands};
use crate::net::out::NetOut;
use crate::plugins::combat::{DamagePopup, LocalAttackLanded};
use crate::plugins::config::ClientConfig;
use crate::plugins::hud::game_window::text_line;
use crate::plugins::hud::inventory::model::InventoryState;
use crate::plugins::hud::inventory::out_of_reach::OutOfReach;
use crate::plugins::hud::inventory::ui::move_request;
use crate::plugins::hud::slot::stretched;
use crate::plugins::net::inventory::{Inventory, BAG_FIRST_SLOT};
use crate::plugins::player::Player;
use crate::plugins::textdata::{ClientItemData, Tables};
use crate::plugins::ui_v2::style::ImageButtonStyle;

/// How far the tidying is.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tidying {
    #[default]
    Off,
    /// The next move may go out.
    Next,
    /// This move is out, and the server has yet to answer.
    Asked { source: u8, target: u8 },
}

/// What ranks the items: their kind (TypeIDs), grade, level and model, an item without a row
/// last. Of one model the better enhanced come first, and the fuller stacks.
type Rank = (
    bool,
    Option<(u32, u32, u32, u32)>,
    (Option<u32>, Option<u32>, u32),
    Reverse<u8>,
    Reverse<u16>,
);

/// A place of the bag as the tidying sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Free,
    /// What lies here is promised to somebody and stays.
    Fixed,
    Holds(Held),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Held {
    rank: Rank,
    ref_id: u32,
    pieces: u16,
    /// How many pieces more the stack takes.
    room: u16,
}

impl Held {
    fn of(item: &InventoryItem, items: &ClientItemData) -> Self {
        let row = items.get(&(item.ref_id as i32));
        let pieces = item.data.stack_count().unwrap_or(1);
        let most = row.and_then(|row| row.max_stack()).unwrap_or(1);
        let plus = match &item.data {
            ItemTypeData::Equipment(equipment) => equipment.opt_level,
            _ => 0,
        };
        let grade = row.and_then(|row| row.grade());
        let level = row.and_then(|row| row.required_level());
        Self {
            rank: (
                row.is_none(),
                row.and_then(|row| row.type_ids()),
                (grade, level, item.ref_id),
                Reverse(plus),
                Reverse(pieces),
            ),
            ref_id: item.ref_id,
            pieces,
            room: u16::try_from(most)
                .unwrap_or(u16::MAX)
                .saturating_sub(pieces),
        }
    }
}

/// The next move that tidies `places`, from one index to the other, or `None` once they are tidy.
/// First each stack that has room takes from the last one of its item. Then every place gets
/// the first by rank of what lies from there on, which takes one move for an item at most.
fn next_move(places: &[Place]) -> Option<(usize, usize)> {
    let held = |from: usize| {
        let rest = places.iter().enumerate().skip(from);
        rest.filter_map(|(at, place)| match place {
            Place::Holds(held) => Some((at, held)),
            Place::Free | Place::Fixed => None,
        })
    };
    let stack = held(0)
        .filter(|(_, into)| into.room > 0)
        .find_map(|(to, into)| {
            let more = |(_, from): &(usize, &Held)| from.ref_id == into.ref_id && from.room > 0;
            Some((held(to + 1).filter(more).last()?.0, to))
        });
    let misplaced = || {
        let ours = (0..places.len()).filter(|at| places[*at] != Place::Fixed);
        ours.filter_map(|to| Some((held(to).min_by_key(|(_, held)| held.rank)?.0, to)))
            .find(|(from, to)| from != to)
    };
    stack.or_else(misplaced)
}

/// What ends the tidying besides the answer of the server: the player fights, reaches into the
/// bag, closes it, or has the hands full with a trade, a stall, a store or a chest.
#[derive(SystemParam)]
pub struct Disturbance<'w, 's> {
    state: Res<'w, InventoryState>,
    hands: Option<Res<'w, Hands>>,
    mouse: Option<Res<'w, ButtonInput<MouseButton>>>,
    player: Query<'w, 's, Entity, With<Player>>,
    strikes: MessageReader<'w, 's, LocalAttackLanded>,
    hits: MessageReader<'w, 's, DamagePopup>,
}

impl Disturbance<'_, '_> {
    /// Reads what has happened since the last call, so it is asked in every frame.
    fn came(&mut self) -> bool {
        let strikes = self.strikes.read().count() > 0;
        let hits = self.hits.read();
        let is_hit = hits.filter(|hit| self.player.contains(hit.anchor)).count() > 0;
        let mouse = self.mouse.as_ref();
        let clicks = mouse.is_some_and(|mouse| mouse.get_just_pressed().next().is_some());
        let reaches_in = clicks && self.state.hovered_slot.is_some();
        strikes
            || is_hit
            || reaches_in
            || self.state.drag.is_some()
            || !self.state.open
            || !self.hands.as_deref().is_none_or(Hands::are_free)
    }
}

/// Sends one move after the other. It runs after the answer was applied to the bag.
pub fn tidy_the_bag(
    mut answers: MessageReader<InventoryOperationResponse>,
    mut disturbance: Disturbance,
    inventories: Query<&Inventory, With<Player>>,
    tables: Res<Tables>,
    out_of_reach: OutOfReach,
    mut tidying: ResMut<Tidying>,
    out: NetOut,
) {
    let disturbed = disturbance.came();
    let mut now = *tidying;
    for answer in answers.read() {
        now = match (now, &answer.operation) {
            (Tidying::Off, _) | (_, None) => Tidying::Off,
            (now, Some(InventoryOperationResult::Move { source, target, .. })) => {
                let (source, target) = (*source, *target);
                match now == (Tidying::Asked { source, target }) {
                    true => Tidying::Next,
                    // the player moves something too
                    false => Tidying::Off,
                }
            }
            (now, Some(_)) => now,
        };
    }
    if disturbed {
        now = Tidying::Off;
    }
    if now == Tidying::Next {
        now = Tidying::Off;
        if let Ok(inventory) = inventories.single() {
            let places: Vec<Place> = (BAG_FIRST_SLOT..inventory.size())
                .map(|slot| match inventory.get(slot) {
                    _ if out_of_reach.holds(slot) => Place::Fixed,
                    Some(item) => Place::Holds(Held::of(item, &tables.item_data)),
                    None => Place::Free,
                })
                .collect();
            if let Some((from, to)) = next_move(&places) {
                let [source, target] = [from, to].map(|at| BAG_FIRST_SLOT + at as u8);
                out.send(move_request(source, target, inventory.get(source)));
                now = Tidying::Asked { source, target };
            }
        }
    }
    tidying.set_if_neq(now);
}

/// Starts the tidying, or ends the one that runs.
fn on_button(_: On<Activate>, hands: Option<Res<Hands>>, mut tidying: ResMut<Tidying>) {
    let free = hands_are_free(hands);
    *tidying = match *tidying {
        Tidying::Off if free => Tidying::Next,
        _ => Tidying::Off,
    };
}

#[derive(Component)]
pub struct SortButton;

/// The button is there as `hud.bag_sort` says, which the options may switch at any time.
pub fn show_button(
    config: Option<Res<ClientConfig>>,
    mut buttons: Query<&mut Node, With<SortButton>>,
) {
    let display = match config.is_none_or(|config| config.hud.bag_sort) {
        true => Display::Flex,
        false => Display::None,
    };
    for mut node in &mut buttons {
        if node.display != display {
            node.display = display;
        }
    }
}

/// The button at the left end of the title bar of a window with this `root`.
pub(super) fn spawn_button(
    root: &mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    fonts: &FontAssets,
    s: f32,
) {
    let art = |state: &str| {
        asset_server.load(media_path(&format!(
            "interface/ifcommon/com_button{state}.ddj"
        )))
    };
    let style = ImageButtonStyle {
        normal: art(""),
        hover: art("_focus"),
        press: art("_press"),
        ..default()
    };
    let (width, height) = (44.0, 16.0);
    root.spawn((
        Name::from("Tidy Bag Button"),
        SortButton,
        Button,
        Hovered::default(),
        Node {
            position_type: PositionType::Absolute,
            left: px(14.0 * s),
            top: px(9.0 * s),
            width: px(width * s),
            height: px(height * s),
            ..default()
        },
        ImageNode {
            image: style.normal.clone(),
            ..stretched()
        },
        style,
    ))
    .observe(on_button)
    .with_child((
        Text::new("Sort"),
        TextColor(Color::WHITE),
        text_line(fonts, 0, Justify::Center, (0.0, 2.0, width, 12.0)),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::net::out::queued;
    use crate::plugins::config::tests::example_config;
    use crate::plugins::hud::consignment::model::Consignment;
    use crate::plugins::hud::exchange::model::ExchangeState;
    use crate::plugins::hud::stall::model::StallState;
    use crate::plugins::hud::store::ui::testing::stack;

    /// `pieces` of the item `ref_id`, which ranks by its number and of which 50 lie in a stack.
    fn of(ref_id: u32, pieces: u16) -> Place {
        let level = (None, None, ref_id);
        Place::Holds(Held {
            rank: (false, None, level, Reverse(0), Reverse(pieces)),
            ref_id,
            pieces,
            room: 50 - pieces,
        })
    }

    /// Does what the server does with the moves, and returns the tidy bag and how many they were.
    fn tidied(mut places: Vec<Place>) -> (Vec<Place>, usize) {
        for moves in 0..100 {
            let Some((from, to)) = next_move(&places) else {
                return (places, moves);
            };
            match (places[from], places[to]) {
                (Place::Holds(source), Place::Holds(target))
                    if source.ref_id == target.ref_id && target.room > 0 =>
                {
                    let moved = source.pieces.min(target.room);
                    places[to] = of(target.ref_id, target.pieces + moved);
                    places[from] = match source.pieces - moved {
                        0 => Place::Free,
                        left => of(source.ref_id, left),
                    };
                }
                _ => places.swap(from, to),
            }
        }
        panic!("it never ends: {places:?}");
    }

    const FREE: Place = Place::Free;

    #[test]
    fn stacks_come_together_and_the_rest_in_order() {
        let (bag, moves) = tidied(vec![
            of(7, 20),
            FREE,
            of(3, 50),
            of(7, 20),
            of(7, 20),
            of(3, 1),
        ]);
        let want = [of(3, 50), of(3, 1), of(7, 50), of(7, 10), FREE, FREE];
        assert_eq!(bag, want);
        // two for the stacks, one for each item that lay wrong
        assert!(moves <= 2 + 4, "{moves}");
    }

    #[test]
    fn a_tidy_bag_an_empty_one_and_full_stacks_take_no_move() {
        for bag in [
            vec![],
            vec![FREE; 4],
            vec![of(3, 50), of(3, 50), of(3, 2), of(7, 1), FREE],
        ] {
            assert_eq!(next_move(&bag), None, "{bag:?}");
        }
    }

    #[test]
    fn what_is_promised_stays() {
        let (bag, _) = tidied(vec![of(7, 1), Place::Fixed, of(3, 1)]);
        assert_eq!(bag, [of(3, 1), Place::Fixed, of(7, 1)]);
    }

    /// A bag that takes two moves: the items 9, 8 and 7 in its places 14 to 16. The first is out.
    fn app() -> (App, Entity) {
        let mut app = App::new();
        app.init_resource::<Tidying>()
            .init_resource::<InventoryState>()
            .init_resource::<Tables>()
            .init_resource::<ExchangeState>()
            .init_resource::<Consignment>()
            .init_resource::<StallState>()
            .init_resource::<ButtonInput<MouseButton>>()
            .add_message::<InventoryOperationResponse>()
            .add_message::<LocalAttackLanded>()
            .add_message::<DamagePopup>()
            .add_systems(Update, tidy_the_bag);
        let world = app.world_mut();
        let (connection, _peer) = SilkroadConnection::loopback();
        world.spawn((connection, AgentConnection));
        let mut bag = Inventory {
            slots: vec![None; 18],
            ..default()
        };
        for (slot, ref_id) in [(14, 9), (15, 8), (16, 7)] {
            bag.place(InventoryItem {
                slot,
                ..stack(ref_id, 1)
            });
        }
        let player = world.spawn((Player, bag)).id();
        world.resource_mut::<InventoryState>().open = true;
        *world.resource_mut::<Tidying>() = Tidying::Next;
        app.update();
        (app, player)
    }

    fn answer(app: &mut App, operation: Option<InventoryOperationResult>) -> Tidying {
        app.world_mut().write_message(InventoryOperationResponse {
            result: if operation.is_some() { 1 } else { 2 },
            operation,
            error: None,
        });
        app.update();
        *app.world().resource::<Tidying>()
    }

    fn went(source: u8, target: u8) -> Option<InventoryOperationResult> {
        Some(InventoryOperationResult::Move {
            source,
            target,
            amount: 1,
            chained: Vec::new(),
        })
    }

    #[test]
    fn a_move_goes_out_after_the_answer_to_the_one_before() {
        let (mut app, player) = app();
        let asked = |source, target| Tidying::Asked { source, target };
        let sent = |app: &mut App| queued::<AgentConnection>(app.world_mut()).len();
        assert_eq!(*app.world().resource::<Tidying>(), asked(16, 13));
        app.update();
        assert_eq!(sent(&mut app), 1, "no answer, no second move");

        // 7 in 13, 9 in 14, 8 in 15; then the last two change places
        for (source, target, then, moves) in [(16, 13, asked(15, 14), 1), (15, 14, Tidying::Off, 0)]
        {
            let mut bag = app.world_mut().get_mut::<Inventory>(player).unwrap();
            bag.apply_move(source, target, 1, &ClientItemData::default());
            assert_eq!(answer(&mut app, went(source, target)), then);
            assert_eq!(sent(&mut app), moves);
        }
    }

    #[test]
    fn a_refusal_a_fight_or_the_player_ends_it() {
        let (mut refused, _) = app();
        assert_eq!(answer(&mut refused, None), Tidying::Off);

        let (mut moved, _) = app();
        assert_eq!(answer(&mut moved, went(14, 6)), Tidying::Off);

        let disturb: [fn(&mut World); 4] = [
            |world| world.resource_mut::<InventoryState>().open = false,
            |world| world.resource_mut::<InventoryState>().drag = Some(14),
            |world| {
                world.resource_mut::<InventoryState>().hovered_slot = Some(14);
                let mut mouse = world.resource_mut::<ButtonInput<MouseButton>>();
                mouse.press(MouseButton::Right);
            },
            |world| {
                world.write_message(LocalAttackLanded(1));
            },
        ];
        for disturb in disturb {
            let (mut app, _) = app();
            disturb(app.world_mut());
            app.update();
            assert_eq!(*app.world().resource::<Tidying>(), Tidying::Off);
        }
    }

    #[test]
    fn the_button_comes_and_goes_with_its_switch() {
        let mut app = App::new();
        app.insert_resource(example_config())
            .add_systems(Update, show_button);
        let button = app.world_mut().spawn((SortButton, Node::default())).id();
        for (bag_sort, display) in [(false, Display::None), (true, Display::Flex)] {
            app.world_mut().resource_mut::<ClientConfig>().hud.bag_sort = bag_sort;
            app.update();
            assert_eq!(app.world().get::<Node>(button).unwrap().display, display);
        }
    }
}
