//! A character's recovery: its own regeneration, the potions for HP, for MP
//! and for both that it drinks (studio slice 11), and the pills it takes
//! against states ([`ailment::cure`]).
//!
//! Each character keeps a one-second timer of its own, from the step it
//! joined. Every fourth beat it regains 8/1000 of its maximum HP and MP, as
//! the vSRO server did in 752 of 752 captured steps, and nothing while it goes:
//! 47 of the beats that fell into a walk were left out, and 1 to 16 were not,
//! by how fast it is taken to run [V capture, peer vSRO]. Sitting it regains
//! ten times as much. A murderer regains nothing in a town, where its guard strikes it on
//! each of these beats [F OpenVSRO, e404152d5].
//!
//! A potion of a flat amount heals a fifth of it with its use and a fifth on each
//! of the next four beats (`packet_dump/0x3057.log:724-729`) [V capture, peer
//! vSRO], one potion after another; one of a percentage heals at once
//! [F OpenVSRO, e404152d5]. In the capture the potion's beats ran 15 to 64 ms
//! ahead of the regeneration; one timer for both is our simplification. Whoever
//! sees the character is told each change (0x3057); a beat that changes nothing
//! sends nothing.

use std::collections::BTreeMap;

use packets::agent::ingame::BARS_SOURCE_REGEN;
use sro_textdata::itemdata::Waiting;

use super::ailment;
use super::attack::{numb, tell_hp};
use super::blow::guard_strikes;
use super::target::{most_own_hp, own_hp};
use crate::boosts::{Boosts, Value};
use crate::features::movement::api::{motion, Motion};
use crate::refdata::{Cure, EUROPE};
use crate::registrar::Registrar;
use crate::store::Character;
use crate::tick::{fires, Stage, STEPS_PER_SECOND};
use crate::values::{self, heal, maxima, stats};
use crate::waits;
use crate::world::{Phase, World};

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Potions>();
    r.item_use(
        (3, 3, 1, 1),
        |world, uid, _| waits::may_use(world, uid, HP),
        |world, uid, potion| drink(world, uid, potion, HP),
    );
    r.item_use(
        (3, 3, 1, 2),
        |world, uid, _| waits::may_use(world, uid, MP),
        |world, uid, potion| drink(world, uid, potion, MP),
    );
    r.item_use((3, 3, 1, 3), may_drink_vigor, |world, uid, potion| {
        drink(world, uid, potion, VIGOR);
    });
    r.item_use(
        (3, 3, 2, 6),
        |world, uid, _| waits::may_use(world, uid, PILL),
        |world, uid, pill| {
            waits::begin(world, uid, PILL, 1_100);
            cure(world, uid, pill);
        },
    );
    r.item_use(
        (3, 3, 2, 1),
        |world, uid, _| waits::may_use(world, uid, PURIFICATION),
        purify,
    );
    r.timer(Stage::Timers, tend);
    r.on_leave(stop);
}

/// Regeneration every fourth beat.
const REGEN_STEPS: u64 = 4 * STEPS_PER_SECOND;

/// The 0x3057 source of a potion's heal (`0x3057.log:724`); `packets` names
/// none for it yet.
pub(crate) const SOURCE_POTION: u16 = 0x20;

/// The parts a potion of a flat amount heals in.
const PARTS: u32 = 5;

/// The kinds of potions. The vigor potions heal both HP and MP; each kind waits only for its
/// own [F OpenVSRO, e404152d5].
const HP: Waiting = Waiting::Kind((3, 3, 1, 1));
const MP: Waiting = Waiting::Kind((3, 3, 1, 2));
const VIGOR: Waiting = Waiting::Kind((3, 3, 1, 3));
/// The pills against the states that hits bring, by their strength. One holds up the next for
/// 1.1 s [F OpenVSRO, e404152d5].
const PILL: Waiting = Waiting::Kind((3, 3, 2, 6));
/// Those against one state with a level.
const PURIFICATION: Waiting = Waiting::Kind((3, 3, 2, 1));

/// How many milliseconds the next potion of a kind waits: 4.1 s after one of a
/// percentage, 1.1 s after one of a flat amount, and 15.1 s if a European drank
/// that [F OpenVSRO, e404152d5]. The vSRO server refused one 0.42 s after the
/// last and took one after 1.65 s (`0xb04c.log:22-24`) [V capture, peer vSRO].
fn reuse_ms(at_once: bool, european: bool) -> u32 {
    match (at_once, european) {
        (true, _) => 4_100,
        (false, true) => 15_100,
        (false, false) => 1_100,
    }
}

/// The potions at work on each character by its uid, on its HP and on its MP.
#[derive(Default)]
struct Potions(BTreeMap<u32, [Cures; 2]>);

/// The potions at work on HP or on MP, of which only the first heals: what each of
/// its parts gives, and the parts to come [F OpenVSRO, e404152d5].
#[derive(Default)]
struct Cures(Vec<(u32, u32)>);

impl Cures {
    /// What the first potion gives on a beat.
    fn part(&mut self) -> u32 {
        let Some((part, left)) = self.0.first_mut() else {
            return 0;
        };
        let part = *part;
        *left -= 1;
        if *left == 0 {
            self.0.remove(0);
        }
        part
    }

    /// Someone who lacks `lacking` drinks a potion of `whole`; what that gives with
    /// its use. One of a flat amount works behind the others, unless they fill
    /// what is lacking. One that heals `at_once` ends those that are not needed
    /// any more.
    fn add(&mut self, whole: u32, at_once: bool, lacking: u32) -> u32 {
        if whole == 0 {
            return 0;
        }
        if at_once {
            let mut healed = whole;
            self.0.retain(|(part, left)| {
                let needed = healed <= lacking;
                healed += part * left;
                needed
            });
            return whole;
        }
        let coming: u32 = self.0.iter().map(|(part, left)| part * left).sum();
        if coming >= lacking {
            return 0;
        }
        self.0.push((whole / PARTS, PARTS - 1));
        whole / PARTS
    }
}

/// The HP that the item `ref_id` gives by the values of the character `uid`, whoever
/// takes it.
pub(crate) fn potion_hp(world: &World, uid: u32, ref_id: u32) -> u32 {
    let row = world.refdata().item(ref_id);
    let param = |n| row.and_then(|row| row.param(n)).unwrap_or(0);
    let c = &world.player(uid).expect("a user is a player").character;
    whole(c, &world.boosts(uid), [param(1), param(2), 0, 0]).0
}

/// Whether `uid` may drink the vigor potion `ref_id` now, or the refusal.
fn may_drink_vigor(world: &World, uid: u32, ref_id: u32) -> Result<(), u16> {
    match waits_by_its_row(world, ref_id) {
        true => Ok(()),
        false => waits::may_use(world, uid, VIGOR),
    }
}

/// Whether the row of the item `ref_id` says how long it waits. For a vigor potion that is all
/// it waits for [F OpenVSRO, e404152d5].
fn waits_by_its_row(world: &World, ref_id: u32) -> bool {
    let row = world.refdata().item(ref_id);
    row.is_some_and(|row| row.reuse_delay().is_some())
}

/// Player `uid` drank the potion `ref_id` of `kind`: it heals, and the next of its
/// kind waits ([`reuse_ms`]).
fn drink(world: &mut World, uid: u32, ref_id: u32, kind: Waiting) {
    let refdata = world.refdata();
    let row = refdata.item(ref_id);
    let param = |n| row.and_then(|row| row.param(n)).unwrap_or(0);
    let c = &world.player(uid).expect("a user is a player").character;
    let params = [param(1), param(2), param(3), param(4)];
    let boosts = world.boosts(uid);
    let (hp, mp) = whole(c, &boosts, params);
    let (max_hp, max_mp) = maxima(c, &boosts);
    let lacking = (max_hp.saturating_sub(c.hp), max_mp.saturating_sub(c.mp));
    let at_once = params[0] == 0 && params[2] == 0;
    let european = refdata.country(c.ref_id) == Some(EUROPE);
    if kind != VIGOR || !waits_by_its_row(world, ref_id) {
        waits::begin(world, uid, kind, reuse_ms(at_once, european));
    }
    if ailment::zombie(world, uid) {
        values::consume(world, uid, (hp, 0), SOURCE_POTION);
        heal(world, uid, (0, mp), SOURCE_POTION);
        return;
    }
    let [on_hp, on_mp] = world.state_mut::<Potions>().0.entry(uid).or_default();
    let hp = on_hp.add(hp, at_once, lacking.0);
    let mp = on_mp.add(mp, at_once, lacking.1);
    heal(world, uid, (hp, mp), SOURCE_POTION);
}

/// `uid`, which is no character, gets `hp` back, less what a state takes off them, up to the
/// most it can have now, and who has selected it is told (0x3057 from `source`).
pub(crate) fn mend(world: &mut World, uid: u32, hp: u32, source: u16) {
    let regained = world.boosts(uid).on(Value::HpRegained, hp as f32) as u32;
    let most = most_own_hp(world, uid);
    let has = own_hp(world, uid);
    *has = has.saturating_add(regained).min(most);
    tell_hp(world, uid, source);
}

/// The character or COS `uid` was given the pill `ref_id`.
pub(crate) fn cure(world: &mut World, uid: u32, ref_id: u32) {
    let points = params(world, ref_id);
    let cure = Cure {
        points,
        most: points.len(),
        ..Cure::default()
    };
    ailment::cure(world, uid, &cure);
}

/// Player `uid` took the purification pill `ref_id`: it is for one state, and the next waits
/// 20.1 s [F OpenVSRO, e404152d5].
fn purify(world: &mut World, uid: u32, ref_id: u32) {
    let [ends, level, percent, ..] = params(world, ref_id);
    let cure = Cure {
        ends,
        percent,
        level,
        most: 1,
        ..Cure::default()
    };
    waits::begin(world, uid, PURIFICATION, 20_100);
    ailment::cure(world, uid, &cure);
}

/// `Param1..6` of the item `ref_id`.
fn params(world: &World, ref_id: u32) -> [u32; 6] {
    let row = world.refdata().item(ref_id);
    let param = |n| row.and_then(|row| u32::try_from(row.param(n)?).ok());
    [1, 2, 3, 4, 5, 6].map(|n| param(n).unwrap_or(0))
}

/// The potions at work on `uid` stop.
pub(super) fn stop(world: &mut World, uid: u32) {
    world.state_mut::<Potions>().0.remove(&uid);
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
        let (strength, intellect) = stats(c, boosts);
        return (grown(hp, strength), grown(mp, intellect));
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
        let cures = world.state_mut::<Potions>().0.get_mut(&uid);
        let [hp, mp] = cures.map_or([0; 2], |cures| cures.each_mut().map(Cures::part));
        heal(world, uid, (hp, mp), SOURCE_POTION);
        if fires(age, REGEN_STEPS) {
            let player = world.player(uid).expect("listed above");
            let (c, boosts) = (&player.character, world.boosts(uid));
            let in_town = !world.refdata().is_battlefield(c.position.region);
            if in_town && world.is_murderer(uid) {
                let (max_hp, _) = maxima(c, &boosts);
                guard_strikes(world, uid, max_hp);
                continue;
            }
            if ailment::zombie(world, uid) {
                continue;
            }
            let thousandths = match motion(world, uid) {
                _ if numb(world, uid) => 0.0,
                Motion::Stands => 8.0,
                Motion::Sits => 80.0,
                Motion::Walks | Motion::Runs | Motion::Changes => 0.0,
            };
            let maxima = maxima(c, &boosts);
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
