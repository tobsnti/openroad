//! Guild wars: who declares one to whom, who hears of it, and how it ends.

use packets::agent::guild_union::UnionInviteRequest;
use packets::agent::guild_war::{
    GuildWarEndRequest, GuildWarStartRequest, GuildWarTerms, GUILD_WAR_ENDLESS,
};

use super::union::masters;
use super::*;
use crate::features::guild::roster::Guilds;
use crate::features::guild::war::War;
use crate::features::testing::{enter, steps};

/// A war for nothing that has no end.
pub(super) const FREE: GuildWarTerms = GuildWarTerms {
    kind: 0,
    period: GUILD_WAR_ENDLESS,
    goal: 0,
    stake: 0,
};

/// 0x7110 from `session`: a war against the guild `name`.
fn declare(world: &mut World, session: SessionId, name: &str, terms: GuildWarTerms) {
    let guild = name.to_owned();
    send(world, session, GuildWarStartRequest { guild, terms });
}

/// 0x7112 from `session`.
fn give_up(world: &mut World, session: SessionId, war_id: u32) {
    send(world, session, GuildWarEndRequest { war_id });
}

/// The guild of Hero, 1, is at war with that of Kiro, 2, and Rin has none.
pub(super) fn at_war(terms: GuildWarTerms) -> (World, [(SessionId, u32); 3], u32) {
    let (mut world, cast, npc) = masters(2);
    declare(&mut world, cast[0].0, "Wolves", terms);
    answer(&mut world, cast[1].0, &[1, 1]);
    drop_frames(&mut world, &cast);
    (world, cast, npc)
}

pub(super) fn war(world: &mut World) -> &mut War {
    let wars = &mut world.state_mut::<Guilds>().wars;
    wars.get_mut(1).expect("the guilds are at war")
}

/// 0x38F5 of this kind about war 1, with what stands behind its number.
pub(super) fn news(kind: u8, tail: &[u8]) -> (u16, Vec<u8>) {
    (0x38F5, [&[kind, 1, 0, 0, 0][..], tail].concat())
}

/// 0x30EF: the guild `number` is at war (0) or at peace.
pub(super) fn peace(at_peace: u8, number: u8) -> (u16, Vec<u8>) {
    (0x30EF, vec![at_peace, number, 0, 0, 0])
}

/// Both pay, and who sees a member hears that its guild is at war.
#[test]
fn a_war_begins_with_the_yes_of_the_other_master() {
    let (mut world, [(hero, hero_uid), (kiro, _), (rin, _)], _) = masters(2);
    let terms = GuildWarTerms {
        goal: 1,
        stake: 1_000,
        ..FREE
    };
    declare(&mut world, hero, "Wolves", terms);
    let endless = [0xFF, 0xFF, 0xFF, 0x7F];
    let terms = [&[0][..], &endless, &[1, 0xE8, 3, 0, 0]].concat();
    let head = [&[10][..], &hero_uid.to_le_bytes(), &text("OpenRoad")].concat();
    let question = (0x3080, [head, terms].concat());
    assert_eq!(told(&mut world, kiro), [question]);
    assert!(!world.known_guild(1).unwrap().at_war);

    answer(&mut world, kiro, &[1, 1]);
    assert!(world.known_guild(1).unwrap().at_war);
    let at_war = [peace(0, 1), peace(0, 2)];
    let sides = [1, 0, 0, 0, 2, 0, 0, 0];
    let began = |enemy: &str| {
        let terms = [&endless[..], &[1, 0xD0, 7, 0, 0], &sides, &[0; 8]].concat();
        news(25, &[terms, text(enemy)].concat())
    };
    for (session, enemy) in [(hero, "Wolves"), (kiro, "OpenRoad")] {
        let [first, second] = at_war.clone();
        let expected = [gold(99_000), first, second, began(enemy)];
        assert_eq!(told(&mut world, session), expected);
    }
    assert_eq!(told(&mut world, rin), at_war);
}

/// The refusals in the original's order [F OpenVSRO, e404152d5]. Rin is in no guild at
/// first, and then in that of Hero.
#[test]
fn who_cannot_declare_a_war_is_told_why() {
    let (mut world, [(hero, hero_uid), (_, kiro_uid), (rin, rin_uid)], _) = masters(2);
    let refuses = |world: &mut World, session, name: &str, terms: GuildWarTerms, code| {
        declare(world, session, name, terms);
        assert_eq!(told(world, session), [(0xB110, refusal(code))], "{name}");
    };
    refuses(&mut world, rin, "Ravens", FREE, 0x4C25);
    let away = |world: &mut World, x: f32| {
        world.player_mut(kiro_uid).unwrap().character.position.x += x;
    };
    away(&mut world, 310.0);
    refuses(&mut world, rin, "Wolves", FREE, 0x4C60);
    away(&mut world, -310.0);
    refuses(&mut world, rin, "Wolves", FREE, 0x4C0D);
    invite(&mut world, hero, rin_uid);
    answer(&mut world, rin, &[1, 1]);
    told(&mut world, rin);
    told(&mut world, hero);
    let long = GuildWarTerms {
        period: GuildWarTerms::lasting(31, 0, 0),
        ..FREE
    };
    refuses(&mut world, rin, "OpenRoad", long, 2);
    refuses(
        &mut world,
        rin,
        "OpenRoad",
        GuildWarTerms { goal: 8, ..FREE },
        2,
    );
    refuses(&mut world, rin, "OpenRoad", FREE, 3);
    refuses(&mut world, rin, "Wolves", FREE, 0x4C1E);

    let rich = |stake| GuildWarTerms { stake, ..FREE };
    refuses(&mut world, hero, "Wolves", rich(100_001), 0x4C43);
    world.player_mut(hero_uid).unwrap().character.gold = 600_000_000;
    refuses(&mut world, hero, "Wolves", rich(500_000_001), 0x4C5E);
    for (own, code) in [(2, 0x4C3F), (1, 0x4C3E)] {
        let wars = &mut world.state_mut::<Guilds>().wars;
        for number in 101..=150 {
            let war = War {
                guilds: [own, number],
                points: [0; 2],
                goal: 0,
                prize: 0,
                ends: None,
                given_up: None,
            };
            wars.insert(1_000 * own + number, war);
        }
        refuses(&mut world, hero, "Wolves", FREE, code);
    }

    let (mut world, [(hero, _), ..], _) = at_war(FREE);
    refuses(&mut world, hero, "wolves", FREE, 0x4C3A);
    let (mut world, [(hero, _), ..], _) = masters(2);
    for number in [1, 2] {
        roster::guild_mut(&mut world, number).union = Some(1);
    }
    refuses(&mut world, hero, "Wolves", FREE, 0x4C41);
}

/// A no, gold that somebody does not have any more by the yes, and no answer.
#[test]
fn who_declared_a_war_hears_why_nothing_came_of_it() {
    let (mut world, [(hero, hero_uid), (kiro, kiro_uid), _], _) = masters(2);
    let terms = GuildWarTerms {
        stake: 1_000,
        ..FREE
    };
    let mut after = |change: &dyn Fn(&mut World), code| {
        declare(&mut world, hero, "Wolves", terms.clone());
        change(&mut world);
        assert_eq!(told(&mut world, hero), [(0xB110, refusal(code))]);
    };
    after(&|world| answer(world, kiro, &[1, 0]), 0x4C16);
    let poor = |uid| {
        move |world: &mut World| {
            world.player_mut(uid).unwrap().character.gold = 999;
            answer(world, kiro, &[1, 1]);
            world.player_mut(uid).unwrap().character.gold = 1_000;
        }
    };
    after(&poor(kiro_uid), 0x4C0C);
    after(&poor(hero_uid), 0x4C43);
    after(&|world| steps(world, 31 * 30), 0x4C10);
}

/// It is behind the guild, and who sees the member is told that its guild is at war.
#[test]
fn a_login_brings_the_wars() {
    let mut world = restart(at_war(FREE).0);
    let (kiro, _) = enter(&mut world, "Kiro");
    let frames = told(&mut world, kiro);
    let (opcode, wars) = &frames[3];
    assert_eq!((*opcode, &wars[..5]), (0x3109, &[1, 1, 0, 0, 0][..]));
    assert!(wars.ends_with(&text("OpenRoad")));
    let (opcode, tag) = &frames[4];
    assert_eq!((*opcode, &tag[tag.len() - 2..]), (0x30FF, &[1, 0][..]));
}

/// The winner has the gold of both. That Hero gives up once more changes nothing.
#[test]
fn a_guild_that_gives_up_loses_a_minute_later() {
    let terms = GuildWarTerms {
        stake: 1_000,
        ..FREE
    };
    let (mut world, [(hero, _), (kiro, _), (rin, _)], _) = at_war(terms);
    for _ in 0..2 {
        give_up(&mut world, hero, 1);
        assert_eq!(told(&mut world, hero), [news(26, &[])]);
        assert_eq!(told(&mut world, kiro), [news(27, &[])]);
        steps(&mut world, 29 * 30);
    }
    assert_eq!(told(&mut world, kiro), []);
    steps(&mut world, 3 * 30);
    let [first, second] = [peace(1, 1), peace(1, 2)];
    for session in [hero, kiro] {
        let over = [news(28, &[2, 0, 0, 0]), first.clone(), second.clone()];
        assert_eq!(told(&mut world, session), over);
    }
    assert_eq!(told(&mut world, rin), [first, second]);
    let world = restart(world);
    let prizes = [1, 2].map(|number| roster::guild(&world, number).prize);
    assert_eq!(prizes, [0, 2_000]);
}

/// Rin is in no guild, and then a member of that of Hero.
#[test]
fn who_cannot_give_up_is_told_why() {
    let (mut world, [(hero, _), _, (rin, rin_uid)], _) = at_war(FREE);
    let refuses = |world: &mut World, session, war_id, code| {
        give_up(world, session, war_id);
        assert_eq!(told(world, session), [(0xB112, refusal(code))]);
    };
    refuses(&mut world, rin, 1, 0x4C0D);
    invite(&mut world, hero, rin_uid);
    answer(&mut world, rin, &[1, 1]);
    told(&mut world, rin);
    refuses(&mut world, rin, 2, 2);
    refuses(&mut world, rin, 1, 0x4C1E);
}

/// Each minute the members hear how long it still lasts. With as many points on both
/// sides it goes on when its time is up.
#[test]
fn a_war_lasts_until_one_is_ahead_when_the_time_is_up() {
    let terms = GuildWarTerms {
        period: GuildWarTerms::lasting(0, 5, 0),
        ..FREE
    };
    let (mut world, [(hero, _), (kiro, _), _], _) = at_war(terms);
    steps(&mut world, 60 * 30);
    let frames = told(&mut world, kiro);
    assert_eq!(frames.len(), 1);
    let (head, left) = frames[0].1.split_at(5);
    assert_eq!((frames[0].0, head), (0x38F5, &[31, 1, 0, 0, 0][..]));
    let left = u32::from_le_bytes(left.try_into().unwrap());
    assert!((17_900..=18_000).contains(&left), "{left}");

    told(&mut world, hero);
    war(&mut world).ends = Some(1);
    steps(&mut world, 30);
    assert_eq!(told(&mut world, hero), []);
    war(&mut world).points = [3, 5];
    steps(&mut world, 30);
    assert_eq!(told(&mut world, hero)[0], news(28, &[2, 0, 0, 0]));
}

#[test]
fn a_guild_at_war_is_not_disbanded_and_no_ally_of_its_enemy() {
    let (mut world, [(hero, _), (_, kiro_uid), _], npc) = at_war(FREE);
    disband(&mut world, hero, npc);
    assert_eq!(told(&mut world, hero), [(0xB0F1, refusal(0x4C46))]);
    let request = UnionInviteRequest {
        target_unique_id: kiro_uid,
    };
    send(&mut world, hero, request);
    assert_eq!(told(&mut world, hero), [(0xB0FB, refusal(0x4C42))]);
}

/// Hero is erased, and its guild ends with it.
#[test]
fn a_guild_that_ends_loses_its_wars() {
    let (mut world, [(hero, hero_uid), (kiro, _), _], _) = at_war(FREE);
    erase(&mut world, hero, hero_uid);
    let over = [news(28, &[2, 0, 0, 0]), peace(1, 2)];
    assert_eq!(told(&mut world, kiro), over);
    assert_eq!(restart(world).state::<Guilds>().wars.iter().count(), 0);
}
