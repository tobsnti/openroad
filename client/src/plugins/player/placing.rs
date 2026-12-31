//! Where an item of a fortress war builds: the free place of its kind that is nearest to the
//! player.
//!
//! Idea: the player names no place, the world has them. The places are fixed in the data
//! ([`FortressPlaces`]), and what stands on one is what the world already shows: a
//! [`SiegeStructure`] with its number. So the choice is the places of the kind that the item
//! builds, which nothing stands on, within the item's reach, and the nearest of them. The
//! original shows every such place and has the player click one; this takes the nearest.
//!
//! A guard has no such place, but stands on any spot of the fortress. The original shows it under
//! the pointer until the player clicks; this takes the spot that the pointer is on already.
//!
//! [`FortressPlaces`]: crate::assets::textdata::siegeplaces::FortressPlaces

use bevy::ecs::system::SystemParam;
use bevy::picking::hover::HoverMap;
use bevy::prelude::*;

use super::structure::SiegeStructure;
use super::Player;
use crate::assets::textdata::characterdata::StructureKind;
use crate::assets::textdata::itemdata::ItemDataRow;
use crate::assets::textdata::siegeplaces::BuildPlace;
use crate::plugins::cursor::{pointer_over_ui, GameCursorCamera};
use crate::plugins::error_text::Refusal;
use crate::plugins::nav::NavMeshRaycast;
use crate::plugins::net::entities::EntityVitals;
use crate::plugins::textdata::Tables;
use crate::plugins::world_origin::WorldOrigin;
use crate::scenes::game_scene::{server_position_to_sro, to_server_position};

/// What an item that builds is refused with where no free place of its kind is in its reach
/// [F OpenVSRO, e404152d5].
pub const NO_PLACE: Refusal = Refusal::ItemOperation(0x18D8);

/// A place is offered only this far inside the reach of the item: the original lists the
/// places within the reach less 5 units [F OpenVSRO, e404152d5].
const END_OF_REACH: f32 = 5.0;

/// The player, and the structures that stand on the places to build at.
#[derive(SystemParam)]
pub struct FreePlaces<'w, 's> {
    origin: Res<'w, WorldOrigin>,
    player: Query<'w, 's, &'static Transform, With<Player>>,
    structures: Query<'w, 's, (&'static SiegeStructure, Option<&'static EntityVitals>)>,
}

impl FreePlaces<'_, '_> {
    /// The fortress and the place that `item` builds at: the nearest free place of its kind
    /// within its reach of the player, which is measured on the ground.
    pub fn for_item(&self, tables: &Tables, item: &ItemDataRow) -> Option<(u32, u32)> {
        let kind = builds(tables, item)?;
        let reach = item.attack_reach()?;
        let player = self.player.single().ok()?;
        let from = self.origin.to_sro(player.translation).xz();
        let places = tables.fortress_places.of_kind(kind);
        let free = places.filter(|place| self.stands_free(place));
        let place = nearest(free, from, reach)?;
        Some((place.fortress_id, place.id))
    }

    fn stands_free(&self, place: &BuildPlace) -> bool {
        let standing = self.structures.iter();
        let mut on_it = standing.filter(|(structure, _)| structure.place() == place.id);
        on_it.all(|(structure, vitals)| is_open(structure, vitals))
    }
}

/// What tells the spot in the world that the player means.
#[derive(SystemParam)]
pub struct MeantSpot<'w, 's> {
    origin: Res<'w, WorldOrigin>,
    player: Query<'w, 's, &'static Transform, With<Player>>,
    cameras: Query<'w, 's, &'static GameCursorCamera>,
    ground: NavMeshRaycast<'w, 's>,
    hovered: Res<'w, HoverMap>,
    nodes: Query<'w, 's, (), With<Node>>,
}

impl MeantSpot<'_, '_> {
    /// The region and the spot in it that the pointer is on, or that the player stands on while
    /// the pointer is over a window, as when he uses an item in his bag.
    pub fn get(&self) -> Option<(u16, [f32; 3])> {
        let ray = self.cameras.iter().find_map(|camera| camera.cursor_ray);
        let ray = ray.filter(|_| !pointer_over_ui(Res::clone(&self.hovered), self.nodes));
        let spot = match ray.and_then(|ray| self.ground.cast(&ray)) {
            Some(hit) => hit.point,
            None => self.player.single().ok()?.translation,
        };
        let (region, x, y, z) = to_server_position(spot, &self.origin, None);
        Some((region, [x, y, z]))
    }
}

/// What the item builds: the kind of the structure that its first parameter names.
fn builds(tables: &Tables, item: &ItemDataRow) -> Option<StructureKind> {
    let id = tables.character_index.id(item.param_desc(1)?)?;
    tables.character_data.get(&id)?.structure_kind()
}

/// Whether a structure is the free place itself: a command post that has no HP yet. Whatever
/// else stands on a place, a barricade included, takes it.
fn is_open(structure: &SiegeStructure, vitals: Option<&EntityVitals>) -> bool {
    structure.kind() == StructureKind::CommandPost && vitals.is_none_or(|vitals| vitals.hp == 0)
}

/// Where a place is on the ground, as every position of the client is counted.
fn ground(place: &BuildPlace) -> Vec2 {
    let [x, y, z] = place.at;
    server_position_to_sro(place.region, x, y, z).xz()
}

/// The place nearest to `from` among those within `reach` of it.
fn nearest<'a>(
    places: impl Iterator<Item = &'a BuildPlace>,
    from: Vec2,
    reach: f32,
) -> Option<&'a BuildPlace> {
    let measured = places.map(|place| (place, ground(place).distance(from)));
    let in_reach = measured.filter(|(_, away)| *away <= reach - END_OF_REACH);
    let best = in_reach.min_by(|(_, one), (_, other)| one.total_cmp(other));
    best.map(|(place, _)| place)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(id: u32, x: f32) -> BuildPlace {
        BuildPlace {
            id,
            fortress_id: 1,
            kind: StructureKind::Barricade,
            shows: String::new(),
            region: 0x4647,
            at: [x, 0.0, 200.0],
        }
    }

    /// The player stands where a place at `x` would.
    fn standing_at(x: f32) -> Vec2 {
        ground(&place(0, x))
    }

    /// The nearest of the places within reach, and none where all are too far.
    #[test]
    fn the_nearest_place_in_reach_is_the_one_to_build_at() {
        let places = [place(1, 100.0), place(2, 150.0), place(3, 400.0)];
        let build_from = |x, reach| {
            let found = nearest(places.iter(), standing_at(x), reach);
            found.map(|place| place.id)
        };
        assert_eq!(build_from(130.0, 100.0), Some(2));
        assert_eq!(build_from(110.0, 100.0), Some(1));
        assert_eq!(build_from(250.0, 100.0), None);
    }

    /// A place near the end of the reach is not offered, as in the original.
    #[test]
    fn a_place_at_the_end_of_the_reach_is_not_offered() {
        let places = [place(1, 100.0)];
        let build_from = |away: f32| {
            let found = nearest(places.iter(), standing_at(100.0 + away), 100.0);
            found.map(|place| place.id)
        };
        assert_eq!(build_from(94.0), Some(1));
        assert_eq!(build_from(96.0), None);
    }

    /// A command post place is free until a post with HP stands on it. Whatever stands on a
    /// barricade place takes it, a destroyed barricade too.
    #[test]
    fn only_a_command_post_without_hp_leaves_its_place_free() {
        let hp = |hp| {
            Some(EntityVitals {
                hp,
                max_hp: 300_000,
            })
        };
        let post = SiegeStructure::new(127, 0, StructureKind::CommandPost);
        let barricade = SiegeStructure::new(109, 0, StructureKind::Barricade);
        assert!(is_open(&post, None));
        assert!(is_open(&post, hp(0).as_ref()));
        assert!(!is_open(&post, hp(300_000).as_ref()));
        assert!(!is_open(&barricade, None));
        assert!(!is_open(&barricade, hp(0).as_ref()));
    }
}
