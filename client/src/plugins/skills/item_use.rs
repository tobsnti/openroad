//! What is seen on who uses an item (0x305C), such as the splash of a potion.
//!
//! The kind of an item picks rows of `skilleffect.txt`. One of another kind has rows under its
//! own code name, or shows nothing [F OpenVSRO, e404152d5]. Two things of the original are
//! missing: `itemeffect.txt`, which goes first and in the user's data names the Nasrun dresses
//! alone, and the object that a firework (3/3/6) is.

use bevy::prelude::*;
use packets::agent::prelude::ItemUseEffect;

use super::status::spawn_buff_auras;
use crate::assets::textdata::skilleffect::SkillEntry;
use crate::commands::SkeletonBinding;
use crate::plugins::net::entities::NetworkEntities;
use crate::plugins::textdata::Tables;

/// The rows for every item of a kind [F OpenVSRO, e404152d5].
fn rows_of_kind(type_ids: (u32, u32, u32, u32)) -> Option<&'static str> {
    match type_ids {
        (3, 3, 1, 1) => Some("SYSTEM_HPPOTION"),
        (3, 3, 1, 2) => Some("SYSTEM_MPPOTION"),
        (3, 3, 1, 3) => Some("SYSTEM_LIFE"),
        (3, 3, 1, 4) => Some("SYSTEM_COS_HPPOTION"),
        (3, 3, 1, 5) => Some("SYSTEM_COS_MPPOTION"),
        (3, 3, 1, 9) => Some("SYSTEM_COS_HGPPOTION"),
        (3, 3, 2, 1 | 6) => Some("PARAM_CURE_ALL"),
        (3, 3, 2, 7) => Some("STATUS_CURE_COS"),
        (3, 3, 3, _) => Some("SYSTEM_RETURNSCROLL"),
        _ => None,
    }
}

/// What the use of the item `ref_id` shows.
fn rows(tables: &Tables, ref_id: u32) -> Option<&SkillEntry> {
    let item = tables.item_data.get(&(ref_id as i32))?;
    let type_ids = item.type_ids()?;
    if matches!(type_ids, (3, 3, 6, _)) {
        return None;
    }
    let effects = &tables.skill_effects;
    let of_kind = rows_of_kind(type_ids).and_then(|rows| effects.get(rows));
    of_kind.or_else(|| effects.get(item.code_name()))
}

pub(super) fn show_used_items(
    mut used: MessageReader<ItemUseEffect>,
    net: Res<NetworkEntities>,
    children: Query<&Children>,
    skeletons: Query<&SkeletonBinding>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for used in used.read() {
        let who = net.get(used.unique_id);
        let children = who.and_then(|who| children.get(who).ok());
        let body = children.and_then(|of| of.iter().find(|child| skeletons.contains(*child)));
        if let Some((rows, body)) = rows(&tables, used.ref_id).zip(body) {
            spawn_buff_auras(rows, body, &skeletons, &asset_server, &mut commands);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use bevy::app::TaskPoolPlugin;
    use bevy::asset::AssetPlugin;

    use super::*;
    use crate::assets::efp::JMXVEFF;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::test_row;
    use crate::plugins::net::entities::NetworkId;
    use crate::plugins::textdata::{ClientItemData, ClientSkillEffects};

    const HERB: u32 = 4;
    const FIREWORK: u32 = 63;
    const GRASS: u32 = 7552;
    const LONGER_BERSERK: u32 = 23938;
    const BERSERK: u32 = 24331;

    /// Five items of the user's data. All but the herb and the grass have rows of their own.
    fn tables() -> Tables {
        let items = [
            (HERB, "ITEM_ETC_HP_POTION_01", [1, 1]),
            (FIREWORK, "ITEM_ETC_FIREWORK_BOOMB_R", [6, 1]),
            (GRASS, "ITEM_COS_P_REVIVAL", [1, 6]),
            (LONGER_BERSERK, "ITEM_ETC_INCREASE_HWAN_TIME_01", [3, 10]),
            (BERSERK, "ITEM_ETC_E080723_HWAN_POTION", [1, 8]),
        ];
        let rows = items.map(|(ref_id, name, [tid3, tid4])| {
            let mut fields = vec![String::from("0"); 161];
            fields[2] = name.to_string();
            for (field, id) in (9..).zip([3, 3, tid3, tid4]) {
                fields[field] = id.to_string();
            }
            (ref_id as i32, test_row(fields))
        });
        let shown = [
            "SYSTEM_HPPOTION",
            "SYSTEM_RETURNSCROLL",
            "ITEM_ETC_FIREWORK_BOOMB_R",
            "ITEM_ETC_INCREASE_HWAN_TIME_01",
            "ITEM_ETC_E080723_HWAN_POTION",
        ];
        Tables {
            item_data: ClientItemData::from_data(ItemData(rows.into())),
            skill_effects: ClientSkillEffects::from_emissions(
                &shown.map(|of| [of, "ACT_S", "shown.efp", "none"]),
            ),
            ..default()
        }
    }

    #[test]
    fn the_kind_of_an_item_goes_before_its_name() {
        let tables = tables();
        let shown = |ref_id| rows(&tables, ref_id).map(|rows| rows.aniset.codename.as_str());
        assert_eq!(shown(HERB), Some("SYSTEM_HPPOTION"));
        assert_eq!(shown(LONGER_BERSERK), Some("SYSTEM_RETURNSCROLL"));
        assert_eq!(shown(BERSERK), Some("ITEM_ETC_E080723_HWAN_POTION"));
        assert_eq!(shown(GRASS), None);
        assert_eq!(shown(FIREWORK), None);
    }

    #[test]
    fn another_player_is_seen_drinking() {
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<JMXVEFF>()
            .init_resource::<NetworkEntities>()
            .insert_resource(tables())
            .add_message::<ItemUseEffect>()
            .add_systems(Update, show_used_items);
        let other = app.world_mut().spawn(NetworkId(7)).id();
        let body = SkeletonBinding {
            bones: HashMap::new(),
            bind_poses: HashMap::new(),
        };
        let body = app.world_mut().spawn((body, ChildOf(other))).id();
        for (unique_id, seen) in [(8, 0), (7, 1)] {
            app.world_mut().write_message(ItemUseEffect {
                unique_id,
                ref_id: HERB,
            });
            app.update();
            let on_it = app.world().get::<Children>(body);
            assert_eq!(on_it.map_or(0, |on_it| on_it.len()), seen);
        }
    }
}
