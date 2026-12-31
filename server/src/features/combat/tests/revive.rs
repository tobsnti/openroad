//! A skill raises the dead: whom it may be cast on, what they are asked (0x3080 4 or 8)
//! and what their answer does.

use bytes::Bytes;
use packets::agent::ingame::{GetUpRequest, HwanActionRequest, ReceiveExperience};
use packets::agent::prelude::ItemUseRequest;

use super::skill::cast;
use crate::features::combat::api::strike;
use crate::features::testing::fight::{self, arena, armed, lair, learn_aid, learn_one, MANGNYANG};
use crate::features::testing::{
    character, found_party, frames, of, opcodes, row, send, shard, steps,
};
use crate::store::{Character, Item};
use crate::values;
use crate::world::{Player, SessionId, World};

/// SKILL_CH_WATER_RESURRECTION_A_01: a tenth of the HP and MP and 1 % of the EXP, up to
/// level 27.
const RAISE: &str = "152 299 1 2 2000 1000 4000 0 137 heal 0 10 0 10 resu 27 1";

/// SKILL_EU_CLERIC_REBIRTHA_GROUP_A_01, here without its weapon and for 1 MP.
const RAISE_PARTY: &str = "11812 788 1 2 2668 1166 120000 0 1 efr 1 1 250 8 0 4 \
    heal 763 0 763 0 resu 60 10";

/// SKILL_EU_CLERIC_REBIRTHA_SPECIAL_A_01, here without its weapon and for 1 MP, and the buff
/// that it raises the dead with, SKILL_EU_CLERIC_REBIRTHA_SPECIAL_A_BUFF_01.
const REBIRTH: &str = "11819 790 1 2 0 500 10000 0 1 rmut 11824 heal 0 100 0 0 resu 60 10";
const BEAST: &str = "11824 791 1 2 2668 1166 300000 17722 0 dura 120000 hpi 0 45 odar 12 45 \
    chcr 20 cmcr 20 msch 4 0 pmdg 120000 50 50 2";

/// ITEM_MALL_RESURRECTION_60P_SCROLL and ITEM_MALL_RESURRECTION_100P_SCROLL of the user's
/// data, which give back 60 and 100 percent of the EXP, one of ours that gives 50 HP and
/// MP and no EXP, and a potion.
const SIXTY: u32 = 3782;
const ALL: u32 = 3783;
const FIFTY: u32 = 3784;
const POTION: u32 = 3785;

/// The use of the scroll in slot 14 (TypeIDs 3/3/13/6), and of the potion there.
const READ: ItemUseRequest = ItemUseRequest::Simple {
    slot: 14,
    type_id: 0x36EC,
};
const DRINK: ItemUseRequest = ItemUseRequest::Simple {
    slot: 14,
    type_id: 0x08EC,
};

/// The rows of those items: their `Param1` to `Param3` are the HP and MP, the percent of the
/// maxima and the percent of the EXP.
fn items() -> String {
    let scroll = [(9, "3"), (10, "3"), (11, "13"), (12, "6"), (57, "50")];
    let potion = [(9, "3"), (10, "3"), (11, "1"), (12, "1"), (57, "50")];
    let rows = [
        (SIXTY, &scroll, ["0", "100", "60"]),
        (ALL, &scroll, ["0", "100", "100"]),
        (FIFTY, &scroll, ["50", "0", "0"]),
        (POTION, &potion, ["0", "0", "0"]),
    ];
    let rows = rows.map(|(id, kind, [amount, percent, exp])| {
        let id = id.to_string();
        let named = [(0, "1"), (1, id.as_str()), (2, id.as_str())];
        let params = [(118, amount), (120, percent), (122, exp)];
        row(161, &[&named[..], &kind[..], &params[..]].concat())
    });
    rows.join("\n")
}

/// The world is Hero's, who learned [`RAISE`] and [`REBIRTH`], and Second's, 20 units east of
/// him, whom the Mangnyang killed at `level` with `exp` EXP: their sessions and uids.
fn fallen(level: u8, exp: u64) -> (World, [SessionId; 2], [u32; 2]) {
    let mut refdata = lair(MANGNYANG, "0");
    let levels = ["16\t127840\t1\t0\t0\t376", "17\t161798\t1\t0\t0\t400"];
    refdata.add_levels(&levels.join("\r\n")).unwrap();
    let gate = "1\t1\tGATE_CH\t2094\tSN_ZONE_22001\t25000\t969\t0\t1369\t150\t1\t0\t1\n";
    refdata.add_teleports([gate, "", ""]).unwrap();
    refdata.add_items(&items()).unwrap();
    learn_one(&mut refdata, BEAST, false);
    let skills = [RAISE, REBIRTH].map(|skill| learn_aid(&mut refdata, skill, false));
    let hero = Character {
        skills: skills.to_vec(),
        ..armed(character("Hero", 969.0, 1419.0))
    };
    let second = Character {
        level,
        max_level: level,
        exp,
        hp: 1,
        mp: 1,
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
/// MP [V capture, peer vSRO], here on top of the 1 MP he fell with.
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
    let bars = [8, 1, 3, 24, 0, 0, 0, 24, 0, 0, 0];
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

/// Hero raises Second by [`REBIRTH`], who says yes: the world, Second's session and the uids of
/// the two. What his client is told of that is not read yet.
fn reborn() -> (World, SessionId, [u32; 2]) {
    let (mut world, [a, b], uids) = fallen(10, 0);
    send(&mut world, a, cast(11819, uids[1]));
    steps(&mut world, 5);
    world.receive(b, 0x3080, Bytes::from_static(&[1, 1]));
    (world, b, uids)
}

/// Second is asked another question then, and his yes gives him all his 239 HP and no MP. He has
/// the buff at once, which gives him room for 45 % more HP, and cannot go berserk while it
/// lasts [F OpenVSRO, e404152d5].
#[test]
fn who_is_reborn_stands_up_as_a_beast() {
    let (mut world, b, [hero, second]) = reborn();
    let told = frames(&mut world, b);
    let asked = [0xB070, 0xB0BD, 0x3080];
    let risen = [0x30BF, 0x30BF, 0x3057];
    let beast = [0xB070, 0xB071, 0xB0BD, 0x303D];
    assert_eq!(opcodes(&told), [&asked[..], &risen, &beast].concat());
    assert_eq!(told[2].1, [&[8][..], &hero.to_le_bytes()].concat());
    let c = player(&mut world, second).character.clone();
    assert_eq!((c.hp, c.mp), (239, 1));
    assert_eq!(values::maxima(&c, &world.boosts(second)), (346, 239));

    steps(&mut world, 186);
    frames(&mut world, b);
    send(&mut world, b, HwanActionRequest::berserk());
    assert_eq!(frames(&mut world, b), [(0xB0A7, vec![2, 5, 0])]);
}

/// When the buff ends, a fifth of those 346 HP and 239 MP is left at most, which is told before
/// its end. Who leaves the world with it keeps no more.
#[test]
fn a_beast_keeps_a_fifth_when_it_ends() {
    let (mut world, b, [_, second]) = reborn();
    steps(&mut world, 3_595);
    let c = &mut player(&mut world, second).character;
    (c.hp, c.mp) = (346, 239);
    frames(&mut world, b);
    steps(&mut world, 10);
    let told = frames(&mut world, b);
    let left = (0x3057, of(second, &[0, 0, 3, 69, 0, 0, 0, 47, 0, 0, 0]));
    let at = told.iter().position(|frame| *frame == left);
    assert_eq!(told[at.expect("it is told") + 1].0, 0xB072);

    let (mut world, _, [_, second]) = reborn();
    world.leave(second);
    assert_eq!(player(&mut world, second).character.hp, 69);
}

/// Second reads a scroll: it is used up, and he stands up where he lies as after a skill,
/// with HP and MP full, and Hero sees him do so [F OpenVSRO, e404152d5].
#[test]
fn a_scroll_raises_who_reads_it_where_it_lies() {
    let (mut world, [a, b], [_, second]) = fallen(10, 0);
    let lies = player(&mut world, second).character.position;
    player(&mut world, second)
        .character
        .bag
        .push(Item::new(14, SIXTY, 2));
    send(&mut world, b, READ);
    let told = frames(&mut world, b);
    assert_eq!(opcodes(&told), [0xB04C, 0x305C, 0x30BF, 0x30BF, 0x3057]);
    assert_eq!(told[0].1, [1, 14, 1, 0, 0xEC, 0x36]);
    let bars = [8, 1, 3, 239, 0, 0, 0, 239, 0, 0, 0];
    let risen = [
        (0x30BF, of(second, &[0, 1])),
        (0x30BF, of(second, &[4, 2])),
        (0x3057, of(second, &bars)),
    ];
    assert_eq!(told[2..], risen);
    let seen = frames(&mut world, a);
    assert_eq!(opcodes(&seen), [0x305C, 0x30BF, 0x30BF, 0x3057]);
    assert_eq!(seen[1..], risen);
    let c = &player(&mut world, second).character;
    assert_eq!((c.position, c.hp, c.mp), (lies, 239, 239));
    assert_eq!(c.bag[0].count, 1);
}

/// Second fell from level 17 to 16 by the 3,235 EXP his death took. A scroll gives back the
/// part of them that it says, and the level with it, or gives none: it gives HP and MP then
/// by a number instead of by a percentage [F OpenVSRO, e404152d5].
#[test]
fn a_scroll_gives_back_what_it_says() {
    let cases = [
        (SIXTY, (17, 1_940), None),
        (ALL, (17, 3_234), None),
        (FIFTY, (16, 127_839), Some((51, 51))),
    ];
    for (scroll, level_and_exp, hp_and_mp) in cases {
        let (mut world, [_, b], [_, second]) = fallen(17, 3_234);
        let bag = &mut player(&mut world, second).character.bag;
        bag.push(Item::new(14, scroll, 1));
        send(&mut world, b, READ);
        let c = player(&mut world, second).character.clone();
        assert_eq!((c.level, c.exp), level_and_exp, "{scroll}");
        let full = values::maxima(&c, &world.boosts(second));
        assert_eq!((c.hp, c.mp), hp_and_mp.unwrap_or(full), "{scroll}");
    }
}

/// A character that lives is told that only the dead read the scroll, and keeps it; the
/// dead use nothing else [F OpenVSRO, e404152d5].
#[test]
fn only_the_dead_read_it_and_the_dead_read_nothing_else() {
    let (mut world, [a, b], [hero, second]) = fallen(10, 0);
    player(&mut world, hero)
        .character
        .bag
        .push(Item::new(14, ALL, 1));
    player(&mut world, second)
        .character
        .bag
        .push(Item::new(14, POTION, 1));
    send(&mut world, a, READ);
    assert_eq!(frames(&mut world, a), [(0xB04C, vec![2, 0x87, 0x18])]);
    send(&mut world, b, DRINK);
    assert_eq!(frames(&mut world, b), [(0xB04C, vec![2, 0x89, 0x18])]);
    assert_eq!(player(&mut world, hero).character.bag.len(), 1);
    assert!(player(&mut world, second).dead);
}

/// What a skill offered Second is void once he stood up by a scroll: his yes brings no
/// EXP a second time.
#[test]
fn a_scroll_voids_what_a_skill_offered() {
    let (mut world, sessions, uids) = fallen(17, 3_234);
    let bag = &mut player(&mut world, uids[1]).character.bag;
    bag.push(Item::new(14, ALL, 1));
    raise(&mut world, sessions, uids);
    send(&mut world, sessions[1], READ);
    frames(&mut world, sessions[1]);
    let stood = player(&mut world, uids[1]).character.clone();
    assert_eq!(answer(&mut world, sessions[1], 1), []);
    assert_eq!(player(&mut world, uids[1]).character, stood);
}
