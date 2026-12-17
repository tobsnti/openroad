//! Imbues, cast with 0x7074 `01 04 <id> 00`. An imbue takes no place in the
//! caster's queue: it is cast while an attack runs, which goes on
//! [V capture, peer vSRO]. Its attack joins the caster's hits in a later
//! change. The original ends the cast and starts the buff in its next 0.3 s
//! round (0xB071 0 to 323 ms after the 0xB070); this server sends all of it
//! when asked, in the same order, so there is no cast in between to keep
//! (ADR-0009).

use bytes::Bytes;
use packets::agent::ingame::{
    ActionKind, BuffAdd, BuffRemove, ObjectActionResponse, ObjectActionUpdate, SkillEnd,
};
use packets::Packet;

use crate::combat;
use crate::refdata::Imbue;
use crate::tick::STEPS_PER_SECOND;
use crate::world::{Reason, SessionId, World};

/// The word of an imbue's 0xB070, where an attack's has 0x3002 (37 of 37
/// casts) [V capture, peer vSRO].
const CAST_WORD: u16 = 0x3000;

/// An imbue running on a character.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Buff {
    pub imbue: Imbue,
    /// The instance its 0xB0BD names, and its 0xB072 again.
    pub instance: u32,
    /// The step it started.
    pub since: u64,
}

/// `uid` casts the imbue `id` it learned, or else it is not handled. Its
/// client is answered `01 <n>`, `n` the attack running and the request
/// waiting (`01 00` 12 times, `01 01` 5 times, `01 02` once)
/// [V capture, peer vSRO]; or the imbue is refused as an attack skill is
/// ([`combat::refusal`]). Who knows `uid` is told of the cast (0xB070, no
/// target), its end (0xB071) and the buff of the next instance (0xB0BD, with
/// nothing behind it: an imbue's row names none of the fields that would
/// add some) [V capture, peer vSRO]; `uid` pays the MP ([`combat::pay`]).
pub(crate) fn cast(world: &mut World, session: SessionId, uid: u32, id: u32) -> Result<(), Reason> {
    let player = world
        .player(uid)
        .expect("a character in the game has a player");
    let learned = player.character.skills.contains(&id);
    let Some(imbue) = learned.then(|| world.refdata().imbue(id)).flatten() else {
        return Err(Reason::NotHandled);
    };
    let queue_len = u8::from(player.attack.is_some()) + u8::from(player.queued.is_some());
    if let Some(error) = combat::refusal(world, uid, &imbue.cast) {
        for packet in combat::refused(error, queue_len) {
            world.send(session, packet);
        }
        return Ok(());
    }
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
    player.buffs.push(buff);
    combat::pay(world, uid, &imbue.cast);
    Ok(())
}

/// Each step: an imbue ends once more than its `'dura'` has passed since its
/// 0xB0BD, by time alone [V original server].
pub(crate) fn step(world: &mut World) {
    let now = world.steps();
    let over = |b: &Buff| (now - b.since) * 1000 > u64::from(b.imbue.dura_ms) * STEPS_PER_SECOND;
    let ended: Vec<(u32, u32)> = world
        .players()
        .flat_map(|(uid, p)| {
            p.buffs
                .iter()
                .filter(|&b| over(b))
                .map(move |b| (uid, b.instance))
        })
        .collect();
    for (uid, instance) in ended {
        end(world, uid, instance);
    }
}

/// `uid`'s buff `instance` ends, and who knows `uid` is told (0xB072).
fn end(world: &mut World, uid: u32, instance: u32) {
    let player = world.player_mut(uid).expect("a buff's caster is a player");
    player.buffs.retain(|b| b.instance != instance);
    let removed = BuffRemove {
        buff_instance_ids: vec![instance],
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::BuffRemove(removed));
}
