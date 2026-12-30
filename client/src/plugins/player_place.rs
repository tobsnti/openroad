//! Where the player stands: the region, and in it the zone of `regioninfo.txt`.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use crate::assets::textdata::zonesound::{ZoneKind, ZoneSound};
use crate::plugins::hud::minimap::MinimapDungeonContext;
use crate::plugins::hud::region_banner::overworld_region_id;
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;
use crate::plugins::world_origin::WorldOrigin;
use crate::util::region::REGION_SIZE;

#[derive(SystemParam)]
pub struct PlayerPlace<'w, 's> {
    tables: Res<'w, Tables>,
    origin: Res<'w, WorldOrigin>,
    dungeon: Option<Res<'w, MinimapDungeonContext>>,
    player: Query<'w, 's, &'static Transform, With<Player>>,
}

/// A region, and on the overworld the spot in its sector. In a dungeon a zone has whole regions.
#[derive(Clone, Copy)]
pub struct Place {
    pub region: u16,
    spot: Option<(f32, f32)>,
}

impl PlayerPlace<'_, '_> {
    pub fn get(&self) -> Option<Place> {
        if let Some(dungeon) = &self.dungeon {
            return Some(Place {
                region: dungeon.region_id,
                spot: None,
            });
        }
        let sro = self.origin.to_sro(self.player.single().ok()?.translation);
        Some(Place {
            region: overworld_region_id(-sro.x, sro.z)?,
            spot: Some(sector_local(sro)),
        })
    }

    pub fn zone(&self, at: Place) -> Option<&ZoneSound> {
        let zones = &self.tables.zone_sounds;
        match at.spot {
            Some((x, z)) => zones.zone_at(at.region, x, z),
            None => zones.zone_for_region(at.region),
        }
    }

    /// The fortress that the player is in.
    pub fn fortress(&self) -> Option<u32> {
        self.tables.fortress_places.fortress_at(self.get()?.region)
    }

    pub fn in_a_town(&self) -> bool {
        let zone = self.get().and_then(|at| self.zone(at));
        zone.is_some_and(|zone| zone.kind == ZoneKind::Town)
    }
}

/// The spot in the sector, in the `0..REGION_SIZE` of the `RECT` bounds in `regioninfo.txt`.
///
/// The X axis is negated first because that is what [`overworld_region_id`] packs: SRO X grows the
/// opposite way from render X (`world_origin`).
fn sector_local(sro: Vec3) -> (f32, f32) {
    (
        (-sro.x).rem_euclid(REGION_SIZE),
        sro.z.rem_euclid(REGION_SIZE),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::region::region_id;

    /// The sector-local offsets handed to the `RECT` lookup: SRO X is negated
    /// (the region-id convention) and both axes wrap into `0..REGION_SIZE`.
    #[test]
    fn sector_local_matches_the_region_id_convention() {
        // sector (167,96): sro.x = -167.5 * 1920, sro.z = 96.25 * 1920
        let sro = Vec3::new(-167.5 * REGION_SIZE, 0.0, 96.25 * REGION_SIZE);
        let (x, z) = sector_local(sro);
        assert!((x - 0.5 * REGION_SIZE).abs() < 0.5);
        assert!((z - 0.25 * REGION_SIZE).abs() < 0.5);
        assert_eq!(overworld_region_id(-sro.x, sro.z), Some(region_id(167, 96)));
    }
}
