//! The ground to walk on: the height of the land, the walls in it and what
//! stands on it, from the user's `Data.pk2`. Which way is free is for
//! `sro_nav` to say, by the rules the client walks by; this module reads the
//! data and answers its questions.
//!
//! Of a region it keeps only what they are about, a third of the file. A
//! dungeon has no land, only rooms, which are objects to it as buildings are.
//! Where it knows no region, the world is flat and has no walls.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::f32::consts::{FRAC_PI_2, TAU};
#[cfg(test)]
use std::io::Cursor;
use std::ops::Range;
use std::path::Path;

use glam::{Affine3A, Quat, Vec2, Vec3, Vec3A, Vec3Swizzles};
use packets::region::{is_dungeon, region_id};
use sro_formats::bms::navmesh::{zone_into, BmsNavMesh};
use sro_formats::bms::parse_bms;
use sro_formats::bsr::parse_bsr;
use sro_formats::cpd;
use sro_formats::dof::{self, DofBlockObject};
use sro_formats::nvm::height_map::HeightMap;
use sro_formats::nvm::{JMXVNVM, REGION_SIZE};
use sro_formats::object_ifo::{NamedObject, ObjectInfo};
use sro_formats::pk2::{Archive, Pk2Key};
use sro_formats::xz_buckets::XzBuckets;
use sro_nav::{ray_triangle_intersection, Circle, Location, NavMeshes, Step, Walk};
use sro_textdata::decode::decode_textdata;
use sro_textdata::dungeoninfo::DungeonInfo;

use crate::layer::Layer;
use crate::store::Position;
use crate::walk::{self, in_region, in_world, Point};

mod rooms;

/// The tiles of a region, on both axes, and the side of one.
const TILES: usize = 96;
const TILE: f32 = REGION_SIZE / TILES as f32;
/// The same of the planes of water and ice.
const PLANES: usize = 6;
const PLANE: f32 = REGION_SIZE / PLANES as f32;

/// How long the pieces of a way are that are tried one by one. A mover changes
/// from the land to a bridge only at the end of one. Of 39,330 calm steps of
/// monsters, 870 end at a wall with these, and as many with pieces of 1.
const PIECE: f32 = 10.0;

/// How far from a wall ahead a way ends or stops: 3,553 of 6,250 halts of the
/// vSRO server are so far from the edge of closed ground [V capture, peer vSRO].
pub(crate) const GAP: f32 = 0.2;

#[derive(Default)]
pub struct Ground {
    /// By region id.
    regions: Vec<Option<Box<Region>>>,
    dungeons: HashMap<u16, Dungeon>,
    objects: Vec<Object>,
    /// The mesh of each object file that is in the world.
    meshes: Vec<BmsNavMesh>,
    /// By the region one walks into them from or in.
    zones: BTreeMap<u16, Vec<Zone>>,
    /// The objects of the map that have a name.
    named: HashMap<String, Named>,
    /// The zones of the mesh of an object that nobody comes into ([`Ground::shut`]), a bit for
    /// each, by the layer: the copies of a world have one ground, and each has its own doors shut.
    shut: HashMap<(Layer, u32), u64>,
}

/// Where an object with a name stands, and what of the ground it is, if it has a mesh.
struct Named {
    at: Position,
    piece: Option<Piece>,
}

/// A zone of the mesh of one of [`Ground::objects`].
#[derive(Clone, Copy)]
struct Piece {
    object: u32,
    zone: u8,
}

struct Region {
    heights: HeightMap,
    /// The height of the ice on each plane, if there is any in the region.
    ice: Option<[f32; PLANES * PLANES]>,
    /// The tiles nobody may stand on: a bit for each x, by z.
    closed: [u128; TILES],
    walls: Walls,
    /// The objects that reach into the region.
    objects: Vec<u32>,
}

struct Walls {
    lines: Vec<(Vec2, Vec2)>,
    /// Which of them are near a place.
    near: XzBuckets,
}

struct Dungeon {
    /// Which of the objects are its rooms.
    rooms: Range<u32>,
    circles: Vec<Circle>,
}

/// A building, a bridge, a room of a dungeon or whatever else can be walked on
/// or into.
struct Object {
    region: u16,
    /// From the mesh to the region, as [`View`] sees it.
    transform: Affine3A,
    footprint: (Vec2, Vec2),
    mesh: u32,
}

/// A piece of the ground with a name. The gates one walks through have one, each
/// a square of two triangles, and places in the fortresses.
struct Zone {
    name: String,
    piece: Piece,
    /// As [`View`] sees them from the region.
    triangles: Vec<[Vec3; 3]>,
}

impl Ground {
    /// The ground of `regions`, from the `Data.pk2` in `folder` with the user's
    /// key.
    pub fn read(folder: &Path, regions: &[u16]) -> Result<Ground, String> {
        let key = Pk2Key::resolve().map_err(|e| e.to_string())?;
        let archive = Archive::open(folder.join("Data.pk2"), &key);
        let archive = archive.map_err(|e| format!("Data.pk2: {e:?}"))?;
        let files = archive.read_file_bytes(Path::new("navmesh/object.ifo"));
        let files = decode_textdata(&files.ok_or("navmesh/object.ifo is missing")?);
        let files = files.lines().filter_map(ObjectInfo::parse);
        let files: HashMap<u32, ObjectInfo> = files.map(|file| (file.id, file)).collect();

        let mut ground = Ground::default();
        ground.regions.resize_with(1 << 15, || None);
        // Of each object file its mesh, and of each object its place in
        // `ground.objects`: it is in the list of every region it reaches into.
        let mut meshes = HashMap::<u32, Option<u32>>::new();
        let mut placed = HashMap::<(u16, i16), Option<u32>>::new();
        for &id in regions.iter().filter(|region| !is_dungeon(**region)) {
            let name = format!("navmesh/nv_{id:04x}.nvm");
            let Some(bytes) = archive.read_file_bytes(Path::new(&name)) else {
                continue;
            };
            let nvm = JMXVNVM::try_from(&bytes[..]).map_err(|e| format!("{name}: {e}"))?;
            let mut region = Region::of(&nvm);
            for object in nvm.object_list.0.iter().map(|listed| &listed.object) {
                let file = object.asset_id as u32;
                let known = placed.entry((object.region_id, object.local_uid));
                let at = *known.or_insert_with(|| {
                    let mesh = *meshes.entry(file).or_insert_with(|| {
                        let mesh = mesh_of(&archive, &files.get(&file)?.path)?;
                        ground.meshes.push(mesh);
                        Some(ground.meshes.len() as u32 - 1)
                    });
                    // The file has its place from the corner of this region,
                    // whichever it belongs to.
                    let (place, yaw) = (object.local_position, object.local_yaw);
                    let object = Object::new(id, place, yaw, mesh?, &ground.meshes);
                    ground.objects.push(object);
                    Some(ground.objects.len() as u32 - 1)
                });
                region.objects.extend(at);
            }
            ground.regions[usize::from(id)] = Some(Box::new(region));
        }
        ground.read_dungeons(&archive, regions)?;
        ground.zones = ground.find_zones();
        let named = archive.read_file_bytes(Path::new("navmesh/objectstring.ifo"));
        let named = decode_textdata(&named.ok_or("navmesh/objectstring.ifo is missing")?);
        let zones = ground.zones.values().flatten();
        let floors = zones.map(|zone| (place_in_floor(&zone.name), zone.piece));
        let floors: HashMap<String, Piece> = floors.collect();
        for object in named.lines().filter_map(NamedObject::parse) {
            // It is an object of its own, whose mesh is one zone, or a piece of a floor.
            let own = placed.get(&object.key).copied().flatten();
            let own = own.map(|object| Piece { object, zone: 0 });
            let of_floor = || floors.get(&object.name.to_ascii_lowercase()).copied();
            let named = Named {
                at: place_of(&object),
                piece: own.or_else(of_floor),
            };
            ground.named.insert(object.name, named);
        }
        Ok(ground)
    }

    /// The dungeons among `regions`: each has a file that places its rooms.
    fn read_dungeons(&mut self, archive: &Archive, regions: &[u16]) -> Result<(), String> {
        let bytes = |path: &str| {
            let bytes = archive.read_file_bytes(Path::new(path));
            bytes.ok_or_else(|| format!("{path} is missing"))
        };
        let table = "dungeon/dungeoninfo.txt";
        let files = DungeonInfo::parse(&decode_textdata(&bytes(table)?));
        let files = files.map_err(|e| format!("{table}: {e}"))?;
        let mut meshes = HashMap::<String, Option<u32>>::new();
        for &region in regions.iter().filter(|region| is_dungeon(**region)) {
            let Some(file) = files.by_region(region) else {
                continue;
            };
            let path = file.dof_path.replace('\\', "/");
            let dungeon = dof::parse(&bytes(&path)?).map_err(|e| format!("{path}: {e}"))?;
            let first = self.objects.len() as u32;
            let mut circles = Vec::new();
            for room in dungeon.blocks {
                let mesh = *meshes.entry(room.path).or_insert_with_key(|path| {
                    let mesh = mesh_of(archive, Path::new(&path.replace('\\', "/")))?;
                    self.meshes.push(mesh);
                    Some(self.meshes.len() as u32 - 1)
                });
                let Some(mesh) = mesh else { continue };
                let object = Object::new(region, room.position, room.yaw, mesh, &self.meshes);
                circles.extend(room.objects.iter().filter_map(circle));
                self.objects.push(object);
            }
            let rooms = first..self.objects.len() as u32;
            self.dungeons.insert(region, Dungeon { rooms, circles });
        }
        Ok(())
    }

    /// How many regions there are, dungeons too, and how many objects in them.
    pub fn size(&self) -> (usize, usize) {
        let land = self.regions.iter().flatten().count();
        (land + self.dungeons.len(), self.objects.len())
    }

    /// Whether the ground and the walls of `region` are known.
    pub(crate) fn knows(&self, region: u16) -> bool {
        self.region(region).is_some() || self.dungeons.contains_key(&region)
    }

    fn region(&self, id: u16) -> Option<&Region> {
        self.regions.get(usize::from(id))?.as_deref()
    }

    /// The height at which a straight way from `from` to `to` ends, or where it
    /// stops before the first wall in it. Where no ground is known a way is free
    /// and flat, but in a dungeon nobody walks where no room is.
    pub(crate) fn way(&self, from: Position, to: Point) -> Result<f32, Point> {
        let view = View {
            layer: from.layer,
            ..View::from(self, from.region)
        };
        let walk = Walk(&view);
        let start = view.point(in_world(from));
        let known = self.knows(from.region);
        let ground = known.then(|| walk.ground(start.xz(), start.y, Location::Unresolved));
        let Some((height, mut on)) = ground.flatten() else {
            return view.dungeon.map_or(Ok(to.y), |_| Err(in_world(from)));
        };
        let start = start.with_y(height);
        let mut at = start;
        // It does not end at a wall either: from the wall itself, the next way
        // would be free to the other side.
        let end = view.point(to).xz();
        let way = end - start.xz();
        let way = way + way.normalize_or_zero() * GAP;
        let pieces = (way.length() / PIECE).ceil();
        for piece in 1..=pieces as u32 {
            let next = start.xz() + way * (piece as f32 / pieces);
            match walk.step(at, next, on) {
                Step::Moved { position, location } => (at, on) = (position, location),
                Step::Blocked | Step::Unknown => {
                    return Err(view.world(before_wall(&view, start, at, next, on)));
                }
            }
        }
        let ground = walk.ground(end, at.y, on);
        Ok(ground.map_or(at.y, |(height, _)| height))
    }

    /// The place `distance` units from `at` in the direction `angle`, or the one
    /// before the first wall on the way there, on the ground ([`Ground::way`]).
    pub(crate) fn beside(
        &self,
        at: Position,
        angle: f32,
        distance: f32,
    ) -> Result<Position, Position> {
        let here = in_world(at);
        let there = Point {
            x: here.x + distance * angle.cos(),
            y: here.y,
            z: here.z + distance * angle.sin(),
        };
        let way = self.way(at, there);
        way.map(|y| placed(Point { y, ..there }, at))
            .map_err(|stop| placed(stop, at))
    }

    /// `at` on the ground nearest to its height, be it the land or an object:
    /// there the original puts whoever comes into the world [F OpenVSRO,
    /// e404152d5]. Where no ground is known, it stays as high as it is.
    pub(crate) fn nearest(&self, at: Position) -> Position {
        if !self.knows(at.region) {
            return at;
        }
        let view = View::from(self, at.region);
        let heights = view.heights(view.point(in_world(at)).xz());
        let off = |height: &f32| (height - at.y).abs();
        let nearest = heights.min_by(|a, b| off(a).total_cmp(&off(b)));
        Position {
            y: nearest.unwrap_or(at.y),
            ..at
        }
    }

    /// Where who is `at` a place on its `walk` stands on the ground, for a frame:
    /// all 3,596 monsters that the vSRO server showed on a way stood on it
    /// [V capture, peer vSRO].
    ///
    /// On a walk, a position has the height of the straight line between its
    /// ends, though a hill may be in between. The ground there is looked up only
    /// here, as few of those that walk are told of at any one step.
    pub(crate) fn place(&self, walk: Option<walk::Walk>, at: Position) -> Position {
        let Some(walk) = walk else {
            return at;
        };
        let (region, from) = in_region(walk.from);
        let from = Position::at(region, from.x, from.y, from.z).in_layer(at.layer);
        let height = self.way(from, in_world(at));
        Position {
            y: height.unwrap_or_else(|stop| stop.y),
            ..at
        }
    }

    /// Where the object `name` of the map stands. The server puts there what the map leaves out,
    /// such as the gate of a fortress.
    pub(crate) fn named(&self, name: &str) -> Option<Position> {
        Some(self.named.get(name)?.at)
    }

    /// Nobody in `layer` comes onto the object `name` from beside it any more, or everybody does
    /// again. Who is on it may leave it either way [F OpenVSRO, e404152d5].
    pub(crate) fn shut(&mut self, layer: Layer, name: &str, is_shut: bool) {
        let piece = self.named.get(name).and_then(|named| named.piece);
        if let Some(Piece { object, zone }) = piece {
            let shut = self.shut.entry((layer, object)).or_default();
            *shut &= !(1 << zone);
            *shut |= u64::from(is_shut) << zone;
        }
    }

    /// The copy `layer` of a world is gone: in the next one nothing is shut at first.
    pub(crate) fn close(&mut self, layer: Layer) {
        self.shut.retain(|(shut_in, _), _| *shut_in != layer);
    }

    /// The place on the outline of the object `name` that is nearest to `from`, but two
    /// [`GAP`]s before it: a way there ends one before the wall, so it is free though the
    /// object is shut. Without a mesh it is where the object stands.
    pub(crate) fn beside_named(&self, name: &str, from: Position) -> Option<Position> {
        let named = self.named.get(name)?;
        let view = View::from(self, from.region);
        let here = view.point(in_world(from));
        let piece = named.piece;
        let object = piece.and_then(|piece| Some((view.object(piece.object)?, piece.zone)));
        let outline = object.into_iter().flat_map(|((transform, meshes), zone)| {
            let edges = meshes.flat_map(move |mesh| {
                let edges = mesh.outline_edges.iter().chain(&mesh.inline_edges);
                let around =
                    edges.filter(move |edge| mesh.ways_in(edge).any(|(into, _)| into == zone));
                around.map(move |edge| (mesh, edge))
            });
            edges.map(move |(mesh, edge)| {
                let corner = |vertex: u16| mesh.vertices[usize::from(vertex)].position;
                [edge.src_vertex, edge.dst_vertex].map(|at| transform.transform_point3(corner(at)))
            })
        });
        let nearest = outline.map(|[a, b]| {
            let (along, to) = ((b - a).xz(), (here - a).xz());
            let share = to.dot(along) / along.length_squared();
            a.lerp(b, share.clamp(0.0, 1.0))
        });
        let off = |at: &Vec3| at.xz().distance_squared(here.xz());
        let Some(nearest) = nearest.min_by(|a, b| off(a).total_cmp(&off(b))) else {
            return Some(named.at);
        };
        let back = (here - nearest).xz().normalize_or_zero() * (2.0 * GAP);
        let before = nearest + Vec3::new(back.x, 0.0, back.y);
        Some(placed(view.world(before), from))
    }

    /// The zone that the step from `from` to `to` on `walk` leads into, or
    /// across: one may be narrower than a step. Who walks about in one, or out
    /// of it, enters none.
    pub(crate) fn entered(&self, walk: walk::Walk, from: Position, to: Position) -> Option<&str> {
        let [start, end] = [from, to].map(in_world);
        let middle = Point {
            x: (start.x + end.x) / 2.0,
            y: (start.y + end.y) / 2.0,
            z: (start.z + end.z) / 2.0,
        };
        let zone = self.zone(walk, to);
        let zone = zone.or_else(|| self.zone(walk, placed(middle, to)))?;
        (self.zone(walk, from) != Some(zone)).then_some(zone)
    }

    /// The zone at `at`, a place on `walk`.
    fn zone(&self, walk: walk::Walk, at: Position) -> Option<&str> {
        let zones = self.zones.get(&at.region)?;
        let point = View::from(self, at.region).point(in_world(at)).xz();
        let here = zones
            .iter()
            .filter_map(|zone| Some((zone, zone.height(point)?)));
        let mut here = here.peekable();
        here.peek()?;
        let ground = self.place(Some(walk), at).y;
        let zone = here.find(|(_, height)| (height - ground).abs() < 1.0);
        zone.map(|(zone, _)| zone.name.as_str())
    }

    fn find_zones(&self) -> BTreeMap<u16, Vec<Zone>> {
        let regions = self.regions.iter().enumerate();
        let on_land = regions.flat_map(|(id, region)| {
            let objects = region.iter().flat_map(|region| &region.objects);
            objects.map(move |object| (id as u16, *object))
        });
        let dungeons = self.dungeons.iter();
        let rooms = dungeons.flat_map(|(id, it)| it.rooms.clone().map(move |room| (*id, room)));
        let mut zones = BTreeMap::<u16, Vec<Zone>>::new();
        for (region, object) in on_land.chain(rooms) {
            let mesh = &self.meshes[self.objects[object as usize].mesh as usize];
            for (zone, name) in (0..=0x3F).zip(&mesh.events) {
                let view = View::from(self, region);
                let Some((transform, _)) = view.object(object) else {
                    continue;
                };
                let piece = Piece { object, zone };
                let triangles = cells_of(mesh, zone).into_iter().map(|cell| {
                    let (a, b, c) = mesh.cell_triangle(&mesh.cells[cell]);
                    [a, b, c].map(|corner| transform.transform_point3(corner))
                });
                let triangles: Vec<_> = triangles.collect();
                if !triangles.is_empty() {
                    zones.entry(region).or_default().push(Zone {
                        name: name.clone(),
                        piece,
                        triangles,
                    });
                }
            }
        }
        zones
    }
}

impl Zone {
    /// How high it is at `at`, if it reaches there.
    fn height(&self, at: Vec2) -> Option<f32> {
        self.triangles.iter().find_map(|[a, b, c]| {
            let above = Vec3::new(at.x, a.y.max(b.y).max(c.y) + 1.0, at.y);
            let down = ray_triangle_intersection(above, Vec3::NEG_Y, *a, *b, *c)?;
            Some(above.y - down)
        })
    }
}

impl Region {
    fn of(nvm: &JMXVNVM) -> Region {
        let middle = |at: usize, side: f32| (at as f32 + 0.5) * side;
        let mut ice = [f32::NEG_INFINITY; PLANES * PLANES];
        for (plane, ice) in ice.iter_mut().enumerate() {
            let (x, z) = (plane % PLANES, plane / PLANES);
            if nvm.is_ice_at(middle(x, PLANE), middle(z, PLANE)) {
                *ice = nvm.plane_height_map.0[plane];
            }
        }
        let mut closed = [0; TILES];
        for (z, row) in closed.iter_mut().enumerate() {
            for x in 0..TILES {
                let (at_x, at_z) = (middle(x, TILE), middle(z, TILE));
                let open = nvm.is_walkable_at(Vec2::new(at_x, at_z)) || nvm.is_ice_at(at_x, at_z);
                *row |= u128::from(!open) << x;
            }
        }
        let edges = &nvm.global_edge_list.0;
        let global = edges.iter().map(|edge| (&edge.flag, edge.line));
        let edges = &nvm.internal_edge_list.0;
        let internal = edges.iter().map(|edge| (&edge.flag, edge.line));
        let blocked = global.chain(internal).filter(|(flag, _)| flag.is_blocked());
        Region {
            heights: nvm.height_map.clone(),
            ice: ice.iter().any(|height| height.is_finite()).then_some(ice),
            closed,
            walls: Walls::new(blocked.map(|(_, line)| line).collect()),
            objects: Vec::new(),
        }
    }
}

impl Walls {
    fn new(lines: Vec<(Vec2, Vec2)>) -> Walls {
        let boxes = lines.iter().map(|(a, b)| (a.min(*b), a.max(*b)));
        let near = XzBuckets::build(&boxes.collect::<Vec<_>>(), 4.0 * TILE, 64);
        Walls { lines, near }
    }
}

/// The circle around a thing of a dungeon that nobody walks into, if it has
/// one. The place of the thing counts from the dungeon's middle, not from that
/// of the room that lists it.
fn circle(thing: &DofBlockObject) -> Option<Circle> {
    let radius = thing.collision_radius()?;
    let Vec3 { x, y, z } = thing.position;
    let center = Vec2::new(-x, z);
    Some(Circle { center, y, radius })
}

impl Object {
    /// The object that stands turned by `yaw` at the place `at` in `region`.
    fn new(region: u16, at: Vec3, yaw: f32, mesh: u32, meshes: &[BmsNavMesh]) -> Object {
        let transform = Affine3A::from_scale_rotation_translation(
            Vec3::new(-1.0, 1.0, 1.0),
            Quat::from_rotation_y(yaw),
            Vec3::new(-at.x, at.y, at.z),
        );
        let (lo, hi) = meshes[mesh as usize].bounds;
        let corners = [lo.x, hi.x].into_iter().flat_map(|x| {
            let ys = [lo.y, hi.y].into_iter();
            ys.flat_map(move |y| [lo.z, hi.z].map(|z| Vec3::new(x, y, z)))
        });
        let corners = corners.map(|corner| transform.transform_point3(corner).xz());
        let (min, max) = corners.fold((Vec2::MAX, Vec2::MIN), |(min, max), corner| {
            (min.min(corner), max.max(corner))
        });
        Object {
            region,
            transform,
            footprint: (min, max),
            mesh,
        }
    }
}

/// Where a way from `start` stops that a wall crosses between `at` and `next`.
fn before_wall(view: &View, start: Vec3, at: Vec3, next: Vec2, on: Location<u32>) -> Vec3 {
    let walk = Walk(view);
    let way = next - at.xz();
    let (mut free, mut shut) = (0.0, way.length());
    let along = |to: f32| at.xz() + way.normalize_or_zero() * to;
    let step = |from: Vec3, to: Vec2, on| match walk.step(from, to, on) {
        Step::Moved { position, location } => Some((position, location)),
        Step::Blocked | Step::Unknown => None,
    };
    while shut - free > GAP / 4.0 {
        let half = (free + shut) / 2.0;
        if step(at, along(half), on).is_some() {
            free = half;
        } else {
            shut = half;
        }
    }
    // A way that meets the wall at a flat angle is closer to it there than world
    // coordinates are exact. So it is the place they give that has to be on this
    // side, and it is farther back if need be, even before `at`.
    let behind = at.xz().distance(start.xz());
    let gaps = std::iter::successors(Some(GAP), |gap| Some(gap * 2.0));
    let mut places = gaps.map(|gap| free - gap).take_while(|to| -to < behind);
    let stop = places.find_map(|to| {
        let (place, on) = step(at, view.told(along(to)), on)?;
        step(place, along(shut), on).is_none().then_some(place)
    });
    stop.unwrap_or(start)
}

/// The cells one comes into the zone number `zone` of `mesh` on. A cell names its
/// zone in the low six bits of a byte, and 0x40 says that stepping on it leads
/// in. An edge between two cells with such a byte leads into the one with the
/// higher number [F OpenVSRO, e404152d5].
fn cells_of(mesh: &BmsNavMesh, zone: u8) -> BTreeSet<usize> {
    let leads_in = |byte: Option<u8>| zone_into(byte) == Some(zone);
    let cells = mesh.cells.iter().enumerate();
    let cells = cells.filter(|(_, cell)| leads_in(cell.event_zone));
    let edges = mesh.inline_edges.iter();
    let edges = edges.filter(|edge| leads_in(edge.event_zone));
    let behind = edges.map(|edge| usize::from(edge.src_cell.max(edge.dst_cell)));
    cells.map(|(cell, _)| cell).chain(behind).collect()
}

/// The mesh that says where the object in the file `path` can be walked, if it
/// has one. A compound has that of another object, whose file it names: all 50 of
/// the map that name one do [V PK2].
fn mesh_of(archive: &Archive, path: &Path) -> Option<BmsNavMesh> {
    let bytes = archive.read_file_bytes(path)?;
    if path.extension().is_some_and(|end| end == "cpd") {
        return mesh_of(archive, &cpd::parse(&bytes).ok()?.collision_mesh);
    }
    let mesh = parse_bsr(&bytes).ok()?.collision_mesh.mesh_file;
    parse_bms(&archive.read_file_bytes(&mesh)?).ok()?.navmesh
}

/// The ground as `sro_nav` walks on it: from the corner of a region, and x runs
/// against the world's. World coordinates themselves are too coarse for it, an
/// `f32` near 490,000 has steps of 0.03.
struct View<'a> {
    ground: &'a Ground,
    /// The [`walk::corner`] of the region it is seen from.
    home: (i32, i32),
    /// The dungeon it is seen from.
    dungeon: Option<&'a Dungeon>,
    /// Whose doors are shut.
    layer: Layer,
}

impl View<'_> {
    fn from(ground: &Ground, region: u16) -> View<'_> {
        View {
            ground,
            home: walk::corner(region),
            dungeon: ground.dungeons.get(&region),
            layer: Layer::SHARED,
        }
    }

    fn point(&self, world: Point) -> Vec3 {
        let (x, z) = (self.home.0 as f32, self.home.1 as f32);
        Vec3::new(
            x * REGION_SIZE - world.x,
            world.y,
            world.z - z * REGION_SIZE,
        )
    }

    fn world(&self, point: Vec3) -> Point {
        let (x, z) = (self.home.0 as f32, self.home.1 as f32);
        Point {
            x: x * REGION_SIZE - point.x,
            y: point.y,
            z: z * REGION_SIZE + point.z,
        }
    }

    /// `at` as exact as world coordinates give it.
    fn told(&self, at: Vec2) -> Vec2 {
        let at = Vec3::new(at.x, 0.0, at.y);
        self.point(self.world(at)).xz()
    }

    fn corner(&self, region: u16) -> Vec3 {
        let (x, z) = walk::corner(region);
        let (x, z) = (x - self.home.0, z - self.home.1);
        Vec3::new(-x as f32, 0.0, z as f32) * REGION_SIZE
    }

    /// The region `x` and `z` regions away from home.
    fn region(&self, x: i32, z: i32) -> Option<(Vec3, &Region)> {
        let (x, z) = (self.home.0 + x, self.home.1 + z);
        let z = u8::try_from(z).ok().filter(|_| z < walk::LAND)?;
        let id = region_id(u8::try_from(x).ok()?, z);
        Some((self.corner(id), self.ground.region(id)?))
    }

    /// Every height to stand at above or below `at`: on the objects there and on
    /// the land.
    fn heights(&self, at: Vec2) -> impl Iterator<Item = f32> + '_ {
        let objects = self
            .objects(at, at)
            .filter_map(|object| self.object(object));
        let on_objects = objects.flat_map(move |(transform, meshes)| {
            let at = transform
                .inverse()
                .transform_point3(Vec3::new(at.x, 0.0, at.y));
            meshes.flat_map(move |mesh| {
                let above = at.with_y(mesh.bounds.1.y + 1.0);
                mesh.cells_under(at.xz()).filter_map(move |cell| {
                    let (a, b, c) = mesh.cell_triangle(cell);
                    let down = ray_triangle_intersection(above, Vec3::NEG_Y, a, b, c)?;
                    Some(transform.transform_point3(above + Vec3::NEG_Y * down).y)
                })
            })
        });
        on_objects.chain(Walk(self).surface_height(at))
    }
}

impl NavMeshes for View<'_> {
    type Region = Region;
    type Object = u32;

    fn regions(&self, min: Vec2, max: Vec2) -> impl Iterator<Item = (Vec3, &Region)> {
        let sectors = |from: f32, to: f32| {
            let sector = |v: f32| (v / REGION_SIZE).floor() as i32;
            sector(from)..=sector(to)
        };
        let (rows, columns) = (sectors(min.y, max.y), sectors(-max.x, -min.x));
        rows.flat_map(move |z| columns.clone().filter_map(move |x| self.region(x, z)))
    }

    fn height(region: &Region, local: Vec2) -> f32 {
        let land = region.heights.height_at(local.x, local.y);
        let plane = |v: f32| ((v / PLANE) as usize).min(PLANES - 1);
        let ice = region.ice.as_ref();
        ice.map_or(land, |ice| {
            land.max(ice[plane(local.y) * PLANES + plane(local.x)])
        })
    }

    fn is_open(region: &Region, local: Vec2) -> bool {
        let tile = |v: f32| ((v / TILE) as usize).min(TILES - 1);
        region.closed[tile(local.y)] >> tile(local.x) & 1 == 0
    }

    fn walls(region: &Region, min: Vec2, max: Vec2) -> impl Iterator<Item = (Vec2, Vec2)> {
        let near = region.walls.near.overlapping(min, max);
        near.map(|wall| region.walls.lines[wall as usize])
    }

    fn objects(&self, min: Vec2, max: Vec2) -> impl Iterator<Item = u32> {
        let on_land = self
            .regions(min, max)
            .flat_map(|(_, region)| &region.objects);
        let rooms = self.dungeon.iter().flat_map(|it| it.rooms.clone());
        on_land.copied().chain(rooms).filter(move |at| {
            let object = &self.ground.objects[*at as usize];
            let corner = self.corner(object.region).xz();
            let (lo, hi) = (corner + object.footprint.0, corner + object.footprint.1);
            lo.cmple(max).all() && hi.cmpge(min).all()
        })
    }

    fn object(&self, object: u32) -> Option<(Affine3A, impl Iterator<Item = &BmsNavMesh>)> {
        let object = &self.ground.objects[object as usize];
        let mut transform = object.transform;
        transform.translation += Vec3A::from(self.corner(object.region));
        let mesh = &self.ground.meshes[object.mesh as usize];
        Some((transform, std::iter::once(mesh)))
    }

    fn shut(&self, object: u32) -> u64 {
        let shut = self.ground.shut.get(&(self.layer, object));
        shut.copied().unwrap_or(0)
    }

    fn circles(&self) -> impl Iterator<Item = Circle> {
        self.dungeon.iter().flat_map(|it| &it.circles).copied()
    }
}

/// `point` as a position that is otherwise like `like`.
fn placed(point: Point, like: Position) -> Position {
    let (region, local) = in_region(point);
    Position {
        region,
        x: local.x,
        y: local.y,
        z: local.z,
        ..like
    }
}

/// The place that the zone `name` of a floor is. Behind the place's own name it has how that is
/// turned: `structure_pos_ht_gate_01_r90` [V PK2].
fn place_in_floor(name: &str) -> String {
    let name = name.to_ascii_lowercase();
    let turned = name.trim_end_matches(|c: char| c.is_ascii_digit());
    turned.strip_suffix("_r").unwrap_or(&name).to_owned()
}

/// The place of `object`. What stands there faces as the object does, but the map counts a turn
/// from another side than a character's heading: a quarter further [F OpenVSRO, e404152d5].
fn place_of(object: &NamedObject) -> Position {
    let [x, y, z] = object.position;
    let turns = (object.yaw - FRAC_PI_2) / TAU;
    Position::at(object.region, x, y, z).facing((turns * 65_536.0) as i32 as u16)
}

#[cfg(test)]
impl Ground {
    /// `region` alone, flat at `height`, with `walls` in its own coordinates.
    pub(crate) fn flat(region: u16, height: f32, walls: Vec<(Vec2, Vec2)>) -> Ground {
        Ground::ridges(region, |_| height, walls)
    }

    /// `region` alone, at every x as high as `height` says of the z, with `walls`
    /// in its own coordinates.
    pub(crate) fn ridges(
        region: u16,
        height: impl Fn(f32) -> f32,
        walls: Vec<(Vec2, Vec2)>,
    ) -> Ground {
        let corners = TILES + 1;
        let heights = (0..corners * corners).map(|at| height((at / corners) as f32 * TILE));
        let heights: Vec<u8> = heights.flat_map(f32::to_le_bytes).collect();
        let mut ground = Ground::default();
        ground.regions.resize_with(1 << 15, || None);
        ground.regions[usize::from(region)] = Some(Box::new(Region {
            heights: HeightMap::from(&mut Cursor::new(&heights[..])),
            ice: None,
            closed: [0; TILES],
            walls: Walls::new(walls),
            objects: Vec::new(),
        }));
        ground
    }

    /// With a floor of 40 by 40 units around `at`, `height` high, whose outline
    /// has the flags `outline`. In a dungeon it is a room.
    pub(crate) fn with_floor(mut self, at: Position, height: f32, outline: u8) -> Ground {
        use sro_formats::bms::navmesh::{NavCell, NavEdge, NavVertex, OutlineLookupGrid, NO_CELL};
        use sro_formats::nav_mesh_edge_flag::NavMeshEdgeFlag;

        let half = 20.0;
        let vertex = |x: f32, z: f32| NavVertex {
            position: Vec3::new(x * half, 0.0, z * half),
            bisector_index: 0,
        };
        let edge = |src_vertex, dst_vertex, src_cell| NavEdge {
            src_vertex,
            dst_vertex,
            src_cell,
            dst_cell: NO_CELL,
            flag: NavMeshEdgeFlag(outline),
            event_zone: None,
        };
        let cell = |vertices| NavCell {
            vertices,
            flag: 0,
            event_zone: None,
        };
        let mesh = BmsNavMesh {
            vertices: vec![
                vertex(-1.0, -1.0),
                vertex(1.0, -1.0),
                vertex(1.0, 1.0),
                vertex(-1.0, 1.0),
            ],
            cells: vec![cell([0, 1, 2]), cell([0, 2, 3])],
            outline_edges: vec![edge(0, 1, 0), edge(1, 2, 0), edge(2, 3, 1), edge(3, 0, 1)],
            inline_edges: vec![NavEdge {
                dst_cell: 1,
                flag: NavMeshEdgeFlag(4),
                ..edge(0, 2, 0)
            }],
            events: Vec::new(),
            outline_lookup: OutlineLookupGrid {
                origin: Vec2::ZERO,
                width: 0,
                height: 0,
                cells: Vec::new(),
            },
            bounds: (Vec3::new(-half, 0.0, -half), Vec3::new(half, 0.0, half)),
            index: None,
        };
        let middle = Vec3::new(-at.x, height, at.z);
        self.objects.push(Object {
            region: at.region,
            transform: Affine3A::from_translation(middle),
            footprint: (middle.xz() - half, middle.xz() + half),
            mesh: self.meshes.len() as u32,
        });
        self.meshes.push(mesh);
        let object = self.objects.len() as u32 - 1;
        if is_dungeon(at.region) {
            let dungeon = self.dungeons.entry(at.region).or_insert(Dungeon {
                rooms: object..object,
                circles: Vec::new(),
            });
            dungeon.rooms.end = object + 1;
        } else {
            let region = self.regions[usize::from(at.region)].as_mut().unwrap();
            region.objects.push(object);
        }
        self
    }

    /// With an object `name` at `at`, which has no mesh.
    pub(crate) fn with_named(mut self, name: &str, at: Position) -> Ground {
        let named = Named { at, piece: None };
        self.named.insert(name.to_owned(), named);
        self
    }

    /// With the last floor ([`Ground::with_floor`]) as the object `name`, which stands at `at`.
    pub(crate) fn with_named_floor(mut self, name: &str, at: Position) -> Ground {
        let object = self.objects.len() as u32 - 1;
        let piece = Some(Piece { object, zone: 0 });
        self.named.insert(name.to_owned(), Named { at, piece });
        self
    }

    /// With the last floor ([`Ground::with_floor`]) as the zone `name`.
    pub(crate) fn with_zone(mut self, name: &str) -> Ground {
        let floor = self.meshes.last_mut().unwrap();
        floor.events.push(name.to_owned());
        for cell in &mut floor.cells {
            cell.event_zone = Some(0xC0);
        }
        self.zones = self.find_zones();
        self
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_4, PI};
    use std::path::PathBuf;

    use sro_formats::bms::navmesh::NavEdge;
    use sro_formats::nav_mesh_edge_flag::NavMeshEdgeFlag;

    use super::*;
    use crate::refdata::RefData;

    const REGION: u16 = 25000;

    fn at(x: f32, z: f32) -> Position {
        Position::at(REGION, x, 0.0, z)
    }

    /// A region 40 units high with a wall along x = 500, up to z = 1000.
    fn walled() -> Ground {
        let wall = (Vec2::new(500.0, 0.0), Vec2::new(500.0, 1000.0));
        Ground::flat(REGION, 40.0, vec![wall])
    }

    /// A model faces down the z axis until it is turned. A character's heading counts from the
    /// x axis.
    #[test]
    fn what_stands_at_a_named_place_faces_as_its_object_does() {
        let turned = |yaw| NamedObject {
            name: String::new(),
            region: REGION,
            key: (REGION, 1),
            position: [960.0, 0.0, 960.0],
            yaw,
        };
        for (yaw, heading) in [(0.0, 0xC000), (FRAC_PI_2, 0), (-FRAC_PI_2, 0x8000)] {
            assert_eq!(place_of(&turned(yaw)).heading, heading);
        }
    }

    /// A way ends on the ground, but one through the wall stops just before it,
    /// from either side, and also if a piece of it ends still closer, as the
    /// fifth does in the last two. Who is so close already stays there. Past the
    /// end of the wall and beside it the way is free; one of no length ends where
    /// it starts.
    #[test]
    fn a_way_stops_before_a_wall() {
        let ground = walled();
        let way = |from, to| ground.way(from, in_world(to));
        assert_eq!(way(at(400.0, 1100.0), at(600.0, 1100.0)), Ok(40.0));
        assert_eq!(way(at(400.0, 100.0), at(400.0, 900.0)), Ok(40.0));
        assert_eq!(way(at(400.0, 900.0), at(400.0, 900.0)), Ok(40.0));
        let close = at(499.9, 900.0);
        let there = Point {
            y: 40.0,
            ..in_world(close)
        };
        assert_eq!(way(close, at(600.0, 900.0)), Err(there));
        let ways = [
            (400.0, 600.0),
            (600.0, 400.0),
            (449.9, 549.6),
            (550.1, 450.4),
        ];
        for (from, to) in ways {
            let stop = way(at(from, 900.0), at(to, 900.0)).unwrap_err();
            let short = (stop.x - in_world(at(500.0, 900.0)).x).abs();
            assert!((GAP - 0.05..GAP + 0.1).contains(&short), "{stop:?}");
            assert_eq!(stop.y, 40.0);
        }
    }

    /// One along the wall that meets it at a flat angle stops on its side of it as
    /// well, though world coordinates are only exact to 0.02 there: the way across
    /// is still shut.
    #[test]
    fn a_way_along_a_wall_stops_on_its_side() {
        let ground = walled();
        for step in 2..=200 {
            let angle = FRAC_PI_2 - step as f32 * 0.001;
            let stop = ground.beside(at(499.0, 100.0), angle, 890.0).unwrap_err();
            assert!(ground.beside(stop, 0.0, 10.0).is_err(), "{stop:?}");
        }
    }

    /// A building stops who walks on the land at its outline, however far its
    /// floor is above or below: that of a town wall is the walkway on top.
    #[test]
    fn a_way_stops_before_a_building() {
        for height in [-160.0, 40.0, 240.0] {
            let land = Ground::flat(REGION, 40.0, Vec::new());
            let ground = land.with_floor(at(500.0, 900.0), height, 3);
            let through = ground.way(at(400.0, 900.0), in_world(at(600.0, 900.0)));
            let stop = through.unwrap_err();
            let short = in_world(at(480.0, 900.0)).x - stop.x;
            assert!((GAP - 0.05..GAP + 0.1).contains(&short), "{stop:?}");
            assert_eq!(stop.y, 40.0);
        }
    }

    /// The shut gate of a fortress stops who comes from beside it and lets out who
    /// stands in it, be he on its floor or on the land under it. The way up to its
    /// edge is free, as somebody has to strike it.
    #[test]
    fn a_shut_gate_keeps_people_out_and_not_in() {
        let gate = at(500.0, 900.0);
        let ground = Ground::flat(REGION, 40.0, Vec::new()).with_floor(gate, 40.0, 0);
        let mut ground = ground.with_named_floor("gate", gate);
        let (west, east) = (at(400.0, 900.0), at(600.0, 900.0));
        let is_free = |ground: &Ground, from, to| ground.way(from, in_world(to)).is_ok();
        assert!(is_free(&ground, west, east));
        ground.shut(Layer::SHARED, "gate", true);
        let stop = ground.way(west, in_world(east)).unwrap_err();
        let short = in_world(at(480.0, 900.0)).x - stop.x;
        assert!((GAP - 0.05..GAP + 0.1).contains(&short), "{stop:?}");
        for from in [gate, Position { y: 40.0, ..gate }] {
            assert!(is_free(&ground, from, west) && is_free(&ground, from, east));
        }
        let edge = ground.beside_named("gate", west).unwrap();
        let off = [480.0 - 2.0 * GAP - edge.x, 900.0 - edge.z];
        assert!(off.iter().all(|off| off.abs() < 0.05), "{edge:?}");
        assert!(is_free(&ground, west, edge));
        ground.shut(Layer::SHARED, "gate", false);
        assert!(is_free(&ground, west, east));
    }

    /// The gate may be a piece of a floor, here the half of it beyond the line from corner to
    /// corner: from the other half nobody comes into it, and who stands in it gets out.
    #[test]
    fn a_shut_piece_of_a_floor_keeps_people_out_and_not_in() {
        let floor = at(500.0, 900.0);
        let ground = Ground::flat(REGION, 40.0, Vec::new()).with_floor(floor, 40.0, 0);
        let mut ground = ground.with_named_floor("gate", floor);
        ground.meshes[0].cells[1].event_zone = Some(0xC0);
        ground.meshes[0].events.push("gate".to_owned());
        let on_floor = |x, z| Position {
            y: 40.0,
            ..at(x, z)
        };
        let (beside, inside) = (on_floor(490.0, 890.0), on_floor(510.0, 910.0));
        let is_free = |ground: &Ground, from, to| ground.way(from, in_world(to)).is_ok();
        assert!(is_free(&ground, beside, inside));
        ground.shut(Layer::SHARED, "gate", true);
        assert!(!is_free(&ground, beside, inside) && is_free(&ground, inside, beside));
        let edge = ground.beside_named("gate", beside).unwrap();
        assert!(is_free(&ground, beside, edge));
    }

    /// The gate may be no more than a line on a floor, here the one from corner to corner. In its
    /// byte 0x40 is the way to the cell with the higher number, 0x80 the way back.
    #[test]
    fn a_shut_line_on_a_floor_holds_in_the_directions_of_its_byte() {
        let floor = at(500.0, 900.0);
        let [low, high] = [(490.0, 890.0), (510.0, 910.0)].map(|(x, z)| Position {
            y: 40.0,
            ..at(x, z)
        });
        let holds = |ground: &Ground| {
            let ways = [(low, high), (high, low)];
            ways.map(|(from, to)| ground.way(from, in_world(to)).is_err())
        };
        for (byte, held) in [
            (0x40, [true, false]),
            (0x80, [false, true]),
            (0xC0, [true; 2]),
        ] {
            let ground = Ground::flat(REGION, 40.0, Vec::new()).with_floor(floor, 40.0, 0);
            let mut ground = ground.with_named_floor("gate", floor);
            ground.meshes[0].inline_edges[0].event_zone = Some(byte);
            ground.meshes[0].events.push("gate".to_owned());
            assert_eq!(holds(&ground), [false; 2]);
            ground.shut(Layer::SHARED, "gate", true);
            assert_eq!(holds(&ground), held, "{byte:#x}");
        }
    }

    /// What is shut in one copy of a world is open in the other, and in the one that opens when
    /// the first is gone.
    #[test]
    fn a_gate_is_shut_in_one_layer_alone() {
        let gate = at(500.0, 900.0);
        let ground = Ground::flat(REGION, 40.0, Vec::new()).with_floor(gate, 40.0, 0);
        let mut ground = ground.with_named_floor("gate", gate);
        let is_free = |ground: &Ground, layer| {
            let (west, east) = (at(400.0, 900.0), at(600.0, 900.0));
            ground.way(west.in_layer(layer), in_world(east)).is_ok()
        };
        let [first, second] = [1, 2].map(|copy| Layer::copy(63, copy));
        ground.shut(first, "gate", true);
        let free = [Layer::SHARED, first, second].map(|layer| is_free(&ground, layer));
        assert_eq!(free, [true, false, true]);
        ground.close(first);
        assert!(is_free(&ground, first));
    }

    #[test]
    fn a_floor_names_a_place_and_how_it_is_turned() {
        for name in ["structure_pos_ht_gate_01_r90", "STRUCTURE_POS_HT_GATE_01"] {
            assert_eq!(place_in_floor(name), "structure_pos_ht_gate_01");
        }
    }

    /// Who walks on the land goes through under a bridge and does not come out on
    /// it.
    #[test]
    fn a_way_leads_under_a_bridge() {
        let land = Ground::flat(REGION, 40.0, Vec::new());
        let ground = land.with_floor(at(500.0, 900.0), 100.0, 16);
        for x in [500.0, 600.0] {
            let end = ground.way(at(400.0, 900.0), in_world(at(x, 900.0)));
            assert_eq!(end, Ok(40.0));
        }
    }

    /// The wall of a fortress runs below the bridge to its gate. It stops who walks
    /// on the land and nobody on the bridge.
    #[test]
    fn a_wall_below_a_bridge_stops_nobody_on_it() {
        let land = Ground::flat(REGION, 40.0, Vec::new());
        let bridge = land.with_floor(at(500.0, 900.0), 60.0, 0);
        let ground = bridge.with_floor(at(520.0, 900.0), 50.0, 3);
        let on_it = |x| Position {
            y: 60.0,
            ..at(x, 900.0)
        };
        let end = ground.way(on_it(485.0), in_world(on_it(515.0)));
        assert_eq!(end, Ok(60.0));
        let end = ground.way(at(530.0, 950.0), in_world(at(530.0, 900.0)));
        assert!(end.is_err());
    }

    /// A barricade may begin a hair before the stairs to it end. When it is shut, nobody gets
    /// through from there either.
    #[test]
    fn a_shut_gate_holds_who_comes_up_the_stairs() {
        let on_floor = |x| Position {
            y: 40.0,
            ..at(x, 900.0)
        };
        let (stairs, gate) = (on_floor(460.0), on_floor(499.0));
        let land = Ground::flat(REGION, 40.0, Vec::new());
        let ground = land.with_floor(stairs, 40.0, 0).with_floor(gate, 40.0, 0);
        let mut ground = ground.with_named_floor("gate", gate);
        let is_free = |ground: &Ground, from, to| ground.way(from, in_world(to)).is_ok();
        let beyond = at(600.0, 900.0);
        assert!(is_free(&ground, stairs, beyond));
        ground.shut("gate", true);
        assert!(!is_free(&ground, stairs, beyond));
        assert!(is_free(&ground, gate, stairs) && is_free(&ground, gate, beyond));
    }

    /// The world ends where no region is known, but where there never was one,
    /// as without the user's archive, every way is free and flat.
    #[test]
    fn a_way_ends_with_the_ground() {
        let west = |x| Position {
            region: REGION - 1,
            ..at(x, 100.0)
        };
        let ground = walled();
        let stop = ground.way(at(9.0, 100.0), in_world(west(1900.0)));
        assert_eq!(in_region(stop.unwrap_err()).0, REGION);
        assert_eq!(ground.way(west(1900.0), in_world(west(1800.0))), Ok(0.0));
        let none = Ground::default();
        let through = none.way(at(400.0, 900.0), in_world(at(600.0, 900.0)));
        assert_eq!(through, Ok(0.0));
    }

    fn inside(x: f32, z: f32) -> Position {
        Position {
            region: 0x8001,
            ..at(x, z)
        }
    }

    /// Two rooms of a dungeon with a door between them, all along x = 20.
    fn rooms() -> Ground {
        let first = Ground::default().with_floor(inside(0.0, 0.0), 40.0, 8);
        first.with_floor(inside(40.0, 0.0), 42.0, 8)
    }

    /// In a dungeon a way leads from room to room and stops where there is none.
    /// Who is in no room goes nowhere.
    #[test]
    fn a_way_in_a_dungeon_stays_in_its_rooms() {
        let ground = rooms();
        let [first, second] = [0.0, 40.0].map(|x| ground.nearest(inside(x, 0.0)));
        assert_eq!((first.y, second.y), (40.0, 42.0));
        assert_eq!(ground.way(first, in_world(second)), Ok(42.0));
        assert_eq!(ground.way(second, in_world(first)), Ok(40.0));
        let stop = ground.way(first, in_world(inside(100.0, 0.0)));
        let short = in_world(inside(60.0, 0.0)).x - stop.unwrap_err().x;
        assert!((GAP - 0.05..GAP + 0.1).contains(&short), "{short}");
        let outside = inside(0.0, 100.0);
        let stop = ground.way(outside, in_world(first));
        assert_eq!(stop, Err(in_world(outside)));
    }

    /// A thing that blocks stops who would walk through it.
    #[test]
    fn a_way_in_a_dungeon_stops_before_a_stone() {
        let mut ground = rooms();
        let dungeon = ground.dungeons.get_mut(&0x8001).unwrap();
        dungeon.circles.extend(circle(&DofBlockObject {
            name: String::new(),
            path: String::new(),
            position: Vec3::new(40.0, 42.0, 0.0),
            rotation: Vec3::ZERO,
            scale: Vec3::ONE,
            flag: DofBlockObject::FLAG_COLLISION,
            light: 0,
            radius_sqrt: 100.0,
            water_color: None,
        }));
        let first = ground.nearest(inside(0.0, 0.0));
        let stop = ground.way(first, in_world(inside(55.0, 0.0)));
        let short = in_world(inside(30.0, 0.0)).x - stop.unwrap_err().x;
        assert!((GAP - 0.05..GAP + 0.1).contains(&short), "{short}");
    }

    fn walk(from: Position, to: Position) -> walk::Walk {
        let goal = in_world(to);
        walk::Walk {
            from: in_world(from),
            to: goal,
            goal,
            speed: 50.0,
            steps: 0,
            onward: false,
        }
    }

    /// The zones that who walks from `from` to `to` enters.
    fn zones(ground: &Ground, from: Position, to: Position) -> Vec<&str> {
        let mut at = ground.nearest(from);
        let mut walk = Some(walk(at, to));
        let steps = std::iter::from_fn(|| {
            let (way, before) = (walk?, at);
            walk::advance(&mut walk, &mut at);
            Some(ground.entered(way, before, at))
        });
        steps.flatten().collect()
    }

    /// Who walks into a zone enters it once, on the land and in a dungeon. Who
    /// walks out of it or through below it does not.
    #[test]
    fn a_zone_is_entered_once() {
        let zone = |height, outline| {
            let land = Ground::flat(REGION, 40.0, Vec::new());
            let floor = land.with_floor(at(500.0, 900.0), height, outline);
            floor.with_zone("gate")
        };
        let [west, within, east] = [400.0, 500.0, 600.0].map(|x| at(x, 900.0));
        let gate = zone(40.0, 8);
        assert_eq!(zones(&gate, west, east), ["gate"]);
        assert_eq!(zones(&gate, west, within), ["gate"]);
        assert!(zones(&gate, within, east).is_empty());
        assert!(zones(&zone(100.0, 16), west, east).is_empty());

        let gate = rooms().with_zone("gate");
        let [first, second] = [0.0, 40.0].map(|x| inside(x, 0.0));
        assert_eq!(zones(&gate, first, second), ["gate"]);
        assert!(zones(&gate, second, first).is_empty());
    }

    #[test]
    fn a_step_across_a_narrow_zone_enters_it() {
        let land = Ground::flat(REGION, 40.0, Vec::new());
        let gate = land.with_floor(at(500.0, 900.0), 40.0, 8);
        let gate = gate.with_zone("gate");
        let [west, east] = [470.0, 530.0].map(|x| gate.nearest(at(x, 900.0)));
        let entered = gate.entered(walk(west, east), west, east);
        assert_eq!(entered, Some("gate"));
    }

    /// An edge with the byte 0x41 leads into zone 1, on the cell with the higher
    /// number. One with 0x82 only leads out of zone 2.
    #[test]
    fn an_edge_leads_into_the_higher_cell() {
        let diagonal = |event_zone| NavEdge {
            src_vertex: 0,
            dst_vertex: 2,
            src_cell: 1,
            dst_cell: 0,
            flag: NavMeshEdgeFlag(4),
            event_zone: Some(event_zone),
        };
        let mut mesh = rooms().meshes.remove(0);
        mesh.inline_edges = vec![diagonal(0x41), diagonal(0x82)];
        let cells = [0, 1, 2].map(|zone| cells_of(&mesh, zone));
        assert_eq!(cells, [vec![], vec![1], vec![]].map(BTreeSet::from_iter));
    }

    /// The folders of the user's textdata and of its `Data.pk2`.
    fn user_data() -> [PathBuf; 2] {
        let folders = ["OPENROAD_TEXTDATA_DIR", "SRO_PK2_PATH"];
        folders.map(|name| std::env::var(name).unwrap().into())
    }

    /// Of the teleport points of the user's data 68 are gates with a link that
    /// leads on, one from each, and one can walk into the zone of each.
    #[test]
    #[ignore = "needs OPENROAD_TEXTDATA_DIR, SRO_PK2_PATH, the folder of the user's Data.pk2, and its key"]
    fn every_gate_can_be_walked_into() {
        let [textdata, folder] = user_data();
        let refdata = RefData::load(&textdata).unwrap();
        let ground = Ground::read(&folder, &refdata.regions).unwrap();
        let table = refdata.teleports();
        let mut gates = BTreeSet::new();
        for (region, zone) in &ground.zones {
            for Zone {
                name, triangles, ..
            } in zone
            {
                let mut points = table.info.iter();
                let point = points.find(|(_, point)| point.codename.eq_ignore_ascii_case(name));
                let links = point.and_then(|(id, _)| table.links.get(id));
                let Some(links) = links else { continue };
                assert_eq!(links.len(), 1, "{name}");
                let corners = triangles.concat();
                let middle = corners.iter().sum::<Vec3>() / corners.len() as f32;
                let (region, middle) = in_region(View::from(&ground, *region).world(middle));
                let middle = Position::at(region, middle.x, middle.y, middle.z);
                let ways_in = (0..8).filter(|eighth| {
                    let away = ground.beside(middle, *eighth as f32 * FRAC_PI_4, 40.0);
                    zones(&ground, away.unwrap_or_else(|stop| stop), middle) == [name]
                });
                assert!(ways_in.count() > 0, "{name}");
                gates.insert(name);
            }
        }
        assert_eq!(gates.len(), 68);
    }

    /// Every place of a fortress that the map names is on its land and has a mesh, the heart and
    /// the gates of Hotan too, which are pieces of its floor.
    #[test]
    #[ignore = "needs OPENROAD_TEXTDATA_DIR, SRO_PK2_PATH, the folder of the user's Data.pk2, and its key"]
    fn the_places_of_the_fortresses_are_on_their_land() {
        let [textdata, folder] = user_data();
        let refdata = RefData::load(&textdata).unwrap();
        let ground = Ground::read(&folder, &refdata.regions).unwrap();
        let places = refdata.siege_places.iter();
        let named = places.filter_map(|place| Some((place, ground.named.get(&place.name)?)));
        let named: Vec<_> = named.collect();
        for (place, Named { at, piece }) in &named {
            let fortress = refdata.fortress_at(at.region);
            assert_eq!(fortress, Some(place.fortress_id), "{}", place.name);
            assert!(piece.is_some(), "{}", place.name);
        }
        assert_eq!(named.len(), 146);
    }

    /// One comes up to each gate of a fortress from two opposite sides, over the bridges of Hotan
    /// too.
    #[test]
    #[ignore = "needs OPENROAD_TEXTDATA_DIR, SRO_PK2_PATH, the folder of the user's Data.pk2, and its key"]
    fn every_gate_of_a_fortress_can_be_reached() {
        let [textdata, folder] = user_data();
        let refdata = RefData::load(&textdata).unwrap();
        let mut ground = Ground::read(&folder, &refdata.regions).unwrap();
        let names = refdata.siege_places.iter().map(|place| &place.name);
        let mut one_sided = Vec::new();
        for name in names.filter(|name| name.to_ascii_lowercase().contains("_gate_")) {
            let gate = ground.named(name).unwrap();
            ground.shut(Layer::SHARED, name, true);
            let comes_up = |eighth: &i32| {
                let Ok(away) = ground.beside(gate, *eighth as f32 * FRAC_PI_4, 150.0) else {
                    return false;
                };
                let end = ground.way(away, in_world(gate));
                end.is_err_and(|stop| walk::span(stop, in_world(gate)) < 30.0)
            };
            let sides: Vec<i32> = (0..8).filter(comes_up).collect();
            if !sides.iter().any(|side| sides.contains(&(side + 4))) {
                one_sided.push((name, sides));
            }
        }
        assert!(one_sided.is_empty(), "{one_sided:?}");
    }

    /// Nobody comes into a place of a fortress that is shut, over the land or over a floor.
    #[test]
    #[ignore = "needs OPENROAD_TEXTDATA_DIR, SRO_PK2_PATH, the folder of the user's Data.pk2, and its key"]
    fn a_shut_place_of_a_fortress_holds_on_every_side() {
        let [textdata, folder] = user_data();
        let refdata = RefData::load(&textdata).unwrap();
        let mut ground = Ground::read(&folder, &refdata.regions).unwrap();
        let mut open = BTreeSet::new();
        for name in refdata.siege_places.iter().map(|place| &place.name) {
            let Some(place) = ground.named(name) else {
                continue;
            };
            ground.shut(Layer::SHARED, name, true);
            let middle = in_world(place);
            for eighth in 0..8 {
                let way = 250.0 * Vec2::from_angle(eighth as f32 * FRAC_PI_4);
                let away = Point {
                    x: middle.x + way.x,
                    z: middle.z + way.y,
                    ..middle
                };
                let end = ground.way(ground.nearest(placed(away, place)), middle);
                if end.is_ok_and(|height| (height - middle.y).abs() < 20.0) {
                    open.insert(name);
                }
            }
        }
        assert!(open.is_empty(), "{open:?}");
    }

    /// The map has a place for 33 doors of the Forgotten World. One walks through each, and not
    /// while it is shut.
    #[test]
    #[ignore = "needs OPENROAD_TEXTDATA_DIR, SRO_PK2_PATH, the folder of the user's Data.pk2, and its key"]
    fn every_door_holds_while_it_is_shut() {
        let [textdata, folder] = user_data();
        let refdata = RefData::load(&textdata).unwrap();
        let mut ground = Ground::read(&folder, &refdata.regions).unwrap();
        let doors = refdata.doors.iter();
        let doors = doors.filter_map(|(_, name)| Some((name, ground.named(name)?)));
        let doors: Vec<_> = doors.collect();
        assert_eq!(doors.len(), 33);
        for (name, door) in doors {
            // From its middle to its edge it is up to 178 units in the village, 18 in the wreck.
            let far = if name.contains("TOGUI") { 200.0 } else { 40.0 };
            let ways_through = |ground: &Ground| {
                let sides = (0..16).map(|side| side as f32 * FRAC_PI_4 / 2.0);
                let free = sides.filter(|side| {
                    let ends = [*side, side + PI].map(|angle| ground.beside(door, angle, far));
                    let [Ok(from), Ok(to)] = ends else {
                        return false;
                    };
                    ground.way(from, in_world(to)).is_ok()
                });
                free.count()
            };
            assert!(ways_through(&ground) > 0, "{name}");
            ground.shut(Layer::SHARED, name, true);
            assert_eq!(ways_through(&ground), 0, "{name}");
        }
    }

    /// The dungeons of the user's data.
    pub(super) fn dungeons() -> (RefData, Ground) {
        let [textdata, folder] = user_data();
        let mut refdata = RefData::load(&textdata).unwrap();
        refdata.regions.retain(|region| is_dungeon(*region));
        let ground = Ground::read(&folder, &refdata.regions).unwrap();
        (refdata, ground)
    }

    /// Every dungeon of `refregion.txt` is there, and its monsters come up in its
    /// rooms: of 1,785 nests, 1,752 are within a unit of a floor.
    #[test]
    #[ignore = "needs OPENROAD_TEXTDATA_DIR, SRO_PK2_PATH, the folder of the user's Data.pk2, and its key"]
    fn the_nests_of_the_dungeons_are_in_their_rooms() {
        let (refdata, ground) = dungeons();
        assert_eq!(ground.size().0, refdata.regions.len());
        let nests = refdata.nests.iter().map(|nest| nest.position);
        for nest in nests.filter(|nest| is_dungeon(nest.region)) {
            let up = ground.nearest(nest);
            let on_a_floor = ground.way(up, in_world(up)).is_ok();
            assert!(
                on_a_floor && (up.y - nest.y).abs() < 20.0,
                "{nest:?} {up:?}"
            );
        }
    }

    /// Where characters and Mangnyangs of the vSRO server stood on the stairs
    /// and squares of Jangan [V capture, peer vSRO], 7 to 34 units above the
    /// land.
    #[test]
    #[ignore = "needs SRO_PK2_PATH, the folder of the user's Data.pk2, and its key"]
    fn jangan_has_its_stairs_and_squares() {
        let folder = std::env::var("SRO_PK2_PATH").unwrap();
        let ground = Ground::read(Path::new(&folder), &[REGION - 1, REGION]).unwrap();
        for (region, x, y, z) in [
            (25000, 1235.05, -23.490, 1363.43),
            (25000, 1228.66, -25.763, 1361.58),
            (25000, 1055.53, -32.609, 1023.96),
            (25000, 990.20, -32.609, 757.18),
            (25000, 915.22, 1.409, 317.78),
            (24999, 1782.32, -0.292, 1403.23),
        ] {
            let there = Position {
                region,
                y,
                ..at(x, z)
            };
            let height = ground.way(there, in_world(there));
            let is_there = height.is_ok_and(|height| (height - y).abs() < 0.05);
            assert!(is_there, "{there:?} {height:?}");
        }
        // The gate, 0.6 above the land, where `teleportdata.txt` says 0.
        let gate = ground.nearest(at(969.0, 1369.0)).y;
        assert!((gate + 32.609).abs() < 0.05, "{gate}");
    }

    /// Where characters of the vSRO server stopped that were sent through the
    /// walls of Jangan's south gate [V capture, peer vSRO].
    #[test]
    #[ignore = "needs SRO_PK2_PATH, the folder of the user's Data.pk2, and its key"]
    fn the_south_gate_of_jangan_stops_who_walks_against_it() {
        let folder = std::env::var("SRO_PK2_PATH").unwrap();
        let region = REGION - 256;
        let ground = Ground::read(Path::new(&folder), &[region]).unwrap();
        let there = |(x, z)| Position { region, ..at(x, z) };
        for (from, to, halt) in [
            ((1273.5, 1686.9), (1280.0, 1622.0), (1274.21, 1679.86)),
            ((1271.0, 1686.9), (1389.0, 1680.0), (1301.48, 1685.18)),
            ((1301.4, 1684.6), (1260.0, 1737.0), (1299.64, 1686.99)),
            ((1273.0, 1620.1), (1236.0, 1708.0), (1271.85, 1623.0)),
        ] {
            let stop = ground.way(there(from), in_world(there(to))).unwrap_err();
            let off = walk::span(stop, in_world(there(halt)));
            assert!(off < 0.5, "{from:?} {stop:?}");
        }
    }
}
