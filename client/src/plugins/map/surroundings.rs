//! Whether the world around a place is there, for everything that covers the
//! picture until it is.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use super::objects::ComingModels;
use super::terrain::{RegionUnloading, Terrain, TerrainLoadState};

/// How long a cover may stay up before it is lifted regardless. A safety net, not
/// a schedule: it keeps a stalled asset or an absent server from trapping the
/// player behind it. Reaching it is a defect, so whoever lifts it says so.
pub const MAX_WAIT_SECS: f32 = 30.0;

/// How far around the place every model stands before the cover goes, in world
/// units. **Ours**: what fills the screen at first. The rest comes in the
/// distance.
pub const SURROUNDINGS: f32 = 600.0;

/// Reads whatever terrain is resident, not a set captured when the cover went up:
/// a jump streams the old regions out and others in.
#[derive(SystemParam)]
pub struct Surroundings<'w, 's> {
    terrain: Query<
        'w,
        's,
        (&'static Terrain, Option<&'static TerrainLoadState>),
        Without<RegionUnloading>,
    >,
    models: ComingModels<'w, 's>,
}

impl Surroundings<'_, '_> {
    /// How many regions are done, and how many there are. After a jump only those
    /// left behind are there at first, all of them done: until `region` is among
    /// them, none counts.
    ///
    /// A region that has finished carries no [`TerrainLoadState`]:
    /// `load_terrain_objects_system` takes it off one poll after `Completed`.
    pub fn terrain(&self, region: Option<u16>) -> (usize, usize) {
        let (mut done, mut total) = (0, 0);
        let mut arrived = region.is_none();
        for (terrain, state) in &self.terrain {
            total += 1;
            if matches!(state, None | Some(TerrainLoadState::Completed)) {
                done += 1;
            }
            arrived |= region == Some(terrain.0 .0);
        }
        (if arrived { done } else { 0 }, total)
    }

    /// How many models around `place` are still to come. It counts only once the
    /// terrain is done, which sends for them.
    pub fn coming(&self, place: Vec3) -> usize {
        self.models.near(place, SURROUNDINGS)
    }

    /// Whether everything around `place` in `region` stands.
    pub fn stand(&self, region: u16, place: Vec3) -> bool {
        let (done, total) = self.terrain(Some(region));
        total > 0 && done == total && self.coming(place) == 0
    }
}
