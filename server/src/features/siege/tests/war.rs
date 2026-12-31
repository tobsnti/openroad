//! The war for the fortress of Jangan, which the Reds hold.

use packets::agent::cape::CapeRequest;
use packets::agent::entity_spawn::STRUCTURE_DESTROYED;
use packets::agent::ingame::{
    ActionKind, CharacterDied, HitEffect, ObjectActionUpdate, SkillPartDamage,
};
use packets::agent::siege::LastName;

use super::applications::joins;
use super::structures::{built, structure, GATE, HEART, INSIDE, LIGHTNING_TOWERS, OUTSIDE, TOWER};
use super::*;
use crate::features::siege::structures::{build_up, place_of};
use crate::features::siege::war::{begin, end};
use crate::features::testing::fight::{attack, over, refused};
use crate::features::testing::{steps, REGION};
use crate::outfit::SUIT_SLOT;
use crate::store::Item;
use crate::tick::STEPS_PER_SECOND;
use crate::values;

/// The teleporter in the fortress.
pub(super) const INNER_GATE: u32 = 49;

/// What the client of `session` was told of the fortresses since the last time, read.
pub(super) fn heard(world: &mut World, session: SessionId) -> Vec<SiegeUpdate> {
    let frames = world.take_frames(session).into_iter();
    let frames = frames.filter(|f| f.opcode == 0x385F);
    let packets = frames.map(|f| Packet::deserialize(f.opcode, f.body).unwrap());
    let updates = packets.filter_map(|packet| match packet {
        Packet::SiegeUpdate(update) => Some(update),
        _ => None,
    });
    updates.collect()
}

/// [`siege`] six seconds after a war of an hour has begun, with Kiro and Zoe back in the
/// fortress, by its things.
fn war() -> (World, [(SessionId, u32); 4]) {
    war_in(structures::fortress())
}

pub(super) fn war_in(refdata: RefData) -> (World, [(SessionId, u32); 4]) {
    let (mut world, cast) = siege_in(refdata);
    let cast = comes_to_war(&mut world, cast);
    (world, cast)
}

/// The same in a world that [`siege_in`] made; the new unique ids.
pub(super) fn comes_to_war(
    world: &mut World,
    cast: [(SessionId, u32); 4],
) -> [(SessionId, u32); 4] {
    let [hero, kiro, zoe, nemo] = cast;
    assert!(begin(world, 60));
    steps(world, 6 * STEPS_PER_SECOND);
    let mut back = |(session, _)| {
        let uid = arrive(world, session);
        (session, goes_in(world, (session, uid)))
    };
    let cast = [hero, back(kiro), back(zoe), (nemo.0, arrive(world, nemo.0))];
    drop_frames(world, &cast);
    cast
}

/// The character of `session` takes the last HP of `target`, once a swing at something else is
/// over, and stands idle again.
pub(super) fn fells(world: &mut World, session: SessionId, target: u32) {
    world.monster_mut(target).unwrap().hp = 1;
    send(world, session, attack(target));
    steps(world, 4 * STEPS_PER_SECOND);
}

fn region(world: &World, session: SessionId) -> u16 {
    let uid = world.uid(session).expect("it is in the game");
    world.player(uid).unwrap().character.position.region
}

/// Kiro is in the town, and Hero in the fortress.
#[test]
fn everybody_hears_of_a_war_and_who_is_in_a_fortress_of_its_structures() {
    let (mut world, [(hero, _), (kiro, _), ..]) = siege();
    teleport(&mut world, kiro, 975.0, 1419.0);
    world.take_frames(kiro);
    assert!(!begin(&mut world, 0));
    assert!(begin(&mut world, 2));
    assert!(!begin(&mut world, 2), "there is one");
    for who in [hero, kiro] {
        assert_eq!(heard(&mut world, who), [SiegeUpdate::WarBegins]);
    }
    steps(&mut world, 60 * STEPS_PER_SECOND);
    let told = heard(&mut world, hero);
    let of_structures = |update: &SiegeUpdate| match update {
        SiegeUpdate::Structures { structures, .. } => Some(structures.clone()),
        _ => None,
    };
    let structures = told.iter().find_map(of_structures).unwrap();
    let places: Vec<_> = structures.iter().map(|s| (s.place, s.hp)).collect();
    let whole = [(84, 936_000), (85, 464_000), (88, 936_000), (127, 0)];
    assert_eq!(places, whole);
    let hears = told.len();
    assert_eq!(hears, 4, "twice of its structures, and who defends it");
    let ends_soon = SiegeUpdate::WarEndsInOneMinute;
    assert_eq!(heard(&mut world, kiro), [ends_soon]);
    steps(&mut world, 60 * STEPS_PER_SECOND);
    assert_eq!(heard(&mut world, kiro), [SiegeUpdate::WarEnds]);
    assert!(!end(&mut world), "it is over");
}

#[test]
fn who_comes_into_a_fortress_hears_how_its_structures_are() {
    let (mut world, [hero, ..]) = siege();
    heard(&mut world, hero.0);
    goes_in(&mut world, hero);
    let told = heard(&mut world, hero.0);
    let [SiegeUpdate::Fortresses { .. }, SiegeUpdate::Structures { structures, .. }] = &told[..]
    else {
        panic!("in peace nobody defends it: {told:?}");
    };
    let places: Vec<_> = structures.iter().map(|s| s.place).collect();
    assert_eq!(places, [84, 85, 88, 127]);
}

/// Five seconds after it began. Kiro's guild does not hold the fortress, and Nemo has none.
#[test]
fn a_war_puts_out_whoever_does_not_defend_the_fortress() {
    let (mut world, [hero, kiro, _, nemo]) = siege();
    begin(&mut world, 60);
    steps(&mut world, 5 * STEPS_PER_SECOND - 1);
    assert_eq!(region(&world, kiro.0), INSIDE);
    steps(&mut world, 1);
    for (session, _) in [kiro, nemo] {
        let uid = arrive(&mut world, session);
        let at = world.player(uid).unwrap().character.position;
        assert_eq!((at.region, at.x, at.z), (REGION, 969.0, 1369.0));
    }
    assert_eq!(region(&world, hero.0), INSIDE);
}

/// Each refusal is the original's [F OpenVSRO, e404152d5].
#[test]
fn a_structure_is_struck_in_a_war_and_only_by_those_who_may() {
    let (mut world, [(hero, _), (kiro, _), ..]) = war();
    let [heart, tower, gate] = [HEART, TOWER, GATE].map(|id| structure(&world, id));
    let mut why = |session, target| refused(&mut world, session, attack(target));
    assert_eq!(why(hero, heart), Some(0x303F));
    assert_eq!(why(hero, tower), Some(0x303F));
    assert_eq!(why(hero, gate), None);
    assert_eq!(why(kiro, heart), Some(0x3040));
    assert_eq!(why(kiro, tower), None);
    fells(&mut world, kiro, gate);
    assert_eq!(refused(&mut world, kiro, attack(gate)), Some(0x3042));
    assert!(end(&mut world));
    let uid = arrive(&mut world, kiro);
    goes_in(&mut world, (kiro, uid));
    assert_eq!(refused(&mut world, kiro, attack(tower)), Some(0x3041));
}

/// The sword reaches 6 units, a character walks one further, and the tower ends at 720. Of the
/// attack a sword brings 0.3 to it [F OpenVSRO, e404152d5].
#[test]
fn a_structure_is_struck_from_its_edge_and_for_a_share_of_the_attack() {
    let (mut world, [_, (kiro, uid), ..]) = war_in(built());
    let tower = structure(&world, TOWER);
    send(&mut world, kiro, attack(tower));
    let told = over(&mut world, kiro, 12 * STEPS_PER_SECOND).into_iter();
    let c = &world.player(uid).unwrap().character;
    let edge = c.position.x - 720.0;
    assert!((4.0..6.0).contains(&edge), "{edge}");
    let boosts = world.boosts(uid);
    let stats = values::stats(c, &boosts);
    let worn = &c.equipment;
    let values = values::of(c.level, stats, &c.masteries, worn, &boosts, world.refdata());
    let (least, most) = values.phy_attack;
    let part = (least * 0.3) as u32..=(most * 0.3) as u32;
    let swings = told.filter_map(|(_, packet)| match packet {
        Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
            kind: ActionKind::Attack { damage },
            ..
        }) => Some(damage?.entities[0].hits.clone()),
        _ => None,
    });
    let hits: Vec<SkillPartDamage> = swings.flatten().collect();
    assert!(hits.len() > 5);
    for hit in hits {
        let HitEffect::Damage { value, .. } = hit.effect else {
            panic!("{hit:?}");
        };
        assert!(part.contains(&value.amount), "{value:?} of {part:?}");
    }
}

/// Its last tower falls: the heart can be struck three minutes later. Kiro takes its last HP,
/// but Zoe's guild has done more to it. The tower is one step back then.
#[test]
fn a_fortress_falls_to_the_guild_that_did_the_most_to_its_heart() {
    let (mut world, [hero, kiro, zoe, _]) = war();
    let place = place_of(&world, 85).unwrap().clone();
    build_up(&mut world, &place, LIGHTNING_TOWERS[0]);
    heard(&mut world, hero.0);
    let [heart, tower] = [HEART, LIGHTNING_TOWERS[0]].map(|id| structure(&world, id));
    fells(&mut world, kiro.0, tower);
    let falls = SiegeUpdate::StructureChanged {
        fortress_id: 1,
        uid: tower,
        place: 85,
        state: STRUCTURE_DESTROYED,
        guild: LastName(None),
    };
    let broken = SiegeUpdate::SealBroken { fortress_id: 1 };
    assert_eq!(heard(&mut world, hero.0), [falls, broken]);
    let strikes = attack(heart);
    assert_eq!(refused(&mut world, kiro.0, strikes.clone()), Some(0x3046));
    steps(&mut world, 180 * STEPS_PER_SECOND);
    assert_eq!(refused(&mut world, kiro.0, strikes), None);

    world.structure_struck(zoe.1, heart, 5000);
    heard(&mut world, hero.0);
    fells(&mut world, kiro.0, heart);
    assert!(defends(&world, zoe.1, 1));
    let told = heard(&mut world, hero.0);
    let taken = |update: &SiegeUpdate| match update {
        SiegeUpdate::Taken { guild, .. } => Some(guild.clone()),
        _ => None,
    };
    assert_eq!(told.iter().find_map(taken), Some("Greens".to_owned()));
    let shut = |update: &SiegeUpdate| match update {
        SiegeUpdate::Fortresses {
            fortresses, phases, ..
        } => Some((*phases, fortresses[0].closed_for)),
        _ => None,
    };
    assert_eq!(told.iter().find_map(shut), Some((1, Some(300))));
    for ref_id in [HEART, TOWER] {
        let whole = world.monster(structure(&world, ref_id)).unwrap();
        assert_eq!(whole.structure.unwrap().state, 0);
        assert_eq!(whole.hp, whole.data.max_hp);
    }
    let hero = (hero.0, arrive(&mut world, hero.0));
    assert_eq!(region(&world, hero.0), OUTSIDE);
    assert_eq!(region(&world, zoe.0), INSIDE);
    let barred = |world: &World| [hero, zoe].map(|who| world.gate_barred(who.1, INNER_GATE));
    assert_eq!(barred(&world), [Some(0x1C1E), None]);
    steps(&mut world, 300 * STEPS_PER_SECOND);
    assert_eq!(barred(&world), [None, None]);
}

/// Nemo has no guild. Kiro and Zoe have the two places in the fortress that are not for those
/// who defend it.
#[test]
fn only_a_guild_goes_into_a_fortress_in_a_war_and_only_where_there_is_a_place() {
    let (mut world, [_, (kiro, _), _, (_, nemo)]) = war();
    let barred = |world: &World, uid| world.gate_barred(uid, INNER_GATE);
    let kiro_goes_out = teleport(&mut world, kiro, 975.0, 1419.0);
    assert_eq!(barred(&world, kiro_goes_out), None);
    let kiro = goes_in(&mut world, (kiro, kiro_goes_out));
    assert_eq!(barred(&world, kiro), Some(0x1C1B));
    assert_eq!(barred(&world, nemo), Some(0x1C1C));
    end(&mut world);
    assert_eq!(barred(&world, nemo), None);
    let character = &mut world.player_mut(nemo).unwrap().character;
    character.equipment.push(Item::one(SUIT_SLOT, 1));
    assert_eq!(barred(&world, nemo), Some(0x1C1A));
}

/// Nemo is in Hero's guild, and Kiro wears the same cape as Hero, which spares him only in
/// peace [F OpenVSRO, e404152d5].
#[test]
fn in_a_war_the_guild_says_who_is_attacked_and_no_cape() {
    let (mut world, [(hero, _), (kiro, enemy), _, nemo]) = siege();
    joins(&mut world, hero, nemo);
    for session in [hero, kiro] {
        send(&mut world, session, CapeRequest { cape: 1 });
    }
    steps(&mut world, 10 * STEPS_PER_SECOND);
    let why = |world: &mut World, target| refused(world, hero, attack(target));
    assert_eq!(why(&mut world, enemy), Some(0x3020));
    begin(&mut world, 60);
    assert_eq!(why(&mut world, nemo.1), Some(0x303C));
    assert_eq!(why(&mut world, enemy), None);
}

/// Nemo is in the town.
#[test]
fn the_guilds_in_a_fortress_are_foes_while_there_is_war() {
    let (mut world, [(_, hero), (_, kiro), _, (_, nemo)]) = war();
    assert_eq!(world.foes_by(hero, kiro), Some(CharacterDied::FORTRESS_WAR));
    assert!(!world.foes(hero, nemo));
    end(&mut world);
    assert!(!world.foes(hero, kiro));
}
