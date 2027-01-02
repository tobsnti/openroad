//! The scrolls that put a buff on their user (TypeID 3/3/13/1): a quest gives
//! some, the item mall sells others. Other modules put such a buff on a character
//! by [`Registrar::lasting_buffs`], as the blessing of a fortress.
//!
//! Idea: the buff is cast like one the user learned ([`cast`]), and beside it
//! stands what it still has to run. That time passes only while the character is
//! in the game, so it is noted when a scroll is used and when its user leaves,
//! and the buff starts again for the rest when the character is back
//! [F OpenVSRO, e404152d5]. The original notes it every 300 s as well; here a
//! server that crashes gives back the time since the user came.

use std::collections::BTreeMap;

use packets::agent::ingame::BuffRemainTime;
use packets::Packet;

use super::cast::{self, Active};
use crate::casting;
use crate::persist::Kept;
use crate::refdata::Buff;
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0001_lasting_buffs.sql")];
    r.persist::<Lasting>("buff", steps);
    r.item_use((3, 3, 13, 1), may_use, used);
    r.lasting_buffs(
        |world, uid, skill| cast::on(world, uid).any(|b| b.buff.cast.skill == skill),
        |world, uid, buff| cast::place(world, uid, buff).map(|_| ()),
        |world, uid, buff| {
            if let Some(dura_ms) = buff.dura_ms {
                put(world, uid, *buff, dura_ms);
            }
        },
    );
    r.on_enter(resume);
    r.on_erase(|world, character| {
        world.state_mut::<Lasting>().0.remove(character.id);
    });
}

/// "Cannot be used", for a scroll whose buff this server does not know [U].
const UNKNOWN: u16 = 0x183E;
const LEVEL_TOO_LOW: u16 = 0x186C;
/// One of its kind works already (`UIIT_SKILL_USE_FAIL_OVERLAP`). The original
/// refuses the buff with this text (0xB070 `02`, 0x300C) and then the scroll
/// with a code that has none [F OpenVSRO, e404152d5]. This one stands for both.
const OVERLAPS: u16 = 0x1894;

/// The scrolls' buffs of the characters, by their ids in the store.
pub(super) struct Lasting(pub Kept<Times>);

/// How long the buff of each skill still runs, in ms: as of the last time its
/// character left, or the use of the scroll.
#[derive(Clone, Default)]
pub(super) struct Times(pub BTreeMap<u32, u32>);

/// The buff of the scroll `ref_id`, whose skill is named beside its `Param1`, and
/// how long it runs, in ms.
fn buff(world: &World, ref_id: u32) -> Option<(Buff, u32)> {
    let refdata = world.refdata();
    let buff = refdata.buff(refdata.skill_of_item(ref_id)?)?;
    Some((buff, buff.dura_ms?))
}

/// Whether the scroll `ref_id` puts its buff on the character `uid` now.
fn may_use(world: &World, uid: u32, ref_id: u32) -> Result<(), u16> {
    let (buff, _) = buff(world, ref_id).ok_or(UNKNOWN)?;
    let scroll = world.refdata().item(ref_id);
    let least = scroll.and_then(|scroll| scroll.required_level());
    let player = world.player(uid).expect("who uses an item is a player");
    if least.is_some_and(|least| u32::from(player.character.level) < least) {
        return Err(LEVEL_TOO_LOW);
    }
    let refusal = cast::refusal(world, uid, &buff);
    refusal.map_or(Ok(()), |_| Err(OVERLAPS))
}

/// The character `uid` used the scroll `ref_id`.
fn used(world: &mut World, uid: u32, ref_id: u32) {
    let (buff, dura_ms) = buff(world, ref_id).expect("it was asked whether the scroll has one");
    put(world, uid, buff, dura_ms);
}

/// `buff` runs on the character `uid` for `dura_ms` of its time in the game.
fn put(world: &mut World, uid: u32, buff: Buff, dura_ms: u32) {
    let player = world.player(uid).expect("who gets a buff is a player");
    let character = player.character.id;
    let lasting = &mut world.state_mut::<Lasting>().0;
    let mut times = lasting.get(character).cloned().unwrap_or_default();
    times.0.insert(buff.cast.skill, dura_ms);
    lasting.insert(character, times);
    casting::cool(world, uid, &buff.cast);
    run(world, uid, buff, dura_ms);
}

/// The character `uid` came into the game, and its scrolls' buffs run on.
fn resume(world: &mut World, uid: u32) {
    let lasting = times(world, uid).cloned().unwrap_or_default();
    for (skill, left_ms) in lasting {
        if let Some(buff) = world.refdata().buff(skill) {
            run(world, uid, buff, left_ms);
        }
    }
}

/// `buff` runs on `uid` for `left_ms`, and its client is told how long
/// (0x3206), which no 0xB0BD says [F OpenVSRO, e404152d5].
fn run(world: &mut World, uid: u32, buff: Buff, left_ms: u32) {
    let buff = Buff {
        dura_ms: Some(left_ms),
        ..buff
    };
    cast::take_on(world, uid, &buff);
    let mut running = cast::running(world, uid).iter();
    let Some(active) = running.find(|b| b.buff.cast.skill == buff.cast.skill) else {
        return;
    };
    let time = BuffRemainTime::Own {
        buff_instance_id: active.instance,
        remaining_play_ms: left_ms,
    };
    let session = world
        .player(uid)
        .expect("who has a buff is a player")
        .session;
    world.send(session, Packet::BuffRemainTime(time));
}

/// `uid` leaves the world with the buffs `running`: how long the scrolls' still
/// run is noted.
pub(super) fn note(world: &mut World, uid: u32, running: &[Active]) {
    let now = world.steps();
    let Some(times) = times(world, uid) else {
        return;
    };
    for active in running {
        if let Some(left_ms) = times.get_mut(&active.buff.cast.skill) {
            *left_ms = active.left_ms(now);
        }
    }
}

/// The buffs `ended` of `uid` are over, so the scrolls' do not come back.
pub(super) fn forget(world: &mut World, uid: u32, ended: &[Active]) {
    if let Some(times) = times(world, uid) {
        for active in ended {
            times.remove(&active.buff.cast.skill);
        }
    }
}

/// The [`Times`] of the character `uid`, if it ever used a scroll.
fn times(world: &mut World, uid: u32) -> Option<&mut BTreeMap<u32, u32>> {
    let character = world.player(uid)?.character.id;
    let times = world.state_mut::<Lasting>().0.get_mut(character)?;
    Some(&mut times.0)
}
