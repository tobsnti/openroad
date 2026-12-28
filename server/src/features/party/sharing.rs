//! What the members of a party share: what they gain by a monster's death, and
//! who shares what one of them picks up.

use super::roster::{party, party_of};
use crate::store::Position;
use crate::walk::distance;
use crate::world::{Player, World};

/// How far from the killer a member still gains, on the ground
/// [F OpenVSRO, 3fd41c714].
const REACH: f32 = 1000.0;

/// Who shares its EXP with the character `uid` hunts together with it
/// ([`Registrar::hunters`](crate::registrar::Registrar::hunters)).
pub(super) fn hunters(world: &World, uid: u32) -> Option<Vec<u32>> {
    Some(members(world, shares_exp_in(world, uid)?))
}

/// The members of a party that shares its items share what the character `uid`,
/// one of them, picks up. The leader has the first turn
/// ([`Registrar::sharers`](crate::registrar::Registrar::sharers)).
pub(super) fn sharers(world: &World, uid: u32) -> Option<Vec<u32>> {
    let (number, _) = party_of(world, uid)?;
    let shared = party(world, number).setup.is_item_shared();
    shared.then(|| members(world, number))
}

/// Who is in the party of the character `uid`, whatever it shares
/// ([`Registrar::comrades`](crate::registrar::Registrar::comrades)).
pub(super) fn comrades(world: &World, uid: u32) -> Option<Vec<u32>> {
    let (number, _) = party_of(world, uid)?;
    Some(members(world, number))
}

/// The members of the party `number` that are in the game, by their places in
/// it: the leader first.
fn members(world: &World, number: u32) -> Vec<u32> {
    let party = party(world, number);
    let place = |(uid, player): (u32, &Player)| Some((party.place_of(player.character.id)?, uid));
    let mut members: Vec<(usize, u32)> = world.players().filter_map(place).collect();
    members.sort_unstable();
    members.into_iter().map(|(_, uid)| uid).collect()
}

/// The number of the party the character `uid` shares its EXP with.
fn shares_exp_in(world: &World, uid: u32) -> Option<u32> {
    let (number, _) = party_of(world, uid)?;
    let shared = party(world, number).setup.is_exp_shared();
    shared.then_some(number)
}

/// Who gains for the damage of the character `uid`, or of its party where that
/// shares its EXP, and by which factor on what the damage gives alone
/// ([`Registrar::gainers`](crate::registrar::Registrar::gainers)).
///
/// Sharing, the members gain that are alive and near the killer, who stands at
/// `killer`, whether they fought or not ([`shares`]). Else only `uid` does,
/// with 3 % more for each other member, wherever that is
/// [F OpenVSRO, 3fd41c714] [V capture, peer vSRO: 6 kills in parties of three].
pub(super) fn gainers(world: &World, uid: u32, killer: Position) -> Option<Vec<(u32, f32)>> {
    let (number, _) = party_of(world, uid)?;
    let party = party(world, number);
    if !party.setup.is_exp_shared() {
        let others = party.size() - 1;
        return Some(vec![(uid, 1.0 + 0.03 * f32::from(others))]);
    }
    let near = world.players().filter(|(_, player)| {
        let c = &player.character;
        party.has(c.id) && !player.dead && distance(c.position, killer) <= REACH
    });
    let (uids, levels): (Vec<u32>, Vec<u8>) = near.map(|(uid, p)| (uid, p.character.level)).unzip();
    Some(uids.into_iter().zip(shares(&levels)).collect())
}

/// The factors for members of these `levels`: each one's part of the sum of the
/// levels, and 10 % more for each other member. Of that addition only half goes
/// to who has more than 0.7 of the sum, where they are three or more and one is
/// at level 21 or above [F OpenVSRO, 3fd41c714].
///
/// The original adds more for characters of another country. The user's data has
/// no such character.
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
