//! The key `G` and the action "Auto pickup": the nearest item, and then the one after it.
//!
//! The original picks up the nearest item and is done [F OpenVSRO, e404152d5]. **Ours**
//! (`combat.gather_all`) goes on until nothing is left around the place where it began, so
//! that a heap takes one key press. It has no clock of its own: the next item is ordered
//! only once the server is done with the one before, which [`combat::action_slot`] knows.
//! It leaves alone what is kept for others, and whatever else the player does ends it.
//!
//! [`combat::action_slot`]: crate::plugins::combat::action_slot

use bevy::prelude::*;

use packets::agent::inventory::InventoryOperationResponse;

use crate::core::hands::Hands;
use crate::plugins::combat::action_slot::{Action, ActionRefused, ActionSlot};
use crate::plugins::combat::{AttackOrder, PickupOrder};
use crate::plugins::config::ClientConfig;
use crate::plugins::cos::grab::OwnLoot;
use crate::plugins::hud::focus::{EscConsumed, FocusKeys};
use crate::plugins::net::entities::{Loot, RemoteEntity};
use crate::plugins::player::motion_lock::HeldMoveOrder;
use crate::plugins::player::{Player, PlayerMoveOrder};
use crate::plugins::skills::cast::CastRequest;

/// How far from the character an item may lie [F OpenVSRO, e404152d5].
const RANGE: f32 = 50.0;

/// The player wants what lies around.
#[derive(Message)]
pub struct GatherOrder;

#[derive(Resource, Default)]
pub struct Gathering(Option<Round>);

struct Round {
    /// Where the character stood at its begin. The range goes by it, or a trail of items
    /// would lead the character away.
    begin: Vec3,
    /// The item it is after now, and whether the order for it has reached the action slot.
    item: Entity,
    asked: bool,
    /// The items before that. One may still lie there for a frame after it was taken.
    done: Vec<Entity>,
}

/// Whether the player does something else, or the server says no. An item that somebody else
/// was faster at is no reason to end.
#[allow(clippy::too_many_arguments)]
pub fn stop_gathering(
    mut gathering: ResMut<Gathering>,
    hands: Option<Res<Hands>>,
    items: Query<(), With<RemoteEntity>>,
    held: Option<Res<HeldMoveOrder>>,
    mut moves: MessageReader<PlayerMoveOrder>,
    mut attacks: MessageReader<AttackOrder>,
    mut casts: MessageReader<CastRequest>,
    mut pickups: MessageReader<PickupOrder>,
    mut refused: MessageReader<ActionRefused>,
    mut answers: MessageReader<InventoryOperationResponse>,
) {
    let acts = moves.read().count() + attacks.read().count() + casts.read().count() > 0;
    let now = gathering.0.as_ref().map(|round| round.item);
    let other = pickups.read().filter(|order| Some(order.0) != now).count() > 0;
    let refusals = refused.read().count() + answers.read().filter(|to| to.result != 1).count();
    let no = refusals > 0 && now.is_some_and(|item| items.contains(item));
    let busy = hands.is_some_and(|hands| !hands.are_free());
    // A click on the ground waits for the end of the bow; the next item would drop it.
    let walks = held.is_some_and(|held| held.is_holding());
    if now.is_some() && (acts || walks || other || no || busy) {
        gathering.0 = None;
    }
}

/// Nothing of it goes on in another world.
pub fn forget_gathering(mut gathering: ResMut<Gathering>) {
    gathering.0 = None;
}

/// Escape ends it, and does nothing else then.
pub fn stop_gathering_on_esc(
    keys: FocusKeys,
    mut gathering: ResMut<Gathering>,
    mut escape: ResMut<EscConsumed>,
) {
    if gathering.0.is_some() && keys.esc() && escape.claim() {
        gathering.0 = None;
    }
}

#[allow(clippy::too_many_arguments)]
pub fn gather(
    mut orders: MessageReader<GatherOrder>,
    config: Res<ClientConfig>,
    slot: Res<ActionSlot>,
    own: OwnLoot,
    player: Query<&Transform, With<Player>>,
    things: Query<(Entity, &RemoteEntity, &Transform, Option<&Loot>), Without<Player>>,
    mut gathering: ResMut<Gathering>,
    mut pickups: MessageWriter<PickupOrder>,
) {
    let ordered = orders.read().count() > 0;
    let Ok(player) = player.single() else {
        return;
    };
    if let Some(round) = &mut gathering.0 {
        if slot.awaits(Action::Pickup(round.item)) {
            round.asked = true;
            return;
        }
        if round.asked && slot.occupied() {
            return;
        }
    }
    let here = player.translation;
    // An order that never reached the slot, as that of who sits, ends the round.
    let (begin, done) = match gathering.0.take().filter(|round| round.asked) {
        Some(mut round) => {
            round.done.push(round.item);
            (round.begin, round.done)
        }
        None if ordered => (here, Vec::new()),
        None => return,
    };

    let all = config.combat.gather_all;
    let own = own.jids();
    let is_ours = |loot: Option<&Loot>| {
        let kept_for = loot.and_then(|loot| loot.kept_for);
        kept_for.is_none_or(|jid| own.contains(&jid))
    };
    let near = things.iter().filter(|(item, kind, at, _)| {
        matches!(kind, RemoteEntity::Item)
            && at.translation.distance(begin) < RANGE
            && !done.contains(item)
    });
    let mut near: Vec<_> = near
        .map(|(item, _, at, loot)| (at.translation.distance(here), item, is_ours(loot)))
        .collect();
    near.sort_by(|(a, ..), (b, ..)| a.total_cmp(b));
    let ours = near.iter().find(|(.., ours)| *ours || !all);
    // Where everything is another's, the server says so of the nearest.
    let any = near.first().filter(|_| done.is_empty());
    let Some((_, item, _)) = ours.or(any).copied() else {
        return;
    };
    pickups.write(PickupOrder(item));
    if all {
        gathering.0 = Some(Round {
            begin,
            item,
            asked: false,
            done,
        });
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use packets::agent::prelude::ObjectActionResponse;

    use super::*;
    use crate::plugins::combat::action_slot::apply_action_acks;
    use crate::plugins::config::tests::example_config;
    use crate::plugins::net::party::PartyRoster;
    use crate::plugins::player::motion_lock::MoveOrders;
    use crate::plugins::player::{ClipPriority, OneShotAttack};

    /// The character at the origin, and items that lie there and are kept for that JID.
    fn app(lies: &[(f32, Option<u32>)]) -> (App, Vec<Entity>) {
        let mut app = App::new();
        app.insert_resource(example_config())
            .init_resource::<Time>()
            .init_resource::<ActionSlot>()
            .init_resource::<Gathering>()
            .init_resource::<PartyRoster>()
            .add_message::<GatherOrder>()
            .add_message::<PlayerMoveOrder>()
            .add_message::<AttackOrder>()
            .add_message::<CastRequest>()
            .add_message::<PickupOrder>()
            .add_message::<ActionRefused>()
            .add_message::<ObjectActionResponse>()
            .add_message::<InventoryOperationResponse>()
            .add_systems(Update, (apply_action_acks, stop_gathering, gather).chain());
        let world = app.world_mut();
        world.spawn((Player, Transform::default()));
        let items = lies.iter().map(|(x, kept_for)| {
            let loot = Loot {
                ref_id: 1,
                kept_for: *kept_for,
            };
            let there = Transform::from_xyz(*x, 0.0, 0.0);
            world.spawn((RemoteEntity::Item, loot, there)).id()
        });
        let items = items.collect();
        world.write_message(GatherOrder);
        (app, items)
    }

    /// The item ordered in the next frame, which goes into the slot as in the game.
    fn ordered(app: &mut App) -> Option<Entity> {
        app.update();
        let mut orders = app.world_mut().resource_mut::<Messages<PickupOrder>>();
        let item = orders.drain().last().map(|PickupOrder(item)| item)?;
        let mut slot = app.world_mut().resource_mut::<ActionSlot>();
        slot.request(Action::Pickup(item), 0.0);
        Some(item)
    }

    /// The server runs the action in the slot, and ends it.
    fn is_carried_out(app: &mut App) {
        assert_eq!(ordered(app), None, "it waits in the slot");
        app.world_mut().resource_mut::<ActionSlot>().clear_pending();
        let started = ObjectActionResponse::Started { queue_len: 1 };
        app.world_mut().write_message(started);
        for _ in 0..3 {
            assert_eq!(ordered(app), None, "the server is at it");
        }
        let ended = ObjectActionResponse::Ended { queue_len: 0 };
        app.world_mut().write_message(ended);
    }

    /// The nearest first; not what is another's, nor what lies out of reach of the begin.
    #[test]
    fn one_item_after_the_other_until_nothing_is_left() {
        let lies = [(30.0, None), (10.0, None), (5.0, Some(9)), (60.0, None)];
        let (mut app, items) = app(&lies);
        assert_eq!(ordered(&mut app), Some(items[1]));
        is_carried_out(&mut app);
        let mut player = app
            .world_mut()
            .query_filtered::<&mut Transform, With<Player>>();
        player.single_mut(app.world_mut()).unwrap().translation.x = 20.0;
        assert_eq!(ordered(&mut app), Some(items[0]));
        is_carried_out(&mut app);
        assert_eq!(ordered(&mut app), None);
        assert!(app.world().resource::<Gathering>().0.is_none());
    }

    #[test]
    fn the_original_picks_up_one_item_whosever_it_is() {
        let (mut app, items) = app(&[(30.0, None), (5.0, Some(9))]);
        let mut config = app.world_mut().resource_mut::<ClientConfig>();
        config.combat.gather_all = false;
        assert_eq!(ordered(&mut app), Some(items[1]));
        is_carried_out(&mut app);
        assert_eq!(ordered(&mut app), None);
    }

    #[test]
    fn whatever_else_the_player_does_ends_it() {
        type Act = fn(&mut World, Entity);
        let acts: [(&str, bool, Act); 7] = [
            ("nothing", true, |_, _| ()),
            ("walks", false, |world, _| {
                world.write_message(PlayerMoveOrder(Vec3::X));
            }),
            ("clicks the ground in its bow", false, |world, _| {
                let mut players = world.query_filtered::<Entity, With<Player>>();
                let player = players.single(world).unwrap();
                let bow = OneShotAttack(ClipPriority::Action);
                world.spawn((bow, ChildOf(player)));
                world.init_resource::<HeldMoveOrder>();
                let click = |mut orders: MoveOrders| orders.go_to(Vec3::X);
                world.run_system_once(click).unwrap();
            }),
            ("strikes", false, |world, _| {
                world.write_message(AttackOrder(Entity::PLACEHOLDER));
            }),
            ("wants another item", false, |world, _| {
                world.write_message(PickupOrder(Entity::PLACEHOLDER));
            }),
            ("has no room", false, |world, _| {
                world.write_message(InventoryOperationResponse {
                    result: 2,
                    operation: None,
                    error: Some(0x1807),
                });
            }),
            ("comes too late", true, |world, item| {
                world.despawn(item);
                world.write_message(ActionRefused(Action::Pickup(item)));
            }),
        ];
        for (what, goes_on, act) in acts {
            let (mut app, items) = app(&[(10.0, None), (30.0, None)]);
            assert_eq!(ordered(&mut app), Some(items[0]));
            assert_eq!(ordered(&mut app), None);
            act(app.world_mut(), items[0]);
            app.world_mut().resource_mut::<ActionSlot>().clear_pending();
            app.update();
            let round = app.world().resource::<Gathering>().0.as_ref();
            let next = round.map(|round| round.item);
            assert_eq!(next, goes_on.then_some(items[1]), "{what}");
        }
    }
}
