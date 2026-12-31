//! What is seen on who uses an item (0x305C), such as the splash of a potion.
//!
//! `itemeffect.txt` goes first: it names rows of `skilleffect.txt` for the use of an item, and
//! others for when it is put on or taken off or its time runs out ([`show_worn_items`]). The kind
//! of an item picks rows else. One of another kind has rows under its own code name, or shows
//! nothing. A firework (3/3/6) has such rows too, but they are not seen on who uses it
//! ([`firework`]) [F OpenVSRO, e404152d5].

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use packets::agent::prelude::{EntityEquip, EntityUnequip, ItemUseEffect};
use packets::agent::spirit::DevilSpiritUpdate;
use sro_textdata::itemeffect::ItemMoment;

use super::firework;
use super::status::spawn_buff_auras;
use crate::assets::textdata::itemdata::ItemDataRow;
use crate::assets::textdata::skilleffect::SkillEntry;
use crate::commands::SkeletonBinding;
use crate::plugins::net::entities::NetworkEntities;
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::Player;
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

/// What `itemeffect.txt` has for the `item` at that `moment`.
fn named<'a>(tables: &'a Tables, item: &ItemDataRow, moment: ItemMoment) -> Option<&'a SkillEntry> {
    let rows = tables.item_effects.of(item.code_name(), moment)?;
    tables.skill_effects.get(rows)
}

/// What the use of the `item` shows on who uses it.
fn rows<'a>(tables: &'a Tables, item: &ItemDataRow) -> Option<&'a SkillEntry> {
    let effects = &tables.skill_effects;
    let of_kind = rows_of_kind(item.type_ids()?).and_then(|rows| effects.get(rows));
    let named = named(tables, item, ItemMoment::Used);
    named.or(of_kind).or_else(|| effects.get(item.code_name()))
}

/// The bodies that something is seen on.
#[derive(SystemParam)]
pub(crate) struct Bodies<'w, 's> {
    characters: Query<'w, 's, &'static Children>,
    skeletons: Query<'w, 's, &'static SkeletonBinding>,
    asset_server: Res<'w, AssetServer>,
    commands: Commands<'w, 's>,
}

impl Bodies<'_, '_> {
    /// What of `rows` lasts.
    pub(crate) fn show(&mut self, rows: &SkillEntry, who: Entity) -> Vec<Entity> {
        let parts = self.characters.get(who).into_iter().flatten();
        let mut bodies = parts.filter(|part| self.skeletons.contains(**part));
        let Some(&body) = bodies.next() else {
            return Vec::new();
        };
        let commands = &mut self.commands;
        spawn_buff_auras(rows, body, &self.skeletons, &self.asset_server, commands)
    }
}

pub(super) fn show_used_items(
    mut used: MessageReader<ItemUseEffect>,
    net: Res<NetworkEntities>,
    places: Query<&GlobalTransform>,
    tables: Res<Tables>,
    mut bodies: Bodies,
) {
    for used in used.read() {
        let who = net.get(used.unique_id);
        let item = tables.item_data.get(&(used.ref_id as i32));
        let Some((who, item)) = who.zip(item) else {
            continue;
        };
        if matches!(item.type_ids(), Some((3, 3, 6, _))) {
            if let Ok(place) = places.get(who) {
                let commands = &mut bodies.commands;
                let carrier = firework::light(item.code_name(), place, commands);
                firework::show_model(item, carrier, &bodies.asset_server, commands);
            }
        } else if let Some(rows) = rows(&tables, item) {
            bodies.show(rows, who);
        }
    }
}

/// Everybody sees how one puts an item on or takes it off, and the player alone how the time of
/// a devil's spirit runs out.
pub(super) fn show_worn_items(
    mut put_on: MessageReader<EntityEquip>,
    mut taken_off: MessageReader<EntityUnequip>,
    mut spirits: MessageReader<DevilSpiritUpdate>,
    player: Query<(Entity, &Inventory), With<Player>>,
    net: Res<NetworkEntities>,
    tables: Res<Tables>,
    mut bodies: Bodies,
) {
    let put_on = put_on.read();
    let put_on = put_on.map(|on| (on.unique_id, on.ref_id, ItemMoment::PutOn));
    let taken_off = taken_off.read();
    let taken_off = taken_off.map(|off| (off.unique_id, off.ref_id, ItemMoment::TakenOff));
    let for_all = put_on.chain(taken_off);
    let for_all = for_all.filter_map(|(who, item, moment)| Some((net.get(who)?, item, moment)));
    let over = spirits.read().filter_map(|update| {
        let DevilSpiritUpdate::Over { slot } = *update else {
            return None;
        };
        let (player, bag) = player.single().ok()?;
        Some((player, bag.in_any(slot)?.ref_id, ItemMoment::TimeOver))
    });
    for (who, ref_id, moment) in for_all.chain(over) {
        let item = tables.item_data.get(&(ref_id as i32));
        if let Some(rows) = item.and_then(|item| named(&tables, item, moment)) {
            bodies.show(rows, who);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use bevy::app::TaskPoolPlugin;
    use bevy::asset::AssetPlugin;
    use sro_textdata::itemeffect::ItemEffects;

    use super::firework::Firework;
    use super::*;
    use crate::assets::bsr::resource::SroResource;
    use crate::assets::efp::JMXVEFF;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::test_row;
    use crate::plugins::net::entities::NetworkId;
    use crate::plugins::net::inventory::test::equipment;
    use crate::plugins::textdata::{ClientItemData, ClientSkillEffects};

    const HERB: u32 = 4;
    const FIREWORK: u32 = 63;
    const GRASS: u32 = 7552;
    const LONGER_BERSERK: u32 = 23938;
    const BERSERK: u32 = 24331;
    const SPIRIT: u32 = 24405;

    const SPIRIT_USED: &str = "ITEMSKILL_MALL_AVATAR_NASRUN_AWAKE";
    const SPIRIT_PUT_ON: &str = "ITEMSKILL_MALL_AVATAR_NASRUN_EQUIP";
    const SPIRIT_TAKEN_OFF: &str = "ITEMSKILL_MALL_AVATAR_NASRUN_UNEQUIP";
    const SPIRIT_OVER: &str = "ITEMSKILL_MALL_AVATAR_NASRUN_TIMEOUT";

    /// Six items of the user's data. The herb and the grass have no rows of their own.
    fn tables() -> Tables {
        let spirit = "ITEM_MALL_AVATAR_M_NASRUN";
        let items = [
            (HERB, "ITEM_ETC_HP_POTION_01", [3, 1, 1]),
            (FIREWORK, "ITEM_ETC_FIREWORK_BOOMB_R", [3, 6, 1]),
            (GRASS, "ITEM_COS_P_REVIVAL", [3, 1, 6]),
            (LONGER_BERSERK, "ITEM_ETC_INCREASE_HWAN_TIME_01", [3, 3, 10]),
            (BERSERK, "ITEM_ETC_E080723_HWAN_POTION", [3, 1, 8]),
            (SPIRIT, spirit, [1, 14, 1]),
        ];
        let rows = items.map(|(ref_id, name, [tid2, tid3, tid4])| {
            let mut fields = vec![String::from("0"); 161];
            fields[2] = name.to_string();
            for (field, id) in (9..).zip([3, tid2, tid3, tid4]) {
                fields[field] = id.to_string();
            }
            (ref_id as i32, test_row(fields))
        });
        let moments = [
            (SPIRIT_PUT_ON, 0),
            (SPIRIT_TAKEN_OFF, 1),
            (SPIRIT_USED, 2),
            (SPIRIT_OVER, 3),
        ];
        let moments = moments.map(|(effect, moment)| format!("{spirit}\t{effect}\t{moment}\t"));
        let moments = format!("#section\titemcodename\n{}", moments.join("\n"));
        let shown = [
            "SYSTEM_HPPOTION",
            "SYSTEM_RETURNSCROLL",
            "ITEM_ETC_FIREWORK_BOOMB_R",
            "ITEM_ETC_INCREASE_HWAN_TIME_01",
            "ITEM_ETC_E080723_HWAN_POTION",
            SPIRIT_PUT_ON,
            SPIRIT_TAKEN_OFF,
            SPIRIT_USED,
            SPIRIT_OVER,
        ];
        Tables {
            item_data: ClientItemData::from_data(ItemData(rows.into())),
            item_effects: ItemEffects::parse(&moments).unwrap(),
            skill_effects: ClientSkillEffects::from_emissions(
                &shown.map(|of| [of, "ACT_S", "shown.efp", "none"]),
            ),
            ..default()
        }
    }

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<JMXVEFF>()
            .init_asset::<SroResource>()
            .init_resource::<NetworkEntities>()
            .insert_resource(tables())
            .add_message::<DevilSpiritUpdate>()
            .add_message::<EntityEquip>()
            .add_message::<EntityUnequip>()
            .add_message::<ItemUseEffect>()
            .add_systems(Update, (show_used_items, show_worn_items));
        app
    }

    /// A character, and its body.
    fn character(app: &mut App, unique_id: u32) -> (Entity, Entity) {
        let world = app.world_mut();
        let character = world.spawn((NetworkId(unique_id), Transform::default()));
        let character = character.id();
        let body = SkeletonBinding {
            bones: HashMap::new(),
            bind_poses: HashMap::new(),
        };
        (character, world.spawn((body, ChildOf(character))).id())
    }

    fn seen_on(app: &App, body: Entity) -> usize {
        let seen = app.world().get::<Children>(body);
        seen.map_or(0, |seen| seen.len())
    }

    #[test]
    fn the_kind_of_an_item_goes_before_its_name_and_itemeffect_before_both() {
        let tables = tables();
        let shown = |ref_id: u32| {
            let item = tables.item_data.get(&(ref_id as i32)).unwrap();
            rows(&tables, item).map(|rows| rows.aniset.codename.as_str())
        };
        assert_eq!(shown(HERB), Some("SYSTEM_HPPOTION"));
        assert_eq!(shown(LONGER_BERSERK), Some("SYSTEM_RETURNSCROLL"));
        assert_eq!(shown(BERSERK), Some("ITEM_ETC_E080723_HWAN_POTION"));
        assert_eq!(shown(GRASS), None);
        assert_eq!(shown(SPIRIT), Some(SPIRIT_USED));
    }

    /// The splash of the herb is on the player, the firework beside.
    #[test]
    fn another_player_is_seen_drinking() {
        let mut app = app();
        let (_, body) = character(&mut app, 7);
        for (unique_id, ref_id, seen, lit) in
            [(8, FIREWORK, 0, 0), (7, FIREWORK, 0, 1), (7, HERB, 1, 1)]
        {
            let used = ItemUseEffect { unique_id, ref_id };
            app.world_mut().write_message(used);
            app.update();
            assert_eq!(seen_on(&app, body), seen);
            let mut fireworks = app.world_mut().query::<&Firework>();
            assert_eq!(fireworks.iter(app.world()).count(), lit);
        }
    }

    #[test]
    fn a_devils_spirit_is_seen_coming_and_going_and_the_end_of_ones_own() {
        let mut app = app();
        let (_, other) = character(&mut app, 8);
        let (player, own) = character(&mut app, 7);
        let mut spirit = equipment(4, 0);
        spirit.ref_id = SPIRIT;
        let mut bag = Inventory {
            avatar_slots: vec![None; 5],
            ..default()
        };
        bag.avatar_slots[4] = Some(spirit);
        app.world_mut().entity_mut(player).insert((Player, bag));

        app.world_mut().write_message(EntityEquip {
            unique_id: 8,
            slot: 4,
            ref_id: SPIRIT,
            opt_level: None,
        });
        app.update();
        assert_eq!((seen_on(&app, other), seen_on(&app, own)), (1, 0));
        app.world_mut().write_message(EntityUnequip {
            unique_id: 8,
            slot: 4,
            ref_id: SPIRIT,
        });
        app.update();
        assert_eq!((seen_on(&app, other), seen_on(&app, own)), (2, 0));
        let over = DevilSpiritUpdate::Over { slot: 4 };
        app.world_mut().write_message(over);
        app.update();
        assert_eq!((seen_on(&app, other), seen_on(&app, own)), (2, 1));
    }
}
