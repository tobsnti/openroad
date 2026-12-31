//! Characters in capes fight each other.

use packets::agent::cape::CapeRequest;
use packets::agent::ingame::{
    ActionKind, GetUpRequest, ObjectActionUpdate, BODY_STATE_UNTOUCHABLE,
};
use packets::Packet;

use super::kill::levels;
use super::skill::cast as cast_on;
use crate::features::combat::api::kill;
use crate::features::movement::api::mount;
pub(super) use crate::features::testing::fight::refused;
use crate::features::testing::fight::{
    armed, attack, cast as cast_around, learn_aid, learn_one, over,
};
use crate::features::testing::{
    character, found_party, frames, horse_row, opcodes, send, shard, steps, HORSE, REGION,
};
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::set_gm_level;
use crate::store::Character;
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

pub(super) const RED: u8 = 1;
pub(super) const BLUE: u8 = 3;
const YELLOW: u8 = 5;

/// The first six columns of `leveldata.txt` for the levels 16 and 17: who dies at 17 by a
/// monster loses EXP.
pub(super) const OF_17: &str = "16\t127840\t1\t0\t0\t376\r\n17\t161798\t1\t0\t0\t400";

/// Who is untouchable.
#[derive(Default)]
struct Untouchable(Option<u32>);

/// Characters who can `skills`, 5 units apart from (969, 1419) on, in `capes`, 0 for
/// none, where characters may fight: their sessions and uids.
pub(super) fn crowd(
    mut refdata: RefData,
    skills: &[u32],
    capes: &[u8],
) -> (World, Vec<(SessionId, u32)>) {
    refdata
        .add_regions(&format!("{REGION}\t0\t0\tx\tx\t1\t1\t-1\n"))
        .unwrap();
    let extra = |r: &mut Registrar| {
        r.state::<Untouchable>();
        r.dimension("body", |world, uid| {
            let spared = world.state::<Untouchable>().0 == Some(uid);
            if spared {
                BODY_STATE_UNTOUCHABLE
            } else {
                0
            }
        });
    };
    let all = (0..capes.len()).map(|at| Character {
        skills: skills.to_vec(),
        ..armed(character(
            &format!("No{at}"),
            969.0 + 5.0 * at as f32,
            1419.0,
        ))
    });
    let (mut world, cast) = shard(refdata, extra, all.collect());
    for (&(session, _), &cape) in cast.iter().zip(capes).filter(|(_, cape)| **cape > 0) {
        send(&mut world, session, CapeRequest { cape });
    }
    steps(&mut world, 10 * STEPS_PER_SECOND);
    for (session, _) in &cast {
        frames(&mut world, *session);
    }
    (world, cast)
}

/// What the client of `session` is sent, but for where the Mangnyang walks (0xB021).
pub(super) fn heard(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let sent = frames(world, session).into_iter();
    sent.filter(|(opcode, _)| *opcode != 0xB021).collect()
}

pub(super) fn hp(world: &World, uid: u32) -> u32 {
    world.player(uid).unwrap().character.hp
}

/// Whom the first cast or swing hits that the client of `session` is told of within a
/// second.
fn hit(world: &mut World, session: SessionId) -> Vec<u32> {
    let mut seen = over(world, session, STEPS_PER_SECOND).into_iter();
    let hit = seen.find_map(|(_, packet)| match packet {
        Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
            kind: ActionKind::Attack { damage },
            ..
        }) => damage,
        _ => None,
    });
    let hit = hit.expect("something is hit").entities.into_iter();
    hit.map(|entity| entity.target).collect()
}

/// Red strikes blue, and strikes on until blue is dead. Whoever sees them is told of the
/// hits and that both fight, and blue alone what it has left. It loses no EXP
/// [F OpenVSRO, e404152d5].
#[test]
fn a_foe_is_hit_and_dies_without_a_loss() {
    let mut refdata = levels();
    refdata.add_levels(OF_17).unwrap();
    let (mut world, cast) = crowd(refdata, &[], &[RED, BLUE, 0]);
    let [(red, a), (blue, b), (other, _)] = cast[..] else {
        panic!("three characters");
    };
    let told = |world: &mut World| [red, blue, other].map(|s| opcodes(&frames(world, s)));
    send(&mut world, red, attack(b));
    world.step();
    let hit = [0xB070, 0x30BF, 0x30BF];
    let [to_red, to_blue, to_other] = told(&mut world);
    assert_eq!(to_red, [&[0xB074][..], &hit].concat());
    assert_eq!(to_blue, [&hit[..], &[0x3057]].concat());
    assert_eq!(to_other, hit);
    assert!(hp(&world, b) < 239 && hp(&world, a) == 239);

    let c = &mut world.player_mut(b).unwrap().character;
    (c.hp, c.level, c.max_level, c.exp) = (1, 17, 17, 35);
    steps(&mut world, 39);
    let [to_red, to_blue, _] = told(&mut world);
    assert_eq!(to_red, hit);
    let death = [0xB070, 0x3011, 0x30BF, 0x30BF, 0x3057, 0x30D2];
    assert_eq!(to_blue, death);
    let player = world.player(b).unwrap();
    assert!(player.dead);
    assert_eq!((player.character.level, player.character.exp), (17, 35));
    steps(&mut world, 39);
    assert_eq!(heard(&mut world, red), [(0xB074, vec![2, 0])]);
}

/// Who falls to a foe stands up where it lies, whatever its level and its choice; not so
/// the next time, by a monster [F OpenVSRO, e404152d5].
#[test]
fn who_falls_to_a_foe_stands_up_where_it_lies() {
    let (mut world, cast) = crowd(levels(), &[], &[RED, BLUE]);
    let [(red, _), (blue, b)] = cast[..] else {
        panic!("two characters");
    };
    let c = &mut world.player_mut(b).unwrap().character;
    (c.hp, c.max_level) = (1, 17);
    send(&mut world, red, attack(b));
    world.step();
    assert!(frames(&mut world, blue).contains(&(0x3011, vec![2])));
    send(&mut world, blue, GetUpRequest::return_to_town());
    assert_eq!(opcodes(&frames(&mut world, blue)), [0x30BF, 0x30BF, 0x3057]);
    assert_eq!(hp(&world, b), 96);

    kill(&mut world, b);
    frames(&mut world, blue);
    send(&mut world, blue, GetUpRequest::present_point());
    assert!(frames(&mut world, blue).is_empty());
}

/// Why the attack of the first of two in `capes` on the other is refused when it starts,
/// after `change`.
fn refusal(capes: [u8; 2], change: impl FnOnce(&mut World, &[(SessionId, u32)])) -> Option<u16> {
    let (mut world, cast) = crowd(levels(), &[], &capes);
    change(&mut world, &cast);
    refused(&mut world, cast[0].0, attack(cast[1].1))
}

/// Two in different capes may attack each other, and two in yellow. Who wears the same is no
/// target, nor is a foe who is untouchable or dead, one of the party, or one where one of the
/// two is in a town, and who wears none only from level 20 on [F OpenVSRO, e404152d5].
#[test]
fn only_a_foe_is_attacked() {
    let as_they_are = |_: &mut World, _: &[(SessionId, u32)]| {};
    for (capes, refused) in [
        ([RED, BLUE], None),
        ([YELLOW, YELLOW], None),
        ([RED, RED], Some(0x3020)),
        ([RED, 0], Some(0x3016)),
        ([0, 0], Some(0x3016)),
    ] {
        assert_eq!(refusal(capes, as_they_are), refused, "{capes:?}");
    }
    let foes = [RED, BLUE];
    let untouchable = |world: &mut World, cast: &[(SessionId, u32)]| {
        world.state_mut::<Untouchable>().0 = Some(cast[1].1);
    };
    assert_eq!(refusal(foes, untouchable), Some(0x3020));
    for in_town in [0, 1] {
        let refused = refusal(foes, |world, cast| {
            let player = world.player_mut(cast[in_town].1).unwrap();
            player.character.position.region = REGION + 1;
        });
        assert_eq!(refused, Some(0x3018));
    }
    let party = |world: &mut World, cast: &[(SessionId, u32)]| found_party(world, cast, 1);
    assert_eq!(refusal(foes, party), Some(0x3022));
    let dead = |world: &mut World, cast: &[(SessionId, u32)]| {
        kill(world, cast[1].1);
    };
    assert_eq!(refusal(foes, dead), Some(0x3006));
}

/// A foe in the saddle is hit by who attacks it or its horse, and the horse takes it
/// [F OpenVSRO, e404152d5].
#[test]
fn a_foes_horse_is_hit_for_it() {
    for at_the_horse in [false, true] {
        let mut refdata = levels();
        refdata.add_characters(&horse_row()).unwrap();
        let (mut world, cast) = crowd(refdata, &[], &[RED, BLUE]);
        let (red, blue) = (cast[0].0, cast[1].1);
        mount(&mut world, blue, HORSE, 983);
        let horse = world.mover(blue);
        let target = if at_the_horse { horse } else { blue };
        send(&mut world, red, attack(target));
        assert_eq!(hit(&mut world, red), [horse]);
        assert_eq!(hp(&world, blue), 239);
        assert!(world.mount(blue).unwrap().hp < 983);
    }
}

/// A skill around its caster hits the foes there as well as the monsters, but nobody else
/// [F OpenVSRO, e404152d5].
#[test]
fn an_area_takes_in_foes_and_monsters() {
    let mut refdata = levels();
    let around = "1 0 1 2 0 1000 0 0 1 att 1 100 100 100 0 efr 1 1 40 8 0 24";
    let skill = learn_one(&mut refdata, around, false);
    let capes = [YELLOW, BLUE, YELLOW, 0];
    let (mut world, cast) = crowd(refdata, &[skill], &capes);
    let mangnyang = world.monsters().next().unwrap().0;
    send(&mut world, cast[0].0, cast_around(skill));
    let hit = hit(&mut world, cast[0].0);
    assert_eq!(hit, [mangnyang, cast[1].1, cast[2].1]);
}

/// A bard gets what its noise deals as MP, but no more than whom it strikes has, who keeps
/// them. A monster has none [F OpenVSRO, e404152d5].
#[test]
fn a_noise_gives_the_bard_mp() {
    let left = |part: u32, foes: Option<u32>| {
        let mut refdata = levels();
        let noise = format!("11421 712 1 2 0 2000 2500 0 29 pdmg 130 dmgt 0 {part}");
        let noise = learn_one(&mut refdata, &noise, true);
        let (mut world, cast) = crowd(refdata, &[noise], &[RED, BLUE]);
        let mangnyang = world.monsters().next().unwrap().0;
        let [bard, foe] = [cast[0].1, cast[1].1];
        for (uid, mp) in [(bard, 40), (foe, foes.unwrap_or(0))] {
            world.player_mut(uid).unwrap().character.mp = mp;
        }
        let struck = foes.map_or(mangnyang, |_| foe);
        send(&mut world, cast[0].0, cast_on(noise, struck));
        steps(&mut world, 5);
        [bard, foe].map(|uid| world.player(uid).unwrap().character.mp)
    };
    for (foes, gained) in [(Some(100), 100), (Some(200), 130), (None, 0)] {
        let [plain, drained] = [0, 100].map(|part| left(part, foes));
        assert!(plain[0] < 40, "it costs MP: {plain:?}");
        assert_eq!(drained, [plain[0] + gained, plain[1]], "{foes:?}");
    }
}

/// A heal is refused for a foe, and for who wears no cape by who wears one, but not for one of
/// the party nor by a game master. One that goes on to others leaves a foe out
/// [F OpenVSRO, e404152d5].
#[test]
fn a_heal_is_not_for_a_foe() {
    type Before = fn(&mut World, &[(SessionId, u32)]);
    let one = "149 296 1 2 0 1000 3000 0 0 heal 100 0 0 0";
    let several = "8353 521 1 2 0 1000 3000 0 0 efr 1 6 300 2 50 7 eshp heal 100 0 0 0";
    let as_they_are: Before = |_, _| {};
    let healed = |line: &str, capes: &[u8], at: usize, before: Before| {
        let mut refdata = levels();
        let skill = learn_aid(&mut refdata, line, true);
        let (mut world, cast) = crowd(refdata, &[skill], capes);
        before(&mut world, &cast);
        for (_, uid) in &cast {
            world.player_mut(*uid).unwrap().character.hp = 50;
        }
        let refused = refused(&mut world, cast[0].0, cast_on(skill, cast[at].1));
        let hp = cast
            .iter()
            .map(|(_, uid)| hp(&world, *uid))
            .collect::<Vec<_>>();
        (refused, hp)
    };
    for capes in [[RED, BLUE], [RED, 0]] {
        let refused = (Some(0x3006), vec![50, 50]);
        assert_eq!(healed(one, &capes, 1, as_they_are), refused);
    }
    let in_a_party: Before = |world, cast| found_party(world, cast, 1);
    let by_a_gm: Before = |world, cast| {
        world.act(|world| assert!(set_gm_level(world, cast[0].1, 1)));
    };
    for before in [in_a_party, by_a_gm] {
        let done = (None, vec![50, 150]);
        assert_eq!(healed(one, &[RED, BLUE], 1, before), done);
    }
    let chain = healed(several, &[RED, BLUE, RED], 0, as_they_are);
    assert_eq!(chain, (None, vec![150, 50, 100]));
}
