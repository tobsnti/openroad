//! Making a stone: a tablet and the elements that it names become the attribute or magic
//! stone it is for. That needs no luck and happens at once. No capture has it, so the
//! checks, their codes and the order of the packets are the original's [F OpenVSRO,
//! e404152d5]. The same request takes material apart ([`disjoin`]).

use packets::agent::alchemy::{
    Alchemy7155Request, Alchemy7155Response, Alchemy7155Step, ALCHEMY_TYPE_DISJOIN,
    ALCHEMY_TYPE_MANUFACTURE,
};
use packets::Packet;
use sro_textdata::itemdata::ItemDataRow;

use super::answer::{take, tell_left};
use super::assimilation::new_stone;
use super::codes::{
    NOTHING_NAMED, NOT_ENOUGH_ELEMENTS, NOT_POSSIBLE, NO_ROOM_IN_THE_BAG, WRONG_KIND,
};
use super::disjoin;
use super::stuff::in_bag;
use crate::features::inventory::api as inventory;
use crate::refdata::RefData;
use crate::store::Item;
use crate::world::{Reason, SessionId, World};

/// Type ids.
pub(super) type Kind = (u32, u32, u32, u32);
const TABLET: Kind = (3, 3, 11, 3);
const ELEMENT: Kind = (3, 3, 11, 5);

/// 0x7155: a stone is made, or material is taken apart, or what still waits of that is
/// stopped. That is confirmed, whether anything waits or not. The original hears nothing
/// else while something does.
pub(super) fn make(
    world: &mut World,
    session: SessionId,
    request: Alchemy7155Request,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let done = match request {
        Alchemy7155Request::Close => {
            disjoin::stop(world, uid);
            Ok(Alchemy7155Step::Closed)
        }
        _ if disjoin::waits(world, uid) => return Err(Reason::Forbidden),
        Alchemy7155Request::Slots {
            alchemy_type: ALCHEMY_TYPE_MANUFACTURE,
            slots,
        } => run(world, session, uid, &slots),
        Alchemy7155Request::Slots {
            alchemy_type: ALCHEMY_TYPE_DISJOIN,
            slots,
        } => disjoin::begin(world, session, uid, &slots),
        _ => return Err(Reason::NotHandled),
    };
    world.send(session, answer(done));
    Ok(())
}

pub(super) fn answer(done: Result<Alchemy7155Step, u16>) -> Packet {
    Packet::Alchemy7155Response(match done {
        Ok(step) => Alchemy7155Response::Accepted(step),
        Err(code) => Alchemy7155Response::Refused { code },
    })
}

/// The client is told of the stone, then of the elements and the tablet that are gone.
fn run(
    world: &mut World,
    session: SessionId,
    uid: u32,
    slots: &[u8],
) -> Result<Alchemy7155Step, u16> {
    let mut dice = world.chance().fork();
    let refdata = world.refdata();
    let bag = &world.player(uid).ok_or(NOT_POSSIBLE)?.character.bag;
    let (first, others) = slots.split_first().ok_or(NOTHING_NAMED)?;
    let (tablet, row) = lying_in(*first, TABLET, bag, refdata)?;
    let elements = others
        .iter()
        .map(|slot| lying_in(*slot, ELEMENT, bag, refdata));
    let elements = elements.collect::<Result<Vec<_>, _>>()?;
    let used = stacks_for(row, &elements).ok_or(NOT_ENOUGH_ELEMENTS)?;
    let stone = row.param_desc(5).and_then(|code| refdata.item_named(code));
    let stone = new_stone(stone.ok_or(NOT_POSSIBLE)?, &[2], refdata, &mut dice);
    inventory::give(world, uid, stone).map_err(|_| NO_ROOM_IN_THE_BAG)?;
    for (serial, count) in used.into_iter().chain([(tablet.serial, 1)]) {
        let left = take(world, uid, serial, count);
        tell_left(world, session, &left);
    }
    let slot = tablet.slot;
    Ok(Alchemy7155Step::Ran { slot, count: 1 })
}

/// The item in `slot` of the bag, which is of this `kind`, and its row.
pub(super) fn lying_in<'a>(
    slot: u8,
    kind: Kind,
    bag: &[Item],
    refdata: &'a RefData,
) -> Result<(Item, &'a ItemDataRow), u16> {
    let item = in_bag(slot, bag)?;
    let row = refdata.item(item.ref_id);
    let row = row.filter(|row| row.type_ids() == Some(kind));
    Ok((item, row.ok_or(WRONG_KIND)?))
}

/// The stacks that the four elements of `tablet` come from, by their serial numbers, and
/// how many each gives. `None` if there is no stack with enough of one: two that have
/// enough together do not do.
fn stacks_for(tablet: &ItemDataRow, elements: &[(Item, &ItemDataRow)]) -> Option<Vec<(u64, u16)>> {
    let of = |n| {
        let code = tablet.param_desc(n)?;
        let count = u16::try_from(tablet.param(n)?).ok()?;
        let mut stacks = elements.iter().filter(|(_, row)| row.code_name() == code);
        let (stack, _) = stacks.find(|(stack, _)| stack.count >= count)?;
        Some((stack.serial, count))
    };
    (1..=4).map(of).collect()
}
