//! A stone runs. What it makes of its item is up to its kind.

use packets::agent::alchemy::{AlchemyReinforceResponse, ALCHEMY_ERROR_STONE_FAILED};
use sro_textdata::itemdata::ItemDataRow;

use super::answer::{changed, ran, refuse};
use super::assimilation::assimilate;
use super::codes::{ELIXIR_NOT_LOADED, EQUIPMENT_NOT_LOADED};
use super::stuff::find;
use super::Work;
use crate::refdata::RefData;
use crate::store::Item;
use crate::world::{SessionId, World};

/// What a stone makes of an item, by the row of the item and that of the stone: `None`
/// if it does not take, or the code of the refusal.
type Effect =
    fn(Item, &ItemDataRow, &ItemDataRow, &RefData, &mut fastrand::Rng) -> Result<Option<Item>, u16>;

/// Runs the stone of `work` for the character `uid`. It is used up whether it takes or
/// not, but not if it is refused, and the item is never destroyed.
pub(super) fn run(world: &mut World, session: SessionId, uid: u32, work: Work, effect: Effect) {
    let Work { kind, stuff, .. } = work;
    let mut dice = world.chance().fork();
    let bag = &world.player(uid).expect("in the game").character.bag;
    let refdata = world.refdata();
    let find = |serial, or| find(serial, bag, refdata).ok_or(or);
    let used = find(stuff.equipment, EQUIPMENT_NOT_LOADED).and_then(|(equipment, row)| {
        let (Item { plus, .. }, stone) = find(stuff.stone, ELIXIR_NOT_LOADED)?;
        let made = effect(equipment, row, stone, refdata, &mut dice)?;
        Ok(made.map(|made| assimilate(made, row, stone, plus, refdata, &mut dice)))
    });
    let ack = match used {
        Ok(Some(equipment)) => changed(world, uid, true, equipment),
        Ok(None) => AlchemyReinforceResponse::refused(ALCHEMY_ERROR_STONE_FAILED),
        Err(code) => return refuse(world, session, kind, code),
    };
    ran(world, session, uid, kind, stuff.stone, ack);
}

/// Whether `stone` takes: in `Param4` of a hundred cases, five at least, and in one
/// more by the comparison of the original.
pub(super) fn takes(stone: &ItemDataRow, dice: &mut fastrand::Rng) -> bool {
    let chance = stone.param(4).unwrap_or(0).clamp(5, 100);
    i64::from(dice.u8(..100)) <= chance
}
