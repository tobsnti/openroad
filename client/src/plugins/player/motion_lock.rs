//! The local player cannot walk out of a skill's action, nor out of a blow.
//!
//! Idea: the original client refuses locomotion while a skill's action runs
//! (its wind-up plus `Action_ActionDuration`) and only *stores* a ground click
//! made meanwhile, sending the walk once the action ends. A plain blow is such
//! an action, and so is the bow for an item [F OpenVSRO, e404152d5]. Without
//! that, a click mid-cast moved the root at once while the body kept playing
//! the skill clip (the one-shot owns the wrapper until it finishes), so the
//! character slid across the ground in its attack pose, and the move also
//! cancelled the cast on the server. A click mid-blow broke the blow off.
//!
//! A click on the ground and Auto Run send the player off through [`MoveOrders`]:
//! while the body is [`Busy`], the destination is parked here instead.
//! [`release_held_move_order`] writes the parked order as soon as the body is
//! free, so every downstream reader (local movement, the network request, the
//! attack cancel) sees one ordinary order at the right moment.
//!
//! What the body is at is its own animation state ([`is_mid_cast`], the same
//! test the action slot uses) rather than a duration budget, so a chain's
//! single long clip holds the lock for its whole length and a retracted
//! prediction releases it at once.

use bevy::ecs::change_detection::Tick;
use bevy::ecs::message::{MessageCursor, Messages};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use super::{is_mid_cast, CastingWrappers, ClipPriority, Player, PlayerMoveOrder};
use crate::plugins::combat::action_slot::ActionSlot;
use crate::plugins::combat::{AttackOrder, PickupOrder};
use crate::plugins::skills::cast::{CastRequest, QueuedPress};

/// Safety valve: a held click is released after this long even if the body
/// still reports a cast. Matches the swing queue's anti-stall bound — the
/// longest authored chain clip is 5.1 s, so past 6 s the wrapper is stuck,
/// and walking late beats never walking.
const MAX_HOLD_SECS: f64 = 6.0;

/// What the player's body is at while it cannot set off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Busy {
    /// A blow, or the bow for an item, that began in this tick. In a fight the next blow
    /// takes over from the last with no moment between them.
    Blow(Tick),
    /// A skill, or it lies on the ground.
    Cast,
}

impl Busy {
    /// Whether a walk that was asked for during `since` waits on. It waits for every skill,
    /// and for the end of one blow.
    pub(super) fn holds(self, since: Option<Self>) -> bool {
        self == Self::Cast || since == Some(self)
    }
}

/// The body of the local player.
#[derive(SystemParam)]
pub struct Body<'w, 's> {
    players: Query<'w, 's, Entity, With<Player>>,
    children: Query<'w, 's, &'static Children>,
    casting: CastingWrappers<'w, 's>,
}

impl Body<'_, '_> {
    /// `None` if it is free to go.
    pub(super) fn busy(&self) -> Option<Busy> {
        let player = self.players.single().ok()?;
        if is_mid_cast(player, &self.children, &self.casting) {
            return Some(Busy::Cast);
        }
        let parts = self.children.get(player).ok()?.iter();
        let mut clips = parts.filter_map(|part| self.casting.get(part).ok()?.0);
        let blow = clips.find(|clip| clip.0 == ClipPriority::Action)?;
        Some(Busy::Blow(blow.last_changed()))
    }
}

/// A ground click made while the player's body was busy, waiting for it.
#[derive(Resource, Default)]
pub struct HeldMoveOrder(Option<Held>);

struct Held {
    destination: Vec3,
    during: Busy,
    held_at: f64,
}

impl HeldMoveOrder {
    /// Park `destination`; a newer click replaces the parked one.
    fn hold(&mut self, destination: Vec3, during: Busy, now: f64) {
        self.0 = Some(Held {
            destination,
            during,
            held_at: now,
        });
    }

    /// Whether a click is parked.
    pub fn is_holding(&self) -> bool {
        self.0.is_some()
    }

    /// Drop the parked click (a newer command replaced it).
    fn clear(&mut self) {
        self.0 = None;
    }

    /// The parked click once it is due: the body is free or at the next blow,
    /// or the click has waited out [`MAX_HOLD_SECS`].
    fn take_due(&mut self, busy: Option<Busy>, now: f64) -> Option<Vec3> {
        let due = self.0.as_ref().is_some_and(|held| {
            let waits = busy.is_some_and(|busy| busy.holds(Some(held.during)));
            !waits || now - held.held_at >= MAX_HOLD_SECS
        });
        if due {
            self.0.take().map(|held| held.destination)
        } else {
            None
        }
    }
}

/// Sends the local player off, but not out of a skill or a blow.
#[derive(SystemParam)]
pub(crate) struct MoveOrders<'w, 's> {
    orders: MessageWriter<'w, PlayerMoveOrder>,
    /// Absent in scenes built without the player plugin, where nothing ever casts.
    held: Option<ResMut<'w, HeldMoveOrder>>,
    time: Res<'w, Time>,
    body: Body<'w, 's>,
    slot: Option<ResMut<'w, ActionSlot>>,
    press: Option<ResMut<'w, QueuedPress>>,
}

impl MoveOrders<'_, '_> {
    pub(crate) fn go_to(&mut self, goal: Vec3) {
        let (Some(held), Some(busy)) = (&mut self.held, self.body.busy()) else {
            self.orders.write(PlayerMoveOrder(goal));
            return;
        };
        held.hold(goal, busy, self.time.elapsed_secs_f64());
        // A walk drops the skill that still waits for its turn, one that waits itself too.
        if let Some(slot) = &mut self.slot {
            slot.clear_pending();
        }
        if let Some(press) = &mut self.press {
            press.clear();
        }
    }
}

/// Write the parked click once the body is free. What the player orders after the
/// click is the newer command and drops it, so the walk cannot fire later and
/// cancel what the player asked for since.
#[allow(clippy::too_many_arguments)]
pub(super) fn release_held_move_order(
    time: Res<Time>,
    mut held: ResMut<HeldMoveOrder>,
    body: Body,
    casts: Option<Res<Messages<CastRequest>>>,
    attacks: Option<Res<Messages<AttackOrder>>>,
    pickups: Option<Res<Messages<PickupOrder>>>,
    mut cast_cursor: Local<MessageCursor<CastRequest>>,
    mut attack_cursor: Local<MessageCursor<AttackOrder>>,
    mut pickup_cursor: Local<MessageCursor<PickupOrder>>,
    mut orders: MessageWriter<PlayerMoveOrder>,
) {
    let newer_cast = casts.is_some_and(|m| cast_cursor.read(&m).count() > 0);
    let newer_attack = attacks.is_some_and(|m| attack_cursor.read(&m).count() > 0);
    let newer_pickup = pickups.is_some_and(|m| pickup_cursor.read(&m).count() > 0);
    if !held.is_holding() {
        return;
    }
    if newer_cast || newer_attack || newer_pickup {
        debug!("player: held move dropped — a newer command replaced it");
        held.clear();
        return;
    }
    if let Some(destination) = held.take_due(body.busy(), time.elapsed_secs_f64()) {
        debug!("player: the body is free — releasing the held move order");
        orders.write(PlayerMoveOrder(destination));
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::plugins::player::OneShotAttack;
    use crate::plugins::skills::cast::release_queued_press;

    const CAST: Option<Busy> = Some(Busy::Cast);

    #[test]
    fn a_held_click_waits_for_the_body() {
        let mut held = HeldMoveOrder::default();
        held.hold(Vec3::X, Busy::Cast, 10.0);
        assert_eq!(held.take_due(CAST, 11.0), None);
        assert!(held.is_holding());
        assert_eq!(held.take_due(None, 11.5), Some(Vec3::X));
        assert!(!held.is_holding());
    }

    #[test]
    fn a_newer_click_replaces_the_held_one() {
        let mut held = HeldMoveOrder::default();
        held.hold(Vec3::X, Busy::Cast, 10.0);
        held.hold(Vec3::Z, Busy::Cast, 10.2);
        assert_eq!(held.take_due(None, 10.3), Some(Vec3::Z));
    }

    #[test]
    fn a_stuck_body_releases_the_click_after_the_bound() {
        let mut held = HeldMoveOrder::default();
        held.hold(Vec3::X, Busy::Cast, 10.0);
        assert_eq!(held.take_due(CAST, 15.9), None);
        assert_eq!(held.take_due(CAST, 16.0), Some(Vec3::X));
    }

    struct Fight(App);

    impl Fight {
        /// The player clicks the ground while the body plays a clip of this rank. A skill
        /// pressed before that waits for its turn.
        fn clicked_during(clip: ClipPriority) -> Self {
            let mut press = QueuedPress::default();
            press.hold(7, None, 0.0);
            let mut app = App::new();
            app.init_resource::<Time>()
                .init_resource::<HeldMoveOrder>()
                .insert_resource(press)
                .add_message::<PlayerMoveOrder>()
                .add_message::<AttackOrder>()
                .add_message::<PickupOrder>()
                .add_message::<CastRequest>()
                .add_systems(Update, (release_queued_press, release_held_move_order));
            let world = app.world_mut();
            world.spawn((Player, children![OneShotAttack(clip)]));
            let click = |mut orders: MoveOrders| orders.go_to(Vec3::X);
            world.run_system_once(click).expect("a click");
            Self(app)
        }

        fn body(&mut self) -> EntityWorldMut<'_> {
            let world = self.0.world_mut();
            let mut bodies = world.query_filtered::<Entity, With<ChildOf>>();
            let body = bodies.single(world).expect("one body");
            world.entity_mut(body)
        }

        fn begins(&mut self, clip: ClipPriority) {
            self.body().insert(OneShotAttack(clip));
        }

        fn ends(&mut self) {
            self.body().remove::<OneShotAttack>();
        }

        /// How many of these the next frame brings.
        fn frame<M: Message>(&mut self) -> usize {
            self.0.update();
            let mut messages = self.0.world_mut().resource_mut::<Messages<M>>();
            messages.drain().count()
        }

        fn sets_off(&mut self) -> bool {
            self.frame::<PlayerMoveOrder>() == 1
        }
    }

    #[test]
    fn a_click_waits_until_the_blow_is_over() {
        let mut fight = Fight::clicked_during(ClipPriority::Action);
        assert!(!fight.sets_off());
        assert!(!fight.sets_off());
        fight.ends();
        assert!(fight.sets_off());
        assert!(!fight.sets_off(), "once is enough");
    }

    #[test]
    fn a_click_does_not_wait_for_the_next_blow() {
        let mut fight = Fight::clicked_during(ClipPriority::Action);
        assert!(!fight.sets_off());
        fight.begins(ClipPriority::Action);
        assert!(fight.sets_off());
    }

    #[test]
    fn a_click_waits_for_every_skill() {
        for first in [ClipPriority::Action, ClipPriority::Cast] {
            let mut fight = Fight::clicked_during(first);
            for _ in 0..2 {
                fight.begins(ClipPriority::Cast);
                assert!(!fight.sets_off());
            }
            fight.begins(ClipPriority::Action);
            assert!(fight.sets_off(), "a blow comes after them");
        }
    }

    #[test]
    fn neither_an_emote_nor_a_flinch_holds_a_click() {
        for clip in [ClipPriority::Emote, ClipPriority::Reaction] {
            assert!(Fight::clicked_during(clip).sets_off());
        }
    }

    #[test]
    fn a_click_that_waits_drops_the_skill_pressed_before_it() {
        let mut fight = Fight::clicked_during(ClipPriority::Action);
        assert_eq!(fight.frame::<CastRequest>(), 0);
    }

    #[test]
    fn what_is_ordered_after_the_click_drops_it() {
        let orders: [fn(&mut World); 3] = [
            |world| {
                world.write_message(AttackOrder(Entity::PLACEHOLDER));
            },
            |world| {
                world.write_message(PickupOrder(Entity::PLACEHOLDER));
            },
            |world| {
                world.write_message(CastRequest {
                    skill_id: 7,
                    target: None,
                });
            },
        ];
        for order in orders {
            let mut fight = Fight::clicked_during(ClipPriority::Action);
            order(fight.0.world_mut());
            assert!(!fight.sets_off());
            fight.ends();
            assert!(!fight.sets_off());
        }
    }
}
