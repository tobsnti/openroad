//! Making a character (0x7007 action 1), and asking whether a name is free
//! (action 4). The checks, their order and their codes are the original's
//! [F OpenVSRO, e404152d5].

use packets::agent::prelude::CharacterCreate;
use sro_textdata::itemdata::ItemDataRow;

use super::tables::Lobby;
use crate::features::inventory::api as inventory;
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

pub(super) const CHINA: u8 = 0;

/// Where a Chinese character starts, at one of three places by chance [F
/// OpenVSRO, e404152d5]. Eight of ten first entries stood within 24 units of
/// one of them, on these heights and facing anywhere [V capture, peer vSRO].
const STARTS: [(u16, [f32; 3]); 3] = [
    (0x62A8, [960.0, 20.0, 420.0]),
    (0x62A8, [958.0, 40.0, 1087.0]),
    (0x61A8, [951.0, 0.0, 170.0]),
];

/// The Chinese masteries, all at level 0 at first [V capture, peer vSRO].
const MASTERIES: [u32; 7] = [257, 258, 259, 273, 274, 275, 276];

/// Where the chosen chest, legs, boots and weapon go.
const SLOTS: [u8; 4] = [1, 4, 5, WEAPON_SLOT];
const OFF_HAND_SLOT: u8 = 7;

/// What comes with a weapon for one hand, and what with a bow [F OpenVSRO,
/// e404152d5].
pub(super) const SHIELD: (&str, u16) = ("ITEM_CH_SHIELD_01_A_DEF", 1);
pub(super) const ARROWS: (&str, u16) = ("ITEM_ETC_AMMO_ARROW_01_DEF", 250);

/// Whether a new character can be called `name`. What it may consist of is the
/// smallest of the six tables in the client's `abusefilter.txt` [V PK2]; which
/// one the original's servers go by is [U]. Capitals make no other name here,
/// so that nobody passes for somebody else.
pub(super) fn check_name(world: &World, name: &str) -> Result<(), u16> {
    if !(2..=12).contains(&name.len()) {
        return Err(NAME_LENGTH);
    }
    let allowed = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    if !name.bytes().all(allowed) {
        return Err(NAME_NOT_ALLOWED);
    }
    let names = &world.state::<Lobby>().names;
    match names.contains(&name.to_ascii_lowercase()) {
        true => Err(NAME_TAKEN),
        false => Ok(()),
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
    let start = start(world);
    let refdata = world.refdata();
    let model = refdata.character(wish.ref_obj_id);
    if model.is_none() || refdata.country(wish.ref_obj_id) != Some(CHINA) || !shaped(wish.scale) {
        return Err(NOT_TO_START_WITH);
    }
    let mut character = Character::new(&wish.name, wish.ref_obj_id, wish.scale, start);
    let chosen = [wish.chest, wish.pants, wish.boots, wish.weapon];
    character.equipment = outfit(&character, refdata, chosen).ok_or(NOT_TO_START_WITH)?;
    let weapon = row(refdata, wish.weapon).ok_or(NO_WEAPON)?;
    check_name(world, &wish.name)?;

    let off_hand = other_hand(weapon).and_then(|(code, count)| {
        let ref_id = refdata.item_named(code)?;
        Some(Item::new(OFF_HAND_SLOT, ref_id, count))
    });
    character.equipment.extend(off_hand);
    character.masteries = MASTERIES.map(|id| (id, 0)).to_vec();
    let name = wish.name.to_ascii_lowercase();
    world.state_mut::<Lobby>().names.insert(name);
    world.add_character(session, character);
    Ok(())
}

fn start(world: &mut World) -> Position {
    let chance = world.chance();
    let (region, [x, y, z]) = STARTS[chance.usize(..STARTS.len())];
    Position {
        region,
        x,
        y,
        z,
        heading: chance.u16(..),
    }
}

/// Whether height and volume, a half of the byte each, are ones that the client
/// has to choose from. The original takes any [F OpenVSRO, e404152d5].
fn shaped(scale: u8) -> bool {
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

fn other_hand(weapon: &ItemDataRow) -> Option<(&'static str, u16)> {
    const BOW: (u32, u32, u32, u32) = (3, 1, 6, 6);
    match weapon.type_ids() {
        Some(BOW) => Some(ARROWS),
        _ => (!weapon.is_two_handed()).then_some(SHIELD),
    }
}

fn row(refdata: &RefData, ref_id: u32) -> Option<&ItemDataRow> {
    refdata.items().get(&i32::try_from(ref_id).ok()?)
}
