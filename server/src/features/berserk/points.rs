//! The points a character gathers for its berserk, up to five, by kills and by a
//! potion. They outlive its logout: admin6 left with five and came back with five
//! (0x3013) [V capture, peer vSRO].

use packets::agent::ingame::{CharacterPointsUpdate, BODY_STATE_BERSERK};
use packets::Packet;

use crate::boosts::Value;
use crate::persist::Kept;
use crate::refdata::MonsterRef;
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.persist::<Points>("berserk", &[include_str!("migrations/0001_points.sql")]);
    r.on_kill(killed);
    r.item_use((3, 3, 1, 8), may_drink, drink);
    r.on_erase(|world, character| {
        world.state_mut::<Points>().0.remove(character.id);
    });
}

/// What a berserk costs, and the most a character has.
pub(super) const FULL: u8 = 5;

/// The refusal of a Berserk potion in berserk [F OpenVSRO, e404152d5:
/// `CGItemExpendable::UsePotion`]. The client shows no text for it
/// [V original handler].
const RAGING: u16 = 0x18CE;

/// By the characters' ids in the store. One without any has no entry.
pub(super) struct Points(pub Kept<Gauge>);

#[derive(Clone)]
pub(super) struct Gauge {
    pub points: u8,
}

/// The points of the character with the id `character`, which need not be in the
/// world.
pub(crate) fn points(world: &World, character: u32) -> u8 {
    let gauge = world.state::<Points>().0.get(character);
    gauge.map_or(0, |gauge| gauge.points)
}

/// The last hit of the character `killer` killed `monster`, which may give it
/// points. A party monster gives them to all alive that hunt together with it,
/// however far away [F OpenVSRO, e404152d5]. In berserk one gets none.
fn killed(world: &mut World, killer: u32, monster: u32) {
    let (Some(player), Some(dead)) = (world.player(killer), world.monster(monster)) else {
        return;
    };
    let rate = world.boosts(killer).on(Value::Berserk, 0.0) as u32;
    let (chance, gain) = gain(player.character.level, &dead.data, rate);
    let mut hunters = vec![killer];
    if dead.data.is_party_monster() {
        hunters = world.hunters(killer);
        hunters.retain(|uid| world.player(*uid).is_some_and(|p| !p.dead));
    }
    let gains = |uid: u32| {
        let character = world.player(uid)?.character.id;
        let before = points(world, character);
        let after = FULL.min(before + gain);
        let raging = world.body_state(uid) == BODY_STATE_BERSERK;
        (after != before && !raging).then_some((uid, character, after))
    };
    let gaining: Vec<_> = hunters.into_iter().filter_map(gains).collect();
    // The original's draw is `rand()`, 0 to 32767.
    if gaining.is_empty() || world.chance().u32(..=32767) % 10_000 >= chance {
        return;
    }
    for (uid, character, points) in gaining {
        let gauges = &mut world.state_mut::<Points>().0;
        gauges.insert(character, Gauge { points });
        tell(world, uid, points, monster);
    }
}

/// Of 10,000 kills of `monster` by a character of `level`, how many give points,
/// and how many points [F OpenVSRO, e404152d5]. Each level the monster is more
/// than 5 below takes 25 off; a unique always fills the gauge, a giant gives
/// five times as often and an elite twice. In admin6, 40 kills gave the five
/// points [V capture, peer vSRO]. `rate` is the character's [`Value::Berserk`].
fn gain(level: u8, monster: &MonsterRef, rate: u32) -> (u32, u8) {
    let below = u32::from(level.saturating_sub(monster.level));
    let chance = 800u32.saturating_sub(25 * below.saturating_sub(5)).max(25);
    let (chance, points) = match monster.rarity & 0xf {
        3 | 8 => (10_000, FULL),
        4 => (5 * chance, 1),
        6 => (2 * chance, 1),
        _ => (chance, 1),
    };
    match rate {
        0 => (chance, points),
        _ => (chance * rate / 100, points),
    }
}

/// Whether the character `uid` may drink a Berserk potion: not in berserk.
fn may_drink(world: &World, uid: u32, _potion: u32) -> Result<(), u16> {
    if world.body_state(uid) == BODY_STATE_BERSERK {
        Err(RAGING)
    } else {
        Ok(())
    }
}

/// The character `uid` drank a Berserk potion, which fills its gauge. One that
/// finds it full is used up all the same, and nothing is told
/// [F OpenVSRO, e404152d5: `CGItemExpendable::UsePotion`].
fn drink(world: &mut World, uid: u32, _potion: u32) {
    let character = world
        .player(uid)
        .expect("who drinks is a player")
        .character
        .id;
    if points(world, character) < FULL {
        world
            .state_mut::<Points>()
            .0
            .insert(character, Gauge { points: FULL });
        tell(world, uid, FULL, 0);
    }
}

/// The berserk of the character `uid` takes all its points.
pub(super) fn spend(world: &mut World, uid: u32) {
    let character = world.player(uid).expect("it asked for it").character.id;
    world.state_mut::<Points>().0.remove(character);
    tell(world, uid, 0, 0);
}

/// The client of the character `uid` is told its points (0x304E), and the
/// monster they are of (5 of 5) [V capture, peer vSRO], 0 for none.
fn tell(world: &mut World, uid: u32, amount: u8, source: u32) {
    let session = world.player(uid).expect("whose points they are").session;
    let gauge = CharacterPointsUpdate::Berserk { amount, source };
    world.send(session, Packet::CharacterPointsUpdate(gauge));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The chance of a kill at level 40 for a monster of a level and a rarity.
    #[test]
    fn a_kill_gives_points_by_the_monsters_level_and_rarity() {
        let at = |level, rarity, rate| {
            let monster = MonsterRef {
                level,
                rarity,
                ..MonsterRef::default()
            };
            gain(40, &monster, rate)
        };
        let of = |level, rarity| at(level, rarity, 0);
        let normal = [50, 40, 35, 34, 25, 9, 8, 4, 3, 1].map(|level| of(level, 0).0);
        assert_eq!(normal, [800, 800, 800, 775, 550, 150, 125, 25, 25, 25]);
        assert_eq!(of(34, 4), (5 * 775, 1), "a giant");
        assert_eq!(of(34, 6), (2 * 775, 1), "an elite");
        assert_eq!(of(1, 3), (10_000, 5), "a unique");
        assert_eq!(of(34, 1), (775, 1), "a champion as a normal one");
        assert_eq!(at(34, 1, 120), (930, 1), "with the honor of a king");
    }
}
