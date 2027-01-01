//! Skills that hit more than their target.

use std::f32::consts::FRAC_PI_2;
use std::time::{Duration, Instant};

use packets::agent::ingame::{ActionKind, ObjectActionUpdate, SkillEnd};
use packets::Packet;

use super::super::target;
use super::kill::{levels, novice};
use super::skill::cast;
use crate::features::testing::fight::{
    self, against, armed, attack, lair, lair_with, learn_one, over, MANGNYANG,
};
use crate::features::testing::{character, frames, opcodes, send, shard, steps, REGION};
use crate::refdata::RefData;
use crate::store::{Character, Position};
use crate::world::{Event, Reason, SessionId, World};

/// Mangnyangs around the one at (979, 1419), whose bodies measure 6 as Hero's
/// measures 4: a circle of 10 around it ends 20 units away. In the order of
/// their uids: at its edge, past it, above it, three inside, and one past it on
/// the other side of Hero.
const AROUND: &str = "1933\t25000\t979.0\t0.0\t1439.0\r\n\
                      1933\t25000\t979.0\t0.0\t1440.0\r\n\
                      1933\t25000\t984.0\t40.0\t1419.0\r\n\
                      1933\t25000\t981.0\t0.0\t1419.0\r\n\
                      1933\t25000\t989.0\t0.0\t1419.0\r\n\
                      1933\t25000\t974.0\t0.0\t1424.0\r\n\
                      1933\t25000\t965.0\t0.0\t1434.0\r\n";

/// With 100,000 monsters elsewhere in the world, who strikes at many looks only at those
/// its client knows. A look at each would take milliseconds, so the limit leaves room for
/// any machine.
#[test]
fn a_strike_at_many_does_not_look_at_the_whole_world() {
    let (mut world, _, uid, near) = against(lair(MANGNYANG, "0"), novice());
    for n in 0..100_000_u32 {
        let at = Position::at(REGION + 10 + (n % 30) as u16, 960.0, 0.0, 960.0);
        world.place_monster(1933, at).unwrap();
    }
    let look = |_| {
        let started = Instant::now();
        let known: Vec<u32> = target::known(&world, uid, None)
            .map(|(uid, ..)| uid)
            .collect();
        assert_eq!(known, [near]);
        started.elapsed()
    };
    let mut times: Vec<Duration> = (0..100).map(look).collect();
    times.sort_unstable();
    assert!(times[50] < Duration::from_micros(200), "{:?}", times[50]);
}

/// `novice` with a skill of `params`, which is cast at a target or not, outside of
/// the towns.
fn versed(refdata: &mut RefData, params: &str, targeted: bool) -> Character {
    refdata
        .add_regions(&format!("{REGION}\t0\t0\tx\tx\t1\t1\t-1\n"))
        .unwrap();
    let row = format!("1 0 1 2 0 1000 0 0 1 {params}");
    Character {
        skills: vec![learn_one(refdata, &row, targeted)],
        ..novice()
    }
}

/// Hero next to the Mangnyangs of `refdata`, who is [`versed`] in a skill and
/// asks for it at the first of them, the fifth being dead, under `imbue` if there
/// is one: the world, its session and the uids of the Mangnyangs.
fn cast_among(
    mut refdata: RefData,
    params: &str,
    targeted: bool,
    imbue: Option<&str>,
) -> (World, SessionId, Vec<u32>) {
    refdata.add_npcs(AROUND).unwrap();
    let mut hero = versed(&mut refdata, params, targeted);
    let imbue = imbue.map(|imbue| learn_one(&mut refdata, imbue, false));
    hero.skills.extend(imbue);
    let (mut world, s, _, target) = against(refdata, hero);
    let all: Vec<u32> = world.monsters().map(|(uid, _)| uid).collect();
    world.monster_mut(all[4]).unwrap().hp = 0;
    if let Some(imbue) = imbue {
        send(&mut world, s, fight::cast(imbue));
    }
    send(&mut world, s, cast(1, target));
    (world, s, all)
}

/// Whom a cast of a skill of `params` hits, with the damage each takes, and for
/// whose death Hero gains EXP.
fn dealt(params: &str, targeted: bool, imbue: Option<&str>) -> (Vec<(usize, f32)>, Vec<usize>) {
    let (mut world, s, all) = cast_among(levels(), params, targeted, imbue);
    let place = |uid| all.iter().position(|other| *other == uid).unwrap();
    let (mut hit, mut gained) = (Vec::new(), Vec::new());
    for (_, packet) in over(&mut world, s, 4) {
        match packet {
            Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
                kind: ActionKind::Attack { damage: Some(d) },
                ..
            }) => {
                for entity in &d.entities {
                    let damage = entity.hits[0].value().unwrap().amount;
                    hit.push((place(entity.target), damage as f32));
                }
            }
            Packet::ReceiveExperience(p) => gained.push(place(p.exp_origin)),
            _ => {}
        }
    }
    (hit, gained)
}

/// [`dealt`] with the area `efr`, and the share each takes of what a target does,
/// in percent.
fn struck(efr: &str, targeted: bool) -> (Vec<(usize, u32)>, Vec<usize>) {
    let params = format!("att 1 100 10000 10000 0 efr {efr}");
    let whole = dealt(&params, true, None).0[0].1;
    let (hit, gained) = dealt(&params, targeted, None);
    let hit = hit.into_iter();
    let hit = hit.map(|(place, damage)| (place, (damage * 100.0 / whole).round() as u32));
    (hit.collect(), gained)
}

/// The living Mangnyangs in the circle are hit by their uids, not by who stands
/// nearest, each for 65 % of what the one before takes, and no more of them than
/// the skill hits. Each one that dies of it gives its own EXP.
#[test]
fn a_circle_hits_those_around_the_target_for_less_and_less() {
    let three = [(0, 100), (1, 65), (5, 42)];
    let all = [(0, 100), (1, 65), (5, 42), (6, 27)];
    for (efr, hit) in [
        ("1 2 10 3 35 24", &three[..]),
        ("1 2 10 5 35 24", &all),
        ("1 2 10 0 35 24", &all),
    ] {
        let dead: Vec<usize> = hit.iter().map(|(place, _)| *place).collect();
        assert_eq!(struck(efr, true), (hit.to_vec(), dead), "{efr}");
    }
}

/// A circle around Hero hits who stands near Hero. A line hits who stands on it
/// at any height, the one behind Hero too: past the bodies it ends after the 6
/// units that the skill reaches, or at the target, 10 units away. A chain hits
/// those nearest to the target, from centre to centre.
#[test]
fn the_other_shapes_hit_those_in_them() {
    for (efr, places) in [
        ("1 1 10 0 35 24", [0, 5, 6, 7]),
        ("1 3 10 0 35 24", [0, 3, 6, 7]),
        ("1 4 8 0 35 24", [0, 3, 5, 6]),
        ("1 6 20 5 35 24", [0, 6, 5, 1]),
        ("1 6 21 4 35 24", [0, 6, 5, 1]),
    ] {
        let hit: Vec<_> = places.into_iter().zip([100, 65, 42, 27]).collect();
        assert_eq!(struck(efr, true).0, hit, "{efr}");
    }
}

/// Under a lightning imbue, which adds as much here as the magical skill deals, a
/// hit jumps to the living monster nearest to the target, which takes 20 % of what
/// is magical in it. It jumps from nobody whom the skill does not hit alone, nor
/// with a skill that takes no imbue.
#[test]
fn lightning_jumps_on_from_who_is_hit_alone() {
    let lightning = "9 9 1 1 0 0 0 0 1 dura 5000 att 8 100 10000 10000 100 efr 1 6 35 2 80 24";
    let whole = dealt("att 8 100 10000 10000 0", true, None).0[0].1;
    for (params, next) in [
        ("att 1 100 10000 10000 100", Some((6, 20))),
        ("att 8 100 10000 10000 100", Some((6, 40))),
        (
            "att 8 100 10000 10000 100 efr 1 2 10 2 35 24",
            Some((1, 130)),
        ),
        ("att 8 100 10000 10000 0", None),
    ] {
        let hit = dealt(params, true, Some(lightning)).0;
        let share = |damage: f32| (damage * 100.0 / whole).round() as u32;
        let others: Vec<_> = hit[1..]
            .iter()
            .map(|&(place, damage)| (place, share(damage)))
            .collect();
        assert_eq!(others, Vec::from_iter(next), "{params}");
    }
}

/// Whoever the circle hits fights back, and nobody else.
#[test]
fn whoever_a_circle_hits_fights_back() {
    let params = "att 1 1 0 0 0 efr 1 2 10 3 35 24";
    let (mut world, s, all) = cast_among(lair(MANGNYANG, "0"), params, true, None);
    let mut biting = Vec::new();
    for (_, packet) in over(&mut world, s, 300) {
        match packet {
            Packet::ObjectActionUpdate(ObjectActionUpdate::Success { source, .. })
                if all.contains(&source) && !biting.contains(&source) =>
            {
                biting.push(source);
            }
            _ => {}
        }
    }
    biting.sort_unstable();
    assert_eq!(biting, [all[0], all[1], all[5]]);
}

/// A skill that needs no target hits those around Hero, whomever it is asked for
/// at: the first of them takes 65 % already.
#[test]
fn a_circle_without_a_target_hits_those_around_the_caster() {
    let all = [(0, 65), (5, 42), (6, 27), (7, 17)];
    for (efr, hit) in [("1 1 10 5 35 24", &all[..]), ("1 1 10 2 35 24", &all[..2])] {
        assert_eq!(struck(efr, false).0, hit, "{efr}");
    }
}

/// A circle of 200 around Hero takes in the Mangnyang next to him, but not the one on
/// the floor above.
#[test]
fn a_circle_ends_at_the_floor() {
    let there = |y: u32| format!("1933\t-32767\t10.0\t{y}.0\t0.0\r\n");
    let mut refdata = lair(&(there(0) + &there(140)), "0");
    let hero = versed(&mut refdata, "att 1 1 0 0 0 efr 1 1 200 5 35 24", false);
    refdata
        .add_regions("-32767\t0\t0\tx\tx\t1\t1\t-1\n")
        .unwrap();
    let position = Position::at(0x8001, 0.0, 0.0, 0.0);
    let (mut world, s, ..) = against(refdata, Character { position, ..hero });
    send(&mut world, s, fight::cast(1));
    steps(&mut world, 4);
    let hurt = world.monsters().map(|(_, m)| m.hp < m.data.max_hp);
    assert_eq!(Vec::from_iter(hurt), [true, false]);
}

/// Hero out of reach of the Mangnyang, who is [`versed`] in a skill and asks for
/// it without a target: the world, its session and Hero's uid.
fn cast_alone(params: &str, targeted: bool) -> (World, SessionId, u32) {
    let mut refdata = lair("1933\t25000\t999.0\t0.0\t1419.0\r\n", "0");
    let hero = versed(&mut refdata, params, targeted);
    let (mut world, s, hero, _) = against(refdata, hero);
    world.take_events();
    send(&mut world, s, fight::cast(1));
    (world, s, hero)
}

/// With nobody in the circle the cast goes out all the same, at nobody. Hero pays
/// for it and is in no fight.
#[test]
fn a_circle_with_nobody_in_it_is_cast_all_the_same() {
    let (mut world, s, hero) = cast_alone("att 1 1 0 0 0 efr 1 1 10 5 35 24", false);
    let mp = world.player(hero).unwrap().character.mp;
    steps(&mut world, 40);
    let sent = frames(&mut world, s);
    assert_eq!(opcodes(&sent), [0xB074, 0xB070, 0x3057, 0xB074]);
    let nobody = [0, 0, 0, 0, 1, 1, 0];
    assert!(sent[1].1.ends_with(&nobody), "{:?}", sent[1]);
    assert_eq!(world.player(hero).unwrap().character.mp, mp - 1);
}

/// In a town nobody strikes around itself: it is refused when it starts, and costs
/// nothing [F OpenVSRO, e404152d5].
#[test]
fn a_circle_is_not_cast_in_a_town() {
    let (mut world, s, hero) = cast_alone("att 1 1 0 0 0 efr 1 1 10 5 35 24", false);
    let character = &mut world.player_mut(hero).unwrap().character;
    character.position.region = REGION + 1;
    let mp = character.mp;
    steps(&mut world, 40);
    let sent = frames(&mut world, s);
    assert_eq!(opcodes(&sent), [0xB074, 0xB070, 0xB074]);
    assert_eq!(sent[1].1, [2, 0x18, 0x30]);
    assert_eq!(world.player(hero).unwrap().character.mp, mp);
}

/// A skill that needs a target and has none is taken and ends, in a town too, and costs
/// nothing [F OpenVSRO, e404152d5].
#[test]
fn a_skill_without_its_target_only_begins_and_ends() {
    let mut refdata = lair(MANGNYANG, "0");
    let hero = versed(&mut refdata, "att 1 1 0 0 0", true);
    let (mut world, s, hero, _) = against(refdata, hero);
    for region in [REGION, REGION + 1] {
        let character = &mut world.player_mut(hero).unwrap().character;
        character.position.region = region;
        let mp = character.mp;
        assert!(fight::fizzles(&mut world, s, fight::cast(1)), "{region}");
        assert_eq!(world.player(hero).unwrap().character.mp, mp);
    }
}

/// A trap is not cast if its row does not say how near one has to come to spring it.
#[test]
fn a_trap_that_nobody_can_spring_is_not_cast() {
    let (mut world, s, _) = cast_alone("att 1 1 0 0 0 trap efr 1 1 10 5 35 24", false);
    let events = world.take_events();
    let reason = Reason::NotHandled;
    assert!(matches!(events[..], [Event::Rejected { reason: r, .. }] if r == reason));
    assert!(frames(&mut world, s).is_empty());
}

/// The Mangnyang at (979, 1419), whose attacks have the area `efr` and hit `casting` ms after
/// they begin, struck by the first of three characters at `places`.
fn swept(efr: &str, casting: &str, places: [(f32, f32); 3]) -> (World, Vec<(SessionId, u32)>, u32) {
    let names = ["Hero", "Ada", "Bob"].into_iter().zip(places);
    let cast = names.map(|(name, (x, z))| armed(character(name, x, z)));
    let refdata = lair_with(MANGNYANG, casting, efr);
    let (mut world, cast) = shard(refdata, |_| {}, cast.collect());
    let mob = world.monsters().next().unwrap().0;
    world.monster_mut(mob).unwrap().hp = 10_000;
    send(&mut world, cast[0].0, attack(mob));
    (world, cast, mob)
}

/// The next blow of `mob` as `session` is told of it: whom it hits, with what it takes, or
/// nobody yet if it has only begun.
fn blow(world: &mut World, session: SessionId, mob: u32) -> Vec<(u32, u32)> {
    let mut frames = (0..200).flat_map(|_| over(world, session, 1));
    let blow = frames.find_map(|(_, packet)| match packet {
        Packet::ObjectActionUpdate(ObjectActionUpdate::Success { source, kind, .. }) => {
            (source == mob).then_some(kind)
        }
        Packet::SkillEnd(SkillEnd::Success { target, kind, .. }) => (target != mob).then_some(kind),
        _ => None,
    });
    let ActionKind::Attack {
        damage: Some(damage),
    } = blow.expect("it strikes back")
    else {
        return Vec::new();
    };
    let dealt = damage.entities.iter().map(|entity| {
        let values = entity.hits.iter().filter_map(|hit| hit.value());
        (entity.target, values.map(|value| value.amount).sum())
    });
    dealt.collect()
}

/// The body of the Mangnyang measures 6, so its circle of 10 ends 20 units from its target,
/// and who stands in it takes half of what that does.
#[test]
fn the_circle_of_a_monster_hits_those_around_its_target() {
    let places = [(969.0, 1419.0), (969.0, 1438.0), (969.0, 1440.0)];
    let (mut world, cast, mob) = swept("6645362 1 2 10 8 50 24", "0", places);
    let blow = blow(&mut world, cast[0].0, mob);
    let [(hero, whole), (ada, half)] = blow[..] else {
        panic!("{blow:?}");
    };
    assert_eq!([hero, ada], [cast[0].1, cast[1].1]);
    assert!(half.abs_diff(whole / 2) <= 2, "{half} of {whole}");
    let hp = |uid| world.player(uid).unwrap().character.hp;
    assert_eq!([hp(ada), hp(cast[2].1)], [239 - half, 239]);
}

/// The blows of the elders of Togui take a share of the most HP of whom they hit, besides
/// what they deal: here half of 239 with each hit, of which a blow has one or two.
#[test]
fn a_blow_can_take_a_share_of_the_most_hp() {
    let places = [(969.0, 1419.0), (969.0, 1500.0), (969.0, 1500.0)];
    let takes = |more| {
        let (mut world, cast, mob) = swept(more, "0", places);
        blow(&mut world, cast[0].0, mob)[0].1
    };
    let (plain, more) = (takes(""), takes("1885629746 50"));
    assert!([119, 2 * 119].contains(&(more - plain)), "{plain} {more}");
}

/// Who is out of the circle around a monster when its hits land is not hit, its target
/// neither.
#[test]
fn who_leaves_the_circle_around_a_monster_is_not_hit() {
    let places = [(969.0, 1419.0), (989.0, 1419.0), (979.0, 1440.0)];
    let (mut world, cast, mob) = swept("6645362 1 1 10 8 0 24", "1000", places);
    assert_eq!(blow(&mut world, cast[0].0, mob), []);
    let hero = world.player_mut(cast[0].1).unwrap();
    hero.character.position.x -= 20.0;
    let hit = blow(&mut world, cast[0].0, mob);
    let hit: Vec<_> = hit.into_iter().map(|(uid, _)| uid).collect();
    assert_eq!(hit, [cast[1].1]);
}

/// A blow that goes ahead goes to where its target stood as it began, and who sees it is told
/// which way that is. It misses the target that has stepped aside, and hits who stands there
/// when it lands, even if the target has died.
#[test]
fn who_steps_aside_is_missed_by_a_blow_that_goes_ahead() {
    const HERE: (f32, f32) = (979.0, 1409.0);
    for dies in [false, true] {
        let line = "6645362 1 3 5 8 0 24 1718187120";
        let (mut world, cast, mob) = swept(line, "1000", [HERE, (1079.0, 1419.0), (979.0, 1469.0)]);
        let mut seen = (0..200).flat_map(|_| over(&mut world, cast[0].0, 1));
        let way = seen.find_map(|(_, packet)| match packet {
            Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
                kind: ActionKind::Ahead { angle },
                ..
            }) => Some(angle),
            _ => None,
        });
        assert!((way.unwrap() + FRAC_PI_2).abs() < 0.001, "{way:?}");
        let hero = world.player_mut(cast[0].1).unwrap();
        match dies {
            true => hero.dead = true,
            false => hero.character.position.x += 40.0,
        }
        let ada = &mut world.player_mut(cast[1].1).unwrap().character;
        (ada.position.x, ada.position.z) = HERE;
        let hit = blow(&mut world, cast[0].0, mob);
        let hit: Vec<_> = hit.into_iter().map(|(uid, _)| uid).collect();
        assert_eq!(hit, [cast[1].1], "{dies}");
    }
}
