//! Who hides, what ends that, and who sees through it: Hero and Foe stand near the Mangnyang
//! of [`arena`].

use packets::agent::cape::CapeRequest;
use packets::agent::ingame::{SelectEntityRequest, BODY_STATE_NONE, BODY_STATE_STEALTH};
use sro_textdata::skilldata::Veil;

use crate::features::buff::api::{sees, struck, unveil};
use crate::features::buff::cast::running;
use crate::features::combat::api::{barred, engage, stands};
use crate::features::testing::fight::{arena, cast, hide, learn_one, HIDING, MANGNYANG};
use crate::features::testing::{character, frames, send, shard, steps};
use crate::store::Character;
use crate::world::{SessionId, World};

/// SKILL_EU_ROG_STEALTHA_DETECT_A_01 and SKILL_EU_WARRIOR_FRENZYA_DETECT_A_01, here without
/// their weapons.
const DETECT: &str = "9384 590 1 2 0 1166 10000 469762094 26 dura 60000 dtt 5 3 \
    efr 2 1 100 0 0 10";
const SEARCH: &str = "8469 539 1 2 500 1166 180000 0 53 nbuf bbuf dura 120000 dttp 5 3 \
    efr 1 1 100 0 0 26";

/// SKILL_EU_ROG_STEALTHP_TIME_A_01 and SKILL_EU_ROG_STEALTHP_MSPEED_A_01.
const PASSIVES: [&str; 2] = [
    "9356 585 1 0 0 0 0 0 0 setv STDU 12000",
    "9739 624 1 0 0 0 0 0 0 setv STSP 10",
];

/// The world, the session and the uid of Hero, who learned `hers`, and of Foe, who learned
/// the other two, 20 units from him.
fn two(hers: &[&str]) -> (World, [(SessionId, u32); 2]) {
    let mut refdata = arena(MANGNYANG);
    let mut learn = |lines: &[&str]| -> Vec<u32> {
        let ids = lines
            .iter()
            .map(|line| learn_one(&mut refdata, line, false));
        ids.collect()
    };
    let cast = [
        ("Hero", 969.0, learn(hers)),
        ("Foe", 989.0, learn(&[DETECT, SEARCH])),
    ];
    let cast = cast.map(|(name, x, skills)| Character {
        skills,
        ..character(name, x, 1419.0)
    });
    let (world, all) = shard(refdata, |_| {}, cast.into());
    (world, all.try_into().expect("two characters"))
}

/// Who may be attacked before may not once it hides, but by who sees it. Who has it selected
/// loses that, as if a menu had closed (0xB04B), and does not select it again
/// [F OpenVSRO, e404152d5].
#[test]
fn nobody_aims_at_the_hidden_who_does_not_see_them() {
    let (mut world, [(a, hero), (b, foe)]) = two(&[HIDING]);
    for (session, cape) in [(a, 1), (b, 3)] {
        send(&mut world, session, CapeRequest { cape });
    }
    steps(&mut world, 301);
    assert_eq!(barred(&world, foe, Some(hero)), None);
    let select = SelectEntityRequest { unique_id: hero };
    send(&mut world, b, select.clone());
    assert_eq!(world.selecting(hero), [b]);
    frames(&mut world, b);
    hide(&mut world, a);
    assert!(frames(&mut world, b).contains(&(0xB04B, vec![1])));
    assert_eq!(barred(&world, foe, Some(hero)), Some(0x3006));
    send(&mut world, b, select);
    assert_eq!(world.selecting(hero), []);
    send(&mut world, b, cast(9384));
    steps(&mut world, 2);
    assert_eq!(barred(&world, foe, Some(hero)), None);
}

/// The monster, which has no such buff, sees Hero by what is on him; the search is on the
/// monster too, but not on who searches [F OpenVSRO, e404152d5].
#[test]
fn a_search_shows_the_hidden_to_all() {
    let (mut world, [(a, hero), (b, foe)]) = two(&[HIDING]);
    let mob = world.monsters().next().unwrap().0;
    hide(&mut world, a);
    assert_eq!(stands(&world, mob, hero), None);
    send(&mut world, b, cast(8469));
    steps(&mut world, 20);
    assert!(stands(&world, mob, hero).is_some());
    let on = [hero, mob, foe].map(|uid| running(&world, uid).len());
    assert_eq!(on, [2, 1, 0]);
}

#[test]
fn some_monsters_see_the_hidden_by_nature() {
    let (mut world, [(a, hero), _]) = two(&[HIDING]);
    let mob = world.monsters().next().unwrap().0;
    hide(&mut world, a);
    assert!(!sees(&world, mob, hero));
    world.monster_mut(mob).unwrap().tactics.sees_hidden = true;
    assert!(sees(&world, mob, hero));
}

/// Of the same kind and of its level at least [F OpenVSRO, e404152d5].
#[test]
fn a_veil_covers_one_of_its_kind_up_to_its_level() {
    let of = |kinds, level| Veil { kinds, level };
    let cases = [(5, 3, true), (5, 4, true), (5, 2, false), (6, 9, false)];
    for (kinds, level, covers) in cases {
        assert_eq!(of(kinds, level).covers(of(1, 3)), covers, "{kinds} {level}");
    }
}

/// The state of the body goes to who sees Hero (0x30BF kind 4), and his 0xB0BD says by how
/// much it is longer. Half as fast, he is a tenth faster than that for the passive skill
/// [F OpenVSRO, e404152d5].
#[test]
fn who_hides_is_slower_and_all_are_told() {
    let passives = [HIDING, PASSIVES[0], PASSIVES[1]];
    for (hers, longer, runs) in [(&passives[..1], 0, 25.0), (&passives[..], 12_000, 27.5)] {
        let (mut world, [(a, hero), (b, _)]) = two(hers);
        frames(&mut world, b);
        hide(&mut world, a);
        let told = frames(&mut world, b);
        let state = [&hero.to_le_bytes()[..], &[4, BODY_STATE_STEALTH]].concat();
        assert!(told.contains(&(0x30BF, state)));
        let added = told.iter().find(|(opcode, _)| *opcode == 0xB0BD).unwrap();
        assert!(added.1.ends_with(&u32::to_le_bytes(longer)));
        assert_eq!(world.player(hero).unwrap().run_speed, runs);
        assert_eq!(running(&world, hero)[0].buff.dura_ms, Some(60_000 + longer));
    }
}

/// A hit, what he casts himself and a talk end it, and he is as fast as before
/// [F OpenVSRO, e404152d5].
#[test]
fn a_hit_or_an_act_ends_the_hiding() {
    let ends: [fn(&mut World, SessionId, u32); 3] = [
        |world, _, hero| struck(world, hero, 1),
        |world, a, _| {
            send(world, a, cast(9384));
            steps(world, 5);
        },
        |world, _, hero| unveil(world, hero),
    ];
    for end in ends {
        let (mut world, [(a, hero), _]) = two(&[HIDING, DETECT]);
        hide(&mut world, a);
        assert_eq!(world.body_state(hero), BODY_STATE_STEALTH);
        end(&mut world, a, hero);
        assert_eq!(world.body_state(hero), BODY_STATE_NONE);
        assert_eq!(world.player(hero).unwrap().run_speed, 50.0);
    }
}

#[test]
fn nobody_hides_in_a_fight() {
    let (mut world, [(a, hero), _]) = two(&[HIDING]);
    engage(&mut world, hero);
    hide(&mut world, a);
    assert_eq!(world.body_state(hero), BODY_STATE_NONE);
}
