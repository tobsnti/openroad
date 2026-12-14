//! A character's recovery: its own regeneration and the HP and MP potions it
//! drinks (studio slice 11).
//!
//! Each character keeps a one-second timer of its own, from the step it
//! joined. Every fourth beat it regains 8/1000 of its maximum HP and MP, as
//! the vSRO server did in 752 of 752 captured steps; a potion heals a fifth
//! of its whole with its use and a fifth on each of the next four beats
//! (`packet_dump/0x3057.log:724-729`) [V capture, peer vSRO]. There the
//! potion's beats ran 15 to 64 ms ahead of the regeneration; one timer for
//! both is our simplification. Whoever sees the character is told each
//! change (0x3057); a beat that changes nothing sends nothing.

use packets::agent::ingame::{EntityBarsUpdate, BARS_FLAG_HP, BARS_FLAG_MP, BARS_SOURCE_REGEN};
use packets::Packet;

use crate::progress::maxima;
use crate::store::Character;
use crate::tick::{fires, STEPS_PER_SECOND};
use crate::world::{Phase, Player, World};

/// Regeneration every fourth beat.
const REGEN_STEPS: u64 = 4 * STEPS_PER_SECOND;

/// The 0x3057 source of a potion's heal (`0x3057.log:724`); `packets` names
/// none for it yet.
const SOURCE_POTION: u16 = 0x20;

/// The parts a potion heals in.
const PARTS: u32 = 5;

/// How long the next potion of a kind waits. The vSRO server refused one
/// 0.42 s after the last and took one after 1.65 s (`0xb04c.log:22-24`);
/// 1 s within that is our choice [U].
const REUSE_STEPS: u64 = STEPS_PER_SECOND;

/// A potion at work: what each of its parts heals, and the parts to come.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cure {
    pub hp: u32,
    pub mp: u32,
    pub left: u32,
}

/// Whether `player` may drink a potion of `kind` (itemdata TypeID4: 1 HP,
/// 2 MP) at step `now`.
pub(crate) fn may_drink(player: &Player, kind: u32, now: u64) -> bool {
    player.reuse_at[(kind - 1) as usize] <= now
}

/// Player `uid` drank the potion `ref_id` of `kind`: its first part heals at
/// once, the next of its kind waits [`REUSE_STEPS`]. A potion working does
/// not hold up another [U].
pub(crate) fn drink(world: &mut World, uid: u32, ref_id: u32, kind: u32) {
    let items = world.refdata().items();
    let row = i32::try_from(ref_id).ok().and_then(|id| items.get(&id));
    let param = |n| row.and_then(|row| row.param(n)).unwrap_or(0);
    let c = &world.player(uid).expect("a user is a player").character;
    let (hp, mp) = whole(c, [param(1), param(2), param(3), param(4)]);
    let cure = Cure {
        hp: hp / PARTS,
        mp: mp / PARTS,
        left: PARTS - 1,
    };
    let now = world.steps();
    let player = world.player_mut(uid).expect("a user is a player");
    player.reuse_at[(kind - 1) as usize] = now + REUSE_STEPS;
    player.cures.push(cure);
    heal(world, uid, (cure.hp, cure.mp), SOURCE_POTION);
}

/// A potion's whole heal for `c` from its `Param1..4`: the flat amounts
/// (`Param1` HP, `Param3` MP) grow with STR or INT and the level, otherwise
/// `Param2` and `Param4` are percent of the maxima [F aegiscore, 076c63663].
/// The four captured flat potions match it (`0x305c.log:2,3,13,23`)
/// [V capture, peer vSRO].
fn whole(c: &Character, [hp, hp_percent, mp, mp_percent]: [i64; 4]) -> (u32, u32) {
    if hp != 0 || mp != 0 {
        let growth = 1.02f64.powi(i32::from(c.level.max(1)) - 1);
        let grown = |base: i64, stat: u16| {
            (base.max(0) as f64 * (1.0 + f64::from(stat) / 416.0) * growth) as u32
        };
        return (grown(hp, c.strength), grown(mp, c.intellect));
    }
    let (max_hp, max_mp) = maxima(c);
    let share = |max: u32, percent: i64| (i64::from(max) * percent.max(0) / 100) as u32;
    (share(max_hp, hp_percent), share(max_mp, mp_percent))
}

/// On each living character's beat in the game: the potions working on it
/// heal a part each, and every fourth beat it regenerates.
pub(crate) fn tend(world: &mut World) {
    let now = world.steps();
    let beating: Vec<(u32, u64)> = world
        .players()
        .filter(|(_, p)| !p.dead && fires(now - p.beat, STEPS_PER_SECOND))
        .filter(|(_, p)| matches!(world.phase(p.session), Some(Phase::Game { .. })))
        .map(|(uid, p)| (uid, now - p.beat))
        .collect();
    for (uid, age) in beating {
        let player = world.player_mut(uid).expect("listed above");
        let parts = player
            .cures
            .iter()
            .fold((0, 0), |(hp, mp), c| (hp + c.hp, mp + c.mp));
        player.cures.retain_mut(|c| {
            c.left -= 1;
            c.left > 0
        });
        heal(world, uid, parts, SOURCE_POTION);
        if fires(age, REGEN_STEPS) {
            let (max_hp, max_mp) = maxima(&world.player(uid).expect("listed above").character);
            heal(
                world,
                uid,
                (max_hp * 8 / 1000, max_mp * 8 / 1000),
                BARS_SOURCE_REGEN,
            );
        }
    }
}

/// Adds `hp` and `mp` to `uid`'s, up to its maxima, and tells whoever sees
/// it what changed, as 0x3057 from `source`.
fn heal(world: &mut World, uid: u32, (hp, mp): (u32, u32), source: u16) {
    let c = &mut world.player_mut(uid).expect("a player").character;
    let (max_hp, max_mp) = maxima(c);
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

/// Raises `value` by `by` up to `max`, never lowering it; true if it changed.
fn raise(value: &mut u32, by: u32, max: u32) -> bool {
    let old = *value;
    *value = max.min(old.saturating_add(by)).max(old);
    *value != old
}
