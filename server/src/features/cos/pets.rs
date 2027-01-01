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
use packets::agent::ingame::{EntityStateUpdate, LIFE_STATE_DEAD, STATE_KIND_LIFE};
use packets::agent::inventory::InventoryItemUpdate;
use packets::agent::pet::{
    CosBody, CosGrowth, CosKind, PetData, PetUnsummonRequest, PetUnsummonResponse, PetUpdate,
    PetUpdatePayload, COS_HGP_FULL, PET_UPDATE_UNSUMMONED,
};
use packets::Packet;

use super::{bag, first_of, hunger, own, potion, rent, settings};
use crate::clock::unix_now;
use crate::companion::{Companion, Task};
use crate::features::combat::api as combat;
use crate::features::movement::api::{motion, Motion};
use crate::features::travel::api::scroll_holds;
use crate::held::{held_item, report_unknown, report_unwritable};
use crate::outfit;
use crate::persist::Kept;
use crate::refdata::MonsterRef;
use crate::registrar::{Phases, Registrar};
use crate::store::Item;
use crate::tick::STEPS_PER_SECOND;
use crate::walk;
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    const MIGRATIONS: &[&str] = &[
        include_str!("migrations/0001_pets.sql"),
        include_str!("migrations/0002_bag_and_settings.sql"),
        include_str!("migrations/0003_hp.sql"),
        include_str!("migrations/0004_growth.sql"),
        include_str!("migrations/0005_potion.sql"),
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
    /// What it had left of its HP when it was last in the world, 0 if it died there.
    pub hp: u32,
    /// The EXP that it has of its level.
    pub exp: u64,
    /// How full it was when it was last in the world ([`hunger`]).
    pub hgp: u16,
    pub potion: Option<potion::Potion>,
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
    /// What its item shows of it.
    pub fn state(&self) -> u8 {
        if self.hp == 0 || self.rent_is_over() {
            COS_STATE_DEAD
        } else if self.is_out {
            COS_STATE_SUMMONED
        } else {
            COS_STATE_UNSUMMONED
        }
    }
}

// Why an item calls no pet (0xB04C) [F OpenVSRO, 3fd41c714].
const TELEPORTS: u16 = 0x1869;
const NOT_NOW: u16 = 5;
const FIGHTS: u16 = 0x1878;
/// Said of a growth pet alone: for a grab pet the original leaves its first code
/// [F OpenVSRO, e404152d5: CGItemCOSSummoner::UseSummonOrScroll].
const CHANGES: u16 = 0x18AD;
const CANNOT_BE_USED: u16 = 0x183E;
pub(super) const LEVEL_TOO_LOW: u16 = 0x186C;
const PET_LEVEL_TOO_HIGH: u16 = 0x18A5;
/// It is dead, or its rent is over.
const GONE: u16 = 0x18A4;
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
    let grows = model.is_some_and(|(_, kind, _)| kind == CosKind::GrowthPet);
    let too_high = model.is_some_and(|(_, _, data)| data.level > level);
    let changes = outfit::changes(world, uid);
    let one_is_out = model.is_some_and(|(_, kind, _)| {
        let mut companions = world.companions_of(uid);
        companions.any(|(_, companion)| companion.kind == kind && companion.hp > 0)
    });
    first_of([
        (scroll_holds(world, uid), TELEPORTS),
        (sits, NOT_NOW),
        (combat::fights(world, uid), FIGHTS),
        (combat::casts(world, uid), NOT_NOW),
        (changes && grows, CHANGES),
        (changes, CANNOT_BE_USED),
        (level < LEAST_LEVEL, LEVEL_TOO_LOW),
        (model.is_none(), NOT_NOW),
        (too_high, PET_LEVEL_TOO_HIGH),
        (known.is_some_and(|pet| pet.state() == COS_STATE_DEAD), GONE),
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
fn rented(world: &World, item: Item) -> Option<u64> {
    let class = world.refdata().items().item_class(item.ref_id);
    if !matches!(class, ItemClass::Container { tid4: 2, .. }) {
        return None;
    }
    Some(unix_now() + rent::seconds(world, item.ref_id)?)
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
    let (ref_id, kind, data) = model(world, item).expect("it was asked whether the item calls");
    Pet {
        number: world.next_number("pet"),
        ref_id,
        name: String::new(),
        is_out: true,
        ends: rented(world, item),
        hp: data.max_hp,
        exp: 0,
        hgp: COS_HGP_FULL,
        potion: None,
        settings: settings::at_first(kind),
        bag: Vec::new(),
    }
}

pub(super) fn tell(world: &mut World, uid: u32, packet: Packet) {
    if let Some(session) = world.session_of(uid) {
        world.send(session, packet);
    }
}

/// The client of `uid` is told what became of the pet of the item in `slot`.
pub(super) fn tell_state(world: &mut World, uid: u32, slot: u8, state: u8) {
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
    /// For so long nobody can strike it, and it strikes nobody [F OpenVSRO, e404152d5].
    const SPARED: u64 = 6 * STEPS_PER_SECOND;
    let Some((ref_id, kind, data)) = model(world, item) else {
        return;
    };
    potion::renew(world, item.serial);
    let pet = stored(world, item.serial).clone();
    let player = world.player(uid).expect("a pet has an owner");
    let at = player.character.position;
    let ahead = f32::from(at.heading) / 65_536.0 * TAU;
    let place = world.refdata().ground.beside(at, ahead, AHEAD);
    let hp = pet.hp.min(data.max_hp);
    let companion = world.add_companion(Companion {
        owner: uid,
        summoner: item.serial,
        ref_id,
        kind,
        data: hunger::fit(data, pet.hgp),
        name: pet.name.clone(),
        hp,
        hgp: pet.hgp,
        spared_until: world.steps() + SPARED,
        hurt_by: 0,
        position: place.unwrap_or_else(|wall| wall),
        walk: None,
        speed: data.run_speed,
        task: Task::Follows,
        rests_until: 0,
    });
    let (growth, inventory_size) = match kind {
        CosKind::GrowthPet => {
            let growth = CosGrowth {
                exp: pet.exp,
                level: data.level,
                hgp: pet.hgp,
            };
            (Some(growth), 0)
        }
        _ => (None, bag::SIZE),
    };
    let carried = pet.bag.iter().filter_map(|item| held_item(item, world));
    let body = CosBody {
        hp,
        mp: 0,
        growth,
        settings: Some(pet.settings),
        name: Some(pet.name),
        inventory_size,
        items: carried.collect(),
        owner: Some(uid),
        summon_slot: Some(item.slot),
    };
    let Some(session) = world.session_of(uid) else {
        return;
    };
    report_unknown(world, session, pet.bag.iter().map(|item| item.ref_id));
    match PetData::with_body(companion, ref_id, &body, world.refdata().items()) {
        Some(data) => world.send(session, Packet::PetData(data)),
        None => report_unwritable(world, session, "pet's bag", body.items.iter()),
    }
    potion::tell_left(world, companion);
}

/// Fills in the pet behind `item` where a client is sent the item.
fn describe(world: &World, item: &Item, record: &mut InventoryItem) {
    let Some(pet) = world.state::<Pets>().0.get(item.serial) else {
        return;
    };
    record.data = ItemTypeData::CosPet {
        state: pet.state(),
        cos_ref_id: Some(pet.ref_id),
        name: Some(pet.name.clone()),
        rent_seconds: pet.rent_left(),
        extras: Some(potion::extras(pet)),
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
    go_back(world, uid, pet);
    Ok(())
}

/// The pet `pet` of the character `uid` goes back into its item.
pub(super) fn go_back(world: &mut World, uid: u32, pet: u32) {
    is_in(world, uid, pet);
    vanish(world, pet);
}

/// The pet `pet` of the character `uid` is out no more: its item shows that, and whether
/// it is dead, and it is gone from its owner's windows.
fn is_in(world: &mut World, uid: u32, pet: u32) {
    keep(world, pet);
    let summoner = world.companion(pet).expect("it was out").summoner;
    let stored = stored_mut(world, summoner);
    stored.is_out = false;
    let state = stored.state();
    let player = world.player(uid).expect("it has a pet out");
    let mut bag = player.character.bag.iter();
    if let Some(item) = bag.find(|item| item.serial == summoner) {
        tell_state(world, uid, item.slot, state);
    }
    tell_gone(world, uid, pet);
}

/// What the pet `uid` has left of its HP and how full it is get stored.
pub(super) fn keep(world: &mut World, uid: u32) {
    let companion = world.companion(uid).expect("it is out");
    let (summoner, hp, hgp) = (companion.summoner, companion.hp, companion.hgp);
    let stored = stored_mut(world, summoner);
    (stored.hp, stored.hgp) = (hp, hgp);
}

/// The pet `uid` lost its last HP.
pub(super) fn dies(world: &mut World, uid: u32) {
    let owner = falls(world, uid);
    is_in(world, owner, uid);
}

/// The companion `uid` is dead. Whoever sees it is told (0x30BF), and its body lies there
/// for a while. Its owner.
pub(super) fn falls(world: &mut World, uid: u32) -> u32 {
    /// As a monster's.
    const BODY_STEPS: u64 = 5 * STEPS_PER_SECOND;

    world.halt_companion(uid);
    let died = EntityStateUpdate {
        unique_id: uid,
        kind: STATE_KIND_LIFE,
        value: LIFE_STATE_DEAD,
        unk_u8_00: None,
    };
    world.broadcast(&world.observers(uid), Packet::EntityStateUpdate(died));
    let gone = world.steps() + BODY_STEPS;
    let companion = world.companion_mut(uid).expect("just seen");
    companion.task = Task::Lies(gone);
    companion.owner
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

/// The pet `pet` is gone from the windows of its owner `uid` (0x30C9).
pub(super) fn tell_gone(world: &mut World, uid: u32, pet: u32) {
    let gone = updated(pet, PET_UPDATE_UNSUMMONED, PetUpdatePayload::Unsummoned);
    tell(world, uid, gone);
}

/// 0x30C9 about the pet `uid`.
pub(super) fn updated(uid: u32, update_type: u8, payload: PetUpdatePayload) -> Packet {
    Packet::PetUpdate(PetUpdate {
        unique_id: uid,
        update_type,
        payload,
    })
}

/// The pet `uid`, or its body, is gone from the world (0x3016).
pub(super) fn vanish(world: &mut World, uid: u32) {
    world.remove_companion(uid);
    combat::forget(world, uid);
}

/// The character `uid` leaves, and its pets with it. They stay called.
fn leaves(world: &mut World, uid: u32) {
    let all = world.companions_of(uid);
    let pets = all.filter(|(_, companion)| companion.kind.is_pet());
    let pets = pets.map(|(pet, companion)| (pet, companion.hp));
    for (pet, hp) in pets.collect::<Vec<_>>() {
        if hp > 0 {
            keep(world, pet);
            tell_gone(world, uid, pet);
        }
        vanish(world, pet);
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
