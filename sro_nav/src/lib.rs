//! Walking on the game's nav meshes, shared by client and server: which
//! surface a mover is on, what stops a step and how high it stands.

use glam::{Affine3A, Vec2, Vec3, Vec3Swizzles};
use sro_formats::bms::navmesh::{BmsNavMesh, NavCell, NavEdge};
use sro_formats::nvm::REGION_SIZE;

mod circle;
pub mod edges;
mod path;

pub use circle::Circle;
use edges::{classify_crossing, edge_param, segments_intersect, side_of, EdgeCross, EdgeProbe};

/// How far above the reference height the downward probe for object nav mesh
/// surfaces starts (see [`Walk::object_surface_height`]).
const HEIGHT_PROBE_RANGE: f32 = 500.0;
/// Max world-Y difference between an object edge and the mover for that edge to
/// apply (see [`Walk::object_crossing`]). Keeps a wall on one floor
/// from blocking movement on a different stacked level of the same object
/// (character bodies are ~18 units tall, so 100 clears a storey). It does not
/// count for a mover on the terrain that meets an object's outline (see
/// [`Walk::objects_block`]).
pub const OBJECT_BLOCK_Y_BAND: f32 = 100.0;
/// How far above the mover's feet a walkable surface may sit and still be
/// stepped onto (see [`prefer_height`]). Lets a mover climb
/// stairs/step objects (whose next tread is a little above), while a full
/// storey up (an overhead bridge deck, ~[`OBJECT_BLOCK_Y_BAND`]) stays out of
/// reach so the mover keeps to the ground running underneath it.
const MAX_STEP_UP: f32 = 30.0;
/// How close a walkable object surface must be to the mover's feet for the
/// mover to count as *standing on* that object (see
/// [`Walk::best_object_surface`]). Tighter than [`MAX_STEP_UP`]: this
/// answers "what am I on right now", not "what could I step onto".
const STAND_TOLERANCE: f32 = 20.0;

/// The loaded nav meshes, as the walking rules ask for them: the terrain of
/// each region and the meshes of the objects placed on it.
pub trait NavMeshes {
    /// The terrain of one region. The questions about it take region-local
    /// positions, `0..=REGION_SIZE` on both axes.
    type Region;
    /// Names one placed object.
    type Object: Copy + PartialEq;

    /// The regions that may touch the world XZ box `min..max`, each with the
    /// world position of its corner.
    fn regions(&self, min: Vec2, max: Vec2) -> impl Iterator<Item = (Vec3, &Self::Region)>;

    /// The height a mover stands at.
    fn height(region: &Self::Region, local: Vec2) -> f32;

    /// Whether a mover may stand there.
    fn is_open(region: &Self::Region, local: Vec2) -> bool;

    /// The blocked edges that may reach into the region-local box `min..max`.
    fn walls(region: &Self::Region, min: Vec2, max: Vec2) -> impl Iterator<Item = (Vec2, Vec2)>;

    /// The objects whose footprint may reach into the world XZ box
    /// `min..max`. May name an object more than once.
    fn objects(&self, min: Vec2, max: Vec2) -> impl Iterator<Item = Self::Object>;

    /// Where an object stands and the meshes it is walked on, or `None` once
    /// it is gone.
    fn object(&self, object: Self::Object)
        -> Option<(Affine3A, impl Iterator<Item = &BmsNavMesh>)>;

    /// The zones of the object's mesh ([`BmsNavMesh::ways_in`]) that nobody comes into from
    /// beside them, a bit for each: such as the shut gate of a fortress, which is an object of its
    /// own or a piece of a floor. Who is in one may leave. The mesh says neither [V PK2].
    fn shut(&self, _object: Self::Object) -> u64 {
        0
    }

    /// The circles nobody walks into. Only dungeons have them, none more than
    /// 14.
    fn circles(&self) -> impl Iterator<Item = Circle>;
}

/// The surface a mover is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Location<O> {
    /// Not known: the next query resolves it from the position.
    Unresolved,
    Terrain,
    OnObject {
        object: O,
    },
}

/// Outcome of [`Walk::step`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step<O> {
    /// The step crossed a blocked edge. Never returned for missing data.
    Blocked,
    /// Nothing loaded covers the destination.
    Unknown,
    Moved {
        position: Vec3,
        location: Location<O>,
    },
}

/// The walking rules over [`NavMeshes`].
pub struct Walk<'a, M>(pub &'a M);

impl<M: NavMeshes> Walk<'_, M> {
    /// Move a mover from `from` towards `to_xz`, resolved against the surface
    /// it is standing on rather than against everything loaded.
    ///
    /// This is the stateful replacement for the
    /// This replaced a stateless `segment_blocked` + `walkable_height` pair
    /// that tested against everything loaded: knowing the mover is on
    /// a bridge deck is what keeps the blocked terrain edges of the water
    /// underneath from stopping it, and what keeps its height on the deck.
    ///
    /// A stale `location` (the object despawned with its region) is silently
    /// re-resolved, so callers can keep handing back whatever they last stored.
    pub fn step(&self, from: Vec3, to_xz: Vec2, location: Location<M::Object>) -> Step<M::Object> {
        // Whatever the mover is on, a circle is in its way.
        if self.0.circles().any(|circle| circle.stops(from, to_xz)) {
            return Step::Blocked;
        }
        match self.validated(from, location) {
            Location::OnObject { object } => self.step_on_object(object, from, to_xz),
            Location::Terrain => self.step_on_terrain(from, to_xz),
            // Nothing loaded covers the mover: hold position and retry.
            Location::Unresolved => Step::Unknown,
        }
    }

    /// Which surface `position` sits on, decided purely geometrically. Used for
    /// spawn, teleport, and recovery from a stale location. Prefers an object
    /// surface within [`STAND_TOLERANCE`] of the position, else terrain.
    pub fn resolve_location(&self, position: Vec3) -> Location<M::Object> {
        self.surface_at(position.xz(), position.y, None)
            .map_or(Location::Unresolved, |(_, location)| location)
    }

    /// Surface height at `xz` on a known surface, with the location corrected
    /// if it went stale. For movers that only need snapping to the ground and
    /// do no blocking tests of their own — server-authoritative remote
    /// entities, decal draping.
    ///
    /// Unlike [`Self::step`] this runs no edge-crossing test, so it never
    /// blocks; it does, however, **re-resolve the surface every call** through
    /// [`Self::surface_at`] — the same helper [`Self::resolve_location`] uses
    /// at spawn. That is what lets a mover walk *onto* an object: stairs, a
    /// bridge deck, the next `.cpd` part of a compound object. Candidacy is
    /// bounded by [`best_object_surface`]'s [`STAND_TOLERANCE`] rule, i.e. an
    /// object only counts when its surface is within a step of the mover's
    /// feet, so a deck overhead can never capture someone walking underneath.
    ///
    /// Before that, terrain movers were locked to the heightfield forever
    /// (`Terrain` had no path back to `OnObject`), which sank remote entities —
    /// mounts, monsters, other players — through every staircase they climbed.
    ///
    /// [`best_object_surface`]: Self::best_object_surface
    pub fn ground(
        &self,
        xz: Vec2,
        reference_y: f32,
        location: Location<M::Object>,
    ) -> Option<(f32, Location<M::Object>)> {
        let probe = Vec3::new(xz.x, reference_y, xz.y);
        let location = self.validated(probe, location);

        match location {
            Location::OnObject { object } => self
                .object_surface_height(object, xz, reference_y)
                .map(|height| (height, location))
                // Walked off the object (or into a gap in its mesh): re-resolve
                // rather than freeze at the old height — the next part of the
                // same staircase, another object, or the terrain below.
                .or_else(|| self.surface_at(xz, reference_y, None)),
            // Terrain movers re-resolve too, so they can board an object.
            Location::Terrain => self.surface_at(xz, reference_y, None),
            Location::Unresolved => None,
        }
    }

    /// Drops a location that no longer refers to a live object and re-resolves
    /// it. [`NavMeshes::object`] failing *is* the invalidation mechanism, so no
    /// separate bookkeeping is needed to notice.
    fn validated(&self, position: Vec3, location: Location<M::Object>) -> Location<M::Object> {
        match location {
            Location::OnObject { object } if self.0.object(object).is_some() => location,
            Location::Terrain => location,
            _ => self.resolve_location(position),
        }
    }

    /// A step taken while standing on `object`: only that object's own edges
    /// and triangles apply, as in the original [F OpenVSRO, e404152d5]. That is
    /// what makes bridges work: the edge of Hotan's wall runs below the bridges
    /// to its gates. A [bare area](is_bare_area) is no floor: there the land and
    /// the other objects hold as well.
    fn step_on_object(&self, object: M::Object, from: Vec3, to_xz: Vec2) -> Step<M::Object> {
        let Some(crossing) = self.object_crossing(object, from, to_xz) else {
            // The object's meshes aren't loaded (yet). Not a wall.
            return Step::Unknown;
        };

        let mut meshes = self.0.object(object).into_iter().flat_map(|(_, it)| it);
        if meshes.any(is_bare_area) && self.land_blocks(from, to_xz, Some(object)) {
            return Step::Blocked;
        }

        match crossing {
            ObjectCrossing::Blocked => Step::Blocked,
            ObjectCrossing::Stays => match self.object_surface_height(object, to_xz, from.y) {
                Some(height) => Step::Moved {
                    position: Vec3::new(to_xz.x, height, to_xz.y),
                    location: Location::OnObject { object },
                },
                // No triangle under the destination even though no outline edge
                // was crossed — a gap in the object's nav mesh. Re-resolve
                // instead of blocking, or movers strand on imperfect meshes.
                None => self.step_after_transfer(from, to_xz, None),
            },
            ObjectCrossing::Exits { edge: (v0, v1) } => {
                let step = self.step_after_transfer(from, to_xz, Some((object, (v0, v1))));
                let Step::Moved { position, location } = step else {
                    return step;
                };
                let is_held = match location {
                    // What is shut may begin before the edge, as the barricades at the stairs of
                    // Jangan's fortress do [V PK2].
                    Location::OnObject { object } => self.is_shut_at(object, position),
                    // From the edge on the mover is on the land.
                    _ => {
                        let left = v0.lerp(v1, edge_param(from.xz(), to_xz, v0.xz(), v1.xz()));
                        self.objects_block(left, to_xz, Some(object))
                    }
                };
                if is_held {
                    return Step::Blocked;
                }
                step
            }
        }
    }

    /// A step taken on the terrain, which may walk onto an object (a bridge
    /// ramp, the first stair tread).
    ///
    /// Both the terrain's own edges *and* the walls of nearby objects apply.
    /// Skipping the latter is what let movers walk straight through a building
    /// wall: once inside, they were resolved onto the building's nav mesh, and
    /// its outline — correctly a wall from within — blocked every direction out
    /// again. Objects have to keep you out, or their insides become traps.
    fn step_on_terrain(&self, from: Vec3, to_xz: Vec2) -> Step<M::Object> {
        if self.land_blocks(from, to_xz, None) {
            return Step::Blocked;
        }

        let step = self.step_after_transfer(from, to_xz, None);

        // Blocked edges are supposed to fence off solid ground, but their
        // coverage can't be relied on — a mover that slips past one walks into
        // rock. The cells themselves are the authoritative signal (see
        // `NavCellQuadList`), so a step that would *land on the terrain* has to
        // land in an open one.
        //
        // Only checked when landing on the terrain: stepping onto a building
        // floor or bridge ramp is legitimate even where the ground beneath it
        // is solid, and that case resolves to `OnObject`.
        if let Step::Moved {
            location: Location::Terrain,
            ..
        } = step
        {
            if !self.terrain_walkable_at(to_xz) {
                return Step::Blocked;
            }
        }

        step
    }

    /// Whether a world XZ position sits in walkable terrain, per the covering
    /// region's open/closed cells. Positions outside every loaded region count
    /// as walkable — missing data must never be a wall.
    fn terrain_walkable_at(&self, world_xz: Vec2) -> bool {
        for (origin, region) in self.0.regions(world_xz, world_xz) {
            let local = to_local(origin, Vec3::new(world_xz.x, 0.0, world_xz.y));
            if !(0.0..=REGION_SIZE).contains(&local.x) || !(0.0..=REGION_SIZE).contains(&local.y) {
                continue;
            }
            return M::is_open(region, local);
        }
        true
    }

    /// Whether something stops a mover on the land: an edge of the land or an
    /// object other than `skipped`.
    fn land_blocks(&self, from: Vec3, to_xz: Vec2, skipped: Option<M::Object>) -> bool {
        self.terrain_blocked(from.xz(), to_xz) || self.objects_block(from, to_xz, skipped)
    }

    /// Whether the step of a mover on the land crosses a blocked edge of any
    /// nearby map object, other than `skipped`.
    ///
    /// A blocked outline holds at any height, as in
    /// the original [F OpenVSRO, e404152d5]. The mesh of a town wall is the
    /// walkway on top of it, at Jangan up to 219 units above the land: with the
    /// storey asked for, one walked in underneath. Of 684 halts of the vSRO
    /// server that no edge of the terrain explains, 405 come out in their place
    /// instead of 342; the 63 are all at Jangan's south gate [V capture, peer
    /// vSRO]. What can be walked under has an `Underpass` outline, which does not
    /// block.
    fn objects_block(&self, from: Vec3, to_xz: Vec2, skipped: Option<M::Object>) -> bool {
        // The whole swept step, not just its endpoints: a long step (high move
        // speed, or a long frame) crosses cells that contain neither end, and a
        // wall living only in those would be missed.
        let from_xz = from.xz();
        self.0
            .objects(from_xz.min(to_xz), from_xz.max(to_xz))
            .filter(|object| skipped != Some(*object))
            .any(|object| self.blocked_edge_crossed(object, from, to_xz))
    }

    /// Does the step cross one of this object's *blocked* edges, or come into a zone
    /// of it that is [shut](NavMeshes::shut)? Object-local throughout: the instance
    /// transform's X mirror would invert side tests done in world space.
    fn blocked_edge_crossed(&self, object: M::Object, from: Vec3, to_xz: Vec2) -> bool {
        let Some((transform, meshes)) = self.0.object(object) else {
            return false;
        };
        let inverse = transform.inverse();
        let a = inverse.transform_point3(from);
        let b = inverse.transform_point3(Vec3::new(to_xz.x, from.y, to_xz.y));
        let (a, b) = (Vec2::new(a.x, a.z), Vec2::new(b.x, b.z));
        let shut = self.0.shut(object);

        for nav in meshes {
            let pad = 5.0;
            let (seg_min, seg_max) = (a.min(b), a.max(b));
            if seg_max.x < nav.bounds.0.x - pad
                || seg_min.x > nav.bounds.1.x + pad
                || seg_max.y < nav.bounds.0.z - pad
                || seg_min.y > nav.bounds.1.z + pad
            {
                continue;
            }

            for (edge, is_outline) in nav.edges_near(a, b) {
                if !edge.flag.is_blocked() && shut == 0 {
                    continue;
                }
                let v0 = nav.vertices[edge.src_vertex as usize].position;
                let v1 = nav.vertices[edge.dst_vertex as usize].position;

                let probe = EdgeProbe {
                    src: Vec2::new(v0.x, v0.z),
                    dst: Vec2::new(v1.x, v1.z),
                    flag: &edge.flag,
                };
                let is_stopped = match classify_crossing(a, b, &probe) {
                    Some(EdgeCross::Blocked) if !lets_through(nav, edge, &probe, a) => true,
                    Some(_) => enters_shut(nav, edge, &probe, a, shut),
                    None => false,
                };
                // A wall inside an object holds only on the mover's own storey.
                if is_stopped && (is_outline || on_movers_storey(&transform, v0, v1, a, b, from.y))
                {
                    return true;
                }
            }
        }
        false
    }

    /// Land the mover at `to_xz`, re-deciding which surface it ends up on.
    /// Used wherever the surface may have changed: leaving an object, entering
    /// one from the terrain, or falling into a hole in an object's mesh.
    ///
    /// `exited` is the object just walked off and the outline edge left
    /// through, when there was one. Where several objects overlap in XZ at a
    /// similar height — the far side of a spiral ramp, the next span of a
    /// multi-part bridge — the one whose own outline meets that edge is the one
    /// actually being stepped onto.
    fn step_after_transfer(
        &self,
        from: Vec3,
        to_xz: Vec2,
        exited: Option<(M::Object, (Vec3, Vec3))>,
    ) -> Step<M::Object> {
        // Walking *into* an object's walkable area is what puts a mover on it,
        // and it settles the question outright — the terrain does not get to
        // compete. Height proximity alone can't decide this: a bridge deck
        // authored a hair below the ground it meets loses `prefer_height`
        // forever, so the mover walks down the terrain underneath instead of
        // boarding. The crossing already said which surface it is on.
        if let Some((object, height)) = self.object_entered(from, to_xz, exited) {
            return Step::Moved {
                position: Vec3::new(to_xz.x, height, to_xz.y),
                location: Location::OnObject { object },
            };
        }

        match self.surface_at(to_xz, from.y, exited) {
            Some((height, location)) => Step::Moved {
                position: Vec3::new(to_xz.x, height, to_xz.y),
                location,
            },
            None => Step::Unknown,
        }
    }

    /// The surface a mover at `reference_y` would end up on at `world_xz`, as
    /// (height, which surface).
    ///
    /// An object surface wins whenever one resolves at all; the terrain is the
    /// *fallback*, used only when no object cell covers the position.
    ///
    /// Terrain and object used to compete on [`prefer_height`], which takes the
    /// higher surface. That silently made every object authored below the
    /// ground it meets unreachable — including bridge decks sitting a few units
    /// under their own abutment, which is how movers ended up walking down the
    /// terrain underneath a bridge instead of across it. Height is not a
    /// membership signal: the nav data decides membership by 2D cells and edge
    /// adjacency and keeps height in a separate field.
    ///
    /// What bounds this is [`best_object_surface`]'s candidacy rule
    /// ([`STAND_TOLERANCE`]) — an object has to have a surface near the mover's
    /// feet to be considered at all.
    fn surface_at(
        &self,
        world_xz: Vec2,
        reference_y: f32,
        exited: Option<(M::Object, (Vec3, Vec3))>,
    ) -> Option<(f32, Location<M::Object>)> {
        if let Some(object) = self.best_object_surface(world_xz, reference_y, exited) {
            if let Some(height) = self.object_surface_height(object, world_xz, reference_y) {
                return Some((height, Location::OnObject { object }));
            }
        }

        self.surface_height(world_xz)
            .map(|height| (height, Location::Terrain))
    }

    /// What a movement segment does to one object's nav mesh: hits a wall,
    /// leaves through an outline edge, or stays inside. `None` when the
    /// object's meshes aren't loaded.
    ///
    /// Everything is computed in object-local space: the instance transform's
    /// X mirror would invert the side tests in world space.
    fn object_crossing(
        &self,
        object: M::Object,
        from: Vec3,
        to_xz: Vec2,
    ) -> Option<ObjectCrossing> {
        let (transform, meshes) = self.0.object(object)?;

        let inverse = transform.inverse();
        let a = inverse.transform_point3(from);
        let b = inverse.transform_point3(Vec3::new(to_xz.x, from.y, to_xz.y));
        let a = Vec2::new(a.x, a.z);
        let b = Vec2::new(b.x, b.z);

        let shut = self.0.shut(object);
        let mut loaded = false;
        let mut exits: Option<(Vec3, Vec3)> = None;

        for nav in meshes {
            loaded = true;

            for (edge, is_outline) in nav.edges_near(a, b) {
                let v0 = nav.vertices[edge.src_vertex as usize].position;
                let v1 = nav.vertices[edge.dst_vertex as usize].position;

                let probe = EdgeProbe {
                    src: Vec2::new(v0.x, v0.z),
                    dst: Vec2::new(v1.x, v1.z),
                    flag: &edge.flag,
                };
                let crossing = classify_crossing(a, b, &probe);
                // An object's mesh can span several storeys in the same XZ
                // area; only edges on the mover's own level apply.
                if crossing.is_none() || !on_movers_storey(&transform, v0, v1, a, b, from.y) {
                    continue;
                }
                match crossing {
                    Some(EdgeCross::Blocked) if !lets_through(nav, edge, &probe, a) => {
                        return Some(ObjectCrossing::Blocked)
                    }
                    Some(_) if enters_shut(nav, edge, &probe, a, shut) => {
                        return Some(ObjectCrossing::Blocked);
                    }
                    // Crossing the border of the walkable area outwards.
                    Some(EdgeCross::Passable) if is_outline => {
                        // An Underpass outline edge is the fall-off boundary of
                        // an elevated walkable surface — a bridge railing, a
                        // stair side, a wall top, a balcony edge. Its flag means
                        // "passthrough from outside, blocked from inside", and
                        // `object_crossing` only ever runs for the object the
                        // mover is standing *on*: the whole walkable area lies
                        // inside its outline, so crossing one is always a step
                        // off the inside. Block it instead of letting the mover
                        // walk off into the drop underneath.
                        //
                        // Measured across the corpus: all 626 Underpass outline
                        // edges are one-sided boundaries (dst_cell = NO_CELL),
                        // and every carrier is a bridge / stair / wall / balcony
                        // — none is a doorway. The way through from outside is
                        // unaffected (the terrain path blocks only
                        // `is_blocked()` edges, preserving "passthrough from
                        // outside"), and unmarked and Global outline edges still
                        // let the mover walk off at the bridge and stair *ends*,
                        // so this cannot trap anyone.
                        if edge.flag.is_underpass() {
                            return Some(ObjectCrossing::Blocked);
                        }
                        let world_edge = (
                            transform.transform_point3(v0),
                            transform.transform_point3(v1),
                        );
                        // A Global outline edge is a portal to *another object*
                        // (the `.nvm` LinkEdge table links Global edges to
                        // Global edges; dungeon blocks meet the same way). It
                        // is a passage only while an object on the far side
                        // meets it; with nothing there it stays a wall, rather
                        // than dropping the mover off the end of a bridge span
                        // or into the void past a dungeon block.
                        //
                        // An unmarked outline edge still lets the mover walk
                        // off onto the terrain, or stairs become traps.
                        if edge.flag.is_global() && !self.seam_has_neighbour(object, world_edge) {
                            return Some(ObjectCrossing::Blocked);
                        }
                        exits = Some(world_edge);
                    }
                    _ => {}
                }
            }
        }

        if !loaded {
            return None;
        }
        Some(match exits {
            Some(edge) => ObjectCrossing::Exits { edge },
            None => ObjectCrossing::Stays,
        })
    }

    /// The object the step walks *into*, and its surface height at the
    /// destination.
    ///
    /// This is the counterpart to [`object_crossing`](Self::object_crossing),
    /// which only ever looks at the object the mover already stands on. Entry
    /// used to be decided purely by height proximity
    /// ([`best_object_surface`](Self::best_object_surface)), which meant any
    /// deck more than [`STAND_TOLERANCE`] off the mover's feet was invisible —
    /// movers walked under bridges instead of onto them.
    ///
    /// A passable outline crossing alone isn't enough to conclude the mover
    /// went *in*: the same edge is crossed on the way out, and a segment can
    /// clip a corner. Asking whether a walkable triangle covers the
    /// destination settles it.
    ///
    /// Ranking matches [`best_object_surface`](Self::best_object_surface): an
    /// object whose outline meets the seam just walked off wins outright,
    /// otherwise the surface nearest the feet does. Height only *ranks* here —
    /// it never rejects a candidate, because the crossing already decided
    /// membership.
    fn object_entered(
        &self,
        from: Vec3,
        to_xz: Vec2,
        exited: Option<(M::Object, (Vec3, Vec3))>,
    ) -> Option<(M::Object, f32)> {
        // (meets the exited seam, vertical distance from the feet, object, height)
        let mut best: Option<(bool, f32, M::Object, f32)> = None;

        let from_xz = from.xz();
        for object in self.0.objects(from_xz.min(to_xz), from_xz.max(to_xz)) {
            // Leaving an object must not immediately re-enter it through the
            // very edge just crossed.
            if exited.is_some_and(|(exited_object, _)| exited_object == object) {
                continue;
            }
            if !self.passable_outline_crossed(object, from, to_xz) {
                continue;
            }
            let Some(height) = self.object_surface_height(object, to_xz, from.y) else {
                continue;
            };

            let meets_seam =
                exited.is_some_and(|(_, edge)| self.object_has_outline_edge(object, edge));

            // Height ranks candidates but does not gate them. Crossing the
            // outline *is* the membership test — the nav data says so: terrain
            // cells and edges are strictly 2D with height in a separate field,
            // and object membership is edge adjacency (`NavEdge::src_cell` /
            // `dst_cell`, `LinkEdge`), never a distance comparison. Gating on
            // height here is what made a bridge deck authored a few units under
            // its own abutment unenterable.
            //
            // What keeps an overpass out is its `Underpass` outline and, for a
            // deck a full level up, the storey filter on the edge (see
            // `passable_outline_crossed`): neither is a door you can walk
            // through in XZ.
            let gap = (height - from.y).abs();
            let better =
                best.is_none_or(
                    |(best_seam, best_gap, _, _)| match (meets_seam, best_seam) {
                        (true, false) => true,
                        (false, true) => false,
                        _ => gap < best_gap,
                    },
                );
            if better {
                best = Some((meets_seam, gap, object, height));
            }
        }

        best.map(|(_, _, object, height)| (object, height))
    }

    /// Does the step cross one of this object's *passable* outline edges — the
    /// border of its walkable area? Object-local throughout, for the same
    /// reason as [`blocked_edge_crossed`](Self::blocked_edge_crossed): the
    /// instance transform's X mirror would invert the side tests in world
    /// space.
    ///
    /// Inline edges are deliberately not scanned: they sit *inside* the
    /// walkable area and say nothing about entering it. Nor are `Underpass`
    /// edges: who crosses one from outside walks through underneath, as in the
    /// original [F OpenVSRO, e404152d5].
    fn passable_outline_crossed(&self, object: M::Object, from: Vec3, to_xz: Vec2) -> bool {
        let Some((transform, meshes)) = self.0.object(object) else {
            return false;
        };
        let inverse = transform.inverse();
        let a = inverse.transform_point3(from);
        let b = inverse.transform_point3(Vec3::new(to_xz.x, from.y, to_xz.y));
        let (a, b) = (Vec2::new(a.x, a.z), Vec2::new(b.x, b.z));

        for nav in meshes {
            let pad = 5.0;
            let (seg_min, seg_max) = (a.min(b), a.max(b));
            if seg_max.x < nav.bounds.0.x - pad
                || seg_min.x > nav.bounds.1.x + pad
                || seg_max.y < nav.bounds.0.z - pad
                || seg_min.y > nav.bounds.1.z + pad
            {
                continue;
            }

            for (edge, is_outline) in nav.edges_near(a, b) {
                if !is_outline || edge.flag.is_underpass() {
                    continue;
                }
                let v0 = nav.vertices[edge.src_vertex as usize].position;
                let v1 = nav.vertices[edge.dst_vertex as usize].position;

                let probe = EdgeProbe {
                    src: Vec2::new(v0.x, v0.z),
                    dst: Vec2::new(v1.x, v1.z),
                    flag: &edge.flag,
                };
                // Only borders on the mover's own storey are entrances; an
                // overhead deck's outline is not a door from the ground.
                if classify_crossing(a, b, &probe) == Some(EdgeCross::Passable)
                    && on_movers_storey(&transform, v0, v1, a, b, from.y)
                {
                    return true;
                }
            }
        }
        false
    }

    /// Whether the object is [shut](NavMeshes::shut) at the place.
    fn is_shut_at(&self, object: M::Object, at: Vec3) -> bool {
        let surface = self.object_surface(object, at.xz(), at.y);
        let zone = surface.and_then(|(_, zone)| zone);
        zone.is_some_and(|zone| (self.0.shut(object) >> zone) & 1 != 0)
    }

    /// Height of one specific object's walkable surface under `world_xz`.
    fn object_surface_height(
        &self,
        object: M::Object,
        world_xz: Vec2,
        reference_y: f32,
    ) -> Option<f32> {
        let (height, _) = self.object_surface(object, world_xz, reference_y)?;
        Some(height)
    }

    /// The same with the zone of the mesh that is there.
    fn object_surface(
        &self,
        object: M::Object,
        world_xz: Vec2,
        reference_y: f32,
    ) -> Option<(f32, Option<u8>)> {
        let (transform, meshes) = self.0.object(object)?;

        let probe_origin = Vec3::new(world_xz.x, reference_y + HEIGHT_PROBE_RANGE, world_xz.y);
        let inverse = transform.inverse();
        let local_origin = inverse.transform_point3(probe_origin);
        let local_dir = inverse.transform_vector3(Vec3::NEG_Y);

        let mut best: Option<(f32, Option<u8>)> = None;
        for nav in meshes {
            let pad = Vec3::splat(5.0);
            if !ray_hits_aabb(
                local_origin,
                local_dir,
                nav.bounds.0 - pad,
                nav.bounds.1 + pad,
            ) {
                continue;
            }

            for cell in probe_cells(nav, local_origin, local_dir) {
                let (a, b, c) = nav.cell_triangle(cell);
                let Some(t) = ray_triangle_intersection(local_origin, local_dir, a, b, c) else {
                    continue;
                };
                let height = transform.transform_point3(local_origin + local_dir * t).y;
                if best.is_none_or(|(best, _)| prefer_height(best, height, reference_y)) {
                    best = Some((height, nav.zone_of(cell)));
                }
            }
        }
        best
    }

    /// Whether a movement segment crosses a blocked *terrain* edge.
    fn terrain_blocked(&self, from_xz: Vec2, to_xz: Vec2) -> bool {
        let seg_min = from_xz.min(to_xz);
        let seg_max = from_xz.max(to_xz);

        for (origin, region) in self.0.regions(seg_min, seg_max) {
            if seg_max.x < origin.x - REGION_SIZE
                || seg_min.x > origin.x
                || seg_max.y < origin.z
                || seg_min.y > origin.z + REGION_SIZE
            {
                continue;
            }

            let a = to_local(origin, Vec3::new(from_xz.x, 0.0, from_xz.y));
            let b = to_local(origin, Vec3::new(to_xz.x, 0.0, to_xz.y));
            let local_min = a.min(b);
            let local_max = a.max(b);

            for line in M::walls(region, local_min, local_max) {
                if local_max.x < line.0.x.min(line.1.x)
                    || local_min.x > line.0.x.max(line.1.x)
                    || local_max.y < line.0.y.min(line.1.y)
                    || local_min.y > line.0.y.max(line.1.y)
                {
                    continue;
                }
                if segments_intersect(a, b, line.0, line.1) {
                    return true;
                }
            }
        }
        false
    }

    /// The object whose walkable surface under `world_xz` the mover belongs on.
    ///
    /// Candidates are objects with a surface within [`STAND_TOLERANCE`] of
    /// `reference_y`. Ranking: an object whose own outline meets the edge just
    /// walked off wins outright — that seam is a definite hand-off, whereas
    /// height proximity is only a guess — and among equals the surface nearest
    /// the mover's feet wins.
    ///
    /// `exited` carries the object that edge belongs to, which is excluded from
    /// the seam bonus: it trivially matches its own edge.
    fn best_object_surface(
        &self,
        world_xz: Vec2,
        reference_y: f32,
        exited: Option<(M::Object, (Vec3, Vec3))>,
    ) -> Option<M::Object> {
        let probe_origin = Vec3::new(world_xz.x, reference_y + STAND_TOLERANCE, world_xz.y);
        // (meets the exited seam, vertical distance from the feet, object)
        let mut best: Option<(bool, f32, M::Object)> = None;

        for object in self.0.objects(world_xz, world_xz) {
            let Some((transform, meshes)) = self.0.object(object) else {
                continue;
            };
            let inverse = transform.inverse();
            let local_origin = inverse.transform_point3(probe_origin);
            let local_dir = inverse.transform_vector3(Vec3::NEG_Y);

            let mut gap: Option<f32> = None;
            for nav in meshes {
                let pad = Vec3::splat(5.0);
                if !ray_hits_aabb(
                    local_origin,
                    local_dir,
                    nav.bounds.0 - pad,
                    nav.bounds.1 + pad,
                ) {
                    continue;
                }

                for cell in probe_cells(nav, local_origin, local_dir) {
                    let (a, b, c) = nav.cell_triangle(cell);
                    let Some(t) = ray_triangle_intersection(local_origin, local_dir, a, b, c)
                    else {
                        continue;
                    };
                    let surface_y = transform.transform_point3(local_origin + local_dir * t).y;
                    let candidate = (surface_y - reference_y).abs();
                    if candidate <= STAND_TOLERANCE && gap.is_none_or(|g| candidate < g) {
                        gap = Some(candidate);
                    }
                }
            }

            let Some(gap) = gap else { continue };

            // Only worth asking once the object is a candidate at all, and
            // never of the object the mover is leaving.
            let meets_seam = exited.is_some_and(|(exited_object, edge)| {
                exited_object != object && self.object_has_outline_edge(object, edge)
            });

            let better =
                best.is_none_or(|(best_seam, best_gap, _)| match (meets_seam, best_seam) {
                    (true, false) => true,
                    (false, true) => false,
                    _ => gap < best_gap,
                });
            if better {
                best = Some((meets_seam, gap, object));
            }
        }

        best.map(|(_, _, object)| object)
    }

    /// Whether any of this object's outline edges coincides with `edge` in
    /// world space — i.e. the two objects meet at that seam.
    fn object_has_outline_edge(&self, object: M::Object, edge: (Vec3, Vec3)) -> bool {
        let Some((transform, mut meshes)) = self.0.object(object) else {
            return false;
        };
        let inverse = transform.inverse();
        let local = |p: Vec3| inverse.transform_point3(p).xz();
        let pad = Vec2::splat(SEAM_EPSILON);
        let (a, b) = (local(edge.0), local(edge.1));
        meshes.any(|nav| {
            // Any coinciding edge lies within the padded box of the seam.
            let near = nav.edges_near(a.min(b) - pad, a.max(b) + pad);
            near.filter(|(_, is_outline)| *is_outline)
                .any(|(candidate, _)| {
                    let v0 = nav.vertices[candidate.src_vertex as usize].position;
                    let v1 = nav.vertices[candidate.dst_vertex as usize].position;
                    edges_coincide(
                        (
                            transform.transform_point3(v0),
                            transform.transform_point3(v1),
                        ),
                        edge,
                    )
                })
        })
    }

    /// Whether another loaded object has an outline edge meeting the world
    /// space seam `edge` — i.e. there is something on the far side of
    /// `object`'s Global edge to walk onto.
    fn seam_has_neighbour(&self, object: M::Object, edge: (Vec3, Vec3)) -> bool {
        let pad = Vec2::splat(SEAM_EPSILON);
        let (a, b) = (edge.0.xz(), edge.1.xz());
        self.0
            .objects(a.min(b) - pad, a.max(b) + pad)
            .filter(|other| *other != object)
            .any(|other| self.object_has_outline_edge(other, edge))
    }

    /// Nav mesh surface height (world Y) at a world-space XZ position, from
    /// the loaded region containing it. `None` if no loaded region covers the
    /// position (or its nav mesh asset hasn't finished loading).
    pub fn surface_height(&self, world_xz: Vec2) -> Option<f32> {
        for (origin, region) in self.0.regions(world_xz, world_xz) {
            let local = Vec2::new(origin.x - world_xz.x, world_xz.y - origin.z);
            if !(0.0..=REGION_SIZE).contains(&local.x) || !(0.0..=REGION_SIZE).contains(&local.y) {
                continue;
            }
            return Some(origin.y + M::height(region, local));
        }
        None
    }
}

/// What a movement segment does to the object nav mesh it is tested against.
enum ObjectCrossing {
    /// Hit a wall on this object.
    Blocked,
    /// Left the object's walkable area through an outline edge, carrying that
    /// edge's world-space endpoints so the transfer can prefer an object
    /// meeting the mover at the same seam (see [`edges_coincide`]).
    Exits { edge: (Vec3, Vec3) },
    /// Stayed inside.
    Stays,
}

/// How close two outline-edge endpoints must be, in world units, to count as
/// the same seam. Linked Global edges (bridge spans, dungeon blocks) are
/// authored to meet, but not always to the unit: endpoints a few units apart
/// still form one portal. 5 absorbs that slop while staying far below the
/// length of any real outline edge, so unrelated edges never match.
pub const SEAM_EPSILON: f32 = 5.0;

/// Whether an object only marks a place of the ground, such as where an event is
/// held: two triangles with the name "event" and no other.
fn is_bare_area(mesh: &BmsNavMesh) -> bool {
    mesh.cells.len() == 2
        && matches!(&mesh.events[..], [name] if name.eq_ignore_ascii_case("event"))
}

/// Whether the step `a`→`b` (object-local XZ) crosses the object edge
/// `v0`→`v1` on the mover's own storey: the edge's world height *where the
/// step crosses it* is within [`OBJECT_BLOCK_Y_BAND`] of the mover's feet.
///
/// Taken at the crossing point, not the edge's midpoint: a long sloped edge (a
/// ramp's side, a wall run thousands of units long) can sit a storey away
/// from its own midpoint height at the place the mover actually meets it.
fn on_movers_storey(
    transform: &Affine3A,
    v0: Vec3,
    v1: Vec3,
    a: Vec2,
    b: Vec2,
    mover_y: f32,
) -> bool {
    let u = edge_param(a, b, v0.xz(), v1.xz());
    let edge_y = transform.transform_point3(v0.lerp(v1, u)).y;
    (edge_y - mover_y).abs() <= OBJECT_BLOCK_Y_BAND
}

/// Whether a blocked `edge`, `probe` in the plane, holds back only who comes from its other
/// side than `a`: each of the two block bits shuts one direction. Just 26 edges have only
/// one of them, among them the rims of the start places in the arenas, which let out and
/// not back in [V PK2].
fn lets_through(nav: &BmsNavMesh, edge: &NavEdge, probe: &EdgeProbe, a: Vec2) -> bool {
    let Some(cell) = nav.cells.get(usize::from(edge.src_cell)) else {
        return false;
    };
    let side = side_of_cell(nav, cell, probe, a);
    side > 0.0 && !edge.flag.is_blocked_src_to_dst()
        || side < 0.0 && !edge.flag.is_blocked_dst_to_src()
}

/// Whether a step from `a` over `edge`, `probe` in the plane, comes into one of the zones `shut`
/// from beside it.
fn enters_shut(nav: &BmsNavMesh, edge: &NavEdge, probe: &EdgeProbe, a: Vec2, shut: u64) -> bool {
    if shut == 0 {
        return false;
    }
    let mut ways = nav.ways_in(edge);
    ways.any(|(zone, cell)| (shut >> zone) & 1 != 0 && side_of_cell(nav, cell, probe, a) < 0.0)
}

/// Positive if `a` lies on the same side of an edge, `probe` in the plane, as its `cell`,
/// negative if on the other. The line of the edge does not part the corners of the cell.
fn side_of_cell(nav: &BmsNavMesh, cell: &NavCell, probe: &EdgeProbe, a: Vec2) -> f32 {
    let side = |at: Vec2| side_of(probe.src, probe.dst, at);
    let corner = |vertex: u16| nav.vertices[usize::from(vertex)].position.xz();
    // The two corners on the edge itself count nothing.
    let inner = cell.vertices.map(corner).map(side).iter().sum::<f32>();
    inner * side(a)
}

/// The triangles a downward probe from `origin` along `dir` (object-local)
/// can hit: one bucket of the mesh's index for a vertical probe — the only
/// kind the movement queries cast, since instances are yaw + mirror +
/// translation — and every triangle otherwise.
fn probe_cells<'a>(
    nav: &'a BmsNavMesh,
    origin: Vec3,
    dir: Vec3,
) -> impl Iterator<Item = &'a NavCell> + 'a {
    let vertical = dir.x.abs() < 1e-4 && dir.z.abs() < 1e-4;
    let (under, all) = if vertical {
        (Some(nav.cells_under(origin.xz())), None)
    } else {
        (None, Some(nav.cells.iter()))
    };
    under.into_iter().flatten().chain(all.into_iter().flatten())
}

/// Whether two world-space outline edges describe the same seam, in either
/// orientation.
///
/// Two objects meeting here is exactly the relation the `.nvm` `LinkEdge` table
/// encodes (a Global edge of one instance linked to a Global edge of another),
/// recovered from geometry instead — which also covers the object↔terrain case
/// `LinkEdge` has no entry for.
pub fn edges_coincide(a: (Vec3, Vec3), b: (Vec3, Vec3)) -> bool {
    let same = |p: Vec3, q: Vec3| p.distance_squared(q) <= SEAM_EPSILON * SEAM_EPSILON;
    (same(a.0, b.0) && same(a.1, b.1)) || (same(a.0, b.1) && same(a.1, b.0))
}

/// Is `candidate` a better surface to stand on than `current`, for a mover
/// whose feet are at `reference_y`?
///
/// Prefers the *highest* surface still within [`MAX_STEP_UP`] of the feet: that
/// climbs stairs and step objects even where the terrain keeps running
/// underneath them (whose height stays near the feet and would otherwise always
/// win), while a full storey up — an overhead bridge deck — stays out of reach
/// so the mover keeps to the ground below it. With nothing in stepping range
/// (the mover is below everything) the nearest surface wins.
fn prefer_height(current: f32, candidate: f32, reference_y: f32) -> bool {
    let reachable = candidate - reference_y <= MAX_STEP_UP;
    let current_reachable = current - reference_y <= MAX_STEP_UP;
    match (reachable, current_reachable) {
        (true, true) => candidate > current,
        (true, false) => true,
        (false, true) => false,
        (false, false) => (candidate - reference_y).abs() < (current - reference_y).abs(),
    }
}

/// World position → region-local nav mesh coordinates. Regions are spawned at
/// `x * -REGION_SIZE` with X-mirrored meshes (see terrain/mod.rs), so world X is
/// negated relative to the region origin; both axes land in `[0, REGION_SIZE]`.
pub fn to_local(origin: Vec3, world: Vec3) -> Vec2 {
    Vec2::new(origin.x - world.x, world.z - origin.z)
}

/// Slab test: does the ray (origin, dir) pass through the AABB, at t >= 0?
pub fn ray_hits_aabb(origin: Vec3, dir: Vec3, min: Vec3, max: Vec3) -> bool {
    let mut t_enter = 0.0_f32;
    let mut t_exit = f32::INFINITY;
    for axis in 0..3 {
        if dir[axis].abs() < 1e-8 {
            if origin[axis] < min[axis] || origin[axis] > max[axis] {
                return false;
            }
            continue;
        }
        let t0 = (min[axis] - origin[axis]) / dir[axis];
        let t1 = (max[axis] - origin[axis]) / dir[axis];
        let (t0, t1) = if t0 <= t1 { (t0, t1) } else { (t1, t0) };
        t_enter = t_enter.max(t0);
        t_exit = t_exit.min(t1);
        if t_enter > t_exit {
            return false;
        }
    }
    true
}

/// Möller–Trumbore without backface culling (instance transforms mirror X,
/// which flips triangle winding). Returns the distance along `dir`.
pub fn ray_triangle_intersection(
    origin: Vec3,
    dir: Vec3,
    v0: Vec3,
    v1: Vec3,
    v2: Vec3,
) -> Option<f32> {
    let e0 = v1 - v0;
    let e1 = v2 - v0;
    let h = dir.cross(e1);
    let det = e0.dot(h);
    if det.abs() < 1e-8 {
        return None;
    }
    let inv_det = 1.0 / det;
    let s = origin - v0;
    let u = inv_det * s.dot(h);
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e0);
    let v = inv_det * dir.dot(q);
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = inv_det * e1.dot(q);
    (t > 1e-4).then_some(t)
}
