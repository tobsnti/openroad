//! The pets: a growth pet, such as the wolf, fights for its owner, and a grab pet
//! picks up for it. An item calls one (0x704C) and stays in the bag. The pet behind
//! it is that item's own, whoever has it: it keeps its model, which is its level as
//! well, its name, how long it is rented for, what it is set to and what it carries.
//!
//! Idea: what is stored is that a pet is out, not where ([`Pet::is_out`]). Its owner
//! finds it at its side wherever it comes into the world, after a teleport as after
//! a login.

use std::f32::consts::TAU;

use packets::agent::character_data::{
    InventoryItem, ItemClass, ItemClassResolver, ItemTypeData, COS_STATE_DEAD, COS_STATE_SUMMONED,
    COS_STATE_UNSUMMONED,
};
use packets::agent::inventory::InventoryItemUpdate;
use packets::agent::pet::{
    CosBody, CosGrowth, CosKind, PetData, PetUnsummonRequest, PetUnsummonResponse, PetUpdate,
    PetUpdatePayload, COS_HGP_FULL, PET_UPDATE_UNSUMMONED,
};
use packets::Packet;

use super::{bag, first_of, own, settings};
use crate::clock::unix_now;
use crate::companion::{Companion, Task};
use crate::features::combat::api as combat;
use crate::features::movement::api::{motion, Motion};
use crate::held::{held_item, report_unknown, report_unwritable};
use crate::persist::Kept;
use crate::refdata::MonsterRef;
use crate::registrar::{Phases, Registrar};
use crate::store::Item;
use crate::walk;
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    const MIGRATIONS: &[&str] = &[
        include_str!("migrations/0001_pets.sql"),
        include_str!("migrations/0002_bag_and_settings.sql"),
    ];
    r.persist::<Pets>("cos", MIGRATIONS);
    r.item_stays((3, 2, 1, 1), may_call, call);
    r.item_stays((3, 2, 1, 2), may_call, call);
    r.item_look(describe);
    r.handle(put_away, Phases::GAME);
    r.on_enter(arrives);
    r.on_leave(leaves);
    r.on_erase(|world, character| {
        for item in &character.bag {
            world.state_mut::<Pets>().0.remove(item.serial);
        }
    });
}

/// The pets that were ever called, by the serial numbers of their items.
pub(super) struct Pets(pub Kept<Pet, u64>);

#[derive(Clone)]
pub(super) struct Pet {
    /// By which the store has what it carries.
    pub number: u32,
    pub ref_id: u32,
    /// Empty until its owner gives it one.
    pub name: String,
    /// Whether it is beside its owner as long as that one is in the world.
    pub is_out: bool,
    /// When its rent is over, in Unix seconds; `None` for one that is not rented.
    pub ends: Option<u64>,
    /// What its owner's client does with it ([`settings`]).
    pub settings: u32,
    /// What it carries ([`bag`]).
    pub bag: Vec<Item>,
}

/// The pet that the item `summoner` called.
pub(super) fn stored(world: &World, summoner: u64) -> &Pet {
    let pet = world.state::<Pets>().0.get(summoner);
    pet.expect("it was called")
}

pub(super) fn stored_mut(world: &mut World, summoner: u64) -> &mut Pet {
    let pet = world.state_mut::<Pets>().0.get_mut(summoner);
    pet.expect("it was called")
}

impl Pet {
    /// How many seconds it is rented for yet.
    fn rent_left(&self) -> Option<u32> {
        let left = self.ends?.saturating_sub(unix_now());
        Some(u32::try_from(left).unwrap_or(u32::MAX))
    }

    fn rent_is_over(&self) -> bool {
        self.rent_left() == Some(0)
    }
}

// Why an item calls no pet (0xB04C) [F OpenVSRO, 3fd41c714].
const TELEPORTS: u16 = 0x1869;
const NOT_NOW: u16 = 5;
const FIGHTS: u16 = 0x1878;
const LEVEL_TOO_LOW: u16 = 0x186C;
const PET_LEVEL_TOO_HIGH: u16 = 0x18A5;
const RENT_IS_OVER: u16 = 0x18A4;
const ONE_IS_OUT: u16 = 0x18A9;

/// The level from which on a character can have a pet.
const LEAST_LEVEL: u8 = 5;

/// Whether `item` calls its pet for the character `uid` now. The questions stand in
/// the original's order. A character has one pet of a kind with it, so the item of
/// one that is out calls nothing either: the original's client puts it away with
/// 0x7116 alone [F OpenVSRO, e404152d5].
pub(super) fn may_call(world: &World, uid: u32, item: Item) -> Result<(), u16> {
    let player = world.player(uid).expect("who uses an item is a player");
    let level = player.character.level;
    let sits = matches!(motion(world, uid), Motion::Sits | Motion::Changes);
    let known = world.state::<Pets>().0.get(item.serial);
    let model = model(world, item);
    let too_high = model.is_some_and(|(_, _, data)| data.level > level);
    let one_is_out = model.is_some_and(|(_, kind, _)| {
        let mut companions = world.companions_of(uid);
        companions.any(|(_, companion)| companion.kind == kind)
    });
    first_of([
        (world.scroll_works(uid), TELEPORTS),
        (sits, NOT_NOW),
        (combat::fights(world, uid), FIGHTS),
        (combat::casts(world, uid), NOT_NOW),
        (level < LEAST_LEVEL, LEVEL_TOO_LOW),
        (model.is_none(), NOT_NOW),
        (too_high, PET_LEVEL_TOO_HIGH),
        (known.is_some_and(Pet::rent_is_over), RENT_IS_OVER),
        (one_is_out, ONE_IS_OUT),
    ])
}

/// The model of the pet behind `item`, or, if it called none yet, the one that is
/// named beside its `Param1`.
fn model(world: &World, item: Item) -> Option<(u32, CosKind, MonsterRef)> {
    let refdata = world.refdata();
    let ref_id = match world.state::<Pets>().0.get(item.serial) {
        Some(pet) => pet.ref_id,
        None => refdata.companion_named(refdata.item(item.ref_id)?.param_desc(1)?)?,
    };
    let (kind, data) = refdata.companion(ref_id)?;
    Some((ref_id, kind, data))
}

/// When the rent of a pet is over that `item` calls now for the first time. The items
/// of those that are rented (TypeID4 2) have the minutes in `Param1`.
fn rent(world: &World, item: Item) -> Option<u64> {
    let refdata = world.refdata();
    let class = refdata.items().item_class(item.ref_id);
    if !matches!(class, ItemClass::Container { tid4: 2, .. }) {
        return None;
    }
    let minutes = refdata.item(item.ref_id)?.param(1)?;
    Some(unix_now() + u64::try_from(minutes).unwrap_or(0) * 60)
}

/// The character `uid` used `item`: its pet comes up, a new one if there is none
/// yet. The bag shows that it is out, and how long a new one is rented for.
fn call(world: &mut World, uid: u32, item: Item) {
    match world.state_mut::<Pets>().0.get_mut(item.serial) {
        Some(pet) => pet.is_out = true,
        None => {
            let pet = new(world, item);
            let left = pet.rent_left();
            world.state_mut::<Pets>().0.insert(item.serial, pet);
            if left.is_some() {
                let rented = InventoryItemUpdate {
                    slot: item.slot,
                    mask: InventoryItemUpdate::DURATION,
                    duration_seconds: left,
                    ..Default::default()
                };
                tell(world, uid, Packet::InventoryItemUpdate(rented));
            }
        }
    }
    tell_state(world, uid, item.slot, COS_STATE_SUMMONED);
    come_up(world, uid, item);
}

/// The pet that `item` calls for the first time.
fn new(world: &mut World, item: Item) -> Pet {
    let (ref_id, kind, _) = model(world, item).expect("it was asked whether the item calls");
    Pet {
        number: world.next_number("pet"),
        ref_id,
        name: String::new(),
        is_out: true,
        ends: rent(world, item),
        settings: settings::at_first(kind),
        bag: Vec::new(),
    }
}

fn tell(world: &mut World, uid: u32, packet: Packet) {
    if let Some(session) = world.session_of(uid) {
        world.send(session, packet);
    }
}

/// The client of `uid` is told what became of the pet of the item in `slot`.
fn tell_state(world: &mut World, uid: u32, slot: u8, state: u8) {
    let update = InventoryItemUpdate {
        slot,
        mask: InventoryItemUpdate::COS_STATE,
        cos_state: Some(state),
        ..Default::default()
    };
    tell(world, uid, Packet::InventoryItemUpdate(update));
}

/// The pet behind `item` comes up ahead of the character `uid`, or before the first
/// wall there. Whoever sees it is shown it (0x3015), and its owner alone is told what
/// it has (0x30C8). Nothing happens if the user's data lack its model.
fn come_up(world: &mut World, uid: u32, item: Item) {
    const AHEAD: f32 = 20.0;
    let Some((ref_id, kind, data)) = model(world, item) else {
        return;
    };
    let pet = stored(world, item.serial).clone();
    let player = world.player(uid).expect("a pet has an owner");
    let at = player.character.position;
    let ahead = f32::from(at.heading) / 65_536.0 * TAU;
    let place = world.refdata().ground.beside(at, ahead, AHEAD);
    let companion = world.add_companion(Companion {
        owner: uid,
        summoner: item.serial,
        ref_id,
        kind,
        data,
        name: pet.name.clone(),
        position: place.unwrap_or_else(|wall| wall),
        walk: None,
        speed: data.run_speed,
        task: Task::Follows,
    });
    let (growth, inventory_size) = match kind {
        CosKind::GrowthPet => {
            let growth = CosGrowth {
                exp: 0,
                level: data.level,
                hgp: COS_HGP_FULL,
            };
            (Some(growth), 0)
        }
        _ => (None, bag::SIZE),
    };
    let carried = pet.bag.iter().filter_map(|item| held_item(item, world));
    let body = CosBody {
        hp: data.max_hp,
        unk_b: 0,
        growth,
        unk_f: Some(pet.settings),
        name: Some(pet.name),
        inventory_size,
        items: carried.collect(),
        unk_g: Some(uid),
        unk_h: Some(item.slot),
    };
    let Some(session) = world.session_of(uid) else {
        return;
    };
    report_unknown(world, session, pet.bag.iter().map(|item| item.ref_id));
    match PetData::with_body(companion, ref_id, &body, world.refdata().items()) {
        Some(data) => world.send(session, Packet::PetData(data)),
        None => report_unwritable(world, session, "pet's bag", body.items.iter()),
    }
}

/// Fills in the pet behind `item` where a client is sent the item.
fn describe(world: &World, item: &Item, record: &mut InventoryItem) {
    let Some(pet) = world.state::<Pets>().0.get(item.serial) else {
        return;
    };
    let state = if pet.rent_is_over() {
        COS_STATE_DEAD
    } else if pet.is_out {
        COS_STATE_SUMMONED
    } else {
        COS_STATE_UNSUMMONED
    };
    record.data = ItemTypeData::CosPet {
        state,
        cos_ref_id: Some(pet.ref_id),
        name: Some(pet.name.clone()),
        rent_seconds: pet.rent_left(),
        unk: Some(0),
    };
}

// Why a pet is not put away (0xB116) [F OpenVSRO, 3fd41c714].
const IN_A_FIGHT: u16 = 0x440D;
const NOT_ITS_OWN: u16 = 3;
const TOO_FAR: u16 = 4;

/// 0x7116: the pet goes back into its item. Its owner is answered only if it does
/// not (0xB116).
fn put_away(
    world: &mut World,
    session: SessionId,
    request: PetUnsummonRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let pet = request.unique_id;
    if let Err(code) = may_put_away(world, uid, pet) {
        let refused = PetUnsummonResponse {
            result: 2,
            error_code: Some(code),
        };
        world.send(session, Packet::PetUnsummonResponse(refused));
        return Ok(());
    }
    let summoner = world.companion(pet).expect("it was asked for").summoner;
    stored_mut(world, summoner).is_out = false;
    let player = world.player(uid).expect("the session plays it");
    let mut bag = player.character.bag.iter();
    if let Some(item) = bag.find(|item| item.serial == summoner) {
        tell_state(world, uid, item.slot, COS_STATE_UNSUMMONED);
    }
    go(world, uid, pet);
    Ok(())
}

/// Whether the character `uid` can put the pet `pet` away now. The questions stand in
/// the original's order.
fn may_put_away(world: &World, uid: u32, pet: u32) -> Result<(), u16> {
    const REACH: f32 = 100.0;
    let player = world.player(uid).expect("the session plays it");
    let own = own(world, uid, pet);
    let here = player.character.position;
    let far = own.is_some_and(|pet| walk::distance(pet.position, here) >= REACH);
    first_of([
        (combat::fights(world, uid), IN_A_FIGHT),
        (own.is_none(), NOT_ITS_OWN),
        (far, TOO_FAR),
    ])
}

/// The pet `pet` of the character `uid` is gone from the world (0x3016), and from its
/// owner's windows (0x30C9).
fn go(world: &mut World, uid: u32, pet: u32) {
    let gone = PetUpdate {
        unique_id: pet,
        update_type: PET_UPDATE_UNSUMMONED,
        payload: PetUpdatePayload::Unsummoned,
    };
    tell(world, uid, Packet::PetUpdate(gone));
    world.remove_companion(pet);
}

/// The character `uid` leaves, and its pets with it. They stay called.
fn leaves(world: &mut World, uid: u32) {
    let pets: Vec<u32> = world.companions_of(uid).map(|(pet, _)| pet).collect();
    for pet in pets {
        go(world, uid, pet);
    }
}

/// The pets that are out come up beside their owner, but for those whose rent ended
/// while it was away.
fn arrives(world: &mut World, uid: u32) {
    let player = world.player(uid).expect("who is in the game is a player");
    for item in player.character.bag.clone() {
        let pets = &mut world.state_mut::<Pets>().0;
        let Some(pet) = pets.get(item.serial).filter(|pet| pet.is_out) else {
            continue;
        };
        if pet.rent_is_over() {
            pets.get_mut(item.serial).expect("just seen").is_out = false;
        } else {
            come_up(world, uid, item);
        }
    }
}
