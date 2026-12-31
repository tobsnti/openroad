//! What it costs a character that it is killed, unless in free battle: EXP, and at worst a
//! level, and a murderer skill points as well [F OpenVSRO, e404152d5]. To a monster it was
//! 3,235 EXP at level 17 (3 of 3), at levels 1 and 2 nothing (4 of 4) [V capture, peer
//! vSRO]. What it may lose of its things is in `features/loot`.
//!
//! This is not in `features/progress`, where a character rises: that one uses
//! the party and by way of it the fight, and the uses must not go round in a
//! circle (ADR 0016).

use std::collections::BTreeMap;

use packets::agent::ingame::{CharacterDied, CharacterPointsUpdate, ReceiveExperience};
use packets::agent::job::Job;
use packets::Packet;
use sro_textdata::leveldata::LevelData;

use super::target;
use crate::registrar::Registrar;
use crate::values;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Lost>();
    r.on_leave(|world, uid| {
        world.state_mut::<Lost>().0.remove(&uid);
    });
}

/// The EXP that its death took from each of the dead, by uid.
#[derive(Default)]
struct Lost(BTreeMap<u32, u64>);

/// Up to this level only a death by a foe of the job costs something.
pub(crate) const SPARED_LEVEL: u8 = 10;

/// What a death costs: the EXP of so many monsters of the level of the dead, at most this
/// share of what that level takes, and so many skill points.
#[derive(Clone, Copy)]
struct Price {
    monsters: u32,
    most: f32,
    points: u32,
}

/// The price of a death by a monster, by an enemy in a guild war or for a fortress, where a
/// structure takes more than a character, or by a character that is no foe [F OpenVSRO,
/// e404152d5].
fn price(cause: u8, murderer: bool, by_monster: bool) -> Option<Price> {
    let (monsters, most, points) = match (cause, murderer) {
        (CharacterDied::MONSTER, false) => (100, 0.02, 0),
        (CharacterDied::MONSTER, true) => (300, 0.06, 60),
        (CharacterDied::CHARACTER, true) => (100, 0.02, 20),
        (CharacterDied::CHARACTER | CharacterDied::GUILD_WAR, _) => (20, 0.004, 0),
        (CharacterDied::FORTRESS_WAR, _) if by_monster => (20, 0.02, 0),
        (CharacterDied::FORTRESS_WAR, _) => (4, 0.004, 0),
        _ => return None,
    };
    Some(Price {
        monsters,
        most,
        points,
    })
}

impl Price {
    /// The EXP a character of `level` pays, at least 1.
    fn exp(self, levels: &LevelData, level: u8) -> Option<u64> {
        let (need, mob_exp) = (levels.max_exp(level)?, levels.mob_exp(level)?);
        let most = (need as f64 * f64::from(self.most)) as u64;
        let loss = u64::from(self.monsters) * u64::from(mob_exp);
        Some(loss.max(1).min(most)).filter(|loss| *loss > 0)
    }
}

/// The level and the EXP of a character of `level` with `exp` EXP after a `loss`. With less
/// than that it falls a level, and the rest comes off that one's EXP.
fn after(levels: &LevelData, loss: u64, level: u8, exp: u64) -> (u8, u64) {
    if let Some(exp) = exp.checked_sub(loss) {
        return (level, exp);
    }
    let exp = exp + levels.max_exp(level - 1).unwrap_or(0);
    (level - 1, exp.saturating_sub(loss))
}

/// Character `uid`, which `by` killed, pays for the `cause` that 0x3011 names: the [`price`],
/// which a thief among the monsters asks for half as many of them, to a foe of its job the EXP
/// of 6 monsters of the lower level of the two, and in free battle nothing [F OpenVSRO,
/// e404152d5]. Its client is sent the lost EXP as a negative gain from itself (0x3056), after a
/// fall the new values (0x303D), and the skill points that are left (0x304E).
pub(super) fn lose(world: &mut World, uid: u32, by: u32, cause: u8) {
    let Some(player) = world.player(uid) else {
        return;
    };
    let level = player.character.level;
    let levels = world.refdata().levels();
    let monster = world.monster(by);
    let price = price(cause, world.is_murderer(uid), monster.is_some());
    let mut price = price.filter(|_| level > SPARED_LEVEL);
    let side = monster.and_then(|monster| monster.data.side);
    if let (Some(price), Some(Job::Thief)) = (&mut price, side) {
        price.monsters /= 2;
    }
    let loss = match cause {
        CharacterDied::JOB => {
            let lower = target::level(world, by).min(level);
            levels.mob_exp(lower).map(|exp| 6 * u64::from(exp))
        }
        _ => price.and_then(|price| price.exp(levels, level)),
    };
    if let Some(loss) = loss {
        take_exp(world, uid, loss);
    }
    if let Some(price) = price {
        take_points(world, uid, price.points);
    }
}

fn take_exp(world: &mut World, uid: u32, loss: u64) {
    let player = world.player(uid).expect("who pays is in the world");
    let (session, before, exp) = (player.session, player.character.level, player.character.exp);
    let (level, exp) = after(world.refdata().levels(), loss, before, exp);
    let c = &mut world.player_mut(uid).expect("looked up above").character;
    (c.level, c.exp) = (level, exp);
    world.state_mut::<Lost>().0.insert(uid, loss);
    let lost = ReceiveExperience {
        exp_origin: uid,
        experience: -(loss as i64),
        sp_exp: 0,
        flags: 0,
        cumulated: None,
        accumulated: None,
        stat_points: None,
    };
    world.send(session, Packet::ReceiveExperience(lost));
    if level < before {
        values::tell(world, uid);
        world.changed_level(uid);
    }
}

/// Up to `points` skill points, as many as the character `uid` has.
fn take_points(world: &mut World, uid: u32, points: u32) {
    let player = world.player_mut(uid).expect("who pays is in the world");
    let had = player.character.skill_points;
    let amount = had.saturating_sub(points);
    if amount < had {
        player.character.skill_points = amount;
        let session = player.session;
        let left = CharacterPointsUpdate::Sp { amount, display: 1 };
        world.send(session, Packet::CharacterPointsUpdate(left));
    }
}

/// `percent` of the EXP that its death took from `uid`, half of that for a murderer, rounded
/// up [F OpenVSRO, e404152d5].
pub(super) fn part(world: &World, uid: u32, percent: u32) -> u32 {
    let lost = world.state::<Lost>().0.get(&uid).copied().unwrap_or(0);
    let whole = if world.is_murderer(uid) { 200 } else { 100 };
    let part = (lost * u64::from(percent)).div_ceil(whole);
    u32::try_from(part).unwrap_or(u32::MAX)
}

/// `uid` stood up where it died, and gets `exp` EXP back.
pub(super) fn settle(world: &mut World, uid: u32, exp: u32) {
    world.state_mut::<Lost>().0.remove(&uid);
    world.regained(uid, exp);
}

#[cfg(test)]
mod test {
    use super::*;

    /// At level 17 a monster takes 2 % of 161,798; with less than that the
    /// character falls to level 16. At level 60 it takes 100 times a monster's
    /// EXP, which is less than 2 %. From a murderer it takes three times as much at both, and
    /// another character takes a fifth of what a monster does, but from a murderer as much
    /// outside of a guild war. In a war for a fortress it is a fifth of that, and no
    /// greater share, and by a structure a fifth of what a monster takes elsewhere.
    #[test]
    fn a_death_costs_exp_and_at_worst_a_level() {
        let rows = "16\t127840\t1\t0\t0\t376\r\n17\t161798\t1\t0\t0\t400";
        let more = "60\t23760997\t1\t0\t0\t2863";
        let levels = LevelData::parse(&[rows, more].join("\r\n")).unwrap();
        let exp = |cause, murderer| {
            let price = price(cause, murderer, false).unwrap();
            [17, 60].map(|level| price.exp(&levels, level).unwrap())
        };
        assert_eq!(exp(CharacterDied::MONSTER, false), [3_235, 286_300]);
        assert_eq!(exp(CharacterDied::MONSTER, true), [9_707, 858_900]);
        assert_eq!(exp(CharacterDied::CHARACTER, false), [647, 57_260]);
        assert_eq!(exp(CharacterDied::CHARACTER, true), [3_235, 286_300]);
        assert_eq!(exp(CharacterDied::GUILD_WAR, true), [647, 57_260]);
        assert_eq!(exp(CharacterDied::FORTRESS_WAR, true), [647, 11_452]);
        let by_tower = price(CharacterDied::FORTRESS_WAR, false, true).unwrap();
        assert_eq!(by_tower.exp(&levels, 17), Some(3_235));
        assert_eq!(by_tower.exp(&levels, 60), Some(57_260));
        assert!(price(CharacterDied::FREE_BATTLE, true, false).is_none());
        assert_eq!(after(&levels, 3_235, 17, 3_235), (17, 0));
        assert_eq!(after(&levels, 3_235, 17, 35), (16, 124_640));
    }
}
