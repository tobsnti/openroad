//! A member of a party as the others were last told of it, and the record the
//! wire describes it with.

use std::cmp::Reverse;

use packets::agent::job::Job;
use packets::agent::party::{
    PartyMemberCore, PartyMemberMask, PartyPositionDungeon, PartyPositionWorld,
};
use packets::region::is_dungeon;

use crate::boosts::Boosts;
use crate::layer::Layer;
use crate::outfit::{job_of, job_state};
use crate::sight::shown_name;
use crate::store::{Character, Position};
use crate::values::maxima;
use crate::world::{Player, World};

pub(super) struct Member {
    /// The character's id in the store.
    pub character: u32,
    pub jid: u32,
    /// What the others read over its head.
    pub name: String,
    /// The job whose suit it wears.
    pub job: Option<Job>,
    pub model: u32,
    pub level: u8,
    /// HP in the low half, MP in the high one.
    bars: u8,
    /// The HP and MP that `bars` were counted from by [`Member::catch_up`], and whether it
    /// was dead.
    counted: Option<(u32, u32, bool)>,
    place: Place,
    pub guild: String,
    masteries: [u32; 2],
}

impl Member {
    /// The character `uid`, which comes in. As long as it is a member, it changes
    /// neither its name nor its job, for a party keeps it from changing its suit.
    /// A new model it can get [F OpenVSRO, e404152d5].
    /// Its HP and MP are tenths of their maxima, truncated: full is 0xAA
    /// [F OpenVSRO, 3fd41c714] [V capture, peer vSRO: 35 of 35].
    pub fn new(world: &World, uid: u32) -> Option<Self> {
        let c = &world.player(uid)?.character;
        let (hp, mp) = tenths(c, &world.boosts(uid));
        Some(Self {
            character: c.id,
            jid: world.jid(uid)?,
            name: shown_name(world, uid),
            job: job_of(world, uid),
            model: c.ref_id,
            level: c.level,
            bars: hp | mp << 4,
            counted: None,
            place: Place::of(c.position),
            guild: world.guild_name(c.id).to_owned(),
            masteries: masteries(c),
        })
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
    ///
    /// A maximum that changes alone is told with the next change of the HP or the MP
    /// [F OpenVSRO, e404152d5], so the `boosts`, which are dear, are only asked for then.
    pub fn catch_up(
        &mut self,
        player: &Player,
        boosts: impl FnOnce() -> Boosts,
        guild: &str,
    ) -> Vec<u8> {
        let c = &player.character;
        let counted = Some((c.hp, c.mp, player.dead));
        let mut bars = self.bars;
        if self.counted != counted {
            let (hp, mp) = tenths(c, &boosts());
            let hp = if player.dead { 0 } else { hp + 1 };
            bars = hp | mp << 4;
            self.counted = counted;
        }
        let (place, masteries) = (Place::of(c.position), masteries(c));
        let mut parts = Vec::new();
        if self.model != c.ref_id {
            self.model = c.ref_id;
            parts.push(PartyMemberMask::NAME);
        }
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

    /// The record with the parts that `mask` names.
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
            record.flag = Some(job_state(self.job));
        }
        if mask.has(PartyMemberMask::MASTERIES) {
            record.mastery_primary = Some(self.masteries[0]);
            record.mastery_secondary = Some(self.masteries[1]);
        }
        record
    }
}

/// HP and MP in tenths of their maxima, truncated.
fn tenths(c: &Character, boosts: &Boosts) -> (u8, u8) {
    let (max_hp, max_mp) = maxima(c, boosts);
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
    layer: Layer,
    region: u16,
    x: i32,
    y: i32,
    z: i32,
}

impl Place {
    fn of(p: Position) -> Self {
        let (x, y, z) = (p.x as i32, p.y as i32, p.z as i32);
        Self {
            layer: p.layer,
            region: p.region,
            x,
            y,
            z,
        }
    }

    /// The block of 320 by 320 units it lies in.
    fn block(self) -> (Layer, u16, i32, i32) {
        let (x, z) = (self.x.div_euclid(320), self.z.div_euclid(320));
        (self.layer, self.region, x, z)
    }

    /// In the overworld three u16, where a height below 0 wraps (-33 is
    /// 65503), in a dungeon three i32.
    fn write(self, record: &mut PartyMemberCore) {
        let (region, x, y, z) = (self.region, self.x, self.y, self.z);
        record.region = Some(region);
        if is_dungeon(region) {
            record.position_dungeon = Some(PartyPositionDungeon { x, y, z });
        } else {
            let (x, y, z) = (x as u16, y as u16, z as u16);
            record.position_world = Some(PartyPositionWorld { x, y, z });
        }
        record.position_tail = Some(self.layer.told());
    }
}
