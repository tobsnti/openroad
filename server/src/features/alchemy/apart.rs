//! Taking equipment apart: it becomes elements of its degree and, if it is dear
//! enough, stones. That takes some rondo and happens at once. No capture has it, so
//! the checks, their codes, the numbers, the chances and the order of the packets are
//! the original's [F OpenVSRO, e404152d5].
//!
//! One thing is missing here: nothing comes of the original's grade of an item, whose
//! table the game data do not have.

use fastrand::Rng;
use packets::agent::alchemy::{
    AlchemyDismantleRequest, AlchemyDismantleResponse, ALCHEMY_RESULT_ERROR,
};
use packets::Packet;
use sro_textdata::itemdata::{ItemDataRow, RONDO};
use sro_textdata::magicoption::{NOT_REPARABLE, REPAIR};

use super::answer::{take, tell_left};
use super::assimilation::new_stone;
use super::codes::{
    AVATAR, MORE_THAN_ONE, NASRUN, NOTHING_NAMED, NOT_ENOUGH_RONDO, NOT_POSSIBLE,
    NO_ROOM_IN_THE_BAG, REINFORCED, UNREPAIRABLE, WRONG_KIND,
};
use super::stuff::in_bag;
use crate::blue;
use crate::drops::{weighted, Kind};
use crate::features::inventory::api as inventory;
use crate::refdata::RefData;
use crate::store::{Item, BAG_START};
use crate::world::{Reason, SessionId, World};

const ELEMENTS: [&str; 4] = ["EARTH", "WATER", "FIRE", "WIND"];

/// Two pairs of different elements come of it. For each element, this much of the
/// price at least, five percent more at most, and so much more for each plus, all in
/// thousandths, buys as many as there are.
const PAIRS: [(u64, u64); 2] = [(150, 25), (100, 20)];

/// What a stone of each degree counts for, from the first on, in hundreds of gold.
const STONES: [u64; 12] = [
    18750, 34950, 53700, 72340, 91150, 114280, 137690, 164830, 193830, 225240, 258180, 294706,
];

/// The most stones of a kind.
const MOST_STONES: u64 = 2;

/// 0x7157: the equipment in the named slot of the bag is taken apart.
pub(super) fn take_apart(
    world: &mut World,
    session: SessionId,
    request: AlchemyDismantleRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let error_code = run(world, session, uid, &request.slots).err();
    let result = error_code.map_or(1, |_| ALCHEMY_RESULT_ERROR);
    let answer = AlchemyDismantleResponse { result, error_code };
    world.send(session, Packet::AlchemyDismantleResponse(answer));
    Ok(())
}

/// The client is told of each thing that comes of it, then of the rondo and the
/// equipment that are gone.
fn run(world: &mut World, session: SessionId, uid: u32, slots: &[u8]) -> Result<(), u16> {
    let mut dice = world.chance().fork();
    let refdata = world.refdata();
    let bag = &world.player(uid).ok_or(NOT_POSSIBLE)?.character.bag;
    let (piece, row) = loaded(slots, bag, refdata)?;
    let rondo = stacks_with(RONDO, row.rondo(), bag, refdata).ok_or(NOT_ENOUGH_RONDO)?;
    let made = made(&piece, row, refdata, &mut dice).ok_or(NOT_POSSIBLE)?;
    stow_all(world, session, uid, made)?;
    for (serial, count) in rondo.into_iter().chain([(piece.serial, 1)]) {
        let left = take(world, uid, serial, count);
        tell_left(world, session, &left);
    }
    Ok(())
}

/// The one piece of equipment in `slots` and its row.
fn loaded<'a>(
    slots: &[u8],
    bag: &[Item],
    refdata: &'a RefData,
) -> Result<(Item, &'a ItemDataRow), u16> {
    let mut loaded = None;
    for slot in slots {
        let item = in_bag(*slot, bag)?;
        let row = refdata.item(item.ref_id).ok_or(WRONG_KIND)?;
        match row.type_ids() {
            Some((3, 1, 13, _)) => return Err(AVATAR),
            Some((3, 1, 14, _)) => return Err(NASRUN),
            Some((3, 1, tid3, _)) if tid3 != 7 => {}
            _ => return Err(WRONG_KIND),
        }
        if blue::has(&item, NOT_REPARABLE, refdata) {
            return Err(UNREPAIRABLE);
        }
        if blue::has(&item, REPAIR, refdata) {
            return Err(REINFORCED);
        }
        if loaded.replace((item, row)).is_some() {
            return Err(MORE_THAN_ONE);
        }
    }
    loaded.ok_or(NOTHING_NAMED)
}

/// All of what alchemy `made` goes into the bag of the character `uid`, and its client is
/// told of it, or nothing does.
pub(super) fn stow_all(
    world: &mut World,
    session: SessionId,
    uid: u32,
    made: Vec<Item>,
) -> Result<(), u16> {
    let character = &world.player(uid).ok_or(NOT_POSSIBLE)?.character;
    let mut bag = character.bag.clone();
    for item in &made {
        let slots = BAG_START..character.inventory_size;
        let most = world.refdata().max_stack(item.ref_id);
        inventory::add(&mut bag, slots, most, *item).map_err(|_| NO_ROOM_IN_THE_BAG)?;
    }
    for item in made {
        let got = inventory::stow(world, uid, item, inventory::GIVEN)?;
        inventory::tell_given(world, session, &got);
    }
    Ok(())
}

/// The stacks that `needed` pieces of the rondo of this name come from, by their serial
/// numbers, and how many each gives: that in the first slot first. `None` if there are too
/// few.
pub(super) fn stacks_with(
    rondo: &str,
    mut needed: u64,
    bag: &[Item],
    refdata: &RefData,
) -> Option<Vec<(u64, u16)>> {
    let rondo = refdata.item_named(rondo)?;
    let mut stacks: Vec<&Item> = bag.iter().filter(|item| item.ref_id == rondo).collect();
    stacks.sort_by_key(|stack| stack.slot);
    let mut used = Vec::new();
    for stack in stacks {
        let count = u64::from(stack.count).min(needed) as u16;
        if count > 0 {
            used.push((stack.serial, count));
            needed -= u64::from(count);
        }
    }
    (needed == 0).then_some(used)
}

/// `count` pieces of `item`, no more in a stack than one slot holds.
pub(super) fn in_stacks(item: u32, mut count: u64, refdata: &RefData) -> Vec<Item> {
    let most = u64::from(refdata.max_stack(item).max(1));
    let mut stacks = Vec::new();
    while count > 0 {
        let stack = count.min(most);
        stacks.push(Item::new(0, item, stack as u16));
        count -= stack;
    }
    stacks
}

/// What `piece` becomes, `None` if the data have no elements of its degree. Attribute
/// stones come of its price alone, magic stones of the places its blue values take too.
pub(super) fn made(
    piece: &Item,
    row: &ItemDataRow,
    refdata: &RefData,
    dice: &mut Rng,
) -> Option<Vec<Item>> {
    let degree = row.degree()?;
    let mut made = Vec::new();
    for (least, per_plus) in PAIRS {
        let mut elements = ELEMENTS;
        dice.shuffle(&mut elements);
        for element in &elements[..2] {
            let code = format!("ITEM_ETC_ARCHEMY_ELEMENT_{element}_{degree:02}");
            let element = refdata.item_named(&code)?;
            let price = refdata.item(element)?.price().max(1);
            let share = least + 10 * dice.u64(0..=5) + per_plus * u64::from(piece.plus);
            let count = row.price() * share / (1000 * price) + 1;
            made.extend(in_stacks(element, count, refdata));
        }
    }
    let worth = *STONES.get(degree as usize - 1)?;
    let places = blue::places_taken(piece) as u64;
    for (kind, times) in [(Kind::AttrStone, 1), (Kind::MagicStone, places)] {
        let count = dice.u64(5..=10) * times * row.price() / (100 * worth);
        let stones = refdata.drops().items(kind, 0, degree);
        for _ in 0..count.min(MOST_STONES) {
            let at = weighted(stones.iter().map(|stone| stone.weight as f32), dice);
            made.extend(at.map(|at| new_stone(stones[at].item, &[2, 3], refdata, dice)));
        }
    }
    Some(made)
}
