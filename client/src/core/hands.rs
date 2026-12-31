//! Whether the player has the hands free: to walk, to strike, to cast, to pick up.
//!
//! The original asks one question before each of these, and an open trade, stall, service of
//! an NPC, alchemy window or a gathering answers it with no [F OpenVSRO, e404152d5]. Here the
//! feature that keeps the hands busy says while what ([`HandsAppExt::hold_hands_while`]), and
//! whoever acts asks [`hands_are_free`]; neither knows the other. What keeps the hands busy
//! asks it too before it opens.
//!
//! The answer is worked out anew each frame from what the features say. So nothing has to
//! let go, and nothing can forget to.

use bevy::prelude::*;

#[derive(Resource, Default)]
pub struct Hands {
    busy: bool,
}

impl Hands {
    pub fn are_free(&self) -> bool {
        !self.busy
    }
}

pub trait HandsAppExt {
    /// The hands are busy in every frame that starts with `held` being true.
    fn hold_hands_while<M>(&mut self, held: impl SystemCondition<M>) -> &mut Self;
}

impl HandsAppExt for App {
    fn hold_hands_while<M>(&mut self, held: impl SystemCondition<M>) -> &mut Self {
        if !self.world().contains_resource::<Hands>() {
            self.init_resource::<Hands>().add_systems(PreUpdate, let_go);
        }
        self.add_systems(PreUpdate, hold.run_if(held).after(let_go))
    }
}

fn let_go(mut hands: ResMut<Hands>) {
    hands.busy = false;
}

fn hold(mut hands: ResMut<Hands>) {
    hands.busy = true;
}

/// Condition of the systems that act for the player. Where no feature holds the hands, as in
/// an app without a HUD, they are free.
pub fn hands_are_free(hands: Option<Res<Hands>>) -> bool {
    hands.as_deref().is_none_or(Hands::are_free)
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;

    #[derive(Resource)]
    struct Trade;
    #[derive(Resource)]
    struct Stall;

    fn free(app: &mut App) -> bool {
        app.update();
        let asked = app.world_mut().run_system_once(hands_are_free);
        asked.expect("the condition runs")
    }

    #[test]
    fn the_hands_are_busy_as_long_as_any_feature_holds_them() {
        let mut app = App::new();
        assert!(free(&mut app), "nobody can hold them");
        app.hold_hands_while(resource_exists::<Trade>)
            .hold_hands_while(resource_exists::<Stall>);
        assert!(free(&mut app));

        app.insert_resource(Trade).insert_resource(Stall);
        assert!(!free(&mut app));
        app.world_mut().remove_resource::<Trade>();
        assert!(!free(&mut app), "the stall still holds them");
        app.world_mut().remove_resource::<Stall>();
        assert!(free(&mut app));
    }
}
