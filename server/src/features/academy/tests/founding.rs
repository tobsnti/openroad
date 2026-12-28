//! How an academy begins and ends.

use super::*;

/// The answer `opcode` that refuses with `code` and says how many seconds are left.
fn refused_for(frames: &[(u16, Vec<u8>)], opcode: u16, code: u16) -> u64 {
    let [(answer, body)] = frames else {
        panic!("one answer, not {frames:?}");
    };
    let (head, seconds) = body.split_at(3);
    assert_eq!((*answer, head), (opcode, &refusal(code)[..]));
    u32::from_le_bytes(seconds.try_into().expect("four bytes")).into()
}

#[test]
fn a_founder_pays_and_leads() {
    let (mut world, [(hero, _), (kiro, _), _], npc) = town();
    select(&mut world, hero, npc);
    found(&mut world, hero, npc);
    let academy = record(&world, &[as_member(&world, 1, Seen::There)]);
    let begun = (0xB470, [&[1], &academy[..]].concat());
    assert_eq!(told(&mut world, hero), [gold(500_000), begun]);
    assert_eq!(told(&mut world, kiro), []);
}

/// The refusals, each by the first check that fails, in the original's order
/// [F OpenVSRO, e404152d5].
#[test]
fn who_may_not_found_is_told_why() {
    let (mut world, [(hero, hero_uid), (kiro, _), _], npc) = town();
    let refuses = |world: &mut World, who: SessionId, code: u16| {
        found(world, who, npc);
        assert_eq!(told(world, who), [(0xB470, refusal(code))], "{code:#x}");
    };
    let has = |world: &mut World, gold: u64| {
        world.player_mut(hero_uid).unwrap().character.gold = gold;
    };
    refuses(&mut world, kiro, 0x6809);
    has(&mut world, 99_999);
    refuses(&mut world, hero, 0x680A);
    has(&mut world, 200_000);
    refuses(&mut world, hero, 3);
    select(&mut world, hero, npc);
    found(&mut world, hero, npc);
    told(&mut world, hero);
    refuses(&mut world, hero, 0x6812);
}

/// Hero cannot end the academy in its first week. After it all hear the end, Hero before its
/// answer, and Hero waits for another week before the next.
#[test]
fn an_academy_lasts_for_a_week_at_least() {
    let (mut world, [(hero, _), (kiro, _), _], npc) = two();
    days_go_by(&mut world, 6);
    disband(&mut world, hero);
    let left = refused_for(&told(&mut world, hero), 0xB471, 0x681D);
    assert_eq!(left.div_ceil(DAY), 1);

    days_go_by(&mut world, 1);
    disband(&mut world, hero);
    let end = update(1, &[]);
    assert_eq!(told(&mut world, hero), [end.clone(), (0xB471, vec![1])]);
    assert_eq!(told(&mut world, kiro), [end]);

    found(&mut world, hero, npc);
    let left = refused_for(&told(&mut world, hero), 0xB470, 0x681C);
    assert_eq!(left.div_ceil(DAY), 7);
}

/// Kiro is an apprentice, and Rin is in no academy.
#[test]
fn only_the_leader_ends_an_academy() {
    let (mut world, [_, (kiro, _), (rin, _)], _) = two();
    for (session, code) in [(kiro, 0x6816), (rin, 3)] {
        disband(&mut world, session);
        assert_eq!(told(&mut world, session), [(0xB471, refusal(code))]);
    }
}
