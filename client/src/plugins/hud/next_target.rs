//! The key that selects the next enemy.
//!
//! The original's (`KeyTargetEnemy`, unbound there) goes through the enemy players alone: from
//! the one selected to the next farther one, and from the last back to the nearest
//! [F OpenVSRO, e404152d5]. That order needs no memory and stays right while everybody moves,
//! so ours keeps it. **Ours** (`combat.target_key_finds_monsters`): the key finds monsters too,
//! as those are what the player fights all day, and of all only who is in the picture and near
//! enough to be struck soon, so that it never selects what the player cannot see.

use bevy::prelude::*;

use crate::core::keys::KeyActionPressed;
use crate::plugins::camera::PlayerCamera;
use crate::plugins::combat::Dying;
use crate::plugins::config::ClientConfig;
use crate::plugins::cos::CosEntity;
use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
use crate::plugins::foes::Foes;
use crate::plugins::net::entities::RemoteEntity;
use crate::plugins::player::Player;
use crate::plugins::settings::keymap::KEY_TARGET_ENEMY;
use crate::plugins::unseen::Unseen;

/// How far from the character an enemy may be. **Ours**: a few steps more than the 180 that a
/// bow carries.
const REACH: f32 = 200.0;

type Visible = (Without<Dying>, Without<Unseen>, Without<CosEntity>);

pub fn next_target(
    mut presses: MessageReader<KeyActionPressed>,
    config: Res<ClientConfig>,
    player: Query<&GlobalTransform, With<Player>>,
    eyes: Query<(&Projection, &GlobalTransform), With<PlayerCamera>>,
    others: Query<(Entity, &RemoteEntity, &GlobalTransform), Visible>,
    foes: Foes,
    mut selected: ResMut<SelectedEntity>,
) {
    if !presses.read().any(|press| press.option == KEY_TARGET_ENEMY) {
        return;
    }
    let Ok(player) = player.single() else {
        return;
    };
    let ours = config.combat.target_key_finds_monsters;
    let in_the_picture = |at: Vec3| {
        eyes.single().is_ok_and(|(lens, eye)| {
            let view = lens.get_clip_from_view() * eye.to_matrix().inverse();
            let at = view.project_point3(at);
            at.x.abs() <= 1.0 && at.y.abs() <= 1.0 && at.z > 0.0
        })
    };
    let enemies = others.iter().filter_map(|(who, kind, at)| {
        let far = at.translation().distance(player.translation());
        let counts = match kind {
            RemoteEntity::Player => true,
            RemoteEntity::Monster => ours,
            RemoteEntity::Npc | RemoteEntity::Item => false,
        };
        let shown = !ours || (far < REACH && in_the_picture(at.translation()));
        (counts && shown && foes.contains(who)).then_some((far, who))
    });
    if let Some(next) = next_farther(selected.0, enemies.collect()) {
        selected.0 = Some(next);
    }
}

/// The one after `now` by distance, or the nearest after the last and if `now` is none of them.
fn next_farther(now: Option<Entity>, mut enemies: Vec<(f32, Entity)>) -> Option<Entity> {
    enemies.sort_by(|(a, one), (b, other)| a.total_cmp(b).then(one.cmp(other)));
    let place = enemies.iter().position(|(_, who)| Some(*who) == now);
    let next = place.map_or(0, |place| (place + 1) % enemies.len());
    enemies.get(next).map(|(_, who)| *who)
}

#[cfg(test)]
mod tests {
    use bevy::input::ButtonState;

    use super::*;
    use crate::plugins::foes::WornSuit;
    use crate::plugins::hud::window_smoke::{hud_app, key};
    use packets::agent::job::Job;

    /// The player looks along -Z. A thief is an enemy of the trader, another trader is none.
    #[test]
    fn the_key_goes_through_the_enemies_from_the_nearest() {
        let mut app = hud_app();
        let world = app.world_mut();
        let at = |x: f32, z: f32| {
            let there = Transform::from_xyz(x, 0.0, z);
            (there, GlobalTransform::from(there))
        };
        world.spawn((Player, WornSuit(Job::Trader), at(0.0, 0.0)));
        let lens = Projection::Perspective(PerspectiveProjection::default());
        world.spawn((PlayerCamera::default(), lens, at(0.0, 50.0)));
        let mut stands = |kind, at| world.spawn((kind, at)).id();
        let far = stands(RemoteEntity::Monster, at(0.0, -90.0));
        let near = stands(RemoteEntity::Monster, at(0.0, -10.0));
        let _behind = stands(RemoteEntity::Monster, at(0.0, 80.0));
        let _beside = stands(RemoteEntity::Monster, at(150.0, 0.0));
        let _too_far = stands(RemoteEntity::Monster, at(0.0, -250.0));
        let _npc = stands(RemoteEntity::Npc, at(0.0, -5.0));
        let thief = stands(RemoteEntity::Player, at(0.0, -40.0));
        let friend = stands(RemoteEntity::Player, at(0.0, -20.0));
        world.entity_mut(thief).insert(WornSuit(Job::Thief));
        world.entity_mut(friend).insert(WornSuit(Job::Trader));

        let selects = |app: &mut App| {
            key(app, KeyCode::KeyD, ButtonState::Pressed);
            key(app, KeyCode::KeyD, ButtonState::Released);
            app.world().resource::<SelectedEntity>().0
        };
        let round = [near, thief, far, near].map(Some);
        assert_eq!([(); 4].map(|()| selects(&mut app)), round);

        let mut config = app.world_mut().resource_mut::<ClientConfig>();
        config.combat.target_key_finds_monsters = false;
        assert_eq!([(); 2].map(|()| selects(&mut app)), [Some(thief); 2]);
        app.world_mut().despawn(thief);
        app.world_mut().resource_mut::<SelectedEntity>().0 = Some(far);
        assert_eq!(selects(&mut app), Some(far), "nobody else to select");
    }
}
