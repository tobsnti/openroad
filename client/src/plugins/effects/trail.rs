//! The bands of the effects: threads of blood, tails of arrows, streaks of light.
//!
//! All that one source emits of one such node, a burst, is one band through the places of its
//! particles, from the oldest to the youngest [F OpenVSRO, e404152d5]. A particle gives its
//! colour, and with the x of its size half the width. RenderLinkDPipe goes straight from place
//! to place, RenderLinkPipe along a curve, both turned to the camera. RenderLinkObj goes along
//! the curve too, but its width lies in the y of each particle, and the start of its texture
//! at the youngest. No band slides its texture.

use bevy::app::{App, PostUpdate};
use bevy::asset::{AssetEventSystems, AssetId, Assets, RenderAssetUsages};
use bevy::camera::visibility::{NoFrustumCulling, RenderLayers, VisibilitySystems};
use bevy::color::ColorToComponents;
use bevy::light::NotShadowCaster;
use bevy::math::{Affine3A, FloatExt};
use bevy::mesh::{Indices, MeshTag, PrimitiveTopology};
use bevy::prelude::*;
use bevy::transform::TransformSystems;
use bevy::utils::Parallel;

use crate::assets::efp::format::{argb_channels, RenderShape};
use crate::plugins::camera::{main_world_camera, WorldCameras};
use crate::plugins::effects::components::{EffectNode, EffectVisual, EmittedBy};
use crate::plugins::effects::material::SroEffectMaterial;

/// The parts of the curve from one particle to the next.
const STEPS: usize = 3;
/// Two particles closer than this on every axis are at one place.
const SAME_PLACE: f32 = 1.0e-6;

pub(super) fn plugin(app: &mut App) {
    // Where the particles are at the end of the frame, and which of them show.
    let bands = draw_bands
        .after(TransformSystems::Propagate)
        .after(VisibilitySystems::VisibilityPropagate)
        .before(AssetEventSystems);
    app.add_systems(PostUpdate, bands);
}

/// A particle that a band goes through.
#[derive(Component)]
pub struct BandPoint {
    pub material: Handle<SroEffectMaterial>,
    pub shape: RenderShape,
    /// Whether it stays where it was emitted while its effect moves on, and where the effect
    /// was then.
    pub stays: bool,
    pub left: Option<Affine3A>,
}

/// What shows all the bands of a look, as one: a crowd that bleeds costs no more draws than
/// there are textures.
#[derive(Component, PartialEq)]
pub struct Sheet(AssetId<SroEffectMaterial>, RenderLayers);

#[derive(Clone, Copy)]
struct Place {
    at: Vec3,
    half_width: f32,
    /// Half the width along the y of the particle.
    up: Vec3,
    colour: Vec4,
}

struct Gathered {
    /// Who emitted it, from which of its nodes.
    burst: (Entity, usize),
    /// The entity keeps the order of twins steady.
    birth: (u32, Entity),
    place: Place,
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn draw_bands(
    cameras: WorldCameras,
    mut particles: Query<(
        Entity,
        &EffectNode,
        &EmittedBy,
        &mut BandPoint,
        (&Transform, &ChildOf, &EffectVisual),
        &InheritedVisibility,
        &MeshTag,
        Option<&RenderLayers>,
    )>,
    placed: Query<&GlobalTransform>,
    sheets: Query<(Entity, &Sheet, &Mesh3d)>,
    mut per_thread: Local<Parallel<Vec<Gathered>>>,
    mut gathered: Local<Vec<Gathered>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut commands: Commands,
) {
    let Some(eye) = main_world_camera(&cameras).map(GlobalTransform::translation) else {
        return;
    };

    particles.par_iter_mut().for_each(
        |(entity, node, by, mut point, (transform, child_of, visual), shown, tag, _)| {
            let Ok([root, parent]) = placed.get_many([node.root, child_of.parent()]) else {
                return;
            };
            if !shown.get() {
                return;
            }
            let root = root.affine();
            let from = if point.stays {
                *point.left.get_or_insert(root)
            } else {
                parent.affine()
            };
            let place = from * transform.compute_affine();
            let half_width = visual.size.x * place.matrix3.x_axis.length();
            let up: Vec3 = place.matrix3.y_axis.into();
            per_thread.borrow_local_mut().push(Gathered {
                burst: (by.emitter, by.group),
                birth: (node.born, entity),
                place: Place {
                    at: place.translation.into(),
                    half_width,
                    up: up.normalize_or_zero() * half_width,
                    colour: light(tag.value),
                },
            });
        },
    );
    gathered.clear();
    per_thread.drain_into(&mut gathered);
    gathered.sort_unstable_by_key(|particle| (particle.burst, particle.birth));

    let mut looks: Vec<(Sheet, Handle<SroEffectMaterial>, Bands)> = Vec::new();
    for burst in gathered.chunk_by(|a, b| a.burst == b.burst) {
        let Ok((.., point, _, _, _, layers)) = particles.get(burst[0].birth.1) else {
            continue;
        };
        let sheet = Sheet(point.material.id(), layers.cloned().unwrap_or_default());
        let known = looks.iter().position(|(other, ..)| *other == sheet);
        let look = known.unwrap_or_else(|| {
            looks.push((sheet, point.material.clone(), Bands::default()));
            looks.len() - 1
        });
        looks[look].2.add(burst, point.shape, eye);
    }
    looks.retain(|(.., bands)| !bands.indices.is_empty());

    for (entity, sheet, mesh) in &sheets {
        if let Some(look) = looks.iter().position(|(other, ..)| other == sheet) {
            let (.., bands) = looks.swap_remove(look);
            if let Some(mut mesh) = meshes.get_mut(&mesh.0) {
                bands.fill(&mut mesh);
            }
        } else {
            commands.entity(entity).despawn();
        }
    }
    for (sheet, material, bands) in looks {
        let mut mesh = empty_trail_mesh();
        bands.fill(&mut mesh);
        commands.spawn((
            Name::from("Bands"),
            sheet.1.clone(),
            sheet,
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(material),
            MeshTag::new(u32::MAX),
            NoFrustumCulling,
            NotShadowCaster,
        ));
    }
}

/// An empty mesh for a band to be filled in, as one triangle without an area: Bevy logs every
/// change of a mesh without corners (#233).
pub fn empty_trail_mesh() -> Mesh {
    let mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0; 3]; 3])
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0; 2]; 3])
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, vec![[0.0; 4]; 3])
        .with_inserted_indices(Indices::U32(vec![0, 1, 2]))
}

/// The light of a packed 0xAARRGGBB.
fn light(argb: u32) -> Vec4 {
    let [a, r, g, b] = argb_channels(argb);
    Color::srgba_u8(r, g, b, a).to_linear().to_vec4()
}

#[derive(Default)]
struct Bands {
    positions: Vec<Vec3>,
    uvs: Vec<[f32; 2]>,
    colours: Vec<Vec4>,
    indices: Vec<u32>,
}

impl Bands {
    /// Of the particles at one place only one counts: the oldest, but of an upright band the
    /// youngest.
    fn add(&mut self, burst: &[Gathered], shape: RenderShape, eye: Vec3) {
        let upright = shape == RenderShape::LinkObj;
        let mut places: Vec<Place> = burst.iter().map(|particle| particle.place).collect();
        places.dedup_by(|next, kept| {
            let same = next.at.abs_diff_eq(kept.at, SAME_PLACE);
            if same && upright {
                *kept = *next;
            }
            same
        });
        if places.len() < 2 {
            return;
        }
        if shape != RenderShape::LinkDPipe {
            places = curve(&places);
        }
        let last = places.len() - 1;
        let first = self.positions.len() as u32;
        for (rung, place) in places.iter().enumerate() {
            let before = places[rung.saturating_sub(1)].at;
            let after = places[(rung + 1).min(last)].at;
            let along = rung as f32 / last as f32;
            let (side, u) = if upright {
                (place.up, 1.0 - along)
            } else {
                let across = (eye - place.at).cross(after - before).normalize_or_zero();
                (across * place.half_width, along)
            };
            for (corner, v) in [(place.at + side, 0.0), (place.at - side, 1.0)] {
                self.positions.push(corner);
                self.uvs.push([u, v]);
                self.colours.push(place.colour);
            }
        }
        for rung in 0..last as u32 {
            let corner = first + 2 * rung;
            let corners = [0, 1, 2, 2, 1, 3].map(|next| corner + next);
            self.indices.extend(corners);
        }
    }

    fn fill(self, mesh: &mut Mesh) {
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, self.positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, self.uvs);
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, self.colours);
        mesh.insert_indices(Indices::U32(self.indices));
    }
}

/// The uniform cubic B-spline along `places`, whose ends count twice, and then the last place.
/// Colour and width go straight from one place to the next.
fn curve(places: &[Place]) -> Vec<Place> {
    let last = places.len() - 1;
    let rungs = (0..last * STEPS).map(|rung| {
        let (at, t) = (rung / STEPS, (rung % STEPS) as f32 / STEPS as f32);
        let near = [at.saturating_sub(1), at, at + 1, (at + 2).min(last)];
        let [a, b, c, d] = near.map(|place| places[place]);
        let (square, cube) = (t * t, t * t * t);
        let along = |[a, b, c, d]: [Vec3; 4]| {
            let sum = a * (1.0 - t).powi(3)
                + b * (3.0 * cube - 6.0 * square + 4.0)
                + c * (3.0 * (t + square - cube) + 1.0)
                + d * cube;
            sum / 6.0
        };
        Place {
            at: along([a.at, b.at, c.at, d.at]),
            up: along([a.up, b.up, c.up, d.up]),
            half_width: b.half_width.lerp(c.half_width, t),
            colour: b.colour.lerp(c.colour, t),
        }
    });
    rungs.chain([places[last]]).collect()
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use bevy::asset::uuid_handle;
    use bevy::camera::RenderTarget;
    use bevy::mesh::VertexAttributeValues;

    use super::*;
    use crate::plugins::effects::components::Lifespan;
    use RenderShape::{LinkDPipe, LinkObj, LinkPipe};

    const BLOOD: Handle<SroEffectMaterial> = uuid_handle!("0d1b7a52-5a0e-4c7e-8f43-3a9e5d1c2b01");
    const LIGHT: Handle<SroEffectMaterial> = uuid_handle!("0d1b7a52-5a0e-4c7e-8f43-3a9e5d1c2b02");

    /// An effect before a camera, from which x goes to the right and y up.
    struct Stage {
        app: App,
        root: Entity,
    }

    /// What one sheet shows.
    struct Shown {
        bands: usize,
        corners: Vec<Vec3>,
        uvs: Vec<[f32; 2]>,
        colours: Vec<[f32; 4]>,
    }

    impl Shown {
        /// The middle of the band at each of its rungs.
        fn middle(&self) -> Vec<Vec3> {
            let rungs = self.corners.chunks(2);
            rungs.map(|ends| ends[0].midpoint(ends[1])).collect()
        }
    }

    impl Stage {
        fn new() -> Self {
            let mut app = App::new();
            app.add_plugins((TransformPlugin, plugin))
                .init_resource::<Assets<Mesh>>();
            let world = app.world_mut();
            world.spawn((
                Camera3d::default(),
                Camera::default(),
                RenderTarget::default(),
                Transform::from_xyz(0.0, 0.0, 100.0),
            ));
            let root = world.spawn(Transform::default()).id();
            Self { app, root }
        }

        /// What one source emits, the oldest particle first. The youngest is the first entity.
        fn burst(&mut self, places: &[Vec3], shape: RenderShape) -> Vec<Entity> {
            let (root, world) = (self.root, self.app.world_mut());
            let emitter = world.spawn_empty().id();
            let ages = places.iter().enumerate().rev();
            let mut burst: Vec<Entity> = ages
                .map(|(born, place)| {
                    let node = EffectNode {
                        handle: Handle::default(),
                        node: 0,
                        step: 0,
                        rest: 0.0,
                        due: 0,
                        born: born as u32,
                        lifespan: Lifespan::Once(20),
                        root,
                    };
                    let point = BandPoint {
                        material: BLOOD,
                        shape,
                        stays: false,
                        left: None,
                    };
                    let of = EmittedBy { emitter, group: 0 };
                    let place = Transform::from_translation(*place);
                    let shown = (
                        InheritedVisibility::VISIBLE,
                        MeshTag::new(u32::MAX),
                        EffectVisual::default(),
                    );
                    let particle = (node, of, point, place, shown, ChildOf(root));
                    world.spawn(particle).id()
                })
                .collect();
            burst.reverse();
            burst
        }

        fn place(&mut self, entity: Entity) -> Mut<'_, Transform> {
            self.app.world_mut().get_mut(entity).unwrap()
        }

        fn size(&mut self, entity: Entity, size: Vec3) {
            let mut visual = self.app.world_mut().get_mut::<EffectVisual>(entity);
            visual.as_mut().unwrap().size = size;
        }

        fn shown(&mut self) -> Vec<Shown> {
            self.app.update();
            let world = self.app.world_mut();
            let mut sheets = world.query_filtered::<&Mesh3d, With<Sheet>>();
            let sheets: Vec<Mesh3d> = sheets.iter(world).cloned().collect();
            let meshes = world.resource::<Assets<Mesh>>();
            let shown = sheets.iter().map(|sheet| {
                let mesh = meshes.get(&sheet.0).unwrap();
                let floats = |attribute| mesh.attribute(attribute).cloned().unwrap();
                let VertexAttributeValues::Float32x3(corners) = floats(Mesh::ATTRIBUTE_POSITION)
                else {
                    panic!("corners are in space");
                };
                let VertexAttributeValues::Float32x2(uvs) = floats(Mesh::ATTRIBUTE_UV_0) else {
                    panic!("a texture is flat");
                };
                let VertexAttributeValues::Float32x4(colours) = floats(Mesh::ATTRIBUTE_COLOR)
                else {
                    panic!("a colour has an alpha");
                };
                // From one rung to the next it takes two triangles.
                let steps = mesh.indices().unwrap().len() / 6;
                Shown {
                    bands: corners.len() / 2 - steps,
                    corners: corners.into_iter().map(Vec3::from).collect(),
                    uvs,
                    colours,
                }
            });
            shown.collect()
        }

        fn bands(&mut self) -> Vec<usize> {
            self.shown().iter().map(|sheet| sheet.bands).collect()
        }
    }

    /// A drop of blood was twenty ribbons, each with a mesh of its own, and a crowd that fights
    /// thousands of draws.
    #[test]
    fn a_burst_is_one_band_and_a_look_is_one_mesh() {
        let mut stage = Stage::new();
        let line: Vec<Vec3> = (0..20).map(|x| Vec3::X * x as f32).collect();

        stage.burst(&line, LinkDPipe);
        assert_eq!(stage.bands(), [1]);
        assert_eq!(stage.shown()[0].corners.len(), 40);

        stage.burst(&line, LinkPipe);
        assert_eq!(stage.bands(), [2]);

        for particle in stage.burst(&line, LinkDPipe) {
            let mut point = stage.app.world_mut().get_mut::<BandPoint>(particle);
            point.as_mut().unwrap().material = LIGHT;
        }
        assert_eq!(stage.bands(), [2, 1]);
        assert_eq!(stage.app.world().resource::<Assets<Mesh>>().len(), 2);
    }

    /// The doll in the inventory is seen by a camera of its own.
    #[test]
    fn the_layer_of_an_effect_has_a_sheet_of_its_own() {
        let mut stage = Stage::new();
        stage.burst(&[Vec3::ZERO, Vec3::X], LinkDPipe);
        let doll = RenderLayers::layer(3);
        for particle in stage.burst(&[Vec3::ZERO, Vec3::X], LinkDPipe) {
            let mut particle = stage.app.world_mut().entity_mut(particle);
            particle.insert(doll.clone());
        }

        assert_eq!(stage.bands(), [1, 1]);
        let world = stage.app.world_mut();
        let mut sheets = world.query_filtered::<&RenderLayers, With<Sheet>>();
        let mut layers: Vec<_> = sheets.iter(world).cloned().collect();
        layers.sort_unstable();
        assert_eq!(layers, [RenderLayers::default(), doll]);
    }

    #[test]
    fn a_band_goes_from_the_oldest_particle_to_the_youngest() {
        let mut stage = Stage::new();
        let places = [0.0, 10.0, 10.0, 30.0].map(|x| Vec3::X * x);
        stage.burst(&places, LinkDPipe);

        let band = stage.shown().remove(0);
        // Two at one place are one.
        assert_eq!(band.middle(), [0.0, 10.0, 30.0].map(|x| Vec3::X * x));
        let along: Vec<f32> = band.uvs.iter().map(|uv| uv[0]).collect();
        assert_eq!(along, [0.0, 0.0, 0.5, 0.5, 1.0, 1.0]);
    }

    #[test]
    fn a_band_stands_across_its_line_and_has_twice_the_size_of_a_particle() {
        let mut stage = Stage::new();
        let burst = stage.burst(&[Vec3::ZERO, Vec3::X], LinkDPipe);
        let root = stage.root;
        stage.place(root).scale = Vec3::splat(3.0);
        stage.size(burst[0], Vec3::new(2.0, 7.0, 7.0));

        let band = stage.shown().remove(0);
        assert_eq!(band.corners[..2], [Vec3::Y * 6.0, Vec3::Y * -6.0]);
        assert_eq!(band.uvs[..2], [[0.0, 0.0], [0.0, 1.0]]);
    }

    #[test]
    fn a_curve_has_three_parts_from_place_to_place_and_ends_at_the_last() {
        let mut stage = Stage::new();
        let places = [Vec3::ZERO, Vec3::X * 6.0, Vec3::new(6.0, 6.0, 0.0)];
        stage.burst(&places, LinkPipe);

        let middle = stage.shown().remove(0).middle();
        assert_eq!(middle.len(), 7);
        let expected = [
            (0, Vec3::X),
            (1, Vec3::new(61.0 / 27.0, 1.0 / 27.0, 0.0)),
            (3, Vec3::new(5.0, 1.0, 0.0)),
            (6, places[2]),
        ];
        for (rung, at) in expected {
            assert!(middle[rung].abs_diff_eq(at, 1.0e-4), "{rung}: {middle:?}");
        }
    }

    /// The wings of an avatar do not turn to who looks at them.
    #[test]
    fn a_band_of_an_object_lies_as_its_particles_do() {
        let mut stage = Stage::new();
        let places = [0.0, 6.0, 12.0, 12.0].map(|x| Vec3::X * x);
        let burst = stage.burst(&places, LinkObj);
        for (particle, size) in burst.into_iter().zip([2.0, 2.0, 5.0, 3.0]) {
            stage.place(particle).rotation = Quat::from_rotation_x(FRAC_PI_2);
            stage.size(particle, Vec3::splat(size));
        }

        let band = stage.shown().remove(0);
        // The curve of the places has seven rungs, of the two at the last place the youngest
        // counts.
        assert_eq!(band.corners.len(), 14);
        let ends = [band.corners[0], band.corners[12], band.corners[13]];
        let expected = [
            Vec3::new(1.0, 0.0, 2.0),
            Vec3::new(12.0, 0.0, 3.0),
            Vec3::new(12.0, 0.0, -3.0),
        ];
        for (corner, at) in ends.into_iter().zip(expected) {
            assert!(corner.abs_diff_eq(at, 1.0e-4), "{ends:?}");
        }
        assert_eq!([band.uvs[0], band.uvs[13]], [[1.0, 0.0], [0.0, 1.0]]);
    }

    /// Blood in the air does not go along with who bleeds.
    #[test]
    fn a_particle_that_has_left_its_effect_stays_when_the_effect_moves() {
        for (stays, y) in [(false, 50.0), (true, 0.0)] {
            let mut stage = Stage::new();
            for particle in stage.burst(&[Vec3::ZERO, Vec3::X], LinkDPipe) {
                let mut point = stage.app.world_mut().get_mut::<BandPoint>(particle);
                point.as_mut().unwrap().stays = stays;
            }
            stage.shown();
            let root = stage.root;
            stage.place(root).translation = Vec3::Y * 50.0;

            let middle = stage.shown().remove(0).middle();
            assert_eq!(middle, [Vec3::Y * y, Vec3::new(1.0, y, 0.0)]);
        }
    }

    #[test]
    fn one_particle_alone_shows_nothing_and_no_sheet_stays() {
        let mut stage = Stage::new();
        let burst = stage.burst(&[Vec3::ZERO, Vec3::X], LinkDPipe);
        assert_eq!(stage.bands(), [1]);

        let mut parked = stage.app.world_mut().entity_mut(burst[1]);
        parked.insert(InheritedVisibility::HIDDEN);
        assert!(stage.bands().is_empty());
    }

    #[test]
    fn a_band_has_the_light_of_its_particles() {
        let mut stage = Stage::new();
        let burst = stage.burst(&[Vec3::ZERO, Vec3::X], LinkDPipe);
        let mut young = stage.app.world_mut().entity_mut(burst[1]);
        young.insert(MeshTag::new(0x33FF_0000));

        let colours = stage.shown().remove(0).colours;
        assert_eq!(
            colours,
            [
                [1.0; 4],
                [1.0; 4],
                [1.0, 0.0, 0.0, 0.2],
                [1.0, 0.0, 0.0, 0.2]
            ]
        );
    }

    /// Bevy logs every change of a mesh without corners, and it is born empty.
    #[test]
    fn an_empty_mesh_has_corners() {
        assert_ne!(empty_trail_mesh().count_vertices(), 0);
    }
}
