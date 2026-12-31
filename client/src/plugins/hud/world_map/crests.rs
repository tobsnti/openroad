//! The crests on the fortresses of the map of the world [F OpenVSRO, e404152d5:
//! `CNIFWorldMap::LoadGuildMarks`]: under a fortress hangs a frame with the crest of the union
//! that holds it and, right of that, the one of the guild. One without a crest has no frame.

use bevy::prelude::*;

use crate::assets::crb::CREST_SIDE;
use crate::assets::textdata::worldmap::MapDef;
use crate::plugins::hud::game_window::art_piece;
use crate::plugins::hud::world_map::ui::map_part;
use crate::plugins::net::guild::crest::CrestPictures;
use crate::plugins::net::siege::FortressHolders;
use crate::plugins::textdata::Tables;

/// The frames for one crest and for two: their picture, their width and their height.
const FRAMES: [(&str, f32, f32); 2] = [
    (
        "media://interface/worldmap/map/fort_worldmap_iconbox1.ddj",
        28.0,
        32.0,
    ),
    (
        "media://interface/worldmap/map/fort_worldmap_iconbox2.ddj",
        44.0,
        32.0,
    ),
];

/// How far inside of the frame the crests begin, from the left and from above.
const INSET: f32 = 6.0;

/// The crests of each fortress that has some, in their order, and the point of `map` that they
/// hang from by the middle of their frame.
fn crests<'a>(
    tables: &Tables,
    holders: &FortressHolders,
    pictures: &'a CrestPictures,
    map: &MapDef,
) -> Vec<(Vec2, Vec<&'a Handle<Image>>)> {
    let fortresses = tables.fortresses.rows().iter();
    let crests = fortresses.filter_map(|fortress| {
        let place = tables.fortress_rewards.get(&fortress.codename)?;
        let [guild, union] = pictures.of(holders.of(fortress.id)?.crests);
        let crests: Vec<_> = union.into_iter().chain(guild).collect();
        (!crests.is_empty()).then(|| (place.map_px(map), crests))
    });
    crests.collect()
}

pub(super) fn spawn_crests(
    canvas: &mut ChildSpawnerCommands,
    (tables, holders, pictures): (&Tables, &FortressHolders, &CrestPictures),
    map: &MapDef,
    s: f32,
    asset_server: &AssetServer,
) {
    let art = |image, rect| art_piece(image, NodeImageMode::Stretch, rect, s);
    for (at, crests) in crests(tables, holders, pictures, map) {
        let (path, width, height) = FRAMES[crests.len() - 1];
        // the frame keeps its size, so it hangs from a point that moves with the map
        let point = map_part(at, Vec2::ZERO, Vec2::new(map.logical_w, map.logical_h));
        let point = canvas.spawn((point, Pickable::IGNORE)).id();
        let frame = (-width / 2.0, 0.0, width, height);
        let mut frame = canvas.spawn(art(asset_server.load(path), frame));
        frame.insert(ChildOf(point)).with_children(|frame| {
            let side = CREST_SIDE as f32;
            for (n, crest) in crests.into_iter().enumerate() {
                let left = INSET + n as f32 * side;
                frame.spawn(art(crest.clone(), (left, INSET, side, side)));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use sro_textdata::worldmap::WorldMapTable;
    use sro_textdata::Table;

    use super::*;
    use crate::assets::textdata::siegefortressreward::FortressRewardTable;
    use crate::plugins::net::guild::crest::tests::pictures_of;
    use crate::plugins::net::guild::crest::Crests;

    const WORLD: &str = "#section\tWLocalmap\t\t\n\
        0\t0\tW\tinterface\\worldmap\\map\\map_world_\t128\t128\t128\t128\t4224\t1408\t46\t113\t177\t70\t0\t192\t192\t0\txxx\tUIIT_PAG_WORLDMAP\t0\t4x4\t\n";
    const FORTRESS: &str = "1\t1\tFORTRESS_JANGAN\t\tSN_A\tGATE\t0\t0\t0\t0\t0\t0\t\t\n";
    const PLACE: &str = "1\tFORTRESS_JANGAN\tRN_CH_JANGAN\t168\t91\t3\t15\n";

    /// The map begins at the region (46, 113), and a region is 32 pixels wide.
    #[test]
    fn a_fortress_wears_the_crest_of_the_union_before_that_of_the_guild() {
        let maps = WorldMapTable::parse(WORLD, "").unwrap();
        let tables = Tables {
            fortresses: Table::parse(FORTRESS).unwrap(),
            fortress_rewards: FortressRewardTable::parse(PLACE).unwrap(),
            ..default()
        };
        let mut images = Assets::<Image>::default();
        let [guild, union] = [2, 3].map(|number| (number, images.add(Image::default())));
        let pictures = pictures_of(guild.clone(), union.clone());
        let on_map = |crests| {
            let holders = FortressHolders::with(1, "Reds", "Hero").wearing(1, crests);
            let all = super::crests(&tables, &holders, &pictures, maps.map(0).unwrap());
            let all = all.into_iter().map(|(at, crests)| {
                let crests: Vec<_> = crests.into_iter().cloned().collect();
                (at.round(), crests)
            });
            all.collect::<Vec<_>>()
        };
        let at = Vec2::new(3907.0, 719.0);
        let mut worn = Crests {
            guild: Some(2),
            union: Some(3),
        };
        assert_eq!(on_map(worn), [(at, vec![union.1, guild.1.clone()])]);
        worn.union = None;
        assert_eq!(on_map(worn), [(at, vec![guild.1])]);
        assert_eq!(on_map(Crests::default()), []);
    }
}
