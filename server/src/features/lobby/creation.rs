//! Making a character (0x7007 action 1), and asking whether a name is free
//! (action 4). The checks, their order and their codes are the original's
//! [F OpenVSRO, e404152d5].

use packets::agent::prelude::CharacterCreate;
use sro_textdata::itemdata::ItemDataRow;

use crate::features::inventory::api as inventory;
use crate::features::travel::api as travel;
use crate::names;
use crate::refdata::RefData;
use crate::store::{Character, Item, Position};
use crate::values::WEAPON_SLOT;
use crate::world::{SessionId, World};

/// The characters of an account, with the deleted ones that can be taken back.
const MOST: usize = 4;

const NOT_TO_START_WITH: u16 = 0x403;
const NO_WEAPON: u16 = 0x404;
const TOO_MANY: u16 = 0x405;
const NAME_LENGTH: u16 = 0x40C;
const NAME_NOT_ALLOWED: u16 = 0x40D;
const NAME_TAKEN: u16 = 0x410;

/// What the country of its model gives a new character [F OpenVSRO, e404152d5].
pub(super) struct Origin {
    /// The places around one of which it stands, by chance.
    starts: [(u16, [f32; 3]); 3],
    /// All at level 0.
    masteries: &'static [u32],
    /// What comes with a weapon for one hand.
    pub shield: &'static str,
    /// The gate building of its start town, which a return scroll takes it to
    /// (`teleportbuilding.txt`: Jangan 2094, Constantinople 19554) [V PK2].
    pub gate: u32,
}

/// China and Europe, by their numbers. Eight of ten first entries of Chinese characters stood
/// within 24 units of a place, on these heights and facing anywhere, with these masteries
/// [V capture, peer vSRO].
pub(super) const ORIGINS: [Origin; 2] = [
    Origin {
        starts: [
            (0x62A8, [960.0, 20.0, 420.0]),
            (0x62A8, [958.0, 40.0, 1087.0]),
            (0x61A8, [951.0, 0.0, 170.0]),
        ],
        masteries: &[257, 258, 259, 273, 274, 275, 276],
        shield: "ITEM_CH_SHIELD_01_A_DEF",
        gate: 2094,
    },
    Origin {
        starts: [
            (0x6B4F, [1205.0, 80.0, 396.0]),
            (0x694D, [1466.0, 79.0, 1488.0]),
            (0x694D, [1466.0, 79.0, 1488.0]),
        ],
        masteries: &[513, 514, 515, 516, 517, 518],
        shield: "ITEM_EU_SHIELD_01_A_DEF",
        gate: 19554,
    },
];

/// Where the chosen chest, legs, boots and weapon go.
const SLOTS: [u8; 4] = [1, 4, 5, WEAPON_SLOT];
const OFF_HAND_SLOT: u8 = 7;

/// What comes with a bow and with a crossbow [F OpenVSRO, e404152d5].
pub(super) const ARROWS: (&str, u16) = ("ITEM_ETC_AMMO_ARROW_01_DEF", 250);
pub(super) const BOLTS: (&str, u16) = ("ITEM_ETC_AMMO_BOLT_01_DEF", 250);

/// Whether a new character can be called `name`. Capitals make no other name here,
/// so that nobody passes for somebody else.
pub(super) fn check_name(world: &World, name: &str) -> Result<(), u16> {
    if !(2..=12).contains(&name.len()) {
        return Err(NAME_LENGTH);
    }
    if !names::is_allowed(name) {
        return Err(NAME_NOT_ALLOWED);
    }
    match world.character_named(name) {
        Some(_) => Err(NAME_TAKEN),
        None => Ok(()),
    }
}

pub(super) fn create(
    world: &mut World,
    session: SessionId,
    wish: &CharacterCreate,
) -> Result<(), u16> {
    if world.characters(session).count() >= MOST {
        return Err(TOO_MANY);
    }
    let refdata = world.refdata();
    let model = refdata.character(wish.ref_obj_id);
    let country = refdata.country(wish.ref_obj_id).map(usize::from);
    let origin = country.and_then(|country| ORIGINS.get(country));
    let Some(origin) = origin.filter(|_| model.is_some() && shaped(wish.scale)) else {
        return Err(NOT_TO_START_WITH);
    };
    let start = start(world, origin);
    let refdata = world.refdata();
    let mut character = Character::new(&wish.name, wish.ref_obj_id, wish.scale, start);
    let chosen = [wish.chest, wish.pants, wish.boots, wish.weapon];
    character.equipment = outfit(&character, refdata, chosen).ok_or(NOT_TO_START_WITH)?;
    let weapon = row(refdata, wish.weapon).ok_or(NO_WEAPON)?;
    check_name(world, &wish.name)?;

    let off_hand = other_hand(weapon, origin).and_then(|(code, count)| {
        let ref_id = refdata.item_named(code)?;
        Some(Item::new(OFF_HAND_SLOT, ref_id, count))
    });
    character.equipment.extend(off_hand);
    character.return_point = origin.gate;
    character.masteries = origin.masteries.iter().map(|id| (*id, 0)).collect();
    world.add_character(session, character);
    Ok(())
}

fn start(world: &mut World, origin: &Origin) -> Position {
    let chance = world.chance();
    let (region, [x, y, z]) = origin.starts[chance.usize(..origin.starts.len())];
    let place = Position::at(region, x, y, z).facing(chance.u16(..));
    travel::around(world, place)
}

/// Whether height and volume, a half of the byte each, are ones that the client
/// has to choose from. The original takes any [F OpenVSRO, e404152d5].
pub(super) fn shaped(scale: u8) -> bool {
    scale & 0xF <= 4 && scale >> 4 <= 4
}

/// The chosen items in their slots, without those that are 0. `None` if one is
/// nothing to start with, or if the armour is not all of one kind, which the
/// original notices after the name and refuses with 0x406 [F OpenVSRO,
/// e404152d5]. It has a table of what one can start with, which is not among
/// the client's data; there, the code names of such items end in `_DEF` [V
/// PK2].
pub(super) fn outfit(c: &Character, refdata: &RefData, chosen: [u32; 4]) -> Option<Vec<Item>> {
    let (mut worn, mut kinds) = (Vec::new(), Vec::new());
    for (slot, ref_id) in SLOTS.into_iter().zip(chosen) {
        if ref_id == 0 {
            continue;
        }
        let (item, row) = (Item::one(slot, ref_id), row(refdata, ref_id)?);
        if !row.code_name().ends_with("_DEF") || !inventory::fits(c, refdata, item, row) {
            return None;
        }
        let (_, _, kind, _) = row.type_ids()?;
        if slot != WEAPON_SLOT {
            kinds.push(kind);
        }
        worn.push(item);
    }
    kinds.dedup();
    (kinds.len() <= 1).then_some(worn)
}

fn other_hand(weapon: &ItemDataRow, origin: &Origin) -> Option<(&'static str, u16)> {
    const BOW: (u32, u32, u32, u32) = (3, 1, 6, 6);
    const CROSSBOW: (u32, u32, u32, u32) = (3, 1, 6, 12);
    match weapon.type_ids() {
        Some(BOW) => Some(ARROWS),
        Some(CROSSBOW) => Some(BOLTS),
        _ => (!weapon.is_two_handed()).then_some((origin.shield, 1)),
    }
}

fn row(refdata: &RefData, ref_id: u32) -> Option<&ItemDataRow> {
    refdata.items().get(&i32::try_from(ref_id).ok()?)
}
