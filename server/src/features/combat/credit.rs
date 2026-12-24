//! Whom a monster's death rewards.

use std::cmp::Reverse;

use crate::world::World;

/// Who hurt a monster and is rewarded as one: a player, or all that hunt
/// together ([`World::hunters`]).
pub(crate) struct Group {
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
        let hunters = world.hunters(uid);
        let mut known = groups.iter_mut();
        match known.find(|group| hunters.contains(&group.best)) {
            Some(group) => {
                group.damage += damage;
                if damage > group.most {
                    (group.best, group.most) = (uid, damage);
                }
            }
            None => groups.push(Group {
                damage,
                best: uid,
                most: damage,
            }),
        }
    }
    groups.sort_by_key(|group| Reverse(group.damage));
    groups
}
