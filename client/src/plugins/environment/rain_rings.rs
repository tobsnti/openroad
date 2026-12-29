//! The rings that drops of rain leave on the water [F OpenVSRO, e404152d5:
//! CWRain::Update, CWRainWave].

use bevy::prelude::*;

use super::underwater::BLOCK_SIZE;
use crate::assets::m::{TerrainBlock, WaterType};

pub(super) const TEXTURE: &str = "map://weather/rain2.ddj";

/// How long a ring is seen, in seconds.
const LASTS: f32 = 1.2;

/// How far a ring spreads from its middle in that time.
const REACH: f32 = 4.0;

/// How far above the water it lies.
const LIFT: f32 = 0.5;

/// All rings there are.
#[derive(Component)]
pub(super) struct Rings {
    mesh: Handle<Mesh>,
    /// The middle of each, and how old it is.
    all: Vec<(Vec3, f32)>,
}

impl Rings {
    pub fn new(mesh: Handle<Mesh>) -> Self {
        let all = Vec::new();
        Self { mesh, all }
    }

    /// A drop fell into the water at each of `places`.
    pub fn add(&mut self, places: Vec<Vec3>) {
        let lifted = places.into_iter().map(|at| (at + Vec3::Y * LIFT, 0.0));
        self.all.extend(lifted);
    }

    fn pass(&mut self, dt: f32) {
        self.all.iter_mut().for_each(|(_, age)| *age += dt);
        self.all.retain(|(_, age)| *age < LASTS);
    }

    /// Writes them into their mesh, whose middle is at `focus`.
    fn draw(&self, focus: Vec3, mesh: &mut Mesh) {
        // The two triangles of a square.
        const CORNERS: [[f32; 2]; 6] = [[0., 0.], [1., 0.], [1., 1.], [0., 0.], [1., 1.], [0., 1.]];
        let count = self.all.len() * CORNERS.len();
        let mut positions: Vec<[f32; 3]> = Vec::with_capacity(count);
        let mut colors: Vec<[f32; 4]> = Vec::with_capacity(count);
        for (middle, age) in &self.all {
            let spread = age / LASTS;
            for [u, v] in CORNERS {
                let side = Vec3::new(u - 0.5, 0.0, v - 0.5) * 2.0;
                positions.push((middle - focus + side * REACH * spread).to_array());
                colors.push([1.0, 1.0, 1.0, 1.0 - spread]);
            }
        }
        let uvs = CORNERS.iter().copied().cycle().take(count);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs.collect::<Vec<[f32; 2]>>());
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    }
}

/// The water drawn within `reach`: over which part of the ground, and how high it
/// stands.
pub(super) fn water_in<'a>(
    reach: Rect,
    blocks: impl Iterator<Item = (&'a GlobalTransform, &'a TerrainBlock)>,
) -> Vec<(Rect, f32)> {
    let water = blocks.filter_map(|(place, block)| {
        let WaterType::Water(_, level) = block.water_type else {
            return None;
        };
        let [near, far] = [0.0, BLOCK_SIZE].map(|side| Vec3::new(side, level, side));
        let [near, far] = [near, far].map(|corner| place.transform_point(corner));
        let over = Rect::from_corners(near.xz(), far.xz());
        let shown = !over.intersect(reach).is_empty() && !block.terrain_is_above(level);
        shown.then_some((over, near.y))
    });
    water.collect()
}

/// They grow and fade.
pub(super) fn spread(
    time: Res<Time>,
    mut rings: Query<(&mut Rings, &mut Transform, &mut Visibility)>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    for (mut rings, mut place, mut visibility) in &mut rings {
        rings.pass(time.delta_secs());
        let Some((first, _)) = rings.all.first() else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        visibility.set_if_neq(Visibility::Inherited);
        place.translation = *first;
        if let Some(mut mesh) = meshes.get_mut(&rings.mesh) {
            rings.draw(place.translation, &mut mesh);
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::asset::RenderAssetUsages;
    use bevy::camera::primitives::Aabb;
    use bevy::mesh::{PrimitiveTopology, VertexAttributeValues};

    use super::*;
    use crate::assets::m::MapVertex;

    /// A block whose ground is at `bed`.
    fn block(water_type: WaterType, bed: f32) -> TerrainBlock {
        TerrainBlock {
            x: 0,
            z: 0,
            flag: 0,
            environment_id: 0,
            water_type,
            vertices: vec![MapVertex {
                x: 0,
                z: 0,
                height: bed,
                texture_id: 0,
                splat_scale: 0,
                splat_offset: 0,
                brightness: 0,
            }],
            tiles: Vec::new(),
            aabb: Aabb::from_min_max(Vec3::ZERO, Vec3::ONE),
        }
    }

    /// The ground is laid out mirrored: a block reaches from its place to lower x.
    #[test]
    fn only_drawn_water_near_the_character_counts() {
        let at = |x: f32| {
            GlobalTransform::from(Transform {
                translation: Vec3::new(x, 0.0, 0.0),
                scale: Vec3::new(-1.0, 1.0, 1.0),
                ..default()
            })
        };
        let lake = WaterType::Water(2, 50.0);
        let blocks = [
            (at(0.0), block(lake, 10.0)),
            // It is under its ground.
            (at(BLOCK_SIZE), block(lake, 60.0)),
            (at(0.0), block(WaterType::None, 10.0)),
            // Too far.
            (at(-BLOCK_SIZE), block(lake, 10.0)),
        ];
        let reach = Rect::from_center_half_size(Vec2::new(0.0, 10.0), Vec2::splat(60.0));
        let water = water_in(reach, blocks.iter().map(|(place, block)| (place, block)));
        let over = Rect::new(-BLOCK_SIZE, 0.0, 0.0, BLOCK_SIZE);
        assert_eq!(water, [(over, 50.0)]);
    }

    #[test]
    fn a_ring_spreads_and_fades_and_is_gone() {
        let mut rings = Rings::new(Handle::default());
        let middle = Vec3::new(700.0, 50.0, -200.0);
        rings.add(vec![middle]);
        rings.pass(0.9);
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        );
        rings.draw(middle, &mut mesh);
        let places = mesh.attribute(Mesh::ATTRIBUTE_POSITION);
        let colors = mesh.attribute(Mesh::ATTRIBUTE_COLOR);
        let (
            Some(VertexAttributeValues::Float32x3(places)),
            Some(VertexAttributeValues::Float32x4(colors)),
        ) = (places, colors)
        else {
            panic!("the mesh has places and colors");
        };
        assert_eq!((places.len(), mesh.count_vertices()), (6, 6));
        for (place, color) in places.iter().zip(colors) {
            let place = Vec3::from_array(*place).abs();
            assert!(
                place.abs_diff_eq(Vec3::new(3.0, LIFT, 3.0), 1e-4),
                "{place}"
            );
            assert!((color[3] - 0.25).abs() < 1e-4, "{color:?}");
        }
        rings.pass(0.4);
        assert!(rings.all.is_empty());
    }
}
