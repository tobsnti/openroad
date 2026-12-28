//! The transports: beasts of burden, which carry the goods that a trader or a thief
//! takes from town to town. A scroll calls one (`scroll`), and its owner sits on it at
//! once, as on a horse. But it stays when its owner gets off, and follows. It is that
//! one's until it dies or is sent away, and then what it carries falls to the ground.
//!
//! Idea: under its rider a transport is a [`Mount`], on its own legs a [`Companion`], and
//! its unique id stays the same. So whatever deals with either of them deals with it.
//! One that is neither has just died under its rider ([`bury`]).

use std::collections::BTreeMap;

use bytes::Bytes;
use packets::agent::pet::{
    CosBody, PetData, PetUpdatePayload, StuckDistanceWarning, PET_UPDATE_BAG,
    PET_UPDATE_UNSUMMONED, STUCK_REASON_TRADE_CART,
};
use packets::Packet;

use super::pets::{falls, tell, updated, vanish};
use crate::companion::{Companion, Task};
use crate::features::movement::api::{dismount, get_off, get_on, halt};
use crate::held::{held_item, report_unknown, report_unwritable};
use crate::mount::Mount;
use crate::persist::Kept;
use crate::placed::{lay, Dropped};
use crate::registrar::{Cargo, Registrar};
use crate::sight;
use crate::store::{Item, Position};
use crate::tick::Stage;
use crate::walk::{advance, distance};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    const MIGRATIONS: &[&str] = &[include_str!("migrations/transports/0001_transports.sql")];
    r.persist::<Transports>("cos_transports", MIGRATIONS);
    r.state::<Out>();
    r.cargo(cargo, cargo_mut);
    r.timer(Stage::World, bury);
    r.timer(Stage::World, hold_back);
    r.on_enter(come_up);
    r.on_leave(leaves);
    r.on_rise(grow);
    r.on_erase(|world, character| {
        world.state_mut::<Transports>().0.remove(character.id);
    });
}

/// The transports there are, by the ids of their owners in the store: one each.
pub(super) struct Transports(pub Kept<Transport, u32>);

#[derive(Clone)]
pub(super) struct Transport {
    pub ref_id: u32,
    /// What it had left of its HP when it was last in the world.
    pub hp: u32,
    /// What it carries.
    pub bag: Vec<Item>,
}

/// The unique ids of the transports in the world, by those of their owners.
#[derive(Default)]
struct Out(BTreeMap<u32, u32>);

/// The transport of the character `uid`.
pub(super) fn stored(world: &World, uid: u32) -> Option<&Transport> {
    let owner = world.player(uid)?.character.id;
    world.state::<Transports>().0.get(owner)
}

fn stored_mut(world: &mut World, uid: u32) -> Option<&mut Transport> {
    let owner = world.player(uid)?.character.id;
    world.state_mut::<Transports>().0.get_mut(owner)
}

/// Whether the model `ref_id` is a transport's, and no horse's.
pub(super) fn is_one(world: &World, ref_id: u32) -> bool {
    world.refdata().companion(ref_id).is_some()
}

/// The characters whose transports are in the world.
pub(super) fn owners(world: &World) -> impl Iterator<Item = u32> + '_ {
    world.state::<Out>().0.keys().copied()
}

/// The unique id of the transport of the character `uid`, and where it is.
pub(super) fn out(world: &World, uid: u32) -> Option<(u32, Position)> {
    let transport = *world.state::<Out>().0.get(&uid)?;
    let at = if rides(world, uid) {
        world.player(uid)?.character.position
    } else {
        let on_foot = world.companion(transport);
        on_foot.filter(|on_foot| on_foot.hp > 0)?.position
    };
    Some((transport, at))
}

/// Whether the character `uid` is on its transport.
pub(super) fn rides(world: &World, uid: u32) -> bool {
    let transport = world.state::<Out>().0.get(&uid);
    let mount = world.mount(uid);
    mount.is_some_and(|mount| Some(&mount.uid) == transport)
}

/// How far a character may get from its transport, and from how far away it still reaches
/// into the bag of that [F OpenVSRO, e404152d5].
const REACH: f32 = 1000.0;

/// Who is further away from its transport than that gets no further: it stops, and its
/// client is told why (0x30E7) [F OpenVSRO, e404152d5].
fn hold_back(world: &mut World) {
    let stray: Vec<u32> = owners(world).filter(|uid| strays(world, *uid)).collect();
    for uid in stray {
        let reason = STUCK_REASON_TRADE_CART;
        let warning = Packet::StuckDistanceWarning(StuckDistanceWarning { reason });
        tell(world, uid, warning);
        halt(world, uid);
    }
}

/// Whether the next step of the character `uid` takes it further from its transport, which
/// is out of its reach.
fn strays(world: &World, uid: u32) -> bool {
    let Some((player, (_, there))) = world.player(uid).zip(out(world, uid)) else {
        return false;
    };
    let (mut walk, mut at) = (player.walk, player.character.position);
    let away = distance(at, there);
    advance(&mut walk, &mut at);
    away > REACH && distance(at, there) > away
}

/// The bag of the transport of the character `uid`.
pub(super) fn cargo(world: &World, uid: u32) -> Option<Cargo<'_>> {
    let (pet, at) = out(world, uid)?;
    let transport = stored(world, uid)?;
    let owner = &world.player(uid)?.character;
    Some(Cargo {
        pet,
        size: size(world, owner.max_level, transport),
        items: &transport.bag,
        in_reach: distance(at, owner.position) <= REACH,
        scale: scale(world, owner.max_level, transport),
    })
}

pub(super) fn cargo_mut(world: &mut World, uid: u32) -> Option<&mut Vec<Item>> {
    out(world, uid)?;
    Some(&mut stored_mut(world, uid)?.bag)
}

/// How much the trade goods of `transport` count for an owner whose highest level was
/// `level`: by their pieces, less the higher that is and for a rare kind [F OpenVSRO,
/// e404152d5].
fn scale(world: &World, level: u8, transport: &Transport) -> u32 {
    let refdata = world.refdata();
    let goods = transport.bag.iter();
    let goods = goods.filter(|item| refdata.is_trade_good(item.ref_id));
    let pieces: u32 = goods.map(|item| u32::from(item.count)).sum();
    let load = load(world, level);
    if pieces == 0 || load == 0 {
        return 0;
    }
    let scale = f64::from(pieces) * 348.0 / f64::from(load) / rare(world, transport);
    (scale as u32).max(1)
}

/// What a character may carry whose highest level was `level`: a number that grows with the
/// gold monsters of that level drop, 0 without the user's data.
fn load(world: &World, level: u8) -> u32 {
    let gold = world.refdata().gold_at(level);
    gold.map_or(0, |gold| gold.start() * 10 / 8)
}

/// How much more than another `transport` carries if it is of a rare kind.
fn rare(world: &World, transport: &Transport) -> f64 {
    let row = world.refdata().row(transport.ref_id);
    let is_rare = row.is_some_and(|row| row.rarity() == 2);
    if is_rare {
        40.0 / 30.0
    } else {
        1.0
    }
}

/// How many slots the bag of `transport` has for an owner whose highest level was `level`:
/// more for one that came further, a rare kind and one that is sold for silk, up to what its
/// row allows [F OpenVSRO, e404152d5]. What lies in it already has its slot in any case.
fn size(world: &World, level: u8, transport: &Transport) -> u8 {
    let refdata = world.refdata();
    let row = refdata.row(transport.ref_id);
    let Some((row, most)) = row.and_then(|row| Some((row, row.inventory_size()?))) else {
        return 0;
    };
    let silk = if row.is_sold_for_silk() { 1.4 } else { 1.0 };
    let load = f64::from(load(world, level));
    let slots = load * 2448.0 / 11_796.0 * rare(world, transport) * silk;
    let taken = transport.bag.iter().map(|item| item.slot + 1).max();
    (slots as u8).clamp(1, most).max(taken.unwrap_or(0))
}

/// The character `uid` rose above the level `from`. If the bag of its transport has more
/// slots for it now, its client is told (0x30C9) [F OpenVSRO, e404152d5].
fn grow(world: &mut World, uid: u32, from: u8) {
    let Some((cargo, transport)) = cargo(world, uid).zip(stored(world, uid)) else {
        return;
    };
    let (pet, slots) = (cargo.pet, cargo.size);
    if slots <= size(world, from, transport) {
        return;
    }
    let bag = PetUpdatePayload::Bag {
        slot_capacity: slots,
        item_count: 0,
        items: Bytes::new(),
    };
    tell(world, uid, updated(pet, PET_UPDATE_BAG, bag));
}

/// The character `uid` used a scroll that calls a transport of the model `ref_id`, which
/// has `hp` HP.
pub(super) fn call(world: &mut World, uid: u32, ref_id: u32, hp: u32) {
    let bag = Vec::new();
    let new = Transport { ref_id, hp, bag };
    let player = world.player(uid).expect("who uses an item is a player");
    let owner = player.character.id;
    world.state_mut::<Transports>().0.insert(owner, new);
    come_up(world, uid);
}

/// The transport of the character `uid`, if it has one, comes up under it
/// [F OpenVSRO, e404152d5]. Nothing happens if the user's data lack its model.
fn come_up(world: &mut World, uid: u32) {
    let Some(transport) = stored(world, uid).cloned() else {
        return;
    };
    let ref_id = transport.ref_id;
    let model = world.refdata().mount(ref_id);
    let (Some(model), Some(session)) = (model, world.session_of(uid)) else {
        return;
    };
    let unique_id = world.next_uid();
    let hp = transport.hp.min(model.max_hp);
    let owner = &world.player(uid).expect("it was asked for").character;
    let bag = &transport.bag;
    let carried = bag.iter().filter_map(|item| held_item(item, world));
    let body = CosBody {
        hp,
        unk_b: 0,
        growth: None,
        unk_f: None,
        name: None,
        inventory_size: size(world, owner.max_level, &transport),
        items: carried.collect(),
        unk_g: Some(uid),
        unk_h: None,
    };
    report_unknown(world, session, bag.iter().map(|item| item.ref_id));
    let data = PetData::with_body(unique_id, ref_id, &body, world.refdata().items());
    if data.is_none() {
        report_unwritable(world, session, "transport's bag", body.items.iter());
    }
    world.state_mut::<Out>().0.insert(uid, unique_id);
    let mount = Mount {
        uid: unique_id,
        ref_id,
        hp,
    };
    get_on(world, uid, mount, data);
}

/// The character `uid` gets off its transport, which stays where it is and follows from
/// then on.
pub(super) fn step_down(world: &mut World, uid: u32) {
    let mount = get_off(world, uid).expect("it rides");
    let model = world.refdata().companion(mount.ref_id);
    let (kind, data) = model.expect("a transport gets about on its own legs too");
    let player = world.player(uid).expect("it rode");
    let on_foot = Companion {
        owner: uid,
        summoner: 0,
        ref_id: mount.ref_id,
        kind,
        data,
        name: String::new(),
        hp: mount.hp,
        hgp: 0,
        spared_until: 0,
        hurt_by: 0,
        position: player.character.position,
        walk: None,
        speed: data.run_speed,
        task: Task::Follows,
        rests_until: 0,
    };
    world.unsaddle(mount.uid, on_foot);
}

/// The character `uid` gets on its transport `transport`, where that one stands.
pub(super) fn step_up(world: &mut World, uid: u32, transport: u32) {
    world.halt_companion(transport);
    let on_foot = world.companion(transport).expect("it is out");
    let (at, hp, ref_id) = (on_foot.position, on_foot.hp, on_foot.ref_id);
    let rider = world.player_mut(uid).expect("who gets on is a player");
    rider.character.position = at;
    sight::update(world, &[uid]);
    world.saddle(transport);
    let mount = Mount {
        uid: transport,
        ref_id,
        hp,
    };
    get_on(world, uid, mount, None);
}

/// The character `uid` sends its transport away, and what it carries falls to the ground.
pub(super) fn send_away(world: &mut World, uid: u32) {
    let (transport, at) = out(world, uid).expect("it was asked for");
    lose(world, uid, transport, at);
    go(world, uid, transport);
}

/// The transport `transport` lost its last HP on its own legs.
pub(super) fn dies(world: &mut World, transport: u32) {
    let owner = falls(world, transport);
    let at = world.companion(transport).expect("its body lies there");
    lose(world, owner, transport, at.position);
    tell_gone(world, owner, transport);
}

/// Who has lost its transport under itself, in the combat, finds there what it carried.
fn bury(world: &mut World) {
    let all = world.state::<Out>().0.iter();
    let is_dead = |(uid, transport): &(&u32, &u32)| {
        !rides(world, **uid) && world.companion(**transport).is_none()
    };
    let dead = all
        .filter(is_dead)
        .map(|(uid, transport)| (*uid, *transport));
    for (uid, transport) in dead.collect::<Vec<_>>() {
        let player = world.player(uid).expect("it takes its transport along");
        lose(world, uid, transport, player.character.position);
    }
}

/// The transport `transport` of the character `uid`, which is at `at`, is that one's no
/// more: what it carries lies on the ground there, and anybody may have it.
fn lose(world: &mut World, uid: u32, transport: u32, at: Position) {
    world.state_mut::<Out>().0.remove(&uid);
    let player = world.player(uid).expect("a transport has an owner");
    let owner = player.character.id;
    let lost = world.state_mut::<Transports>().0.remove(owner);
    for item in lost.expect("it was out").bag {
        lay(world, Dropped::Item(item), transport, at, None);
    }
}

/// The character `uid` leaves, and its transport with it, which comes up under it again
/// where it enters next. One whose owner is dead then dies [F OpenVSRO, e404152d5].
fn leaves(world: &mut World, uid: u32) {
    let Some(&transport) = world.state::<Out>().0.get(&uid) else {
        return;
    };
    let player = world.player(uid).expect("it leaves only now");
    let (is_dead, here) = (player.dead, player.character.position);
    let on_foot = world.companion(transport);
    let on_foot = on_foot.map(|on_foot| (on_foot.hp, on_foot.position));
    let ridden = world.mount(uid).map(|mount| (mount.hp, here));
    // A blow of the last stage of a step may have killed it, and nobody has seen to that yet
    let (hp, at) = on_foot.or(ridden).unwrap_or((0, here));
    if is_dead || hp == 0 {
        lose(world, uid, transport, at);
    } else {
        stored_mut(world, uid).expect("it is out").hp = hp;
        world.state_mut::<Out>().0.remove(&uid);
    }
    go(world, uid, transport);
}

/// The transport `transport` is gone from the world, and from the windows of its owner,
/// the character `uid`.
fn go(world: &mut World, uid: u32, transport: u32) {
    if world.companion(transport).is_some() {
        tell_gone(world, uid, transport);
        vanish(world, transport);
    } else {
        dismount(world, uid);
    }
}

fn tell_gone(world: &mut World, uid: u32, transport: u32) {
    let gone = updated(
        transport,
        PET_UPDATE_UNSUMMONED,
        PetUpdatePayload::Unsummoned,
    );
    tell(world, uid, gone);
}
