//! The states a hit brings onto a character: what its client is told, and what it can
//! still do.

use packets::agent::ingame::{
    Ailment, AilmentDamage, CharacterDied, EntityHwanSpeedUpdate, EntitySpeedUpdate,
    ObjectActionRequest, ObjectActionUpdate, StateBoard, StateSlot,
};
use packets::agent::prelude::{ItemUseRequest, MovementRequest};
use packets::Packet;

use super::super::ailment::{bring, cure, helpless, news, still};
use super::ailment::{FIRE, FROST, FROSTBITE, OUT, SHOCK};
use super::bleed::BLEEDING;
use super::blow::bite;
use super::foes::{crowd, heard, hp, BLUE, OF_17, RED};
use super::kill::{levels, novice};
use super::skill::cast as cast_on;
use super::stun::STUN;
use crate::blue::tests::{blue as with, with_rows};
use crate::features::buff::api as buff;
use crate::features::movement::api::mount;
use crate::features::testing::fight::{
    against, attack, cast, lair, learn, learn_aid, learn_one, over, MANGNYANG,
};
use crate::features::testing::{
    horse_row, of, opcodes, record, row, send, steps, teleport, wire, HORSE, REGION,
};
use crate::refdata::{Cure, RefData};
use crate::store::Item;
use crate::values;
use crate::world::{SessionId, World};

/// Red and Blue, foes 5 units apart who can use the imbue `line`, which is the skill: the
/// world, their sessions and uids, and the skill.
pub(super) fn foes(line: &str) -> (World, [(SessionId, u32); 2], u32) {
    let (world, cast, imbue) = camps(line, &[RED, BLUE]);
    (world, [cast[0], cast[1]], imbue)
}

/// Who fights in `capes`, as [`foes`], and knows the [`CURES`]. The second has two of a
/// pill with 36 points against a frost and a fire and 1 against else;
/// ITEM_ETC_CURE_ALL_01 has 36 against all. It has two of ITEM_ETC_CURE_RANDOM_01 too. A
/// [`SUIT`] is there to wear.
fn camps(line: &str, capes: &[u8]) -> (World, Vec<(SessionId, u32)>, u32) {
    let mut refdata = with_rows(levels());
    refdata.add_levels(OF_17).unwrap();
    refdata.add_characters(&horse_row()).unwrap();
    let named = [(0, "1"), (1, "55"), (2, "PILL")];
    let kind = [(9, "3"), (10, "3"), (11, "2"), (12, "6")];
    let points = [(118, "36"), (120, "1"), (122, "36"), (124, "1"), (126, "1")];
    let pill = row(161, &[&named[..], &kind, &points].concat());
    refdata.add_items(&pill).unwrap();
    let named = [(0, "1"), (1, "57"), (2, "PURIFICATION")];
    let kind = [(9, "3"), (10, "3"), (11, "2"), (12, "1")];
    let params = [(118, "25145280"), (120, "3"), (122, "100")];
    let pill = row(161, &[&named[..], &kind, &params].concat());
    refdata.add_items(&pill).unwrap();
    let named = [(0, "1"), (1, "56"), (2, "SUIT")];
    let defenses = [65, 66, 76, 77].map(|column| (column, "50"));
    let suit = row(161, &[&named[..], &defenses].concat());
    refdata.add_items(&suit).unwrap();
    let imbue = learn(&mut refdata, line)[0];
    let [one, both] = CURES.map(|line| learn_aid(&mut refdata, line, true));
    learn_one(&mut refdata, WARMTH, false);
    learn_one(&mut refdata, INNOCENT, false);
    let (mut world, cast) = crowd(refdata, &[imbue, one, both], capes);
    let second = &mut world.player_mut(cast[1].1).unwrap().character;
    second.bag.push(Item::new(13, 55, 2));
    second.bag.push(Item::new(14, 57, 2));
    (world, cast, imbue)
}

/// Clothes with 50 of either defense.
const SUIT: u32 = 56;

/// SKILL_CH_WATER_CURE_A_01, which takes 36 points off of up to two states, and the same
/// for one.
const CURES: [&str; 2] = [
    "146 294 1 2 0 1000 2100 0 29 curt 63 36 curl 25145280 100 1 rcur 2",
    "147 294 1 2 0 1000 2100 0 29 curt 63 36 curl 25145280 100 1 rcur 1",
];

/// SKILL_CH_FIRE_SHIELD_A_01.
const WARMTH: &str = "127 274 1 2 0 2000 5000 16 72 cbuf dura 1814400000 bgra 63 18";

/// SKILL_EU_CLERIC_SAINTA_ABNORMAL_A_01, but it takes 100 percent off the chances and not 50.
const INNOCENT: &str = "128 275 1 2 0 0 5000 16 72 dura 300000 reat 63 48 real 25145280 100 2";

/// Blue's use of a pill.
const PILL: ItemUseRequest = ItemUseRequest::Simple {
    slot: 13,
    type_id: 0x316C,
};

/// Blue's use of a purification pill of the third level.
const PURIFICATION: ItemUseRequest = ItemUseRequest::Simple {
    slot: 14,
    type_id: 0x096C,
};

/// Two curses of the second level at every hit, as an imbue.
const CURSES: &str = "126 273 1 1 0 0 5000 1 52 dura 5000 att 8 100 16 26 100 \
    csmd 30000 100 2 5 cssr 30000 100 2 5";

/// The Mangnyang with the fire of MOB_EU_BAROI in every hit of its first attack, instead of in
/// 20 of 100.
pub(super) fn fiery() -> RefData {
    let mut refdata = lair(MANGNYANG, "0");
    let times = [(13, "2400"), (14, "3000")];
    let kind = [(1, "160"), (8, "2"), (21, "10"), (66, "100"), (67, "80")];
    let hits = ["6386804", "5", "200", "17", "19", "100"];
    let fire = ["25205", "38", "100", "9"];
    let params: Vec<_> = (69..).zip([&hits[..], &fire].concat()).collect();
    let bite = row(119, &[&times[..], &kind, &params].concat());
    refdata.add_skills(&bite).unwrap();
    refdata
}

/// The hits of a monster bring the states of its skill. Hero dies of its fire as of its hits,
/// but of nobody once the monster is gone [F OpenVSRO, e404152d5].
#[test]
fn a_monster_brings_its_states() {
    let causes = [CharacterDied::MONSTER, CharacterDied::NOBODY];
    for cause in causes {
        let (mut world, session, hero, mob) = against(fiery(), novice());
        bite(&mut world, hero, 1.0, false);
        assert_eq!(news(&mut world, hero).0, Ailment::Burn.bit());
        world.player_mut(hero).unwrap().character.hp = 1;
        if cause == CharacterDied::NOBODY {
            world.remove_monster(mob);
        }
        let mut told = over(&mut world, session, 3).into_iter();
        let died = told.find_map(|(_, packet)| match packet {
            Packet::CharacterDied(died) => Some(died.death_cause),
            _ => None,
        });
        assert_eq!(died, Some(cause));
    }
}

/// Red's blow lights a fire on Blue, whose client is told how long it lasts and how strong
/// it is, and both clients what it takes. Who burns to death loses no EXP and burns no
/// more [F OpenVSRO, e404152d5].
#[test]
fn a_foe_burns_to_death_without_a_loss() {
    let (mut world, [(red, _), (blue, b)], fire) = foes(FIRE);
    send(&mut world, red, cast(fire));
    steps(&mut world, 2);
    send(&mut world, red, attack(b));
    world.step();
    let burns = StateSlot {
        index: 3,
        lasts: 225,
        elapsed: 0,
        strength: 30,
    };
    let board = StateBoard { slots: vec![burns] };
    assert!(heard(&mut world, blue).contains(&wire(board)));
    send(&mut world, red, ObjectActionRequest::Cancel);
    heard(&mut world, red);
    let before = hp(&world, b);
    world.step();
    assert_eq!(hp(&world, b), before - 8);
    let taken = wire(AilmentDamage {
        unique_id: b,
        damage: 8,
    });
    for session in [red, blue] {
        assert_eq!(heard(&mut world, session)[0], taken);
    }

    steps(&mut world, 62);
    let c = &mut world.player_mut(b).unwrap().character;
    (c.hp, c.level, c.max_level, c.exp) = (8, 17, 17, 35);
    world.step();
    let player = world.player(b).unwrap();
    assert!(player.dead);
    assert_eq!((player.character.level, player.character.exp), (17, 35));
    heard(&mut world, red);
    world.step();
    assert_eq!(heard(&mut world, red), [(0x3057, of(b, &OUT))]);
}

/// Blue is frozen on its way: it stops, and what it asks for is dropped or refused. What it
/// asks for while it thaws begins when it has, 1.5 s after the 2.91 s of the frost
/// [F OpenVSRO, e404152d5].
#[test]
fn who_is_frozen_does_nothing_until_it_has_thawed() {
    let (mut world, [(red, a), (blue, b)], frost) = foes(FROST);
    let mangnyang = world.monsters().next().unwrap().0;
    let away = || MovementRequest::ToLocation {
        region: REGION,
        x: 1069,
        y: 0,
        z: 1419,
    };
    send(&mut world, blue, away());
    steps(&mut world, 10);
    heard(&mut world, red);
    bring(&mut world, a, b, frost, 1);
    let began = world.steps();
    assert_eq!(opcodes(&heard(&mut world, red)), [0xB023]);
    let here = |world: &World| world.player(b).unwrap().character.position;
    let stands = here(&world);
    teleport(&mut world, red, 969.0, 1419.0);
    let shown = record(&mut world, red, b).state.unwrap();
    assert_eq!(shown.motion_state, 10);
    heard(&mut world, blue);
    send(&mut world, blue, away());
    send(&mut world, blue, attack(mangnyang));
    world.step();
    let refused = [
        (0xB070, vec![2, 0x09, 0x30]),
        (0xB074, vec![3, 0, 0x04, 0x40]),
    ];
    assert_eq!(heard(&mut world, blue), refused);

    let thaws = began + 88 - world.steps();
    steps(&mut world, thaws);
    heard(&mut world, blue);
    send(&mut world, blue, attack(mangnyang));
    let strikes = |(_, packet): &(u64, Packet)| match packet {
        Packet::ObjectActionUpdate(ObjectActionUpdate::Success { source, .. }) => *source == b,
        _ => false,
    };
    assert!(!over(&mut world, blue, 44).iter().any(strikes));
    assert_eq!(here(&world), stands);
    assert!(over(&mut world, blue, 60).iter().any(strikes));
}

/// A stunned character stands in a motion of its own, what it asks for is refused, and no
/// pill helps. Its board has the level of the stun as its strength. After 5 s it is free at
/// once [F OpenVSRO, e404152d5].
#[test]
fn who_is_stunned_does_nothing_until_it_ends() {
    let (mut world, [(red, a), (blue, b)], stun) = foes(STUN);
    let mangnyang = world.monsters().next().unwrap().0;
    heard(&mut world, blue);
    bring(&mut world, a, b, stun, 1);
    let ends = world.steps() + 150;
    let slot = StateSlot {
        index: 14,
        lasts: 50,
        elapsed: 0,
        strength: 2,
    };
    let board = StateBoard { slots: vec![slot] };
    assert!(heard(&mut world, blue).contains(&wire(board)));
    teleport(&mut world, red, 969.0, 1419.0);
    let shown = record(&mut world, red, b).state.unwrap();
    assert_eq!(shown.motion_state, 9);
    send(&mut world, blue, PILL);
    send(&mut world, blue, PURIFICATION);
    send(&mut world, blue, attack(mangnyang));
    world.step();
    let refused = (0xB070, vec![2, 0x09, 0x30]);
    assert!(heard(&mut world, blue).contains(&refused));
    while world.steps() < ends - 1 {
        world.step();
    }
    assert!(helpless(&world, b));
    world.step();
    assert!(!still(&world, b));
}

/// Under a frostbite Blue goes at half its speed and strikes half as often, which who sees
/// it is told and finds in its record, and after 7.5 s it is as before [F OpenVSRO,
/// e404152d5].
#[test]
fn a_frostbitten_character_goes_and_strikes_half_as_fast() {
    let (mut world, [(red, a), (blue, b)], bite) = foes(FROSTBITE);
    let player = world.player(b).unwrap();
    let (walks, runs) = (player.walk_speed, player.run_speed);
    let told = |pace: f32| {
        let speeds = EntitySpeedUpdate {
            unique_id: b,
            walk_speed: walks * pace,
            run_speed: runs * pace,
        };
        let acts = EntityHwanSpeedUpdate {
            unique_id: b,
            hwan_speed: 100.0 / pace,
        };
        [wire(speeds), wire(acts)]
    };
    bring(&mut world, a, b, bite, 1);
    assert_eq!(heard(&mut world, red), told(0.5));
    steps(&mut world, 225);
    assert_eq!(heard(&mut world, red), told(1.0));

    bring(&mut world, a, b, bite, 1);
    send(&mut world, blue, attack(a));
    let strikes = |(step, packet): (u64, Packet)| match packet {
        Packet::ObjectActionUpdate(ObjectActionUpdate::Success { source, .. }) if source == b => {
            Some(step)
        }
        _ => None,
    };
    let seen = over(&mut world, blue, 100).into_iter();
    let strikes: Vec<_> = seen.filter_map(strikes).collect();
    assert_eq!(strikes[1] - strikes[0], 2 * 36 + 3);
    teleport(&mut world, red, 969.0, 1419.0);
    let shown = record(&mut world, red, b).state.unwrap();
    assert_eq!((shown.run_speed, shown.hwan_speed), (runs * 0.5, 200.0));
}

/// Under a shock of 50 in 100 Blue has half its parry, and all of it again after 15 s; its
/// client is told its values both times (0x303D) [F OpenVSRO, e404152d5].
#[test]
fn a_shocked_character_parries_half_as_well() {
    let (mut world, [(_, a), (blue, b)], shock) = foes(&format!("{SHOCK} 50"));
    let parry = |world: &World| values::now(world, b).parry;
    let usual = parry(&world);
    bring(&mut world, a, b, shock, 1);
    assert_eq!(parry(&world), usual / 2);
    assert_eq!(opcodes(&heard(&mut world, blue)), [0x303D, 0x30D2]);
    steps(&mut world, 450);
    assert_eq!(parry(&world), usual);
    assert!(opcodes(&heard(&mut world, blue)).contains(&0x303D));
}

/// While Blue bleeds, both its defenses are 20 percent less, and a curse takes its points off
/// one of them; its client is told its values when that begins and when it ends (0x303D)
/// [F OpenVSRO, e404152d5].
#[test]
fn a_weakened_character_defends_itself_less() {
    let bleeding = BLEEDING.replace("156", "1");
    // SKILL_EU_WARLOCK_RAZEA_MAGICAL_A_01 at every cast, with 5 points instead of 49.
    let curse = "10839 687 1 2 0 500 2000 0 0 csmd 30000 100 3 5 tant 244";
    for (state, left) in [(&bleeding[..], [40.0, 40.0]), (curse, [50.0, 45.0])] {
        let (mut world, [(_, a), (blue, b)], state) = foes(state);
        let equipment = &mut world.player_mut(b).unwrap().character.equipment;
        equipment.push(Item::one(1, SUIT));
        let defenses = |world: &World| {
            let v = values::now(world, b);
            [v.phy_defense, v.mag_defense]
        };
        bring(&mut world, a, b, state, 1);
        assert_eq!(defenses(&world), left);
        assert_eq!(opcodes(&heard(&mut world, blue)), [0x303D, 0x30D2]);
        steps(&mut world, 900);
        assert_eq!(defenses(&world), [50.0; 2]);
        assert!(opcodes(&heard(&mut world, blue)).contains(&0x303D));
    }
}

/// A pill takes 27 s off a fire of 54 points, which lasts 40.5 s. It ends a frost of 30 at
/// once, and Blue thaws from then on. The next pill waits [F OpenVSRO, e404152d5].
#[test]
fn a_pill_ends_states_sooner() {
    let (mut world, [(_, a), (blue, b)], fire) = foes(&FIRE.replace("bu 30", "bu 54"));
    bring(&mut world, a, b, fire, 1);
    steps(&mut world, 30);
    heard(&mut world, blue);
    send(&mut world, blue, PILL);
    send(&mut world, blue, PILL);
    let burns = StateSlot {
        index: 3,
        lasts: 405,
        elapsed: 280,
        strength: 54,
    };
    let board = StateBoard { slots: vec![burns] };
    let told = heard(&mut world, blue);
    assert_eq!(opcodes(&told), [0xB04C, 0x305C, 0x30D2, 0xB04C]);
    assert_eq!(told[2], wire(board));
    assert_eq!(told[3].1, [2, 0x5B, 0x18]);
    let empty = wire(StateBoard::default());
    steps(&mut world, 374);
    assert!(!heard(&mut world, blue).contains(&empty));
    world.step();
    assert!(heard(&mut world, blue).contains(&empty));

    let (mut world, [(_, a), (blue, b)], frost) = foes(FROST);
    bring(&mut world, a, b, frost, 1);
    send(&mut world, blue, PILL);
    steps(&mut world, 44);
    assert!(still(&world, b));
    world.step();
    assert!(!still(&world, b));
}

/// A purification pill ends one state with a level and is for no other, and the next waits
/// 20.1 s [F OpenVSRO, e404152d5].
#[test]
fn a_purification_pill_ends_one_curse() {
    let (mut world, [(_, a), (blue, b)], states) = foes(&format!("{CURSES} es 60 100 0"));
    bring(&mut world, a, b, states, 1);
    heard(&mut world, blue);
    send(&mut world, blue, PURIFICATION);
    assert_eq!(opcodes(&heard(&mut world, blue)), [0xB04C, 0x305C]);
    world.step();
    assert_eq!(news(&mut world, b).0.count_ones(), 2);
    steps(&mut world, 601);
    heard(&mut world, blue);
    send(&mut world, blue, PURIFICATION);
    assert_eq!(heard(&mut world, blue), [(0xB04C, vec![2, 0x5B, 0x18])]);
    world.step();
    send(&mut world, blue, PURIFICATION);
    world.step();
    assert_eq!(news(&mut world, b).0, Ailment::ElectricShock.bit());
}

/// Of the states that are five levels above the pill it ends one in five
/// [F OpenVSRO, e404152d5].
#[test]
fn a_purification_pill_seldom_ends_a_much_higher_curse() {
    let curse = "10839 687 1 2 0 500 2000 0 0 csmd 30000 100 8 5 tant 244";
    let (mut world, [(_, a), (_, b)], curse) = foes(curse);
    let pill = Cure {
        ends: 25145280,
        percent: 100,
        level: 3,
        most: 1,
        ..Cure::default()
    };
    let mut ended = 0;
    for _ in 0..100 {
        bring(&mut world, a, b, curse, 1);
        cure(&mut world, b, &pill);
        world.step();
        ended += u32::from(news(&mut world, b).0 == 0);
    }
    assert!((19..=21).contains(&ended), "{ended}");
}

/// What a buff keeps off of the states makes them weaker, and shorter for it
/// [F OpenVSRO, e404152d5].
#[test]
fn a_shield_of_fire_weakens_the_states() {
    let (mut world, [(_, a), (blue, b)], fire) = foes(FIRE);
    let warmth = world.refdata().buff(127).unwrap();
    buff::finish(&mut world, b, &warmth, 0, Some(b));
    heard(&mut world, blue);
    bring(&mut world, a, b, fire, 1);
    let burns = StateSlot {
        index: 3,
        lasts: 180,
        elapsed: 0,
        strength: 24,
    };
    let board = StateBoard { slots: vec![burns] };
    assert!(heard(&mut world, blue).contains(&wire(board)));
}

/// A buff that takes more than their strength from some, and all of their chance from the
/// others, keeps them off [F OpenVSRO, e404152d5].
#[test]
fn a_blessing_keeps_the_states_off() {
    for line in [FIRE, CURSES] {
        let (mut world, [(_, a), (blue, b)], skill) = foes(line);
        let blessing = world.refdata().buff(128).unwrap();
        buff::finish(&mut world, b, &blessing, 0, Some(b));
        heard(&mut world, blue);
        bring(&mut world, a, b, skill, 10);
        let told = heard(&mut world, blue);
        assert!(!told.iter().any(|(opcode, _)| *opcode == 0x30D2), "{line}");
    }
}

/// So does a blue value of what Blue wears. One against stuns keeps them off as often as it
/// says [F OpenVSRO, e404152d5].
#[test]
fn blue_values_are_against_states() {
    for (line, against) in [(FIRE, (29, 40)), (STUN, (281, 100))] {
        let (mut world, [(_, a), (session, b)], skill) = foes(line);
        let worn = &mut world.player_mut(b).unwrap().character.equipment;
        worn.push(with(9, 1, &[against]));
        heard(&mut world, session);
        bring(&mut world, a, b, skill, 10);
        let burns = StateSlot {
            index: 3,
            lasts: 135,
            elapsed: 0,
            strength: 18,
        };
        let board = wire(StateBoard { slots: vec![burns] });
        let told = heard(&mut world, session);
        let told = told.into_iter().find(|(opcode, _)| *opcode == 0x30D2);
        assert_eq!(told, (line == FIRE).then_some(board));
    }
}

/// Blue's friend cures Blue, which takes its points off of as many states as it says, or ends
/// them if they have a level; which, chance decides [F OpenVSRO, e404152d5].
#[test]
fn a_cure_ends_as_many_states_as_it_says() {
    let hurts = FIRE.replace("bu 30", "es 30 100 0 bu 30");
    for (hurts, cure, left) in [
        (&hurts[..], 146, 0),
        (&hurts[..], 147, 1),
        (CURSES, 146, 0),
        (CURSES, 147, 1),
    ] {
        let (mut world, cast, hurts) = camps(hurts, &[RED, BLUE, BLUE]);
        let [(_, a), (blue, b), (friend, _)] = cast[..] else {
            panic!("three characters")
        };
        bring(&mut world, a, b, hurts, 1);
        send(&mut world, friend, cast_on(cure, b));
        let boards = over(&mut world, blue, 9).into_iter();
        let boards = boards.filter_map(|(_, packet)| match packet {
            Packet::StateBoard(board) => Some(board.slots.len()),
            _ => None,
        });
        let boards: Vec<usize> = boards.collect();
        assert_eq!((boards[0], boards.last()), (2, Some(&left)));
    }
}

/// Who rides gets no state, and neither does what it rides [F OpenVSRO, e404152d5].
#[test]
fn a_rider_gets_no_state() {
    let (mut world, [(_, a), (blue, b)], fire) = foes(FIRE);
    mount(&mut world, b, HORSE, 983);
    heard(&mut world, blue);
    bring(&mut world, a, b, fire, 1);
    assert!(heard(&mut world, blue).is_empty());
}
