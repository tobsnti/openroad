//! Curses: a cast that hits nobody, and the hits that come on its target from there.

use packets::agent::ingame::{ActionKind, ObjectActionUpdate, PerEntityDamage, SkillEvent};
use packets::Packet;

use super::kill::novice;
use super::skill::cast;
use crate::features::testing::fight::{against, arena, learn, over, MANGNYANG};
use crate::features::testing::send;
use crate::store::Character;
use crate::world::{SessionId, World};

/// SKILL_EU_WARLOCK_DOTA_BURN_A_01 from level 1 on, without its burn.
const BURN: &str = "40 677 1 2 0 1166 3000 0 21 nbuf bbuf lnks 9 0 2 0 lks2 dura 12000 \
    puls 2000 att 8 37 32 39 0";

/// Hero, who learned `skills`, next to the Mangnyangs of `npcpos`, which do not strike back:
/// the world, its session, its uid and that of the first.
fn versed(skills: &str, npcpos: &str) -> (World, SessionId, u32, u32) {
    let mut refdata = arena(npcpos);
    let skills = learn(&mut refdata, skills);
    let (mut world, a, uid, mob) = against(refdata, Character { skills, ..novice() });
    world.monster_mut(mob).unwrap().hp = 9000;
    (world, a, uid, mob)
}

/// The hits of the turns in `told`: when, on whom, and the damage.
fn turns(told: &[(u64, Packet)]) -> Vec<(u64, u32, u32)> {
    let hits = |(step, packet): &(u64, Packet)| match packet {
        Packet::SkillEvent(SkillEvent::Pulse { damage, .. }) => {
            let hits = damage.entities.iter();
            let amount = |e: &PerEntityDamage| e.hits[0].value().unwrap().amount;
            hits.map(|e| (*step, e.target, amount(e))).collect()
        }
        _ => Vec::new(),
    };
    told.iter().flat_map(hits).collect()
}

/// When ends of links and buffs went, in `told`.
fn ends(told: &[(u64, Packet)]) -> Vec<u64> {
    let ends = |(step, packet): &(u64, Packet)| match packet {
        Packet::BuffRemove(gone) => vec![*step; gone.buff_instance_ids.len()],
        _ => Vec::new(),
    };
    told.iter().flat_map(ends).collect()
}

/// The cast hits nobody. From there the curse is on its target, which it hits at once and
/// then every 2 s, 6 times in its 12 s, for its MP once [F OpenVSRO, e404152d5].
#[test]
fn a_curse_hits_again_and_again() {
    let (mut world, a, uid, mob) = versed(BURN, MANGNYANG);
    let mp = |world: &World| world.player(uid).unwrap().character.mp;
    let had = mp(&world);
    send(&mut world, a, cast(40, mob));
    let mut told = over(&mut world, a, 2);
    assert_eq!(mp(&world), had - 21);
    let rest = over(&mut world, a, 400).into_iter();
    told.extend(rest.map(|(step, packet)| (step + 2, packet)));
    assert!(mp(&world) >= had - 21);
    let casts = told.iter().filter_map(|(_, packet)| match packet {
        Packet::ObjectActionUpdate(ObjectActionUpdate::Success { kind, .. }) => Some(kind),
        _ => None,
    });
    assert_eq!(casts.collect::<Vec<_>>(), [&ActionKind::None]);
    let turns = turns(&told);
    let began = turns[0].0;
    let at: Vec<u64> = turns.iter().map(|turn| turn.0 - began).collect();
    assert_eq!(at, [0, 60, 120, 180, 240, 300]);
    let dealt: u32 = turns.iter().map(|turn| turn.2).sum();
    assert_eq!(world.monster(mob).unwrap().hp, 9000 - dealt);
    assert_eq!(ends(&told), [began + 361; 2]);
}

/// Nobody gets a curse again that it has from the same caster, nor a third one of it
/// [F OpenVSRO, e404152d5].
#[test]
fn two_different_curses_are_the_most() {
    let [other, third] = ["41", "42"].map(|id| BURN.replacen("40", id, 1));
    let (mut world, a, _, mob) = versed(&[BURN, &other, &third].join("\n"), MANGNYANG);
    let refusal = |skill| {
        send(&mut world, a, cast(skill, mob));
        let mut told = over(&mut world, a, 100).into_iter();
        told.find_map(|(_, packet)| match packet {
            Packet::ObjectActionUpdate(ObjectActionUpdate::Failure { error }) => Some(error),
            _ => None,
        })
    };
    let refused = [40, 40, 41, 42].map(refusal);
    assert_eq!(refused, [None, Some(0x300C), None, Some(0x3029)]);
}

/// Both ends of a curse go with its target.
#[test]
fn a_curse_ends_with_its_target() {
    let (mut world, a, _, mob) = versed(BURN, MANGNYANG);
    world.monster_mut(mob).unwrap().hp = 1;
    send(&mut world, a, cast(40, mob));
    let told = over(&mut world, a, 100);
    assert_eq!((turns(&told).len(), ends(&told).len()), (1, 2));
}

/// The curse of a circle comes on as many as it takes in, and hits each by itself.
#[test]
fn a_curse_comes_on_all_in_its_circle() {
    let more = [975, 983, 987].map(|x| MANGNYANG.replace("979.0", &format!("{x}.0")));
    let row = format!("{BURN} efr 1 2 70 3 0 24");
    let (mut world, a, ..) = versed(&row, &(MANGNYANG.to_owned() + &more.concat()));
    for uid in world.monsters().map(|(uid, _)| uid).collect::<Vec<_>>() {
        world.monster_mut(uid).unwrap().hp = 9000;
    }
    let first = world.monsters().next().unwrap().0;
    send(&mut world, a, cast(40, first));
    let mut hit = turns(&over(&mut world, a, 400));
    assert_eq!(hit.len(), 3 * 6);
    hit.sort_by_key(|turn| turn.1);
    hit.dedup_by_key(|turn| turn.1);
    assert_eq!(hit.len(), 3);
}
