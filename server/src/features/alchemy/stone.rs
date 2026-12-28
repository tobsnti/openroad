//! What comes of an attribute stone when it runs.

use packets::agent::alchemy::{AlchemyReinforceResponse, ALCHEMY_ERROR_STONE_FAILED};
use sro_textdata::itemdata::{with_roll, HIGHEST_ROLL};

use super::answer::{changed, ran, refuse};
use super::codes::{ELIXIR_NOT_LOADED, EQUIPMENT_NOT_LOADED, STONE_MISMATCH};
use super::stuff::{find, Stuff};
use super::Kind;
use crate::durability::keep_left;
use crate::refdata::RefData;
use crate::store::Item;
use crate::world::{SessionId, World};

/// What a draw of 0 to 5 makes of a roll, in percent of the highest.
const STEPS: [u32; 6] = [0, 23, 43, 63, 83, 100];

/// The `Rarity` of a sealed item.
const SEALED: u8 = 2;

/// Runs the stone of `stuff` for the character `uid`. If it takes, the white value
/// it is for gets another roll, better or worse. The stone is used up either way,
/// but not if it is not for this item, and the item never suffers.
pub(super) fn run(world: &mut World, session: SessionId, uid: u32, stuff: Stuff) {
    let bag = &world.player(uid).expect("in the game").character.bag;
    let stone = match Stone::of(stuff, bag, world.refdata()) {
        Ok(stone) => stone,
        Err(code) => return refuse(world, session, Kind::AttributeStone, code),
    };
    let dice = world.chance();
    let ack = if i64::from(dice.u8(..100)) <= stone.chance {
        let roll = new_roll(dice, stone.sealed);
        let mut equipment = stone.equipment;
        keep_left(&mut equipment, world.refdata(), |item| {
            item.variance = with_roll(item.variance, stone.place, roll);
        });
        changed(world, uid, true, equipment)
    } else {
        AlchemyReinforceResponse::refused(ALCHEMY_ERROR_STONE_FAILED)
    };
    ran(world, session, uid, Kind::AttributeStone, stuff.stone, ack);
}

/// A stone that is for the equipment it is used on.
struct Stone {
    equipment: Item,
    /// The place of the roll that it draws anew.
    place: usize,
    /// It takes if a draw of 0 to 99 is no higher.
    chance: i64,
    sealed: bool,
}

impl Stone {
    /// Of the items of `stuff` in `bag`, or the code of the refusal.
    fn of(stuff: Stuff, bag: &[Item], refdata: &RefData) -> Result<Stone, u16> {
        let find = |serial| find(serial, bag, refdata);
        let (equipment, row) = find(stuff.equipment).ok_or(EQUIPMENT_NOT_LOADED)?;
        let (_, stone) = find(stuff.stone).ok_or(ELIXIR_NOT_LOADED)?;
        if stone.param(1) != row.degree().map(i64::from) {
            return Err(STONE_MISMATCH);
        }
        Ok(Stone {
            equipment,
            place: row.rolled_by(stone).ok_or(STONE_MISMATCH)?,
            chance: stone.param(4).unwrap_or(0).clamp(5, 100),
            sealed: row.rarity() == SEALED,
        })
    }
}

/// The lowest of four draws, or of five for a `sealed` item, makes the roll. In the
/// original it is no higher than the number of blue values the item can have
/// either; those of the user's itemdata can have nine, but for the tools of the
/// fortress war, which can have none.
pub(super) fn new_roll(dice: &mut fastrand::Rng, sealed: bool) -> u8 {
    let draws = if sealed { 5 } else { 4 };
    let lowest = (0..draws).map(|_| dice.usize(..STEPS.len())).min();
    let percent = STEPS[lowest.expect("there are draws")];
    (u32::from(HIGHEST_ROLL) * percent / 100) as u8
}
