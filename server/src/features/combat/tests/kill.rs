//! What a kill leads to in-process: the body goes and the monster comes back,
//! and who hurt it gains EXP, SP-EXP and gold.

use packets::agent::entity_spawn::{parse_single_spawn, SingleTail, SpawnKind};
use packets::agent::ingame::{
    CharacterPointsUpdate, CharacterStatsUpdate, EntityBarsUpdate, EntityLevelUp,
    ReceiveExperience, BARS_FLAG_HP, BARS_FLAG_MP, BARS_SOURCE_LEVEL_UP,
};
use packets::Packet;

use super::{against, hero, until_dead, MANGNYANG};
use crate::features::testing::fight::{arena, armed, attack, over};
use crate::features::testing::gold::{add_piles, LIES};
use crate::features::testing::{character, frames, send, shard, steps, wire};
use crate::refdata::RefData;
use crate::store::Character;

/// The killed Mangnyang's body lies 150 steps (5 s); then Hero is told it is
/// gone (0x3016), and it leaves the world. 420 to 510 steps (14 to 17 s) after
/// its death, the monster of its row comes back under a new uid, standing at
/// the row with full HP, as a single spawn whose last byte is 1.
#[test]
fn a_killed_monster_is_taken_away_and_its_row_comes_back() {
    let (mut world, s, _, mob) = against(arena(MANGNYANG), hero());
    until_dead(&mut world, s, mob);
    let (mut gone, mut back) = (Vec::new(), None);
    for step in 1..=510 {
        steps(&mut world, 1);
        for (opcode, body) in frames(&mut world, s) {
            match opcode {
                0x3016 => gone.push((step, body)),
                0x3015 => back = Some((step, body)),
                _ => {}
            }
        }
    }
    assert_eq!(gone, [(150, mob.to_le_bytes().to_vec())]);
    let (step, spawn) = back.expect("it comes back");
    assert!(step >= 420, "{step}");
    let (new, m) = world.monsters().next().expect("it is placed");
    assert_ne!(new, mob);
    let placed = (m.ref_id, m.position.x, m.position.z, m.hp, m.walk);
    assert_eq!(placed, (1933, 979.0, 1419.0, 54, None));
    assert_eq!(spawn[4..8], new.to_le_bytes());
    assert_eq!(spawn.last(), Some(&1));
}

/// The Mangnyang, and the first six columns of `leveldata.txt:1` and `:2`.
fn levels() -> RefData {
    let mut refdata = arena(MANGNYANG);
    let rows = "1\t118\t1\t0\t0\t24\r\n2\t470\t1\t0\t0\t47\r\n";
    refdata.add_levels(rows).unwrap();
    refdata
}

/// Hero at level 1, where STR and INT 20 make 200 maximum HP and MP.
fn novice() -> Character {
    Character {
        level: 1,
        max_level: 1,
        ..hero()
    }
}

/// A kill gives a level 1 Hero without masteries the 23 EXP and 119 SP-EXP
/// that the vSRO server gave for a Mangnyang (`packet_dump/0x3056.log:19`),
/// the monster named as their origin. From 390 SP-EXP that makes a skill
/// point, which its client is told (0x304E 2), with 109 SP-EXP left over.
#[test]
fn a_kill_gives_exp_and_sp_exp_and_400_sp_exp_make_a_skill_point() {
    let hero = Character {
        skill_exp: 390,
        skill_points: 7,
        ..novice()
    };
    let (mut world, s, uid, mob) = against(levels(), hero);
    send(&mut world, s, attack(mob));
    let (mut exp, mut points) = (Vec::new(), Vec::new());
    for (_, packet) in over(&mut world, s, 60 * 30) {
        match packet {
            Packet::ReceiveExperience(p) => exp.push((p.exp_origin, p.experience, p.sp_exp)),
            Packet::CharacterPointsUpdate(p) => points.push(p),
            _ => {}
        }
    }
    let sp = CharacterPointsUpdate::Sp {
        amount: 8,
        display: 0,
    };
    assert_eq!((exp, points), (vec![(mob, 23, 119)], vec![sp]));
    let c = &world.player(uid).unwrap().character;
    assert_eq!((c.exp, c.skill_exp, c.skill_points), (23, 109, 8));
}

/// Two heroes hurt the Mangnyang, one from each side. When it dies, each gains
/// for its share of the damage, the one that did not kill it too: less than
/// the 23 EXP and 119 SP-EXP of a kill alone [V original server].
#[test]
fn whoever_hurt_a_monster_gains_for_its_share() {
    let second = Character {
        name: "Second".to_owned(),
        position: character("", 989.0, 1419.0).position,
        ..novice()
    };
    let cast = vec![armed(novice()), armed(second)];
    let (mut world, cast) = shard(levels(), |_| {}, cast);
    let mob = world.monsters().next().expect("it is placed").0;
    for (session, _) in &cast {
        send(&mut world, *session, attack(mob));
    }
    steps(&mut world, 10 * 39);
    for (session, _) in cast {
        let seen = over(&mut world, session, 1).into_iter();
        let gained: Vec<ReceiveExperience> = seen
            .filter_map(|(_, packet)| match packet {
                Packet::ReceiveExperience(gained) => Some(gained),
                _ => None,
            })
            .collect();
        let [gained] = &gained[..] else {
            panic!("{gained:?}");
        };
        assert_eq!(gained.exp_origin, mob);
        assert!((1..23).contains(&gained.experience), "{gained:?}");
        assert!((1..119).contains(&gained.sp_exp), "{gained:?}");
    }
}

/// The values follow from level, STR and INT (decision 0025 E2). A kill that
/// takes the EXP past the level's need (115 + 23 against 118 at level 1, as
/// at `packet_dump/0x3056.log:24`) is one 0x3056 with the 3 free stat points,
/// then 0x3054 with Hero's uid, the values of level 2 (STR and INT 21, max HP
/// and MP 214) and HP and MP filled (0x3057, source 0x80), as the vSRO
/// server's level-up of 2026-08-12 [V capture, peer vSRO].
#[test]
fn a_kill_past_the_levels_need_raises_the_level() {
    let hero = Character {
        exp: 115,
        mp: 150,
        ..novice()
    };
    let (mut world, s, uid, mob) = against(levels(), hero);
    let c = &world.player(uid).unwrap().character;
    assert_eq!((c.hp, c.mp), (200, 150));
    let seen = until_dead(&mut world, s, mob);
    let up = ReceiveExperience {
        exp_origin: mob,
        experience: 23,
        sp_exp: 119,
        flags: 0,
        cumulated: None,
        accumulated: None,
        stat_points: Some(3),
    };
    // The sword's attack (15 to 16, no PAStr in this row) and the hit and
    // parry of level 2.
    let level_2 = CharacterStatsUpdate {
        phys_attack_min: 15,
        phys_attack_max: 16,
        mag_attack_min: 0,
        mag_attack_max: 0,
        phys_defense: 0,
        mag_defense: 0,
        hit_rate: 12,
        parry_rate: 12,
        max_hp: 214,
        max_mp: 214,
        strength: 21,
        intelligence: 21,
    };
    let filled = EntityBarsUpdate {
        unique_id: uid,
        source: BARS_SOURCE_LEVEL_UP,
        flag: BARS_FLAG_HP | BARS_FLAG_MP,
        hp: Some(214),
        mp: Some(214),
        unknown16: None,
        bad_status: None,
        bad_status_levels: Vec::new(),
    };
    let told = [
        wire(up),
        wire(EntityLevelUp { unique_id: uid }),
        wire(level_2),
        wire(filled),
    ];
    assert_eq!(seen[seen.len() - 4..], told);
    let c = &world.player(uid).unwrap().character;
    assert_eq!((c.level, c.max_level, c.exp, c.stat_points), (2, 2, 20, 3));
}

/// The Mangnyang, a level 1 monster, which drops 28 to 59 gold
/// (`levelgold.txt:1`).
fn golden() -> RefData {
    let mut refdata = arena(MANGNYANG);
    add_piles(&mut refdata);
    refdata.add_level_gold("1\t28\t59\r\n");
    refdata
}

/// A killed Mangnyang drops its gold for Hero in the step it dies, each pile
/// alone (0x3015): an ITEM_ETC_GOLD_01 of 28 to 59 gold, owned by Hero's id,
/// from the Mangnyang (source 5), 10 to 30 units from it, for 180 s.
#[test]
fn a_killed_monster_drops_gold_near_it() {
    let (mut world, s, _, mob) = against(golden(), hero());
    world.fix_gold_drop(1000);
    let at = world.monster(mob).unwrap().position;
    let seen = until_dead(&mut world, s, mob);
    let (_, body) = seen.iter().find(|f| f.0 == 0x3015).expect("a pile falls");
    let client = world.refdata().spawn_tables();
    let (pile, tail) = parse_single_spawn(body, &client).unwrap();
    let from = SingleTail::Item {
        source: 5,
        dropper: Some(mob),
    };
    assert_eq!((pile.ref_id, pile.spawn_rarity, tail), (1, Some(0), from));
    let SpawnKind::Item {
        amount: Some(amount),
        owner: Some(1),
        ..
    } = pile.kind
    else {
        panic!("{pile:?}");
    };
    assert!((28..=59).contains(&amount), "{amount}");
    assert_eq!(pile.position.region, at.region);
    let apart = (pile.position.x - at.x).hypot(pile.position.z - at.z);
    assert!((10.0..=30.0).contains(&apart), "{apart}");
    let decays = world.ground_item(pile.unique_id).unwrap().decays;
    assert_eq!(decays, world.steps() + LIES);
}

/// With the bench's gold chance fixed (`World::fix_gold_drop`), a kill drops
/// one pile at 1000 per mille and none at 0.
#[test]
fn a_fixed_gold_chance_drops_one_pile_or_none() {
    let piles = |permille| {
        let (mut world, s, _, mob) = against(golden(), hero());
        world.fix_gold_drop(permille);
        until_dead(&mut world, s, mob);
        world.ground_items().count()
    };
    assert_eq!((piles(1000), piles(0)), (1, 0));
}
