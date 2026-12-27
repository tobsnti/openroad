//! What it costs a character that a monster kills it: EXP, and at worst a level
//! [F OpenVSRO, e404152d5]. At level 17 it was 3,235 EXP (3 of 3), at levels 1
//! and 2 nothing (4 of 4) [V capture, peer vSRO]. What it may lose from its bag
//! is in `features/loot`.
//!
//! This is not in `features/progress`, where a character rises: that one uses
//! the party and by way of it the fight, and the uses must not go round in a
//! circle (ADR 0016).

use std::collections::BTreeMap;

use packets::agent::ingame::ReceiveExperience;
use packets::agent::job::Job;
use packets::Packet;
use sro_textdata::leveldata::LevelData;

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

/// Up to this level a death costs nothing.
pub(crate) const SPARED_LEVEL: u8 = 10;

/// What a character of `level` with `exp` EXP loses, and its level and EXP then.
/// It loses the EXP of `monsters` of its level, at least 1 and at most 2 % of what
/// the level takes. With less than that it falls a level, and the rest comes off
/// that one's EXP.
fn loss(levels: &LevelData, monsters: u64, level: u8, exp: u64) -> Option<(u64, u8, u64)> {
    let (need, mob_exp) = (levels.max_exp(level)?, levels.mob_exp(level)?);
    let most = (need as f64 * f64::from(0.02_f32)) as u64;
    let loss = (monsters * u64::from(mob_exp)).max(1).min(most);
    if level <= SPARED_LEVEL || loss == 0 {
        return None;
    }
    if let Some(exp) = exp.checked_sub(loss) {
        return Some((loss, level, exp));
    }
    let exp = exp + levels.max_exp(level - 1).unwrap_or(0);
    Some((loss, level - 1, exp.saturating_sub(loss)))
}

/// Character `uid`, which the monster `by` killed, loses its EXP ([`loss`]): that of 100
/// monsters, or of 50 if it was a thief [F OpenVSRO, e404152d5]. Its client is sent the
/// loss as a negative gain from itself (0x3056), and after a fall the new values (0x303D).
pub(super) fn lose(world: &mut World, uid: u32, by: u32) {
    let Some(player) = world.player(uid) else {
        return;
    };
    let (session, before) = (player.session, player.character.level);
    let side = world.monster(by).and_then(|monster| monster.data.side);
    let monsters = if side == Some(Job::Thief) { 50 } else { 100 };
    let levels = world.refdata().levels();
    let loss = loss(levels, monsters, before, player.character.exp);
    let Some((loss, level, exp)) = loss else {
        return;
    };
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
    }
}

/// `percent` of the EXP that its death took from `uid`, rounded up. The original halves
/// that for a murderer [F OpenVSRO, e404152d5], which nobody is here yet.
pub(super) fn part(world: &World, uid: u32, percent: u32) -> u32 {
    let lost = world.state::<Lost>().0.get(&uid).copied().unwrap_or(0);
    let part = (lost * u64::from(percent)).div_ceil(100);
    u32::try_from(part).unwrap_or(u32::MAX)
}

/// `uid` stood up where it died, and gets `exp` EXP back.
pub(super) fn settle(world: &mut World, uid: u32, exp: u32) {
    world.state_mut::<Lost>().0.remove(&uid);
    if exp > 0 {
        world.regained(uid, exp);
    }
}

#[cfg(test)]
mod test {
    use super::*;

    /// At level 17 a death costs 2 % of 161,798; with less than that the
    /// character falls to level 16. At level 60 it costs 100 times a monster's
    /// EXP, which is less than 2 %, or 50 times, and at level 10 nothing.
    #[test]
    fn a_death_costs_exp_and_at_worst_a_level() {
        let rows = ["10\t23500\t1\t0\t0\t235", "16\t127840\t1\t0\t0\t376"];
        let more = ["17\t161798\t1\t0\t0\t400", "60\t23760997\t1\t0\t0\t2863"];
        let levels = LevelData::parse(&[rows, more].concat().join("\r\n")).unwrap();
        assert_eq!(loss(&levels, 100, 17, 3_235), Some((3_235, 17, 0)));
        assert_eq!(loss(&levels, 100, 17, 35), Some((3_235, 16, 124_640)));
        assert_eq!(loss(&levels, 100, 60, 300_000), Some((286_300, 60, 13_700)));
        assert_eq!(loss(&levels, 50, 17, 3_235), Some((3_235, 17, 0)));
        assert_eq!(loss(&levels, 50, 60, 300_000), Some((143_150, 60, 156_850)));
        assert_eq!(loss(&levels, 100, 10, 20_000), None);
    }
}
