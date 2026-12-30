//! Robbers. Monsters in the suits of thieves go for who has goods on its transport, and for
//! a thief some in those of hunters.
//!
//! Idea: a caravan is nothing that begins or ends. Once a second whoever has goods on its
//! transport is looked at, and one who is new among them gets a time at which robbers come.
//! They are monsters like any other. Only whom they go for ([`super::fight`]) and that they
//! leave when they strike nobody is their own. The numbers are the original's
//! [F OpenVSRO, e404152d5].

use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::TAU;
use std::ops::RangeInclusive;

use packets::agent::job::Job;

use super::life::{self, CHAMPION};
use crate::nest::Tactics;
use crate::outfit::worn_suit;
use crate::registrar::Registrar;
use crate::sight;
use crate::store::Position;
use crate::tick::{fires, Stage, STEPS_PER_SECOND};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Raids>();
    r.timer(Stage::World, tend);
    r.on_kill(|world, _, uid| {
        world.state_mut::<Raids>().leaves.remove(&uid);
    });
}

#[derive(Default)]
struct Raids {
    /// The step at which robbers come next, by the unique id of whom they rob.
    due: BTreeMap<u32, u64>,
    /// The step at which a robber leaves, by its own.
    leaves: BTreeMap<u32, u64>,
}

/// After how many steps robbers come, and others again: one to two minutes.
const PAUSE: RangeInclusive<u64> = 60 * STEPS_PER_SECOND..=120 * STEPS_PER_SECOND;

/// A robber leaves when it has struck nobody for so long: 20 s.
const STAYS: u64 = 20 * STEPS_PER_SECOND;

/// How far from the transport they come up at most.
const AROUND: f32 = 150.0;

/// How far they see.
const SIGHT: f32 = 250.0;

/// Two of a hundred are champions, and as many times something is doubled.
const RARELY: u32 = 2;

/// Once a second: the robbers whose time is up leave, and others come to who has goods.
fn tend(world: &mut World) {
    let now = world.steps();
    if !fires(now, STEPS_PER_SECOND) {
        return;
    }
    let leaves = &mut world.state_mut::<Raids>().leaves;
    let gone: Vec<(u32, u64)> = leaves.extract_if(.., |_, at| *at <= now).collect();
    for (uid, _) in gone {
        life::take_away(world, uid);
    }
    let players = world.players().map(|(uid, _)| uid);
    let laden = players.filter(|uid| world.cargo(*uid).is_some_and(|cargo| cargo.scale > 0));
    let laden: BTreeSet<u32> = laden.collect();
    let due = &mut world.state_mut::<Raids>().due;
    due.retain(|uid, _| laden.contains(uid));
    for uid in laden {
        let next = now + world.chance().u64(PAUSE);
        let due = world.state_mut::<Raids>().due.entry(uid).or_insert(next);
        if *due <= now {
            *due = next;
            come(world, uid);
        }
    }
}

/// Robbers come up around the transport of the character `uid`, unless it is in a town.
/// The more goods, the more there are and the higher is their level, and special goods bring
/// more of them than others.
fn come(world: &mut World, uid: u32) {
    let (player, cargo) = (world.player(uid), world.cargo(uid));
    let (player, cargo) = player.zip(cargo).expect("who is laden is there");
    let character = &player.character;
    let on_foot = world.companion(cargo.pet);
    let at = on_foot.map_or(character.position, |pet| pet.position);
    if !world.refdata().is_battlefield(at.region) {
        return;
    }
    let side = match worn_suit(world.refdata(), character) {
        Some(Job::Trader) => Job::Thief,
        _ => Job::Hunter,
    };
    let masteries = character.masteries.iter().map(|(_, level)| *level);
    let best = masteries.fold(character.level, u8::max);
    let (least, stage) = (best.saturating_sub(4).max(16), cargo.stage());
    let special = cargo.has_special_goods(world.refdata());
    let robbers = how_many(cargo.scale, stage, special);
    let count = (robbers + world.chance().u32(..2)) * rarely_two(world);
    for _ in 0..count {
        let more = world.chance().u8(..4) + stage.max(1) * rarely_two(world) as u8 - 1;
        come_up(world, side, (least + more).min(140), at);
    }
}

/// How much scale of goods brings one robber more, the default of TRADE_MON_FACTOR
/// [F OpenVSRO, e404152d5].
const PER_ROBBER: u32 = 306;

/// How many robbers the goods on a transport bring before the dice: one while they count one star
/// or less, else one more for each [`PER_ROBBER`] of their scale. Special goods count for 55 % more
/// from the first piece on [F OpenVSRO, e404152d5].
fn how_many(scale: u32, stage: u8, special: bool) -> u32 {
    if special {
        // The original multiplies by a `float`, which is a little less than 1.55.
        let scaled = f64::from(scale) * f64::from(1.55_f32);
        return ((scaled - 1.0) / f64::from(PER_ROBBER) + 1.0) as u32;
    }
    match stage {
        0 | 1 => 1,
        _ => (scale - 1) / PER_ROBBER + 1,
    }
}

/// 2, two times in a hundred, and else 1.
fn rarely_two(world: &mut World) -> u32 {
    1 + u32::from(world.chance().u32(..100) < RARELY)
}

/// A robber on the side of `side` comes up near `at`, if there is one of `level` or less.
fn come_up(world: &mut World, side: Job, level: u8, at: Position) {
    let models = world.refdata().robbers(side, at.region, level);
    let Some(model) = world.chance().choice(models) else {
        return;
    };
    let chance = world.chance();
    let (angle, away) = (chance.f32() * TAU, chance.f32() * AROUND);
    let is_champion = chance.u32(..100) < RARELY;
    let (Ok(up) | Err(up)) = world.refdata().ground.beside(at, angle, away);
    let uid = world.place_monster(model, up).expect("a robber has a row");
    let robber = world.monster_mut(uid).expect("it was just placed");
    if is_champion {
        robber.data = robber.data.of_rarity(CHAMPION);
        robber.hp = robber.data.max_hp;
    }
    robber.tactics = Tactics {
        chase: f32::INFINITY,
        sight: SIGHT,
        aggressive: true,
        sees_hidden: false,
        ..Tactics::default()
    };
    sight::monster_returned(world, uid);
    world.appeared(uid);
    let leaves = world.steps() + STAYS;
    world.state_mut::<Raids>().leaves.insert(uid, leaves);
}

/// Monster `uid` struck somebody: if it is a robber, it stays for longer.
pub(super) fn struck(world: &mut World, uid: u32) {
    let leaves = world.steps() + STAYS;
    if let Some(at) = world.state_mut::<Raids>().leaves.get_mut(&uid) {
        *at = leaves;
    }
}
