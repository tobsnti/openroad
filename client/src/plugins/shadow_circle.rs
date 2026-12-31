//! Which characters have a shadow, and the original's round one
//! (`graphics.shadows.circle`).
//!
//! Idea: the move circle already drapes a textured grid over the walkable
//! surface (`nav::decal`); a shadow is the same decal with the map's
//! `skybox/shadowsphere.ddj`, black at alpha 0xA8, its edge the character's
//! BCRadius + 5 [F OpenVSRO, 4999d7a2b]. As in the original, the ten visible
//! characters nearest to the player get one, the player among them; a
//! character without a radius holds its place without a circle. The ten
//! decals are spawned once, and each keeps its character while that one stays
//! chosen, so two characters that trade places in the order keep their circles.
//!
//! The circles give way while a light casts shadow maps: those shadow the
//! characters themselves, and the original's detailed shadows replace the
//! circles too.
//!
//! In the hybrid render mode the same ten cast into the Sun's shadow maps, and
//! nothing else does: the shadow of the world is in the baked light already.
//! Bevy's list of what each cascade draws is cut down to them ([`cast_chosen`]).
//! `NotShadowCaster` on the world would do too, but it means "never in the way"
//! to the camera (`camera::obstacle`) and the nameplates, and would have to
//! come and go with the mode; the cut touches no mesh, and bounds the cost.

use bevy::camera::visibility::{CascadesVisibleEntities, NoFrustumCulling};
use bevy::ecs::entity::EntityHashSet;
use bevy::light::{NotShadowCaster, NotShadowReceiver, SimulationLightSystems};
use bevy::prelude::*;
use bevy::transform::TransformSystems;

use crate::plugins::config::graphics::RenderMode;
use crate::plugins::config::ClientConfig;
use crate::plugins::environment::{EnvironmentSettings, Sun};
use crate::plugins::nav::decal::{decal_grid, NavMeshDecal, FOLLOW_EPSILON};
use crate::plugins::net::entities::CharacterRef;
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

/// How many characters get a shadow [F OpenVSRO, 4999d7a2b].
const CIRCLES: usize = 10;
/// Added to the BCRadius for the circle's edge [F OpenVSRO, 4999d7a2b].
const MARGIN: u32 = 5;
/// Black at the original's alpha [F OpenVSRO, 4999d7a2b].
const SHADE: Color = Color::srgba_u8(0, 0, 0, 0xA8);
/// Quads per side. A player's circle is 9 units across and the nav height map
/// samples every 20, so four quads follow the ground; the move circle's 16
/// would cost 289 nav raycasts for each circle on every step.
const GRID: usize = 4;

pub struct ShadowCirclePlugin;

impl Plugin for ShadowCirclePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Shadowed>()
            .add_systems(Startup, spawn_circles)
            .add_systems(
                PostUpdate,
                (
                    // After the characters moved in `Update`, before their transforms
                    // propagate: a circle stands where its character is drawn.
                    (choose, place_circles)
                        .chain()
                        .before(TransformSystems::Propagate),
                    cast_chosen
                        .run_if(|settings: Res<EnvironmentSettings>| {
                            settings.mode == RenderMode::Hybrid
                        })
                        .after(SimulationLightSystems::CheckLightVisibility),
                ),
            );
    }
}

/// The characters that have a shadow in this frame, the nearest first.
#[derive(Resource, Default)]
struct Shadowed(Vec<Candidate>);

/// One of the ten decals, and the character it lies under.
#[derive(Component, Default)]
struct ShadowCircle(Option<Entity>);

/// A character that may get a shadow: where it stands, and its BCRadius.
struct Candidate {
    entity: Entity,
    at: Vec3,
    radius: u32,
}

fn spawn_circles(
    asset_server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let material = materials.add(StandardMaterial {
        base_color: SHADE,
        base_color_texture: Some(asset_server.load("map://skybox/shadowsphere.ddj")),
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        ..default()
    });
    for _ in 0..CIRCLES {
        commands.spawn((
            Name::from("Shadow Circle"),
            ShadowCircle::default(),
            NavMeshDecal { size: 0.0 },
            // One grid each: draping writes it around its own character.
            Mesh3d(meshes.add(decal_grid(GRID))),
            MeshMaterial3d(material.clone()),
            Transform::default(),
            Visibility::Hidden,
            // The mesh is rewritten on every move, so its baked Aabb is meaningless.
            NoFrustumCulling,
            NotShadowCaster,
            NotShadowReceiver,
        ));
    }
}

/// Has [`nearest`] choose among the visible characters.
fn choose(
    tables: Res<Tables>,
    player: Query<(Entity, &Transform, &InheritedVisibility), With<Player>>,
    others: Query<(Entity, &Transform, &InheritedVisibility, &CharacterRef), Without<Player>>,
    mut shadowed: ResMut<Shadowed>,
    mut own_radius: Local<Option<u32>>,
) {
    // The player carries no row of the table yet. Every CHAR_* row has the
    // same BCRadius (4, `characterdata.rs`), so theirs stands in.
    if own_radius.is_none() {
        *own_radius = tables.character_data.data().and_then(|data| {
            data.values()
                .filter(|row| row.code_name().starts_with("CHAR_"))
                .map(|row| row.radius())
                .max()
        });
    }

    shadowed.0 = match player.single() {
        Ok((me, own, visible)) => {
            let radius = |character: &CharacterRef| {
                let row = tables.character_data.get(&(character.0 as i32));
                row.map_or(0, |row| row.radius())
            };
            let mut candidates: Vec<Candidate> = others
                .iter()
                .filter(|(_, _, visibility, _)| visibility.get())
                .map(|(entity, transform, _, character)| Candidate {
                    entity,
                    at: transform.translation,
                    radius: radius(character),
                })
                .collect();
            if visible.get() {
                candidates.push(Candidate {
                    entity: me,
                    at: own.translation,
                    radius: own_radius.unwrap_or(0),
                });
            }
            nearest(own.translation, candidates)
        }
        Err(_) => Vec::new(),
    };
}

/// Lays the circles under the chosen characters, as [`assign`] shares them out.
/// A circle that stays with its character follows real moves only
/// (`FOLLOW_EPSILON`); one that comes to a character is laid at once, which
/// also drapes it there.
fn place_circles(
    config: Res<ClientConfig>,
    lights: Query<&DirectionalLight>,
    shadowed: Res<Shadowed>,
    mut circles: Query<(
        &mut ShadowCircle,
        &mut NavMeshDecal,
        &mut Transform,
        &mut Visibility,
    )>,
) {
    let shown =
        config.graphics.shadows.circle && !lights.iter().any(|light| light.shadow_maps_enabled);
    let chosen: &[Candidate] = if shown { &shadowed.0 } else { &[] };

    let owners: Vec<Option<Entity>> = circles.iter().map(|(circle, ..)| circle.0).collect();
    let slots = assign(&owners, chosen);
    for ((mut circle, mut decal, mut transform, mut visibility), slot) in
        circles.iter_mut().zip(slots)
    {
        let Some(character) = slot.map(|k| &chosen[k]) else {
            circle.0 = None;
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        let edge = (character.radius + MARGIN) as f32;
        if circle.0 != Some(character.entity)
            || decal.size != edge
            || transform.translation.distance_squared(character.at) > FOLLOW_EPSILON.powi(2)
        {
            circle.0 = Some(character.entity);
            decal.size = edge;
            transform.translation = character.at;
        }
        visibility.set_if_neq(Visibility::Visible);
    }
}

/// Leaves the chosen characters, with all they wear and hold, as the only
/// casters in the Sun's shadow maps.
fn cast_chosen(
    shadowed: Res<Shadowed>,
    children: Query<&Children>,
    mut sun: Query<&mut CascadesVisibleEntities, With<Sun>>,
) {
    let casters: EntityHashSet = shadowed
        .0
        .iter()
        .flat_map(|c| std::iter::once(c.entity).chain(children.iter_descendants(c.entity)))
        .collect();
    for mut cascades in &mut sun {
        for cascade in cascades.entities.values_mut().flatten() {
            cascade.entities.retain(|mesh| casters.contains(mesh));
        }
    }
}

/// The original's choice: the ten visible characters nearest to the player.
/// One without a radius holds its place and gets no circle, so it drops out
/// after the cut, not before.
fn nearest(player: Vec3, mut candidates: Vec<Candidate>) -> Vec<Candidate> {
    candidates.sort_by(|a, b| {
        let (a, b) = (a.at.distance_squared(player), b.at.distance_squared(player));
        a.total_cmp(&b)
    });
    candidates.truncate(CIRCLES);
    candidates.retain(|candidate| candidate.radius > 0);
    candidates
}

/// Which of `chosen` each circle lies under next, by index: a circle keeps its
/// character while that one is chosen, and the free circles take the rest.
fn assign(owners: &[Option<Entity>], chosen: &[Candidate]) -> Vec<Option<usize>> {
    let mut slots: Vec<Option<usize>> = owners
        .iter()
        .map(|owner| chosen.iter().position(|c| Some(c.entity) == *owner))
        .collect();
    let rest: Vec<usize> = (0..chosen.len())
        .filter(|k| !slots.contains(&Some(*k)))
        .collect();
    let mut rest = rest.into_iter();
    for slot in slots.iter_mut().filter(|slot| slot.is_none()) {
        *slot = rest.next();
    }
    slots
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::camera::visibility::VisibleMeshEntities;

    /// The ten nearest to the player hold the places, in whatever order they
    /// come. The one without a radius holds its place without a circle, which
    /// keeps the eleventh out.
    #[test]
    fn the_ten_nearest_hold_the_places() {
        let mut world = World::new();
        let candidates = (0..12)
            .rev()
            .map(|i| Candidate {
                entity: world.spawn_empty().id(),
                at: Vec3::X * (i * 10) as f32,
                radius: if i == 3 { 0 } else { 4 },
            })
            .collect();
        let xs: Vec<f32> = nearest(Vec3::ZERO, candidates)
            .iter()
            .map(|c| c.at.x)
            .collect();
        assert_eq!(xs, [0.0, 10.0, 20.0, 40.0, 50.0, 60.0, 70.0, 80.0, 90.0]);
    }

    /// The sword in a chosen character's hand casts; a house and a character
    /// that was not chosen do not.
    #[test]
    fn only_the_chosen_cast_into_the_shadow_maps() {
        let mut app = App::new();
        app.add_systems(Update, cast_chosen);
        let world = app.world_mut();
        let [view, chosen, other, house] = [(); 4].map(|()| world.spawn_empty().id());
        let hand = world.spawn(ChildOf(chosen)).id();
        let sword = world.spawn(ChildOf(hand)).id();
        world.insert_resource(Shadowed(vec![Candidate {
            entity: chosen,
            at: Vec3::ZERO,
            radius: 4,
        }]));
        let mut cascades = CascadesVisibleEntities::default();
        let seen = VisibleMeshEntities {
            entities: vec![house, sword, other, chosen],
        };
        cascades.entities.insert(view, vec![seen.clone(), seen]);
        let sun = world.spawn((Sun, cascades)).id();

        app.update();

        let cascades = app.world().get::<CascadesVisibleEntities>(sun).unwrap();
        for cascade in &cascades.entities[&view] {
            assert_eq!(cascade.entities, [sword, chosen]);
        }
    }

    /// Two characters that trade places in the order keep their circles, a
    /// free circle takes the newcomer, and the circle of one who left goes free.
    #[test]
    fn a_circle_keeps_its_character() {
        let mut world = World::new();
        let [a, b, c] = [(); 3].map(|()| world.spawn_empty().id());
        let chosen = |order: &[Entity]| -> Vec<Candidate> {
            let at = Vec3::ZERO;
            order
                .iter()
                .map(|&entity| Candidate {
                    entity,
                    at,
                    radius: 4,
                })
                .collect()
        };
        let slots = assign(&[Some(a), Some(b), None], &chosen(&[b, a, c]));
        assert_eq!(slots, [Some(1), Some(0), Some(2)]);
        let slots = assign(&[Some(a), Some(b), Some(c)], &chosen(&[c, a]));
        assert_eq!(slots, [Some(1), None, Some(0)]);
    }
}
