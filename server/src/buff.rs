//! Imbues, cast with 0x7074 `01 04 <id> 00`. An imbue takes no place in the
//! caster's queue: it is cast while an attack runs, which goes on
//! [V capture, peer vSRO]. Its attack joins the caster's hits in a later
//! change. The original ends the cast and starts the buff in its next 0.3 s
//! round (0xB071 0 to 323 ms after the 0xB070); this server sends all of it
//! when asked, in the same order, so there is no cast in between to keep
//! (ADR-0009).

use std::collections::BTreeMap;

use bytes::Bytes;
use packets::agent::ingame::{
    ActionKind, BuffAdd, BuffRemove, ObjectActionResponse, ObjectActionUpdate, SkillEnd,
};
use packets::Packet;

use crate::combat;
use crate::refdata::Imbue;
use crate::registrar::Registrar;
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Running>();
    r.timer(Stage::Combat, step);
    r.on_leave(|world, uid| {
        world.state_mut::<Running>().0.remove(&uid);
    });
}

/// The word of an imbue's 0xB070, where an attack's has 0x3002 (37 of 37
/// casts) [V capture, peer vSRO].
const CAST_WORD: u16 = 0x3000;

/// Why an imbue is refused for one that runs ([`place`]) [V original server].
const HELD: u16 = 0x300C;

/// The imbues running on each character, by its uid.
#[derive(Default)]
struct Running(BTreeMap<u32, Vec<Buff>>);

/// An imbue running on a character.
struct Buff {
    imbue: Imbue,
    /// The instance its 0xB0BD names, and its 0xB072 again.
    instance: u32,
    /// The step it started.
    since: u64,
}

/// `uid` casts the imbue `id` it learned, or else it is not handled. Its
/// client is answered `01 <n>`, `n` the attack running and the request
/// waiting (`01 00` 12 times, `01 01` 5 times, `01 02` once)
/// [V capture, peer vSRO]; or the imbue is refused as an attack skill is
/// ([`combat::refusal`]), and then for the imbues running ([`place`]), as
/// the original checks [V original server]. Who knows `uid` is told of the
/// cast (0xB070, no target), its end (0xB071), the buff of the next instance
/// (0xB0BD, with nothing behind it: an imbue's row names none of the fields
/// that would add some) and then the end of the imbue it takes the place of
/// (0xB072 0 to 2 ms after the 0xB0BD, 12 of 12) [V capture, peer vSRO];
/// `uid` pays the MP ([`combat::pay`]).
pub(crate) fn cast(world: &mut World, session: SessionId, uid: u32, id: u32) -> Result<(), Reason> {
    let player = world
        .player(uid)
        .expect("a character in the game has a player");
    let learned = player.character.skills.contains(&id);
    let Some(imbue) = learned.then(|| world.refdata().imbue(id)).flatten() else {
        return Err(Reason::NotHandled);
    };
    let queue_len = u8::from(player.attack.is_some()) + u8::from(player.queued.is_some());
    let running = world.state::<Running>().0.get(&uid);
    let checked = match combat::refusal(world, uid, &imbue.cast) {
        Some(error) => Err(error),
        None => place(running.map_or(&[][..], Vec::as_slice), &imbue),
    };
    let replaced = match checked {
        Ok(replaced) => replaced,
        Err(error) => {
            for packet in combat::refused(error, queue_len) {
                world.send(session, packet);
            }
            return Ok(());
        }
    };
    let started = ObjectActionResponse::Started { queue_len };
    world.send(session, Packet::ObjectActionResponse(started));
    let now = world.steps();
    let instance = world.next_action();
    let update = ObjectActionUpdate::Success {
        unknown: CAST_WORD,
        skill_id: id,
        source: uid,
        instance,
        target: 0,
        kind: ActionKind::None,
    };
    let ended = SkillEnd::Success {
        instance,
        target: 0,
        kind: ActionKind::None,
    };
    let buff = Buff {
        imbue,
        instance: world.next_action(),
        since: now,
    };
    let added = BuffAdd {
        unique_id: uid,
        ref_skill_id: id,
        buff_instance_id: buff.instance,
        skill_fields: Bytes::new(),
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::ObjectActionUpdate(update));
    world.broadcast(&observers, Packet::SkillEnd(ended));
    world.broadcast(&observers, Packet::BuffAdd(added));
    let player = world.player_mut(uid).expect("checked above");
    combat::cool(player, &imbue.cast, now);
    let running = world.state_mut::<Running>();
    running.0.entry(uid).or_default().push(buff);
    if let Some(old) = replaced {
        end(world, uid, old);
    }
    combat::pay(world, uid, &imbue.cast);
    Ok(())
}

/// Whether `imbue` may join the imbues `running` [V original server]: one of
/// its GroupID refuses it if of a higher level, or else gives way to it; with
/// none of its GroupID running, its overlap bits must be free. The instance
/// of the imbue it takes the place of, or the refusal.
fn place(running: &[Buff], imbue: &Imbue) -> Result<Option<u32>, u16> {
    let same = running.iter().find(|b| b.imbue.group_id == imbue.group_id);
    match same {
        Some(b) if b.imbue.level > imbue.level => Err(HELD),
        Some(b) => Ok(Some(b.instance)),
        None if running.iter().any(|b| b.imbue.overlap & imbue.overlap != 0) => Err(HELD),
        None => Ok(None),
    }
}

/// Each step: an imbue ends once more than its `'dura'` has passed since its
/// 0xB0BD, by time alone [V original server].
fn step(world: &mut World) {
    let now = world.steps();
    let over = |b: &Buff| (now - b.since) * 1000 > u64::from(b.imbue.dura_ms) * STEPS_PER_SECOND;
    let ended: Vec<(u32, u32)> = world
        .state::<Running>()
        .0
        .iter()
        .flat_map(|(uid, buffs)| {
            let ended = buffs.iter().filter(|&b| over(b));
            ended.map(move |b| (*uid, b.instance))
        })
        .collect();
    for (uid, instance) in ended {
        end(world, uid, instance);
    }
}

/// `uid`'s buff `instance` ends, and who knows `uid` is told (0xB072).
fn end(world: &mut World, uid: u32, instance: u32) {
    let running = world.state_mut::<Running>().0.get_mut(&uid);
    running
        .expect("the buff runs on it")
        .retain(|b| b.instance != instance);
    let removed = BuffRemove {
        buff_instance_ids: vec![instance],
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::BuffRemove(removed));
}
