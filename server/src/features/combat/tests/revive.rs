//! A skill raises the dead: whom it may be cast on, what they are asked (0x3080 4) and
//! what their answer does.

use bytes::Bytes;
use packets::agent::ingame::{GetUpRequest, ReceiveExperience};

use super::skill::cast;
use crate::features::combat::api::strike;
use crate::features::testing::fight::{self, arena, armed, lair, learn_aid, learn_one, MANGNYANG};
use crate::features::testing::{character, found_party, frames, of, opcodes, send, shard, steps};
use crate::store::Character;
use crate::world::{Player, SessionId, World};

/// SKILL_CH_WATER_RESURRECTION_A_01: a tenth of the HP and MP and 1 % of the EXP, up to
/// level 27.
const RAISE: &str = "152 299 1 2 2000 1000 4000 0 137 heal 0 10 0 10 resu 27 1";

/// SKILL_EU_CLERIC_REBIRTHA_GROUP_A_01, here without its weapon and for 1 MP.
const RAISE_PARTY: &str = "11812 788 1 2 2668 1166 120000 0 1 efr 1 1 250 8 0 4 \
    heal 763 0 763 0 resu 60 10";

/// The world is Hero's, who learned [`RAISE`], and Second's, 20 units east of him, whom
/// the Mangnyang killed at `level` with `exp` EXP: their sessions and uids.
fn fallen(level: u8, exp: u64) -> (World, [SessionId; 2], [u32; 2]) {
    let mut refdata = lair(MANGNYANG, "0");
    let levels = ["16\t127840\t1\t0\t0\t376", "17\t161798\t1\t0\t0\t400"];
    refdata.add_levels(&levels.join("\r\n")).unwrap();
    let gate = "1\t1\tGATE_CH\t2094\tSN_ZONE_22001\t25000\t969\t0\t1369\t150\t1\t0\t1\n";
    refdata.add_teleports([gate, "", ""]).unwrap();
    let hero = Character {
        skills: vec![learn_aid(&mut refdata, RAISE, false)],
        ..armed(character("Hero", 969.0, 1419.0))
    };
    let second = Character {
        level,
        max_level: level,
        exp,
        hp: 1,
        mp: 0,
        ..character("Second", 989.0, 1419.0)
    };
    let (mut world, cast) = shard(refdata, |_| {}, vec![hero, second]);
    let [(a, hero), (b, second)] = cast[..] else {
        panic!("two characters");
    };
    let mob = world.monsters().next().unwrap().0;
    let bite = world.refdata().monster_attacks(1933, 0)[0];
    strike(&mut world, mob, second, bite);
    for session in [a, b] {
        frames(&mut world, session);
    }
    (world, [a, b], [hero, second])
}

fn player(world: &mut World, uid: u32) -> &mut Player {
    world.player_mut(uid).unwrap()
}

/// Hero casts [`RAISE`] on Second. What the clients of the two are told until Second is
/// asked.
fn raise(
    world: &mut World,
    sessions: [SessionId; 2],
    [hero, second]: [u32; 2],
) -> [Vec<(u16, Vec<u8>)>; 2] {
    player(world, hero).character.mp = 239;
    send(world, sessions[0], cast(152, second));
    steps(world, 62);
    sessions.map(|session| frames(world, session))
}

/// Second's client sends the answer `yes` or the no. What it is told then.
fn answer(world: &mut World, session: SessionId, yes: u8) -> Vec<(u16, Vec<u8>)> {
    world.receive(session, 0x3080, Bytes::copy_from_slice(&[1, yes]));
    frames(world, session)
}

/// Second is asked in Hero's name after the cast, whose buff on the dead is told as one
/// of the instance 0. His yes stands him up where he lies, as on the vSRO server: life
/// state 1, body state 2 for 186 steps, and at once 1 HP and a tenth of his 239 HP and
/// MP [V capture, peer vSRO].
#[test]
fn who_says_yes_stands_up_where_it_lies() {
    let (mut world, [a, b], uids) = fallen(10, 0);
    let lies = player(&mut world, uids[1]).character.position;
    let [to_hero, to_second] = raise(&mut world, [a, b], uids);
    let codes = [0xB074, 0xB070, 0xB071, 0xB0BD, 0x3057];
    assert_eq!(opcodes(&to_hero), codes);
    assert_eq!(opcodes(&to_second), [0xB070, 0xB071, 0xB0BD, 0x3080]);
    assert_eq!(to_second[3].1, [&[4][..], &uids[0].to_le_bytes()].concat());

    let second = uids[1];
    let bars = [8, 1, 3, 24, 0, 0, 0, 23, 0, 0, 0];
    let risen = [
        (0x30BF, of(second, &[0, 1])),
        (0x30BF, of(second, &[4, 2])),
        (0x3057, of(second, &bars)),
    ];
    assert_eq!(answer(&mut world, b, 1), risen);
    assert_eq!(frames(&mut world, a), risen);
    assert_eq!(player(&mut world, second).character.position, lies);
    steps(&mut world, 186);
    let mut later = frames(&mut world, a);
    later.retain(|frame| frame.0 == 0x30BF);
    assert_eq!(later, [(0x30BF, of(second, &[4, 0]))]);
}

/// Second fell from level 17 to 16 by the 3,235 EXP his death took. 1 % of them, rounded
/// up, comes from the origin 0, and with it the level, which brings no points again
/// [F OpenVSRO, e404152d5].
#[test]
fn the_exp_comes_back_and_a_lost_level_with_it() {
    let (mut world, sessions, uids) = fallen(17, 3_234);
    let had = player(&mut world, uids[1]).character.clone();
    assert_eq!((had.level, had.exp), (16, 127_839));
    raise(&mut world, sessions, uids);
    let told = answer(&mut world, sessions[1], 1);
    let codes = [0x30BF, 0x30BF, 0x3056, 0x3054, 0x303D, 0x3057];
    assert_eq!(opcodes(&told), codes);
    let gained = ReceiveExperience::try_from(Bytes::from(told[2].1.clone())).unwrap();
    assert_eq!((gained.exp_origin, gained.experience), (0, 33));
    let c = &player(&mut world, uids[1]).character;
    assert_eq!((c.level, c.exp), (17, 32));
    assert_eq!((c.stat_points, c.strength), (had.stat_points, had.strength));
}

/// Who is of a higher level than the skill raises is refused as the cast starts
/// (0x3012). On the living it is cast for nothing: it costs its MP, but nobody is told
/// of a buff or asked [F OpenVSRO, e404152d5].
#[test]
fn it_raises_only_the_dead_up_to_its_level() {
    let (mut world, sessions, uids) = fallen(10, 0);
    player(&mut world, uids[1]).character.level = 28;
    let [to_hero, to_second] = raise(&mut world, sessions, uids);
    assert_eq!(to_hero[1], (0xB070, vec![2, 0x12, 0x30]));
    assert_eq!(to_second, []);

    let (mut world, sessions, uids) = fallen(10, 0);
    let second = player(&mut world, uids[1]);
    (second.dead, second.character.hp, second.character.level) = (false, 1, 27);
    let [to_hero, to_second] = raise(&mut world, sessions, uids);
    assert_eq!(opcodes(&to_hero), [0xB074, 0xB070, 0xB071, 0x3057]);
    assert_eq!(opcodes(&to_second), [0xB070, 0xB071]);
}

/// A no and 30 s without an answer say nothing to anyone and leave Second dead, whom
/// Hero may then ask again. While he is asked he is not asked twice, and once he took the
/// way back to town his yes comes too late.
#[test]
fn who_does_not_say_yes_stays_dead() {
    let (mut world, sessions, uids) = fallen(10, 0);
    let b = sessions[1];
    let asked = |world: &mut World| {
        steps(world, 90);
        frames(world, b);
        let [_, told] = raise(world, sessions, uids);
        told.iter().any(|frame| frame.0 == 0x3080)
    };
    assert!(asked(&mut world));
    assert!(!asked(&mut world));
    assert_eq!(answer(&mut world, b, 0), []);
    assert!(asked(&mut world));
    steps(&mut world, 900);
    frames(&mut world, b);
    assert_eq!(answer(&mut world, b, 1), []);
    assert!(player(&mut world, uids[1]).dead);
    assert!(asked(&mut world));
    send(&mut world, b, GetUpRequest { option: 1 });
    frames(&mut world, b);
    assert_eq!(answer(&mut world, b, 1), []);
}

/// All of the caster's party within 250 units are asked at once, and nobody else.
#[test]
fn a_party_is_raised_at_once() {
    let mut refdata = arena(MANGNYANG);
    let hero = Character {
        skills: vec![learn_one(&mut refdata, RAISE_PARTY, false)],
        ..armed(character("Hero", 969.0, 1419.0))
    };
    let others = [("Near", 989.0), ("Far", 1019.0), ("Stranger", 999.0)];
    let others = others.map(|(name, x)| character(name, x, 1419.0));
    let all = [hero].into_iter().chain(others).collect();
    let (mut world, all) = shard(refdata, |_| {}, all);
    found_party(&mut world, &all[..3], 0);
    player(&mut world, all[2].1).character.position.x = 1224.0;
    for (session, uid) in &all[1..] {
        frames(&mut world, *session);
        let dead = player(&mut world, *uid);
        (dead.dead, dead.character.hp) = (true, 0);
    }
    send(&mut world, all[0].0, fight::cast(11812));
    steps(&mut world, 90);
    let asked = all.iter().map(|(session, _)| {
        let told = frames(&mut world, *session);
        told.iter().any(|frame| frame.0 == 0x3080)
    });
    assert_eq!(Vec::from_iter(asked), [false, true, false, false]);
}
