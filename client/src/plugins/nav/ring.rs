//! The ring on the ground. There is one: it lies under whom the player clicked, and where the
//! player walks to after a click on the ground [F OpenVSRO, e404152d5].
//!
//! **Ours** are two things. The original leaves the ring where it is when only the window of the
//! target closes, and on the way to an NPC it lies where the player will stop. Here the ring
//! goes with the target, and it lies under the NPC.

use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::prelude::*;

use super::decal::{decal_mesh, NavMeshDecal, FOLLOW_EPSILON};
use crate::plugins::cos::CosEntity;
use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
use crate::plugins::net::entities::{Gate, RemoteEntity};

/// World-space edge length of the ring [F OpenVSRO, e404152d5].
const SIZE: f32 = 12.0;

/// Where the ring is.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub enum Ring {
    #[default]
    Nowhere,
    /// Where the player walks to.
    Goal(Vec3),
    /// Under this one while it is the target.
    Under(Entity),
}

/// What the ring looks like at the goal of a walk, under an NPC, a player and a monster
/// [F OpenVSRO, e404152d5].
const PICTURES: [&str; 4] = [
    "media://effect/select_01.ddj",
    "media://effect/select_02.ddj",
    "media://effect/select_03.ddj",
    "media://effect/select_04.ddj",
];

/// The ring, with its [`PICTURES`].
#[derive(Component)]
pub struct RingDecal([Handle<Image>; 4]);

pub fn spawn_ring(
    asset_server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    commands.spawn((
        Name::from("Ring"),
        RingDecal(PICTURES.map(|picture| asset_server.load(picture))),
        NavMeshDecal { size: SIZE },
        Mesh3d(meshes.add(decal_mesh())),
        MeshMaterial3d(materials.add(StandardMaterial {
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            ..default()
        })),
        Transform::default(),
        Visibility::Hidden,
        // The mesh is rewritten with every move, so its baked Aabb is meaningless.
        NoFrustumCulling,
        NotShadowCaster,
        NotShadowReceiver,
    ));
}

/// Lays the ring where it is, in grey for the goal of a walk, red for monsters and pets, blue
/// for players and green for all others. A gate has none [F OpenVSRO, e404152d5].
pub fn lay_ring(
    selected: Res<SelectedEntity>,
    mut ring: ResMut<Ring>,
    bodies: Query<
        (&Transform, Option<&RemoteEntity>, Has<CosEntity>),
        (Without<RingDecal>, Without<Gate>),
    >,
    mut rings: Query<(
        &RingDecal,
        &mut Transform,
        &mut Visibility,
        &MeshMaterial3d<StandardMaterial>,
    )>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    if let Some(target) = selected.0.filter(|_| selected.is_changed()) {
        *ring = Ring::Under(target);
    }
    let place = match *ring {
        Ring::Goal(goal) => Some((goal, 0)),
        Ring::Under(who) if selected.0 == Some(who) => {
            bodies.get(who).ok().map(|(at, kind, is_pet)| {
                let picture = match kind {
                    _ if is_pet => 3,
                    Some(RemoteEntity::Monster) => 3,
                    Some(RemoteEntity::Player) | None => 2,
                    Some(RemoteEntity::Npc | RemoteEntity::Item) => 1,
                };
                (at.translation, picture)
            })
        }
        Ring::Nowhere | Ring::Under(_) => None,
    };

    let Ok((RingDecal(pictures), mut at, mut visibility, material)) = rings.single_mut() else {
        return;
    };
    let Some((place, picture)) = place else {
        visibility.set_if_neq(Visibility::Hidden);
        return;
    };
    // Every write drapes the ring anew, and a hidden one is not draped.
    let is_hidden = *visibility == Visibility::Hidden;
    if is_hidden || at.translation.distance_squared(place) > FOLLOW_EPSILON.powi(2) {
        at.translation = place;
    }
    visibility.set_if_neq(Visibility::Visible);
    if let Some(mut material) = materials.get_mut(&material.0) {
        if material.base_color_texture.as_ref() != Some(&pictures[picture]) {
            material.base_color_texture = Some(pictures[picture].clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::entity_spawn::Pass;
    use packets::agent::pet::CosKind;

    use super::*;

    /// [F OpenVSRO, e404152d5]
    #[test]
    fn the_ring_goes_from_the_target_to_the_goal_of_a_walk_and_back() {
        let mut app = App::new();
        app.init_resource::<Assets<Image>>()
            .init_resource::<Assets<StandardMaterial>>()
            .init_resource::<SelectedEntity>()
            .init_resource::<Ring>()
            .add_systems(Update, lay_ring);
        let world = app.world_mut();
        let images = world.resource::<Assets<Image>>();
        let pictures = [(); 4].map(|()| images.reserve_handle());
        let mut materials = world.resource_mut::<Assets<StandardMaterial>>();
        let material = materials.add(StandardMaterial::default());
        let ring = (
            RingDecal(pictures.clone()),
            Transform::default(),
            Visibility::Hidden,
            MeshMaterial3d(material.clone()),
        );
        let ring = world.spawn(ring).id();
        // where it lies, and which picture it has
        let lies = |app: &mut App| {
            app.update();
            let world = app.world();
            let materials = world.resource::<Assets<StandardMaterial>>();
            let shown = materials.get(&material).unwrap().base_color_texture.clone();
            let picture = pictures
                .iter()
                .position(|picture| Some(picture) == shown.as_ref());
            let is_shown = world.get::<Visibility>(ring) == Some(&Visibility::Visible);
            let x = world.get::<Transform>(ring).unwrap().translation.x;
            is_shown.then(|| (x, picture.unwrap() + 1))
        };

        let at = |x: f32| Transform::from_xyz(x, 0.0, 0.0);
        let pet = CosEntity {
            kind: CosKind::GrabPet,
            owner_uid: None,
        };
        let monster = world.spawn((RemoteEntity::Monster, at(1.0))).id();
        let pet = world.spawn((RemoteEntity::Npc, pet, at(2.0))).id();
        let merchant = world.spawn((RemoteEntity::Npc, at(3.0))).id();
        let other = world.spawn((RemoteEntity::Player, at(4.0))).id();
        let own = world.spawn(at(5.0)).id();
        assert_eq!(lies(&mut app), None);
        for (target, there) in [
            (monster, (1.0, 4)),
            (pet, (2.0, 4)),
            (merchant, (3.0, 2)),
            (other, (4.0, 3)),
            (own, (5.0, 3)),
        ] {
            app.world_mut().resource_mut::<SelectedEntity>().0 = Some(target);
            assert_eq!(lies(&mut app), Some(there));
        }

        let gate = Gate {
            pass: Pass::EVERYBODY,
            opened_with: 0,
        };
        let gate = (RemoteEntity::Npc, gate, at(6.0));
        let gate = app.world_mut().spawn(gate).id();
        app.world_mut().resource_mut::<SelectedEntity>().0 = Some(gate);
        assert_eq!(lies(&mut app), None);
        app.world_mut().resource_mut::<SelectedEntity>().0 = Some(own);
        assert_eq!(lies(&mut app), Some((5.0, 3)));

        app.insert_resource(Ring::Goal(Vec3::X * 9.0));
        assert_eq!(lies(&mut app), Some((9.0, 1)));
        app.insert_resource(Ring::Under(own));
        assert_eq!(lies(&mut app), Some((5.0, 3)));
        app.world_mut().resource_mut::<SelectedEntity>().0 = None;
        assert_eq!(lies(&mut app), None);
    }
}
