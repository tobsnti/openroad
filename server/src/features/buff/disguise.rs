//! Who goes about as somebody else: a rogue as the monster whose essence it drank or as another
//! character, a warlock as somebody whom every client makes up by itself.
//!
//! Idea: the looks come with a buff ([`Buff::masks`]) and go with it, so all that is kept beside
//! it is as whom a character goes, for who comes to see it later. Only its looks are somebody
//! else's: whom it fights, who may strike it and what it earns go by the character it is. No
//! packet of its own tells of the end. The original client goes by the end of the buff (0xB072)
//! [F OpenVSRO, e404152d5].
//!
//! The essence of a monster is what a rogue makes of a dead one ([`Buff::captures`]). It keeps
//! which monster that was ([`Item::mask`]).

use std::collections::BTreeMap;

use packets::agent::character_data::{InventoryItem, ItemTypeData};
use packets::agent::disguise::{DisguiseStarted, Figure, Mask};
use packets::agent::entity_spawn::{SpawnKind, SpawnedEntity};
use packets::agent::ingame::BODY_STATE_BERSERK;
use packets::Packet;
use sro_textdata::skilldata::Masks;

use super::cast::{self, end, on};
use super::hidden::RAGES;
use crate::features::movement::api::{motion, update_speeds, Motion};
use crate::outfit::{in_suit, wears_cape};
use crate::placed::{lay, Dropped};
use crate::refdata::{Buff, Capture};
use crate::registrar::{Disguise, Registrar};
use crate::store::Item;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Looks>();
    r.disguise(disguise, unmask);
    r.look(look);
    r.item_look(essence);
    r.item_spent((3, 2, 2, 0), may_drink, drink);
    r.on_leave(|world, uid| {
        world.state_mut::<Looks>().0.remove(&uid);
    });
}

// Why nobody goes about as somebody else, or gets an essence [F OpenVSRO, e404152d5].
const NOT_NOW: u16 = 0x3006;
const LEVEL_TOO_LOW: u16 = 0x3008;
const BUSY: u16 = 0x3009;
/// The monster is no ordinary one.
const TOO_STRONG: u16 = 0x3033;
const LEVEL_TOO_HIGH: u16 = 0x3035;
/// Who wears the suit of a job or a cape is to be known by it, and nobody goes about as a game
/// master or as a murderer.
const NOT_AS_THIS: u16 = 0x3039;

/// The last slot of what is worn that another shows who goes about as its wearer.
const LAST_SHOWN: u8 = 8;

/// As whom each character goes about, by its uid. Whom each client makes up by itself is not
/// here.
#[derive(Default)]
struct Looks(BTreeMap<u32, Mask>);

fn disguise(world: &World, uid: u32) -> Option<Disguise> {
    if on(world, uid).any(|b| b.buff.beast) {
        return Some(Disguise::Beast);
    }
    on(world, uid).find_map(|b| b.buff.masks)?;
    let looks = world.state::<Looks>().0.get(&uid);
    Some(match looks {
        Some(Mask {
            ref_id,
            figure: None,
        }) => Disguise::Monster(*ref_id),
        _ => Disguise::Character,
    })
}

fn unmask(world: &mut World, uid: u32) {
    end(world, uid, |b| b.buff.masks.is_some());
}

fn look(world: &World, uid: u32, shown: &mut SpawnedEntity) {
    if let SpawnKind::Player { mask, .. } = &mut shown.kind {
        *mask = world.state::<Looks>().0.get(&uid).cloned();
    }
}

/// The record of an essence says of which monster it is.
fn essence(_: &World, item: &Item, record: &mut InventoryItem) {
    if let ItemTypeData::TransformScroll { mask_ref_id } = &mut record.data {
        *mask_ref_id = item.mask;
    }
}

/// Why `uid` may not cast `buff` now, if that makes it look like somebody else and it is not
/// free to.
pub(super) fn refusal(world: &World, uid: u32, buff: &Buff) -> Option<u16> {
    let masks = buff.masks?;
    if world.body_state(uid) == BODY_STATE_BERSERK {
        return Some(RAGES);
    }
    let as_another = matches!(masks, Masks::Character(_));
    (as_another && is_marked(world, uid)).then_some(NOT_AS_THIS)
}

/// Why `uid` may not go about as the character `target` by `buff`, if it may not.
pub(super) fn barred(world: &World, buff: &Buff, target: u32) -> Option<u16> {
    let Some(Masks::Character(most)) = buff.masks else {
        return None;
    };
    let level = world.player(target)?.character.level;
    match () {
        () if is_marked(world, target) => Some(NOT_AS_THIS),
        () if level > most => Some(LEVEL_TOO_HIGH),
        () if world.is_gm(target) || world.is_murderer(target) => Some(NOT_AS_THIS),
        () => None,
    }
}

/// Why `capture` may not take the essence of the dead monster `target`, if it may not: only an
/// ordinary one leaves any, and no robber, hunter or monster of a quest does.
pub(super) fn keeps_its(world: &World, capture: &Capture, target: u32) -> Option<u16> {
    let monster = world.monster(target)?;
    let row = world.refdata().row(monster.ref_id);
    let is_special = row.is_some_and(|row| matches!(row.type_ids(), Some((1, 2, 1, 2..=4))));
    match () {
        () if monster.data.rarity != 0 => Some(TOO_STRONG),
        () if is_special => Some(NOT_NOW),
        () if monster.data.level > capture.most_level => Some(LEVEL_TOO_HIGH),
        () => None,
    }
}

/// The essence of the dead monster `target` lands beside the character `uid`, which owns it at
/// first as it does its loot.
pub(super) fn capture(world: &mut World, uid: u32, target: u32, capture: &Capture) {
    let Some(mask) = world.monster(target).map(|monster| monster.ref_id) else {
        return;
    };
    let essence = Item {
        mask,
        ..Item::new(0, capture.item, 1)
    };
    let player = world.player(uid).expect("who casts is a player");
    let here = player.character.position;
    let jid = world.jid(uid);
    lay(world, Dropped::Item(essence), uid, here, jid);
}

/// Whether the character `uid` wears what all are to know it by.
fn is_marked(world: &World, uid: u32) -> bool {
    let player = world.player(uid);
    player.is_some_and(|player| in_suit(&player.character)) || wears_cape(world, uid)
}

/// The looks of the character `uid`, for somebody else.
pub(super) fn looks_of(world: &World, uid: u32) -> Option<Mask> {
    let character = &world.player(uid)?.character;
    let worn = character.equipment.iter();
    let mut worn: Vec<&Item> = worn.filter(|item| item.slot <= LAST_SHOWN).collect();
    worn.sort_unstable_by_key(|item| item.slot);
    Some(Mask {
        ref_id: character.ref_id,
        figure: Some(Figure {
            scale: character.scale,
            items: worn.into_iter().map(|item| item.ref_id).collect(),
        }),
    })
}

/// `uid` goes about as `mask` from here, and who sees it is told, it too (0x3207).
pub(super) fn begins(world: &mut World, uid: u32, mask: Mask) {
    world.state_mut::<Looks>().0.insert(uid, mask.clone());
    let started = DisguiseStarted {
        unique_id: uid,
        mask,
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::DisguiseStarted(started));
    update_speeds(world, uid);
}

/// `uid` goes about as itself again, unless another buff that began by now has it go about as
/// somebody else.
pub(super) fn over(world: &mut World, uid: u32) {
    let goes_on = on(world, uid).any(|b| b.buff.masks.is_some());
    if goes_on || world.player(uid).is_none() {
        return;
    }
    if world.state_mut::<Looks>().0.remove(&uid).is_some() {
        update_speeds(world, uid);
    }
}

/// The buff that the essence `item` gives. Its skill is named beside its `Param1`.
fn buff_of(world: &World, item: Item) -> Option<Buff> {
    let refdata = world.refdata();
    refdata.buff(refdata.skill_of_item(item.ref_id)?)
}

/// Whether `uid` may drink the essence `item` now. The original refuses the skill and the item
/// with a packet each. Here the answer for the item has the code of the skill (ADR 0009).
fn may_drink(world: &World, uid: u32, item: Item) -> Result<(), u16> {
    let buff = buff_of(world, item).ok_or(NOT_NOW)?;
    let monster = world.refdata().monster(item.mask).ok_or(NOT_NOW)?;
    if let Some(refusal) = cast::refusal(world, uid, &buff) {
        return Err(refusal);
    }
    let player = world.player(uid).expect("who uses an item is a player");
    if player.character.level < monster.level {
        return Err(LEVEL_TOO_LOW);
    }
    let busy = world.rides(uid) || world.occupation(uid) != 0;
    match busy || motion(world, uid) == Motion::Sits {
        true => Err(BUSY),
        false => Ok(()),
    }
}

/// `uid` drank the essence `item`: it is hidden no longer, nor anybody else, and goes about as
/// the monster.
fn drink(world: &mut World, uid: u32, item: Item) {
    let buff = buff_of(world, item).expect("it was asked whether the essence has one");
    end(world, uid, |b| {
        b.buff.masks.is_some() || b.buff.hides.is_some()
    });
    let instance = cast::begin(world, uid, &buff, None);
    cast::finish(world, uid, &buff, instance, Some(uid));
    let mask = Mask {
        ref_id: item.mask,
        figure: None,
    };
    begins(world, uid, mask);
}
