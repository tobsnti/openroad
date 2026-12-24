//! Whom a monster's death rewards, and what the members of a party gain by it.

use std::cmp::Reverse;

use super::roster::{party, party_of};
use crate::store::Position;
use crate::walk::distance;
use crate::world::World;

/// How far from the killer a member still gains, on the ground
/// [F OpenVSRO, 3fd41c714].
const REACH: f32 = 1000.0;

/// Who hurt a monster and is rewarded as one: a player, or all of a party that
/// shares its EXP.
pub(crate) struct Group {
    party: Option<u32>,
    pub(crate) damage: u32,
    /// The one that did the most of it, by its unique id, and how much.
    pub(crate) best: u32,
    most: u32,
}

/// The groups of the players in `hurt_by` that are still in the game, the one
/// that did the most damage first. Of equal ones that is who hurt the monster
/// first [U]; the original leaves it to chance [F OpenVSRO, 3fd41c714].
pub(crate) fn groups(world: &World, hurt_by: &[(u32, u32)]) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for &(uid, damage) in hurt_by {
        if world.player(uid).is_none() {
            continue;
        }
        let party = shares_exp_in(world, uid);
        let mut known = groups.iter_mut();
        match known.find(|group| party.is_some() && group.party == party) {
            Some(group) => {
                group.damage += damage;
                if damage > group.most {
                    (group.best, group.most) = (uid, damage);
                }
            }
            None => groups.push(Group {
                party,
                damage,
                best: uid,
                most: damage,
            }),
        }
    }
    groups.sort_by_key(|group| Reverse(group.damage));
    groups
}

/// Who shares its EXP with the character `uid` hunts together with it
/// ([`Registrar::hunters`](crate::registrar::Registrar::hunters)).
pub(super) fn hunters(world: &World, uid: u32) -> Option<Vec<u32>> {
    let party = party(world, shares_exp_in(world, uid)?);
    let members = world.players().filter(|(_, p)| party.has(p.character.id));
    Some(members.map(|(uid, _)| uid).collect())
}

/// The number of the party the character `uid` shares its EXP with.
pub(crate) fn shares_exp_in(world: &World, uid: u32) -> Option<u32> {
    let (number, _) = party_of(world, uid)?;
    let shared = party(world, number).setup.is_exp_shared();
    shared.then_some(number)
}

/// Who gains for the damage of the character `uid`, or of its party where that
/// shares its EXP, and by which factor on what the damage gives alone.
///
/// Sharing, the members gain that are alive and near the killer, who stands at
/// `killer`, whether they fought or not ([`shares`]). Else only `uid` does,
/// with 3 % more for each other member, wherever that is
/// [F OpenVSRO, 3fd41c714] [V capture, peer vSRO: 6 kills in parties of three].
pub(crate) fn who_gains(world: &World, uid: u32, killer: Position) -> Vec<(u32, f32)> {
    let Some((number, _)) = party_of(world, uid) else {
        return vec![(uid, 1.0)];
    };
    let party = party(world, number);
    if !party.setup.is_exp_shared() {
        let others = party.size() - 1;
        return vec![(uid, 1.0 + 0.03 * f32::from(others))];
    }
    let near = world.players().filter(|(_, player)| {
        let c = &player.character;
        party.has(c.id) && !player.dead && distance(c.position, killer) <= REACH
    });
    let (uids, levels): (Vec<u32>, Vec<u8>) = near.map(|(uid, p)| (uid, p.character.level)).unzip();
    uids.into_iter().zip(shares(&levels)).collect()
}

/// The factors for members of these `levels`: each one's part of the sum of the
/// levels, and 10 % more for each other member. Of that addition only half goes
/// to who has more than 0.7 of the sum, where they are three or more and one is
/// at level 21 or above [F OpenVSRO, 3fd41c714].
///
/// The original adds more for characters of another country and gives half for
/// a party monster below their mean level. The user's data has no such
/// character, and this server places no such monster.
fn shares(levels: &[u8]) -> Vec<f32> {
    let sum: u32 = levels.iter().map(|&level| u32::from(level)).sum();
    let addition = 0.1 * levels.len().saturating_sub(1) as f32;
    let halves = levels.len() >= 3 && levels.iter().any(|&level| level >= 21);
    let factor = |&level: &u8| {
        let part = f32::from(level) / sum as f32;
        let addition = match halves && part > 0.7 {
            true => addition * 0.5,
            false => addition,
        };
        part * (1.0 + addition)
    };
    levels.iter().map(factor).collect()
}

#[cfg(test)]
mod test {
    use super::*;

    #[track_caller]
    fn check(levels: &[u8], expected: &[f32]) {
        let got = shares(levels);
        let near = got.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-6);
        assert!(near && got.len() == expected.len(), "{levels:?}: {got:?}");
    }

    #[test]
    fn a_share_goes_by_level_and_grows_with_the_members() {
        check(&[], &[]);
        check(&[10], &[1.0]);
        check(&[10, 10], &[0.55, 0.55]);
        check(&[10, 10, 4], &[0.5, 0.5, 0.2]);
    }

    /// The first has 0.75 of the levels each time.
    #[test]
    fn who_towers_over_the_others_gets_half_of_the_addition() {
        check(&[24, 4, 4], &[0.825, 0.15, 0.15]);
        check(&[18, 3, 3], &[0.9, 0.15, 0.15]);
        check(&[24, 8], &[0.825, 0.275]);
    }
}
