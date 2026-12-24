//! A member of a party as the others were last told of it, and the record the
//! wire describes it with.

use std::cmp::Reverse;

use packets::agent::party::{
    PartyMemberCore, PartyMemberMask, PartyPositionDungeon, PartyPositionWorld,
};
use packets::region::is_dungeon;

use crate::store::{Character, Position};
use crate::values::maxima;
use crate::world::{Phase, Player, World};

/// The u32 behind a member's position: 0x00010001 in every captured record
/// [V capture, peer vSRO], the world and the layer the member is in
/// [F OpenVSRO, 3fd41c714]. This server has one of each.
const WORLD_AND_LAYER: u32 = 0x0001_0001;

/// A member's job type: 4, none [F OpenVSRO, 3fd41c714] [V capture, peer vSRO].
const NO_JOB: u8 = 4;

/// The JID of the character `uid`, in the game: its account's id, as its own
/// record tells its client (`features/travel/loading.rs`). The captured JIDs are the peer's
/// small account numbers [V capture, peer vSRO].
pub(super) fn jid(world: &World, uid: u32) -> Option<u32> {
    match world.phase(world.session_of(uid)?)? {
        Phase::Game { account, .. } => Some(account.0),
        _ => None,
    }
}

pub(super) struct Member {
    /// The character's id in the store.
    pub character: u32,
    pub jid: u32,
    pub name: String,
    pub model: u32,
    pub level: u8,
    /// HP in the low half, MP in the high one.
    bars: u8,
    place: Place,
    guild: String,
    masteries: [u32; 2],
}

impl Member {
    /// The character of `player`, in the guild named `guild`, which comes in.
    /// Its HP and MP are tenths of their maxima, truncated: full is 0xAA
    /// [F OpenVSRO, 3fd41c714] [V capture, peer vSRO: 35 of 35].
    pub fn new(player: &Player, jid: u32, guild: &str) -> Self {
        let c = &player.character;
        let (hp, mp) = tenths(c);
        Self {
            character: c.id,
            jid,
            name: c.name.clone(),
            model: c.ref_id,
            level: c.level,
            bars: hp | mp << 4,
            place: Place::of(c.position),
            guild: guild.to_owned(),
            masteries: masteries(c),
        }
    }

    /// Takes over what changed of the character since, and names the parts
    /// that did ([`PartyMemberMask`]). HP and MP change by a tenth, and here HP
    /// counts one more, for 0 is dead: full is 0xAB. The place changes with
    /// the block [F OpenVSRO, 3fd41c714] [V capture, peer vSRO: 30 and 105 of
    /// 135].
    ///
    /// The client takes one off HP either way, so to who came in full it is at
    /// 90 % by the first count and right by the second. The original corrects
    /// that with the member's next change, this server with the next step.
    pub fn catch_up(&mut self, player: &Player, guild: &str) -> Vec<u8> {
        let c = &player.character;
        let (hp, mp) = tenths(c);
        let hp = if player.dead { 0 } else { hp + 1 };
        let bars = hp | mp << 4;
        let (place, masteries) = (Place::of(c.position), masteries(c));
        let mut parts = Vec::new();
        if self.level != c.level {
            self.level = c.level;
            parts.push(PartyMemberMask::LEVEL);
        }
        if self.bars != bars {
            self.bars = bars;
            parts.push(PartyMemberMask::HP_MP);
        }
        if self.place.block() != place.block() {
            self.place = place;
            parts.push(PartyMemberMask::POSITION);
        }
        if self.guild != guild {
            self.guild = guild.to_owned();
            parts.push(PartyMemberMask::GUILD);
        }
        if self.masteries != masteries {
            self.masteries = masteries;
            parts.push(PartyMemberMask::MASTERIES);
        }
        parts
    }

    /// The record with the parts that `mask` names. No job yet.
    pub fn record(&self, mask: u8) -> PartyMemberCore {
        let mask = PartyMemberMask(mask);
        let mut record = PartyMemberCore {
            presence: mask.0,
            ..PartyMemberCore::default()
        };
        if mask.has(PartyMemberMask::MEMBER_ID) {
            record.member_id = Some(self.jid);
        }
        if mask.has(PartyMemberMask::NAME) {
            record.name = Some(self.name.clone());
            record.model_id = Some(self.model);
        }
        if mask.has(PartyMemberMask::LEVEL) {
            record.level = Some(self.level);
        }
        if mask.has(PartyMemberMask::HP_MP) {
            record.hp_mp = Some(self.bars);
        }
        if mask.has(PartyMemberMask::POSITION) {
            self.place.write(&mut record);
        }
        if mask.has(PartyMemberMask::GUILD) {
            record.guild_name = Some(self.guild.clone());
        }
        if mask.has(PartyMemberMask::FLAG) {
            record.flag = Some(NO_JOB);
        }
        if mask.has(PartyMemberMask::MASTERIES) {
            record.mastery_primary = Some(self.masteries[0]);
            record.mastery_secondary = Some(self.masteries[1]);
        }
        record
    }
}

/// HP and MP in tenths of their maxima, truncated.
fn tenths(c: &Character) -> (u8, u8) {
    let (max_hp, max_mp) = maxima(c);
    let tenths = |value: u32, max: u32| (value * 10 / max) as u8;
    (tenths(c.hp, max_hp), tenths(c.mp, max_mp))
}

/// The two learned masteries of the highest levels, the smaller id first of
/// two equal levels, 0 for one missing; a mastery at level 0 is not learned
/// [F OpenVSRO, 3fd41c714].
fn masteries(c: &Character) -> [u32; 2] {
    let mut learned = c.masteries.clone();
    learned.retain(|&(_, level)| level > 0);
    learned.sort_by_key(|&(id, level)| (Reverse(level), id));
    [0, 1].map(|i| learned.get(i).map_or(0, |&(id, _)| id))
}

/// A place in its region, truncated.
#[derive(Clone, Copy)]
struct Place {
    region: u16,
    x: i32,
    y: i32,
    z: i32,
}

impl Place {
    fn of(p: Position) -> Self {
        let (x, y, z) = (p.x as i32, p.y as i32, p.z as i32);
        Self {
            region: p.region,
            x,
            y,
            z,
        }
    }

    /// The block of 320 by 320 units it lies in.
    fn block(self) -> (u16, i32, i32) {
        (self.region, self.x.div_euclid(320), self.z.div_euclid(320))
    }

    /// In the overworld three u16, where a height below 0 wraps (-33 is
    /// 65503), in a dungeon three i32.
    fn write(self, record: &mut PartyMemberCore) {
        let Self { region, x, y, z } = self;
        record.region = Some(region);
        if is_dungeon(region) {
            record.position_dungeon = Some(PartyPositionDungeon { x, y, z });
        } else {
            let (x, y, z) = (x as u16, y as u16, z as u16);
            record.position_world = Some(PartyPositionWorld { x, y, z });
        }
        record.position_tail = Some(WORLD_AND_LAYER);
    }
}
