//! The states a hit brings, in-process: the fire that an imbue lights, what it
//! takes and until when, who is told, and who gains by it.

use packets::agent::ingame::{EntityHwanSpeedUpdate, EntitySpeedUpdate, ObjectActionUpdate};
use packets::agent::prelude::{
    AilmentDamage, EntityBarsUpdate, SelectEntityRequest, SkillEnd, BARS_FLAG_BAD_STATUS,
    BARS_FLAG_HP,
};
use packets::Packet;

use super::super::ailment::bring;
use super::kill::{levels, novice};
use super::skill;
use super::TIGER;
use crate::boosts::Value;
use crate::features::testing::fight::{
    against, arena, armed, attack, cast, lair, learn, over, MANGNYANG,
};
use crate::features::testing::{
    character, empty_shard, enter, frames, of, row, send, shard, steps, wire,
};
use crate::monster::entity;
use crate::refdata::RefData;
use crate::store::Character;
use crate::walk::{in_world, Point};
use crate::world::{SessionId, World};

/// The imbue SKILL_CH_FIRE_GIGONGTA_A_01, with a fire that every hit lights
/// instead of 25 in 100: it burns 22.5 s and takes 8 HP, as these monsters have
/// no MAR.
pub(super) const FIRE: &str = "124 271 1 1 0 0 5000 1 52 dura 5000 att 8 100 16 26 100 bu 30 100 1";

/// The imbue SKILL_EU_ROG_POISONA_BLADE_A_01, with a poison in every hit instead
/// of 20 in 100.
const POISON: &str = "9402 594 1 1 0 0 6000 1 26 dura 6000 att 8 0 0 0 0 ps 48 100 27";

/// The imbue SKILL_CH_COLD_GIGONGTA_A_01 with one of its two states each, in
/// every hit instead of 5 and 25 in 100.
pub(super) const FROST: &str = "90 237 1 1 0 0 5000 1 52 dura 5000 att 8 100 13 19 100 fz 30 100 5";
pub(super) const FROSTBITE: &str =
    "90 237 1 1 0 0 5000 1 52 dura 5000 att 8 100 13 19 100 fb 30 100";

/// The imbue SKILL_CH_LIGHTNING_GIGONGTA_A_01, with a shock in every hit instead
/// of 20 in 100, but for the last argument: how much of the parry it takes, in
/// percent.
pub(super) const SHOCK: &str = "107 254 1 1 0 0 5000 1 52 dura 5000 att 8 100 12 23 100 es 30 100";

/// The wave SKILL_CH_FIRE_GIGONGSUL_E_01, as weak as [`FIRE`] and with its fire.
const WAVE: &str = "8278 411 1 2 0 1000 0 0 1 att 10 100 16 26 100 bu 30 100 1";

/// SKILL_CH_COLD_GIGONGJANG_A_01, for 0 MP, which has no `'att'`; and one that would do
/// more, with a `'tpdd'`, which is not read.
const TOUCHES: &str = "96 243 1 2 0 1000 4000 822083584 0 fb 44 100 tant 118 0
157 305 1 2 0 1000 2000 0 0 fb 44 100 tpdd 43 tant 329 0";

/// What tells the states only (0x3057 with flag 4), after its unique id: a fire
/// was lit by a hit, and it went out.
const LIT: [u8; 7] = [1, 1, 4, 8, 0, 0, 0];
pub(super) const OUT: [u8; 7] = [0, 1, 4, 0, 0, 0, 0];

/// Hero under `imbue` attacks the monster of `refdata`, which it has selected;
/// Second looks on, and Third has yet to come into the game. The two sessions
/// and the monster's uid. The monster's HP outlasts Hero's blows.
fn at_the_monster(mut refdata: RefData, imbue: &str) -> (World, [SessionId; 2], u32) {
    let skills = learn(&mut refdata, imbue);
    let imbue = cast(skills[0]);
    let hero = Character {
        skills,
        ..armed(novice())
    };
    let others = ["Second", "Third"].map(|name| character(name, 989.0, 1419.0));
    let cast_of = [vec![hero], others.into()].concat();
    let mut world = empty_shard(refdata, |_| {}, cast_of);
    let [a, b] = ["Hero", "Second"].map(|name| enter(&mut world, name).0);
    let (mob, _) = world.monsters().next().expect("it is placed");
    world.monster_mut(mob).unwrap().hp = 9999;
    send(&mut world, a, SelectEntityRequest { unique_id: mob });
    send(&mut world, a, imbue);
    steps(&mut world, 2);
    send(&mut world, a, attack(mob));
    frames(&mut world, b);
    (world, [a, b], mob)
}

/// The steps up to the hit that brings the state. What was sent until then is
/// dropped.
fn until_brought(world: &mut World, [a, b]: [SessionId; 2], mob: u32) {
    for _ in 0..60 {
        world.step();
        frames(world, a);
        let mut seen = frames(world, b).into_iter();
        if seen.any(|(opcode, body)| opcode == 0x3057 && body.starts_with(&of(mob, &LIT[..3]))) {
            return;
        }
    }
    panic!("no hit brings a state");
}

/// The bars (0x3057) among `seen`, with the step they came in.
pub(super) fn bars(seen: &[(u64, Packet)]) -> Vec<(u64, EntityBarsUpdate)> {
    let bars = |(step, packet): &(u64, Packet)| match packet {
        Packet::EntityBarsUpdate(bars) => Some((*step, bars.clone())),
        _ => None,
    };
    seen.iter().filter_map(bars).collect()
}

/// A fire is told with the hit that lights it: its HP and the fire to who has
/// the monster selected, the fire to all who see it. It takes 8 HP in the next
/// step and every 2.1 s after, which only Hero is told as a number, and goes out
/// after 22.5 s, though Hero's next hits would have lit it again: one as strong
/// does not prolong it [F OpenVSRO, e404152d5].
#[test]
fn a_fire_burns_until_its_strength_is_used_up() {
    let (mut world, [a, b], tiger) = at_the_monster(arena(TIGER), FIRE);
    let seen = over(&mut world, a, 800);
    let changes = bars(&seen)
        .into_iter()
        .filter(|(_, b)| b.source & 0x100 != 0);
    let changes: Vec<_> = changes
        .map(|(step, b)| (step, b.source, b.flag, b.bad_status))
        .collect();
    let lit = changes[0].0;
    let (hp, states) = (BARS_FLAG_HP, BARS_FLAG_BAD_STATUS);
    assert_eq!(
        changes,
        [
            (lit, 0x101, hp | states, Some(8)),
            (lit, 0x101, states, Some(8)),
            (lit + 675, 0x100, hp | states, Some(0)),
            (lit + 675, 0x100, states, Some(0)),
        ]
    );
    let number = |(step, packet): &(u64, Packet)| match packet {
        Packet::AilmentDamage(number) => Some((step - lit, number.clone())),
        _ => None,
    };
    let numbers: Vec<_> = seen.iter().filter_map(number).collect();
    let taken = AilmentDamage {
        unique_id: tiger,
        damage: 8,
    };
    let ticks = (0..11).map(|n| (1 + 63 * n, taken.clone()));
    assert_eq!(numbers, ticks.collect::<Vec<_>>());
    let of_it = |(opcode, body): &(u16, Vec<u8>)| {
        [0x3057, 0x3058].contains(opcode) && body.starts_with(&tiger.to_le_bytes())
    };
    let told = frames(&mut world, b).into_iter().filter(of_it);
    let told: Vec<_> = told.collect();
    assert_eq!(told, [LIT, OUT].map(|states| (0x3057, of(tiger, &states))));
}

/// A monster keeps off its share of the strength. Of 30, the 40 percent of the
/// row that its model links to leave 18, which burn 13.5 s; one that keeps off
/// everything never burns.
#[test]
fn a_monster_keeps_off_its_share_of_a_fire() {
    let burns_for = |percent: &str| {
        let mut refdata = arena(TIGER);
        let resists = row(81, &[(0, "7"), (7, percent)]);
        let text = |file: &str| match file {
            "refobjchar.tsv" => resists.as_str(),
            _ => "1954\t7",
        };
        refdata.add_resists(text).unwrap();
        let (mut world, [a, _], _) = at_the_monster(refdata, FIRE);
        let seen = bars(&over(&mut world, a, 800));
        let first = |source| Some(seen.iter().find(|(_, b)| b.source == source)?.0);
        Some(first(0x100)? - first(0x101)?)
    };
    assert_eq!(burns_for("40"), Some(405));
    assert_eq!(burns_for("100"), None);
}

/// Who comes to see a burning monster is not told that it burns, neither with
/// the monster nor as an answer to selecting it, but only when its HP changes
/// next [F OpenVSRO, e404152d5].
#[test]
fn who_comes_later_is_told_of_a_fire_when_the_hp_changes() {
    let (mut world, both, tiger) = at_the_monster(arena(TIGER), FIRE);
    until_brought(&mut world, both, tiger);
    let (c, _) = enter(&mut world, "Third");
    send(&mut world, c, SelectEntityRequest { unique_id: tiger });
    let hp = world.monster(tiger).unwrap().hp;
    let hp_only = [&[1][..], &of(tiger, &[1]), &hp.to_le_bytes()].concat();
    let (opcode, answer) = frames(&mut world, c).pop().unwrap();
    assert_eq!((opcode, &answer[..10]), (0xB045, &hp_only[..]));
    let told = bars(&over(&mut world, c, 3));
    let (step, first) = &told[0];
    assert_eq!((*step, first.source, first.bad_status), (1, 2, Some(8)));
}

/// A monster that burns to death is the kill of who lit the fire, as if a hit
/// had killed it: Hero is told the number, all who see the monster that it has
/// no HP and still burns, as in the captured deaths of burning monsters (2 of 2)
/// [V capture, peer vSRO], and that it is dead, and Hero gains.
#[test]
fn a_monster_that_burns_to_death_is_the_kill_of_who_lit_the_fire() {
    let (mut world, both, mob) = at_the_monster(levels(), FIRE);
    until_brought(&mut world, both, mob);
    world.monster_mut(mob).unwrap().hp = 3;
    steps(&mut world, 1);
    let [a, b] = both.map(|session| frames(&mut world, session));
    let empty = (0x3057, of(mob, &[2, 0, 5, 0, 0, 0, 0, 8, 0, 0, 0]));
    let dead = (0x30BF, of(mob, &[0, 2]));
    assert_eq!(b, [empty.clone(), dead.clone()]);
    let number = (0x3058, of(mob, &[8, 0, 0, 0]));
    assert_eq!(a[..4], [number, empty.clone(), empty, dead]);
    let gain = a.iter().find(|f| f.0 == 0x3056).expect("Hero gains");
    assert_eq!(gain.1[..4], mob.to_le_bytes());
}

/// A fire burns on when who lit it has left the game, and kills; nobody gains
/// by it.
#[test]
fn a_fire_outlasts_who_lit_it() {
    let (mut world, [a, b], mob) = at_the_monster(levels(), FIRE);
    until_brought(&mut world, [a, b], mob);
    world.disconnect(a);
    let hp = |world: &World| world.monster(mob).unwrap().hp;
    let before = hp(&world);
    steps(&mut world, 1);
    assert_eq!(hp(&world), before - 8);
    world.monster_mut(mob).unwrap().hp = 3;
    frames(&mut world, b);
    steps(&mut world, 63);
    let empty = (0x3057, of(mob, &[2, 0, 5, 0, 0, 0, 0, 8, 0, 0, 0]));
    let dead = (0x30BF, of(mob, &[0, 2]));
    assert_eq!(frames(&mut world, b), [empty, dead]);
}

/// A poison takes the 27 HP of its row every 2.1 s for 48 s, and never the last
/// HP: of 28, it takes 27 once and then nothing [F OpenVSRO, e404152d5].
#[test]
fn a_poison_leaves_one_hp() {
    let (mut world, [a, b], tiger) = at_the_monster(arena(TIGER), POISON);
    until_brought(&mut world, [a, b], tiger);
    world.disconnect(a);
    let hp = |world: &World| world.monster(tiger).unwrap().hp;
    let before = hp(&world);
    steps(&mut world, 64);
    assert_eq!(hp(&world), before - 2 * 27);
    world.monster_mut(tiger).unwrap().hp = 28;
    steps(&mut world, 2 * 63);
    assert_eq!(hp(&world), 1);
    frames(&mut world, b);
    let left = 48 * 30 - 64 - 2 * 63;
    let told = bars(&over(&mut world, b, left + 1)).into_iter();
    let told: Vec<_> = told.map(|(step, bars)| (step, bars.bad_status)).collect();
    assert_eq!(told, [(left, Some(0))]);
}

/// A monster that freezes stops where it is, and the blow it is at does not
/// land. It neither goes nor strikes until it has thawed, 1.5 s after the 2.91 s
/// of the frost [F OpenVSRO, e404152d5].
#[test]
fn a_frozen_monster_stands_until_it_has_thawed() {
    let mut refdata = lair(MANGNYANG, "500");
    let frost = learn(&mut refdata, FROST)[0];
    let (mut world, session, hero, mob) = against(refdata, novice());
    world.monster_mut(mob).unwrap().hp = 9999;
    send(&mut world, session, attack(mob));
    let blow = |(step, packet): &(u64, Packet)| match packet {
        Packet::ObjectActionUpdate(ObjectActionUpdate::Success { source, .. })
            if *source == mob =>
        {
            Some(*step)
        }
        _ => None,
    };
    while !over(&mut world, session, 1)
        .iter()
        .any(|p| blow(p).is_some())
    {}
    let here = in_world(world.monster(mob).unwrap().position);
    let away = Point {
        x: here.x + 100.0,
        ..here
    };
    world.walk_monster(mob, away, 5.0);
    bring(&mut world, hero, mob, frost, 1);
    let seen = over(&mut world, session, 200);
    let stopped = |(_, packet): &(u64, Packet)| matches!(packet, Packet::MovementPositionUpdate(at) if at.unique_id == mob);
    assert!(seen.iter().any(stopped));
    let next = seen.iter().find_map(blow).expect("it strikes again");
    let thawed = 88 + 45;
    assert!((thawed..thawed + 9).contains(&next), "{next}");
    let landed = |(step, packet): &(u64, Packet)| match packet {
        Packet::SkillEnd(SkillEnd::Success { target, .. }) if *target == hero => Some(*step),
        _ => None,
    };
    assert_eq!(seen.iter().find_map(landed), Some(next + 15));
}

/// Under a frostbite a monster goes at half its speed, also on the way it is on,
/// and acts half as fast. Who sees it is told both, and who comes later finds
/// both in its record. After 7.5 s it is as before [F OpenVSRO, e404152d5].
#[test]
fn a_frostbitten_monster_goes_half_as_fast() {
    let mut refdata = arena(TIGER);
    let bite = learn(&mut refdata, FROSTBITE)[0];
    let (mut world, session, hero, tiger) = against(refdata, novice());
    let data = world.monster(tiger).unwrap().data;
    let place = |world: &World| in_world(world.monster(tiger).unwrap().position);
    let from = place(&world);
    let to = Point {
        x: from.x + 600.0,
        ..from
    };
    world.walk_monster(tiger, to, data.run_speed);
    steps(&mut world, 30);
    frames(&mut world, session);
    bring(&mut world, hero, tiger, bite, 1);
    steps(&mut world, 30);
    let gone = place(&world).x - from.x;
    assert!((gone - 1.5 * data.run_speed).abs() < 0.01, "{gone}");
    let speeds = |pace: f32| (data.walk_speed * pace, data.run_speed * pace, 100.0 / pace);
    let told = |pace: f32| {
        let (walk_speed, run_speed, hwan_speed) = speeds(pace);
        let speeds = EntitySpeedUpdate {
            unique_id: tiger,
            walk_speed,
            run_speed,
        };
        let acts = EntityHwanSpeedUpdate {
            unique_id: tiger,
            hwan_speed,
        };
        [wire(speeds), wire(acts)]
    };
    assert_eq!(frames(&mut world, session), told(0.5));
    let shown = entity(tiger, world.monster(tiger).unwrap(), &world);
    let shown = shown.state.unwrap();
    let shown = (shown.walk_speed, shown.run_speed, shown.hwan_speed);
    assert_eq!(shown, speeds(0.5));
    steps(&mut world, 225 - 30);
    assert!(frames(&mut world, session).ends_with(&told(1.0)));
}

/// Under a shock of 50 in 100 a monster loses to the same blows what it would
/// with half its parry, and after 15 s it has all of it back [F OpenVSRO,
/// e404152d5].
#[test]
fn a_shocked_monster_parries_half_as_well() {
    let shocked = |percent: u32, parry: f32| {
        let imbue = format!("{SHOCK} {percent}");
        let (mut world, sessions, mob) = at_the_monster(arena(MANGNYANG), &imbue);
        until_brought(&mut world, sessions, mob);
        world.monster_mut(mob).unwrap().data.parry *= parry;
        steps(&mut world, 449);
        (world, mob)
    };
    let hp = |(world, mob): (World, u32)| world.monster(mob).unwrap().hp;
    let beaten = hp(shocked(50, 1.0));
    assert_eq!(beaten, hp(shocked(0, 0.5)));
    assert!(beaten < hp(shocked(0, 1.0)));

    let (mut world, mob) = shocked(50, 1.0);
    let parry = |world: &World| world.boosts(mob).on(Value::Parry, 100.0);
    assert_eq!(parry(&world), 50.0);
    steps(&mut world, 1);
    assert_eq!(parry(&world), 100.0);
}

/// Hero touches a Mangnyang, which gets the state and is as threatened as by 119 damage,
/// but loses no HP: it goes for Hero, though Second strikes it from then on. The touch that
/// would do more is not taken.
#[test]
fn a_touch_deals_nothing_but_brings_its_state_and_a_threat() {
    let mut refdata = lair(MANGNYANG, "0");
    let skills = learn(&mut refdata, TOUCHES);
    let hero = Character {
        skills,
        ..armed(novice())
    };
    let second = armed(character("Second", 989.0, 1419.0));
    let (mut world, cast) = shard(refdata, |_| {}, vec![hero, second]);
    let [(a, hero), (b, _)] = cast[..] else {
        panic!("two characters")
    };
    let (mob, monster) = world.monsters().next().expect("it is placed");
    let hp = monster.hp;
    send(&mut world, a, skill::cast(157, mob));
    steps(&mut world, 2);
    assert!(frames(&mut world, b).is_empty());
    send(&mut world, a, skill::cast(96, mob));
    steps(&mut world, 2);
    let seen = frames(&mut world, b);
    let nothing = [&[1, 1][..], &of(mob, &[0, 0x11, 0, 0, 0, 2, 0, 0, 0])].concat();
    let touch = |(opcode, body): &(u16, Vec<u8>)| *opcode == 0xB070 && body.ends_with(&nothing);
    assert!(seen.iter().any(touch), "{seen:x?}");
    assert!(seen.contains(&(0x3057, of(mob, &[1, 1, 4, 2, 0, 0, 0]))));
    assert_eq!(world.monster(mob).unwrap().hp, hp);

    // Until it has chosen its first blow, it goes for the last who hit it.
    steps(&mut world, 9);
    send(&mut world, b, attack(mob));
    let bitten = |(_, packet): &(u64, Packet)| match packet {
        Packet::ObjectActionUpdate(ObjectActionUpdate::Success { source, target, .. }) => {
            (*source == mob).then_some(*target)
        }
        _ => None,
    };
    let bitten: Vec<u32> = over(&mut world, b, 150).iter().filter_map(bitten).collect();
    assert!(!bitten.is_empty() && bitten.iter().all(|uid| *uid == hero));
    assert!(world.monster(mob).unwrap().hp < hp);
}

/// A hit tells which states it brought. One that deals nothing and tells of none is resisted:
/// the client writes that over who keeps the state off [F OpenVSRO, e404152d5].
#[test]
fn a_hit_tells_which_states_it_brought() {
    let told = |percent: &str| {
        let mut refdata = arena(TIGER);
        let resists = row(81, &[(0, "7"), (6, percent)]);
        let text = |file: &str| match file {
            "refobjchar.tsv" => resists.as_str(),
            _ => "1954\t7",
        };
        refdata.add_resists(text).unwrap();
        let skills = learn(&mut refdata, TOUCHES);
        let hero = Character { skills, ..novice() };
        let (mut world, session, _, tiger) = against(refdata, hero);
        send(&mut world, session, skill::cast(96, tiger));
        steps(&mut world, 60);
        let hit = of(tiger, &[0, 0x11, 0, 0, 0]);
        let states = |(opcode, body): (u16, Vec<u8>)| {
            let (head, states) = body.split_last_chunk()?;
            let told = opcode == 0xB070 && head.ends_with(&hit);
            told.then(|| u32::from_le_bytes(*states))
        };
        frames(&mut world, session).into_iter().find_map(states)
    };
    assert_eq!(told("40"), Some(2));
    assert_eq!(told("100"), Some(0));
}

/// An attack brings the states of its own row besides those of the imbue
/// [F OpenVSRO, e404152d5].
#[test]
fn a_wave_of_fire_burns_what_the_imbue_poisons() {
    let skills = format!("{POISON}\n{WAVE}");
    let (mut world, [a, b], mob) = at_the_monster(arena(MANGNYANG), &skills);
    send(&mut world, a, skill::cast(8278, mob));
    steps(&mut world, 90);
    let poisoned_and_burning = of(mob, &[1, 1, 4, 0x18, 0, 0, 0]);
    assert!(frames(&mut world, b).contains(&(0x3057, poisoned_and_burning)));
}
