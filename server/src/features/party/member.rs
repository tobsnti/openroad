//! A member as the wire describes it.

use std::cmp::Reverse;

use packets::agent::party::{
    PartyMemberCore, PartyMemberMask, PartyPositionDungeon, PartyPositionWorld,
};
use packets::region::is_dungeon;

use crate::progress::maxima;
use crate::world::{Phase, Player, World};

/// The u32 behind a member's position: 0x00010001 in every captured record
/// [V capture, peer vSRO], the world and the layer the member is in
/// [F OpenVSRO, 3fd41c714]. This server has one of each.
const WORLD_AND_LAYER: u32 = 0x0001_0001;

/// A member's job type: 4, none [F OpenVSRO, 3fd41c714] [V capture, peer vSRO].
const NO_JOB: u8 = 4;

/// The JID of the character `uid`, in the game: its account's id, as its own
/// record tells its client ([`crate::join`]). The captured JIDs are the peer's
/// small account numbers [V capture, peer vSRO].
pub(super) fn jid(world: &World, uid: u32) -> Option<u32> {
    match world.phase(world.session_of(uid)?)? {
        Phase::Game { account, .. } => Some(account.0),
        _ => None,
    }
}

/// A member's record with every part (mask 0xFF), as 0x3065 and 0x3864 type
/// 2 carry it [F OpenVSRO, 3fd41c714] [V capture, peer vSRO: 35 of 35]. HP
/// and MP are tenths of their maxima, truncated, HP in the low half; full is
/// 0xAA. The position is region-local and truncated: in the overworld three
/// u16, where a height below 0 wraps (-33 is 65503), in a dungeon three i32.
/// No guild, no job, and the two learned masteries of the highest levels,
/// the smaller id first of two equal levels, 0 for one missing; a mastery at
/// level 0 is not learned [F OpenVSRO, 3fd41c714].
pub(super) fn record(player: &Player, jid: u32) -> PartyMemberCore {
    let c = &player.character;
    let (max_hp, max_mp) = maxima(c);
    let tenths = |value: u32, max: u32| (value * 10 / max) as u8;
    let mut masteries = c.masteries.clone();
    masteries.retain(|&(_, level)| level > 0);
    masteries.sort_by_key(|&(id, level)| (Reverse(level), id));
    let mastery = |i: usize| masteries.get(i).map_or(0, |&(id, _)| id);
    let p = c.position;
    let (position_world, position_dungeon) = if is_dungeon(p.region) {
        let (x, y, z) = (p.x as i32, p.y as i32, p.z as i32);
        (None, Some(PartyPositionDungeon { x, y, z }))
    } else {
        let wrap = |v: f32| v as i16 as u16;
        let (x, y, z) = (wrap(p.x), wrap(p.y), wrap(p.z));
        (Some(PartyPositionWorld { x, y, z }), None)
    };
    PartyMemberCore {
        presence: PartyMemberMask::ALL,
        member_id: Some(jid),
        name: Some(c.name.clone()),
        model_id: Some(c.ref_id),
        level: Some(c.level),
        hp_mp: Some(tenths(c.hp, max_hp) | tenths(c.mp, max_mp) << 4),
        region: Some(p.region),
        position_dungeon,
        position_world,
        position_tail: Some(WORLD_AND_LAYER),
        guild_name: Some(String::new()),
        flag: Some(NO_JOB),
        mastery_primary: Some(mastery(0)),
        mastery_secondary: Some(mastery(1)),
    }
}
