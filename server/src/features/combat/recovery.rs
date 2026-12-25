//! A character's recovery: its own regeneration and the potions for HP, for MP
//! and for both that it drinks (studio slice 11).
//!
//! Each character keeps a one-second timer of its own, from the step it
//! joined. Every fourth beat it regains 8/1000 of its maximum HP and MP, as
//! the vSRO server did in 752 of 752 captured steps, and nothing while it goes:
//! 47 of the beats that fell into a walk were left out, and 1 to 16 were not,
//! by how fast it is taken to run [V capture, peer vSRO]. Sitting it regains
//! ten times as much [F OpenVSRO, e404152d5].
//!
//! A potion heals a fifth of its whole with its use and a fifth on each of the
//! next four beats (`packet_dump/0x3057.log:724-729`) [V capture, peer vSRO].
//! There the potion's beats ran 15 to 64 ms ahead of the regeneration; one
//! timer for both is our simplification. Whoever sees the character is told
//! each change (0x3057); a beat that changes nothing sends nothing.

use std::collections::BTreeMap;

use packets::agent::ingame::{EntityBarsUpdate, BARS_FLAG_HP, BARS_FLAG_MP, BARS_SOURCE_REGEN};
use packets::agent::prelude::ITEM_USE_ERROR_REUSE_DELAY;
use packets::Packet;

use crate::boosts::{Boosts, Value};
use crate::features::movement::api::{motion, Motion};
use crate::registrar::Registrar;
use crate::store::Character;
use crate::tick::{fires, Stage, STEPS_PER_SECOND};
use crate::values::maxima;
use crate::world::{Phase, World};

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Potions>();
    r.item_use(
        (3, 3, 1, 1),
        |world, uid, _| may_drink(world, uid, HP),
        |world, uid, potion| drink(world, uid, potion, HP),
    );
    r.item_use(
        (3, 3, 1, 2),
        |world, uid, _| may_drink(world, uid, MP),
        |world, uid, potion| drink(world, uid, potion, MP),
    );
    r.item_use(
        (3, 3, 1, 3),
        |world, uid, _| may_drink(world, uid, VIGOR),
        |world, uid, potion| drink(world, uid, potion, VIGOR),
    );
    r.timer(Stage::Timers, tend);
    r.on_leave(|world, uid| {
        world.state_mut::<Potions>().0.remove(&uid);
    });
}

/// Regeneration every fourth beat.
const REGEN_STEPS: u64 = 4 * STEPS_PER_SECOND;

/// The 0x3057 source of a potion's heal (`0x3057.log:724`); `packets` names
/// none for it yet.
const SOURCE_POTION: u16 = 0x20;

/// The parts a potion heals in.
const PARTS: u32 = 5;

/// The kinds of potions, as they stand in [`Drunk::reuse_at`]. The vigor potions
/// heal both HP and MP; each kind waits only for its own
/// [F OpenVSRO, e404152d5].
const HP: usize = 0;
const MP: usize = 1;
const VIGOR: usize = 2;

/// How long the next potion of a kind waits. The vSRO server refused one
/// 0.42 s after the last and took one after 1.65 s (`0xb04c.log:22-24`);
/// 1 s within that is our choice [U].
const REUSE_STEPS: u64 = STEPS_PER_SECOND;

/// What each character drank, by its uid.
#[derive(Default)]
struct Potions(BTreeMap<u32, Drunk>);

#[derive(Default)]
struct Drunk {
    /// The potions at work.
    cures: Vec<Cure>,
    /// The step from which the next potion of each kind may be drunk.
    reuse_at: [u64; 3],
}

/// A potion at work: what each of its parts heals, and the parts to come.
#[derive(Clone, Copy)]
struct Cure {
    hp: u32,
    mp: u32,
    left: u32,
}

impl Drunk {
    /// The next part of each potion at work: its HP and MP together.
    fn part(&mut self) -> (u32, u32) {
        let add = |(hp, mp), c: &Cure| (hp + c.hp, mp + c.mp);
        let part = self.cures.iter().fold((0, 0), add);
        self.cures.retain_mut(|c| {
            c.left -= 1;
            c.left > 0
        });
        part
    }
}

/// Whether `uid` may drink a potion of `kind` now, or the refusal.
fn may_drink(world: &World, uid: u32, kind: usize) -> Result<(), u16> {
    match world.state::<Potions>().0.get(&uid) {
        Some(drunk) if drunk.reuse_at[kind] > world.steps() => Err(ITEM_USE_ERROR_REUSE_DELAY),
        _ => Ok(()),
    }
}

/// Player `uid` drank the potion `ref_id` of `kind`: its first part heals at
/// once, the next of its kind waits [`REUSE_STEPS`]. A potion working does
/// not hold up another [U].
fn drink(world: &mut World, uid: u32, ref_id: u32, kind: usize) {
    let row = world.refdata().item(ref_id);
    let param = |n| row.and_then(|row| row.param(n)).unwrap_or(0);
    let c = &world.player(uid).expect("a user is a player").character;
    let params = [param(1), param(2), param(3), param(4)];
    let (hp, mp) = whole(c, &world.boosts(uid), params);
    let cure = Cure {
        hp: hp / PARTS,
        mp: mp / PARTS,
        left: PARTS - 1,
    };
    let now = world.steps();
    let drunk = world.state_mut::<Potions>().0.entry(uid).or_default();
    drunk.reuse_at[kind] = now + REUSE_STEPS;
    drunk.cures.push(cure);
    heal(world, uid, (cure.hp, cure.mp), SOURCE_POTION);
}

/// The potions at work on `uid` stop.
pub(super) fn stop(world: &mut World, uid: u32) {
    if let Some(drunk) = world.state_mut::<Potions>().0.get_mut(&uid) {
        drunk.cures.clear();
    }
}

/// A potion's whole heal for `c` with `boosts` from its `Param1..4`: the flat amounts
/// (`Param1` HP, `Param3` MP) grow with STR or INT and the level, otherwise
/// `Param2` and `Param4` are percent of the maxima [F aegiscore, 076c63663].
/// The four captured flat potions match it (`0x305c.log:2,3,13,23`)
/// [V capture, peer vSRO].
fn whole(c: &Character, boosts: &Boosts, [hp, hp_percent, mp, mp_percent]: [i64; 4]) -> (u32, u32) {
    if hp != 0 || mp != 0 {
        let growth = 1.02f64.powi(i32::from(c.level.max(1)) - 1);
        let grown = |base: i64, stat: u16| {
            (base.max(0) as f64 * (1.0 + f64::from(stat) / 416.0) * growth) as u32
        };
        return (grown(hp, c.strength), grown(mp, c.intellect));
    }
    let (max_hp, max_mp) = maxima(c, boosts);
    let share = |max: u32, percent: i64| (i64::from(max) * percent.max(0) / 100) as u32;
    (share(max_hp, hp_percent), share(max_mp, mp_percent))
}

/// On each living character's beat in the game: the potions working on it
/// heal a part each, and every fourth beat it regenerates.
fn tend(world: &mut World) {
    let now = world.steps();
    let beating: Vec<(u32, u64)> = world
        .players()
        .filter(|(_, p)| !p.dead && fires(now - p.beat, STEPS_PER_SECOND))
        .filter(|(_, p)| matches!(world.phase(p.session), Some(Phase::Game { .. })))
        .map(|(uid, p)| (uid, now - p.beat))
        .collect();
    for (uid, age) in beating {
        let drunk = world.state_mut::<Potions>().0.get_mut(&uid);
        let part = drunk.map_or((0, 0), Drunk::part);
        heal(world, uid, part, SOURCE_POTION);
        if fires(age, REGEN_STEPS) {
            let thousandths = match motion(world, uid) {
                Motion::Stands => 8.0,
                Motion::Sits => 80.0,
                Motion::Walks | Motion::Runs | Motion::Changes => 0.0,
            };
            let boosts = world.boosts(uid);
            let maxima = maxima(&world.player(uid).expect("listed above").character, &boosts);
            let share = |max: u32, regen| {
                let thousandths = f64::from(boosts.on(regen, thousandths));
                (f64::from(max) * thousandths / 1000.0) as u32
            };
            let regained = (
                share(maxima.0, Value::HpRegen),
                share(maxima.1, Value::MpRegen),
            );
            heal(world, uid, regained, BARS_SOURCE_REGEN);
        }
    }
}

/// Adds `hp` and `mp` to `uid`'s, up to its maxima, and tells whoever sees
/// it what changed, as 0x3057 from `source`.
fn heal(world: &mut World, uid: u32, (hp, mp): (u32, u32), source: u16) {
    let boosts = world.boosts(uid);
    let c = &mut world.player_mut(uid).expect("a player").character;
    let (max_hp, max_mp) = maxima(c, &boosts);
    let mut flag = 0;
    if raise(&mut c.hp, hp, max_hp) {
        flag |= BARS_FLAG_HP;
    }
    if raise(&mut c.mp, mp, max_mp) {
        flag |= BARS_FLAG_MP;
    }
    if flag == 0 {
        return;
    }
    let bars = EntityBarsUpdate {
        unique_id: uid,
        source,
        flag,
        hp: (flag & BARS_FLAG_HP != 0).then_some(c.hp),
        mp: (flag & BARS_FLAG_MP != 0).then_some(c.mp),
        unknown16: None,
        bad_status: None,
        bad_status_levels: Vec::new(),
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::EntityBarsUpdate(bars));
}

/// Raises `value` by `by` up to `max`; true if it changed. If it is above, since a
/// buff that raised the maximum ended, it falls to it [F OpenVSRO, e404152d5].
fn raise(value: &mut u32, by: u32, max: u32) -> bool {
    let old = *value;
    if by > 0 {
        *value = max.min(old.saturating_add(by));
    }
    *value != old
}
