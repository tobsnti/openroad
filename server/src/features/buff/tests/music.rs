//! What bards play: whom it runs on, what it costs them, and what ends it.

use packets::agent::ingame::ObjectActionRequest;
use packets::Packet;

use crate::features::buff::cast::{finish, running};
use crate::features::buff::music::struck;
use crate::features::testing::fight::{
    against, arena, armed, attack, cancel, cast, lair, learn_one, over, MANGNYANG,
};
use crate::features::testing::{character, found_party, frames, send, shard, steps};
use crate::store::Character;
use crate::world::{SessionId, World};

/// The songs SKILL_EU_BARD_BATTLAA_GUARD_A_01 and SKILL_EU_BARD_SPEEDUPA_HITRATE_A_01 and
/// the dances SKILL_EU_BARD_DANCEA_WARRIOR_A_01, _CLERIC_A_01 and _ROG_A_01, all here with
/// the sword and for 63 MP.
const PLAYED: [&str; 5] = [
    "11302 730 1 2 0 2000 10000 1107296285 63 efta scls 1 onff 5000 63 efr 2 1 700 8 0 5 \
     ovl2 30 odar 4 20 getv BDMD getv MUER getv MUCR skc 15 0 80 reqi 6 2",
    "11333 734 1 2 0 2000 10000 1090519069 63 efta scls 1 onff 5000 63 efr 2 1 700 8 0 5 \
     ovl2 61 hr 53 0 getv BDMD getv MUER getv MUCR skc 15 0 80 reqi 6 2",
    "11488 754 1 2 1510 1490 10000 1342177315 63 efta onff 5000 63 efr 2 1 700 8 0 5 \
     ovl2 56 dru 10 0 getv BDMD getv DSER getv DSCR skc 15 0 80 reqc 32 reqi 6 2",
    "11509 758 1 2 1510 1490 10000 1375731747 63 efta onff 5000 63 efr 2 1 700 8 0 5 \
     ovl2 63 rhru 18 0 getv BDMD getv DSER getv DSCR skc 15 0 80 reqc 32 reqi 6 2",
    "11518 760 1 2 1510 1490 10000 1392508963 63 efta onff 5000 63 efr 2 1 700 8 0 5 \
     ovl2 64 dcmp 22 getv BDMD getv DSER getv DSCR skc 15 0 80 reqc 32 reqi 6 2",
];
const GUARD: u32 = 11302;
const HITRATE: u32 = 11333;
const WARRIOR: u32 = 11488;
const CLERIC: u32 = 11509;
const ROGUE: u32 = 11518;

/// What [`heard`] tells when nothing runs.
const NOTHING: [[u32; 0]; 2] = [[]; 2];

/// SKILL_CH_WATER_SELFHEAL_A_01, here of 100 HP.
const HEAL: &str = "143 295 1 2 0 1000 3000 0 74 heal 100 0 0 0";

/// Hero and Near, who learned [`PLAYED`] and [`HEAL`], in one party and 20 units from each
/// other: the world, and their sessions and uids.
fn bards() -> (World, [(SessionId, u32); 2]) {
    let mut refdata = arena(MANGNYANG);
    let skills = PLAYED.iter().chain([&HEAL]);
    let skills = Vec::from_iter(skills.map(|line| learn_one(&mut refdata, line, false)));
    let bard = |(name, x)| Character {
        skills: skills.clone(),
        mp: 239,
        ..armed(character(name, x, 1419.0))
    };
    let both = [("Hero", 969.0), ("Near", 989.0)].map(bard).to_vec();
    let (mut world, both) = shard(refdata, |_| {}, both);
    found_party(&mut world, &both, 0);
    (world, both.try_into().expect("two characters"))
}

/// The skills of what runs on each of `bards`.
fn heard(world: &World, bards: [(SessionId, u32); 2]) -> [Vec<u32>; 2] {
    let skills = |uid| running(world, uid).iter().map(|b| b.buff.cast.skill);
    bards.map(|(_, uid)| skills(uid).collect())
}

/// A song is on the party. It takes its MP as it is cast and then of its bard alone, every
/// 151 steps: once more than five seconds have passed. Without so many it ends for all
/// [F OpenVSRO, e404152d5].
#[test]
fn a_song_runs_on_the_mp_of_its_bard() {
    let (mut world, both) = bards();
    let [(a, hero), (_, near)] = both;
    send(&mut world, a, cast(GUARD));
    let sent = over(&mut world, a, 305).into_iter();
    let paid = sent
        .filter(|(_, packet)| matches!(packet, Packet::EntityBarsUpdate(bars) if bars.source == 4));
    let paid: Vec<u64> = paid.map(|(step, _)| step).collect();
    assert_eq!(paid, [2, 153, 304]);
    assert_eq!(world.player(near).unwrap().character.mp, 239);
    assert_eq!(heard(&world, both), [[GUARD], [GUARD]]);
    world.player_mut(hero).unwrap().character.mp = 0;
    steps(&mut world, 151);
    assert_eq!(heard(&world, both), NOTHING);
}

/// A song ends the one its bard plays, and a dance both of theirs, but never another's: it
/// takes two bards for a song and a dance. Without the song the dance is over too
/// [F OpenVSRO, e404152d5].
#[test]
fn a_bard_plays_one_song_or_dance() {
    let (mut world, both) = bards();
    let [(a, _), (b, _)] = both;
    let mut plays = |session, skill, expected: &[u32]| {
        send(&mut world, session, cast(skill));
        steps(&mut world, 70);
        assert_eq!(heard(&world, both), [expected; 2]);
        running(&world, both[1].1)[0].instance
    };
    plays(a, GUARD, &[GUARD]);
    let song = plays(a, HITRATE, &[HITRATE]);
    assert_eq!(plays(b, GUARD, &[HITRATE, GUARD]), song);
    assert_eq!(plays(b, WARRIOR, &[HITRATE, WARRIOR]), song);
    send(&mut world, a, cancel(HITRATE, None));
    steps(&mut world, 2);
    assert_eq!(heard(&world, both), NOTHING);
}

/// Without a song on them nobody dances (0x3032). Their own is no help, for it ends as the
/// dance begins, which is lost then [F OpenVSRO, e404152d5].
#[test]
fn a_dance_wants_a_song() {
    let (mut world, both) = bards();
    let (a, _) = both[0];
    send(&mut world, a, cast(WARRIOR));
    steps(&mut world, 2);
    let refused = (0xB070, vec![2, 0x32, 0x30]);
    assert!(frames(&mut world, a).contains(&refused));
    for skill in [GUARD, WARRIOR] {
        send(&mut world, a, cast(skill));
        steps(&mut world, 70);
    }
    assert!(!frames(&mut world, a).contains(&refused));
    assert_eq!(heard(&world, both), NOTHING);
}

/// A dance of the cleric makes the heals of whom it is on give more, and one of the rogue
/// their skills cost less MP [F OpenVSRO, e404152d5].
#[test]
fn a_dance_helps_who_heals() {
    for (dance, expected) in [(CLERIC, (118, 74)), (ROGUE, (100, 57))] {
        let (mut world, [(a, hero), (_, near)]) = bards();
        for (uid, skill) in [(hero, GUARD), (near, dance)] {
            let played = world.refdata().buff(skill).unwrap();
            finish(&mut world, uid, &played, 0, Some(uid));
            steps(&mut world, 1);
        }
        let c = &mut world.player_mut(hero).unwrap().character;
        (c.hp, c.mp) = (1, 239);
        send(&mut world, a, cast(143));
        steps(&mut world, 2);
        let c = &world.player(hero).unwrap().character;
        assert_eq!((c.hp - 1, 239 - c.mp), expected);
    }
}

/// One in five hits on a bard ends what they play, and none what they hear from another
/// [F OpenVSRO, e404152d5].
#[test]
fn a_hit_may_end_what_a_bard_plays() {
    let (mut world, both) = bards();
    let [(_, hero), (_, near)] = both;
    let song = world.refdata().buff(GUARD).unwrap();
    let mut play = |hits| {
        world.player_mut(hero).unwrap().character.mp = 239;
        finish(&mut world, hero, &song, 0, Some(hero));
        struck(&mut world, hero, hits);
        running(&world, hero).is_empty()
    };
    let ended = (0..1000).filter(|_| play(1)).count();
    assert!((160..=240).contains(&ended), "{ended}");
    play(0);
    steps(&mut world, 1);
    struck(&mut world, near, 100);
    assert_eq!(heard(&world, both), [[GUARD], [GUARD]]);
}

/// The hits of a monster are such, here of one that fights back.
#[test]
fn a_monster_ends_a_song() {
    let mut refdata = lair(MANGNYANG, "0");
    let skills = vec![learn_one(&mut refdata, PLAYED[0], false)];
    let hero = Character {
        skills,
        ..character("Hero", 969.0, 1419.0)
    };
    let (mut world, a, hero, mangnyang) = against(refdata, hero);
    let keep = |world: &mut World| {
        let c = &mut world.player_mut(hero).unwrap().character;
        (c.hp, c.mp) = (239, 239);
    };
    keep(&mut world);
    send(&mut world, a, cast(GUARD));
    steps(&mut world, 61);
    assert_eq!(running(&world, hero).len(), 1);
    send(&mut world, a, attack(mangnyang));
    steps(&mut world, 1);
    send(&mut world, a, ObjectActionRequest::Cancel);
    let ended = (0..3000).any(|_| {
        keep(&mut world);
        steps(&mut world, 1);
        running(&world, hero).is_empty()
    });
    assert!(ended);
}
