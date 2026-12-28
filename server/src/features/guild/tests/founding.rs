//! Founding a guild and disbanding it.

use super::*;
use crate::outfit::SUIT_SLOT;
use crate::store::Item;

/// Hero pays, is the master in the answer's record, where it is not in the game
/// yet, and then it is; Kiro sees Hero's guild. As captured but for the level,
/// 5 on that server (`gf_admin5`, 2026-08-24) [V capture, peer vSRO].
#[test]
fn a_founder_pays_and_is_the_master() {
    let (mut world, [(hero, hero_uid), (kiro, _), _], npc) = town();
    select(&mut world, hero, npc);
    found(&mut world, hero, npc, "OpenRoad");
    let founded = [vec![1], record(&[as_member(1, "Hero", true)])].concat();
    let shown = tag(hero_uid, true);
    let to_hero = [
        gold(100_000),
        (0xB0F0, founded),
        shown.clone(),
        there(1, true),
    ];
    assert_eq!(told(&mut world, hero), to_hero);
    assert_eq!(told(&mut world, kiro), [shown]);
}

/// The refusals, each by the first check that fails, in the original's order
/// [F OpenVSRO, 3fd41c714]. Nobody pays for one.
#[test]
fn who_may_not_found_a_guild_is_told_why() {
    let (mut world, [(hero, hero_uid), (kiro, kiro_uid), _], npc) = town();
    let refuses = |world: &mut World, who: (SessionId, u32), name: &str, code: u16| {
        let before = world.player(who.1).unwrap().character.gold;
        found(world, who.0, npc, name);
        let refused = [&[2][..], &code.to_le_bytes()].concat();
        assert_eq!(told(world, who.0), [(0xB0F0, refused)], "{name}");
        assert_eq!(world.player(who.1).unwrap().character.gold, before);
    };
    let (hero, kiro) = ((hero, hero_uid), (kiro, kiro_uid));
    refuses(&mut world, hero, "OpenRoad", 3);
    for (session, _) in [hero, kiro] {
        select(&mut world, session, npc);
    }
    refuses(&mut world, hero, "A", 0x4C18);
    refuses(&mut world, hero, "ThirteenChars", 0x4C18);
    refuses(&mut world, hero, "Open Road", 0x4C19);
    found(&mut world, kiro.0, npc, "OpenRoad");
    told(&mut world, hero.0);
    refuses(&mut world, hero, "openroad", 0x4C1A);

    let kiros = &mut world.player_mut(kiro_uid).unwrap().character;
    kiros.gold = 500_000;
    told(&mut world, kiro.0);
    refuses(&mut world, kiro, "Another", 0x4C17);
    let kiros = &mut world.player_mut(kiro_uid).unwrap().character;
    kiros.equipment = vec![Item::one(SUIT_SLOT, 1)];
    refuses(&mut world, kiro, "Another", 0x4C57);

    let heros = &mut world.player_mut(hero_uid).unwrap().character;
    heros.gold = 499_999;
    refuses(&mut world, hero, "Another", 0x4C0C);
    let heros = &mut world.player_mut(hero_uid).unwrap().character;
    heros.level = 19;
    refuses(&mut world, hero, "Another", 0x4C0A);
}

/// All who see Hero see no guild any more, and Hero, whose gold would do,
/// founds none for three days.
#[test]
fn a_disbanded_guild_is_gone_and_its_master_waits() {
    let (mut world, [(hero, hero_uid), (kiro, _), _], npc) = guild();
    disband(&mut world, hero, npc);
    let to_hero = [(0x38F5, vec![1]), untag(hero_uid), (0xB0F1, vec![1])];
    assert_eq!(told(&mut world, hero), to_hero);
    assert_eq!(told(&mut world, kiro), [untag(hero_uid)]);

    let character = &mut world.player_mut(hero_uid).unwrap().character;
    character.gold = 500_000;
    found(&mut world, hero, npc, "OpenRoad");
    let refused = told(&mut world, hero);
    let [(0xB0F0, body)] = &refused[..] else {
        panic!("{refused:?}");
    };
    assert_eq!(body[..3], [2, 0x3C, 0x4C]);
    let seconds = u32::from_le_bytes(body[3..].try_into().unwrap());
    assert!((259_100..=259_200).contains(&seconds), "{seconds}");
}

/// Hero went away from the NPC, and Kiro has no guild.
#[test]
fn a_guild_is_disbanded_by_who_has_it_at_the_npc() {
    let (mut world, [(hero, hero_uid), (kiro, _), _], npc) = guild();
    let heros = &mut world.player_mut(hero_uid).unwrap().character;
    heros.position.x += 600.0;
    disband(&mut world, hero, npc);
    assert_eq!(told(&mut world, hero), [(0xB0F1, vec![2, 3, 0])]);
    select(&mut world, kiro, npc);
    disband(&mut world, kiro, npc);
    assert_eq!(told(&mut world, kiro), []);
}
