//! What a character does with its bag. Using an item (0x704C) is answered the
//! way the vSRO server answers it: 0xB04C with the used slot, what is left of
//! the stack and the request's type word, then the item's effect on the user
//! (0x305C) for the clients that see it. What an item does is up to the module
//! that has its kind ([`Registrar::item_use`]). A return scroll is used here
//! ([`travel::start_scroll`]): it alone works before the answer.

use packets::agent::job::Job;
use packets::agent::prelude::{
    InventoryOperationResponse, InventoryOperationResult, ItemUseEffect, ItemUseRequest,
    ItemUseResponse, ITEM_USE_ERROR_ITEM_GONE,
};
use packets::Packet;

use crate::features::movement::api::{motion, Motion};
use crate::features::travel::api::{self as travel, Destination};
use crate::layer::Layer;
use crate::outfit::worn_suit;
use crate::registrar::{ItemUse, Phases, Registrar};
use crate::store::{Item, BAG_START};
use crate::waits;
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.handle(use_item, Phases::GAME);
}

/// The client's refusal for a slot outside the bag. The vSRO server sent it
/// for slots 0x00, 0x06 and 0xFF [V capture, peer vSRO]; the client shows no
/// text for it [V original handler].
const NOT_IN_BAG: u16 = 0x1806;

/// The client's refusal "cannot be used" [V original handler]. Which code the
/// vSRO server sends for an item that is not used is not recorded [U].
const CANNOT_BE_USED: u16 = 0x183E;

/// The refusal of a return scroll for a character that sits
/// [F OpenVSRO, e404152d5].
const SITS: u16 = 5;

/// The refusal of a return scroll while one works [F OpenVSRO, e404152d5].
const SCROLL_WORKS: u16 = 0x185D;

/// The refusal of a return scroll for who must walk ([`World::must_walk`])
/// [F OpenVSRO, e404152d5].
const MUST_WALK: u16 = 0x185F;

/// The refusal of a return scroll for a murderer [F OpenVSRO, e404152d5].
const MURDERER: u16 = 0x1875;

/// The refusal of a return scroll in the war for a fortress [F OpenVSRO, e404152d5].
const IN_A_WAR: u16 = 0x18EB;

/// The refusal of a return scroll for who has a transport out. The one to the
/// thieves' den takes it along [F OpenVSRO, e404152d5].
const HAS_TRANSPORT: u16 = 0x185E;

/// The refusal of the scroll to the thieves' den for who does not wear the suit
/// of a thief [F OpenVSRO, e404152d5].
const NO_THIEF: u16 = 0x186A;

/// The refusal of the reverse return scroll in a copy of a world, which no scroll leads back
/// from [F OpenVSRO, e404152d5].
const IN_A_COPY: u16 = 0x18F5;

/// The refusals of the reverse return scroll for who has no place that it last returned from,
/// or none where it last died [F OpenVSRO, e404152d5].
const NO_RETURN_PLACE: u16 = 0x1885;
const NO_DEATH_PLACE: u16 = 0x1886;

/// The refusal of the reverse return scroll for a place that the client names and the server
/// does not know. The client names the map's own places by 7, which this server does not
/// carry out [F OpenVSRO, e404152d5].
const NO_SUCH_PLACE: u16 = 2;

/// The TypeIDs of the reverse return scroll.
const REVERSE: (u32, u32, u32, u32) = (3, 3, 3, 3);

/// What the client names behind the reverse return scroll: the place where its reader last
/// returned from, or where it last died [F OpenVSRO, e404152d5].
const LAST_RETURN: u32 = 2;
const LAST_DEATH: u32 = 3;

/// The dead use no item but one, the scroll that raises them ([`RAISES`])
/// [F OpenVSRO, e404152d5].
const DEAD: u16 = 0x1889;

/// The TypeIDs of that scroll. `features/combat/death.rs` has its use.
const RAISES: (u32, u32, u32, u32) = (3, 3, 13, 6);

/// What a used item does.
#[derive(Clone, Copy)]
enum Use {
    /// A return scroll, working its `Param1` in milliseconds, and where it leads.
    Scroll(u64, Destination),
    /// What the module does with it that has its kind.
    Module(fn(&mut World, u32, u32)),
    /// The same for an item that is given to the module.
    Itself(fn(&mut World, u32, Item), Item),
    /// The same for an item that is used on this: a slot, or a COS.
    On(fn(&mut World, u32, u32, u32), u32),
    /// The same for an item whose request the module is given.
    With(fn(&mut World, u32, u32, ItemUseRequest)),
    /// Nothing but what this one's client shows.
    Thrown(u32),
}

/// 0x704C. An item in the bag that can be used loses one, unless it is of a kind
/// that stays; anything else is refused with the client's code for it. A return scroll starts working before
/// the answer, a potion heals after the effect, as at the vSRO server
/// (`0x305c.log:13`, `0x3057.log:724`). The effect is seen on the user, on the COS that
/// the item is for [F OpenVSRO, e404152d5] or on whom it is thrown at, and goes to every client
/// that knows that one; the captures show only the user's own [U]. Behind it the
/// user is told that a used-up item is gone (`0xb034.log`, seven of seven,
/// always kind 2) [V capture, peer vSRO].
fn use_item(world: &mut World, session: SessionId, request: ItemUseRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let (slot, type_id) = (request.slot(), request.type_id());
    match take(world, uid, &request) {
        Ok((ref_id, remaining, usage)) => {
            if let Use::Scroll(ms, to) = usage {
                travel::start_scroll(world, uid, ms, to);
            }
            let used = ItemUseResponse::Success {
                slot,
                remaining,
                type_id,
            };
            world.send(session, Packet::ItemUseResponse(used));
            let unique_id = match (usage, &request) {
                (Use::Thrown(at), _) => at,
                (Use::On(_, cos), ItemUseRequest::WithTarget { .. }) => cos,
                _ => uid,
            };
            let effect = Packet::ItemUseEffect(ItemUseEffect { unique_id, ref_id });
            let observers = world.observers(unique_id);
            world.broadcast(&observers, effect);
            waits::begin_item(world, uid, ref_id);
            if remaining == 0 {
                let gone = InventoryOperationResponse {
                    result: 1,
                    operation: Some(InventoryOperationResult::Removed { slot, kind: 2 }),
                    error: None,
                };
                world.send(session, Packet::InventoryOperationResponse(gone));
            }
            match usage {
                Use::Scroll(..) | Use::Thrown(_) => {}
                Use::Module(used) => used(world, uid, ref_id),
                Use::Itself(used, item) => used(world, uid, item),
                Use::On(used, on) => used(world, uid, ref_id, on),
                Use::With(used) => used(world, uid, ref_id, request),
            }
        }
        Err(code) => world.send(
            session,
            Packet::ItemUseResponse(ItemUseResponse::Error { code }),
        ),
    }
    Ok(())
}

/// Where the return scroll leads that the character `uid` reads: that to the thieves'
/// `den` to the gate with this code name, any other to the return point.
fn leads_to(world: &World, uid: u32, den: Option<&str>) -> Result<Destination, u16> {
    let refdata = world.refdata();
    let player = world.player(uid);
    let suit = player.and_then(|player| worn_suit(refdata, &player.character));
    match den {
        None if world.cargo(uid).is_some() => Err(HAS_TRANSPORT),
        None => Ok(Destination::ReturnPoint),
        Some(_) if suit != Some(Job::Thief) => Err(NO_THIEF),
        Some(gate) => {
            let gate = travel::gate_named(refdata.teleports(), gate);
            gate.ok_or(travel::NO_TARGET).map(Destination::Point)
        }
    }
}

/// Where the reverse return scroll leads that the character `uid` reads, by what its client
/// names behind it (`named`): the place it kept where it last returned from, or where it last
/// died. Unlike a plain return scroll, this one keeps no place for the way.
fn leads_back(world: &World, uid: u32, named: Option<u32>) -> Result<Destination, u16> {
    let player = world.player(uid).ok_or(NOT_IN_BAG)?;
    let character = &player.character;
    if character.position.layer != Layer::SHARED {
        return Err(IN_A_COPY);
    }
    if world.cargo(uid).is_some() {
        return Err(HAS_TRANSPORT);
    }
    match named {
        Some(LAST_RETURN) => character
            .returned_from
            .map(Destination::Kept)
            .ok_or(NO_RETURN_PLACE),
        Some(LAST_DEATH) => character
            .died_at
            .map(Destination::Kept)
            .ok_or(NO_DEATH_PLACE),
        _ => Err(NO_SUCH_PLACE),
    }
}

/// Takes one from the stack in the slot of `uid`'s bag that is asked for if its module lets it be
/// used now, or if it is a return scroll that the character may read: the item's
/// ref, what is left, the slot emptied at 0, and what it does; or the code of the
/// refusal. Whether it still waits is asked before all that its kind asks
/// [F OpenVSRO, e404152d5]. An item that stays loses none.
fn take(world: &mut World, uid: u32, request: &ItemUseRequest) -> Result<(u32, u16, Use), u16> {
    let slot = request.slot();
    let player = world.player(uid).ok_or(NOT_IN_BAG)?;
    let character = &player.character;
    if !(BAG_START..character.inventory_size).contains(&slot) {
        return Err(NOT_IN_BAG);
    }
    let held = character.bag.iter().find(|item| item.slot == slot);
    let held = *held.ok_or(ITEM_USE_ERROR_ITEM_GONE)?;
    let ref_id = held.ref_id;
    let row = world.refdata().item(ref_id);
    if player.dead && row.and_then(|row| row.type_ids()) != Some(RAISES) {
        return Err(DEAD);
    }
    waits::may_use_item(world, uid, ref_id)?;
    let den = row.and_then(|row| row.den_gate());
    let reverse = row.and_then(|row| row.type_ids()) == Some(REVERSE);
    let scroll = row
        .filter(|row| row.is_return_scroll() || den.is_some() || reverse)
        .and_then(|row| u64::try_from(row.param(1)?).ok());
    let usage = match scroll {
        Some(_) if motion(world, uid) == Motion::Sits => return Err(SITS),
        Some(_) if world.must_walk(uid) => return Err(MUST_WALK),
        Some(_) if travel::scroll_works(world, uid) => return Err(SCROLL_WORKS),
        Some(_) if world.is_murderer(uid) => return Err(MURDERER),
        Some(_) if world.in_war(uid) => return Err(IN_A_WAR),
        Some(ms) if reverse => Use::Scroll(ms, leads_back(world, uid, request.target())?),
        Some(ms) => Use::Scroll(ms, leads_to(world, uid, den)?),
        None => match world.item_use(ref_id).ok_or(CANNOT_BE_USED)? {
            ItemUse::Up { may, used } => {
                may(world, uid, ref_id)?;
                Use::Module(used)
            }
            ItemUse::Stays { may, used } => {
                may(world, uid, held)?;
                return Ok((ref_id, held.count, Use::Itself(used, held)));
            }
            ItemUse::Spent { may, used } => {
                may(world, uid, held)?;
                Use::Itself(used, held)
            }
            ItemUse::On { may, used } => {
                let on = request.target().ok_or(CANNOT_BE_USED)?;
                may(world, uid, ref_id, on)?;
                Use::On(used, on)
            }
            ItemUse::With { may, used } => {
                may(world, uid, ref_id, request)?;
                Use::With(used)
            }
            ItemUse::Thrown { at } => Use::Thrown(at(world, uid)?),
            ItemUse::Tells { may, used } => match may(world, uid, ref_id)? {
                true => Use::Module(used),
                false => return Ok((ref_id, held.count, Use::Module(used))),
            },
        },
    };
    let bag = &mut world.player_mut(uid).ok_or(NOT_IN_BAG)?.character.bag;
    let at = bag.iter().position(|item| item.slot == slot);
    let at = at.ok_or(ITEM_USE_ERROR_ITEM_GONE)?;
    bag[at].count -= 1;
    let remaining = bag[at].count;
    if remaining == 0 {
        bag.remove(at);
    }
    Ok((ref_id, remaining, usage))
}
