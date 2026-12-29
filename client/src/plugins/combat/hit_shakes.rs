//! A player's own hard blows shake the view [F OpenVSRO, e404152d5: CIDecoDamageEffect].

use bevy::prelude::*;

use super::hit_sounds::Fighter;
use super::DamagePopup;
use crate::assets::textdata::skilleffect::Shake;
use crate::plugins::camera::shake::shake_in;
use crate::plugins::player::Player;

pub(super) fn shake_at_hits(
    mut popups: MessageReader<DamagePopup>,
    own: Query<Fighter, With<Player>>,
    mut commands: Commands,
) {
    for popup in popups.read() {
        let Some(blow) = popup.blow else {
            continue;
        };
        let Ok(fighter) = own.get(blow.attacker) else {
            continue;
        };
        let shake = match (popup.critical, fighter.is_berserk()) {
            (true, true) => Shake::Strong,
            (false, false) => continue,
            _ => Shake::Light,
        };
        shake_in(popup.delay, blow.attacker, shake, &mut commands);
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::prelude::BODY_STATE_BERSERK;

    use super::*;
    use crate::plugins::camera::shake::DelayedShake;
    use crate::plugins::combat::hit_sounds::tests::hit;
    use crate::plugins::net::entities::{BodyState, RemoteEntity};

    /// How a blow of `attacker` shakes the view.
    fn shaken(attacker: impl Bundle, critical: bool) -> Option<Shake> {
        let mut world = World::new();
        world.init_resource::<Messages<DamagePopup>>();
        let attacker = world.spawn(attacker).id();
        let victim = world.spawn(RemoteEntity::Monster).id();
        world.write_message(DamagePopup {
            critical,
            ..hit(attacker, 1, victim)
        });
        world.run_system_once(shake_at_hits).unwrap();
        let mut shakes = world.query::<&DelayedShake>();
        shakes.iter(&world).next().map(|waits| waits.shake)
    }

    #[test]
    fn the_own_hard_blows_shake_the_view() {
        let berserk = || BodyState(BODY_STATE_BERSERK);
        assert_eq!(shaken(Player, false), None);
        assert_eq!(shaken(Player, true), Some(Shake::Light));
        assert_eq!(shaken((Player, berserk()), false), Some(Shake::Light));
        assert_eq!(shaken((Player, berserk()), true), Some(Shake::Strong));
        let another = (RemoteEntity::Player, berserk());
        assert_eq!(shaken(another, true), None);
    }
}
