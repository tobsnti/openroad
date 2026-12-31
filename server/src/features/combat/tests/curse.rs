//! Curses: a cast that hits nobody, and the hits that come on its target from there, or, of an
//! aura, on those around.

use packets::agent::ingame::{ActionKind, ObjectActionUpdate, PerEntityDamage, SkillEvent};
use packets::Packet;

use super::super::attack::{resolve, slay};
use super::super::blow;
use super::kill::novice;
use super::skill::cast;
use crate::boosts::Value;
use crate::features::testing::fight::{self, against, arena, lair, learn, over, MANGNYANG};
use crate::features::testing::{send, REGION};
use crate::refdata::RefData;
use crate::store::Character;
use crate::world::{SessionId, World};

/// SKILL_EU_WARLOCK_DOTA_BURN_A_01 from level 1 on, without its burn.
const BURN: &str = "40 677 1 2 0 1166 3000 0 21 nbuf bbuf lnks 9 0 2 0 lks2 dura 12000 \
    puls 2000 att 8 37 32 39 0";

/// SKILL_CH_WATER_CANCEL_A_01 from level 1 on and a later one of its group, which takes the hit
/// rate instead.
const WEAKEN: &str = "43 307 1 2 0 1000 2000 0 110 bbuf dura 10000 terd 43 tant 329
44 307 2 2 0 1000 2000 0 20 bbuf dura 10000 thrd 60 tant 329";

/// Hero, who learned `skills`, next to the Mangnyangs of `refdata`: the world, its session,
/// its uid and that of the first.
pub(super) fn versed(skills: &str, mut refdata: RefData) -> (World, SessionId, u32, u32) {
    let skills = learn(&mut refdata, skills);
    let (mut world, a, uid, mob) = against(refdata, Character { skills, ..novice() });
    world.monster_mut(mob).unwrap().hp = 9000;
    (world, a, uid, mob)
}

/// [`arena`] outside of the towns.
pub(super) fn outside(npcpos: &str) -> RefData {
    let mut refdata = arena(npcpos);
    refdata
        .add_regions(&format!("{REGION}\t0\t0\tx\tx\t1\t1\t-1\n"))
        .unwrap();
    refdata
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

/// The passive skills that a skill names make it last 80 percent longer, so that this curse
/// hits 11 times, cost 17 percent less MP and reach 40 units further. Its 0xB0BD says how many
/// ms longer it lasts [F OpenVSRO, e404152d5].
#[test]
fn passive_skills_change_what_a_skill_does() {
    let burn = format!(
        "{BURN} getv DTDR getv WIMD getv WIRU
46 900 1 0 0 0 0 0 0 setv DTDR 80 0
47 901 1 0 0 0 0 0 0 setv WIMD 17 0
48 902 1 0 0 0 0 0 0 setv WIRU 40 0"
    );
    let (mut world, a, uid, mob) = versed(&burn, arena(MANGNYANG));
    let reach = |world: &World| resolve(world, uid, Some(40)).unwrap().reach;
    let further = reach(&world);
    let skills = &mut world.player_mut(uid).unwrap().character.skills;
    let passive = skills.split_off(1);
    assert_eq!(further, reach(&world) + 40.0);
    let skills = &mut world.player_mut(uid).unwrap().character.skills;
    skills.extend(passive);
    let mp = |world: &World| world.player(uid).unwrap().character.mp;
    let had = mp(&world);
    send(&mut world, a, cast(40, mob));
    let first = over(&mut world, a, 2);
    assert_eq!(mp(&world), had - 17);
    let rest = over(&mut world, a, 900);
    assert_eq!(turns(&first).len() + turns(&rest).len(), 11);
    let longer = first.into_iter().chain(rest).find_map(|told| match told.1 {
        Packet::BuffAdd(buff) => Some(buff.skill_fields),
        _ => None,
    });
    assert_eq!(longer.as_deref(), Some(&9600_u32.to_le_bytes()[..]));
}

/// The cast hits nobody. From there the curse is on its target, which it hits at once and
/// then every 2 s, 6 times in its 12 s, for its MP once [F OpenVSRO, e404152d5].
#[test]
fn a_curse_hits_again_and_again() {
    let (mut world, a, uid, mob) = versed(BURN, arena(MANGNYANG));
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

/// SKILL_EU_WARLOCK_CHAOS_A_01 from level 1 on, and the first of the passive skills that make
/// it stronger.
const CHAOS: &str = "41 678 1 2 0 1000 2000 0 21 dura 16000 puls 2000 efr 2 1 50 5 35 24 \
    pdmg 126 getv SAAA
42 679 1 0 0 0 0 0 0 setv BSHP 21 0 setv SAAA 28";

/// An aura that strikes hits who is around who has it at once and then every 2 s, 8 times in
/// its 16 s. Each takes what the skill and the passive one say, 154, whatever its defense,
/// here less the 35 percent that already the first is spared [F OpenVSRO, e404152d5].
#[test]
fn an_aura_strikes_those_around() {
    let (mut world, a, _, mob) = versed(CHAOS, outside(MANGNYANG));
    send(&mut world, a, fight::cast(41));
    let turns = turns(&over(&mut world, a, 700));
    let began = turns[0].0;
    let each = |n: u64| (began + 60 * n, mob, 100);
    assert_eq!(turns, (0..8).map(each).collect::<Vec<_>>());
}

/// That of a monster strikes the characters around it for as long as it lives. This one is
/// that of Nephthys, but weaker.
#[test]
fn the_aura_of_a_monster_strikes_until_it_dies() {
    let aura = "43 680 1 2 0 1376 3000 0 0 dura 60000 puls 2000 efr 2 1 100 5 5 24 pdmg 20";
    let (mut world, a, uid, mob) = versed(aura, arena(MANGNYANG));
    blow::help(&mut world, mob, 43, &[mob]);
    let told = turns(&over(&mut world, a, 122));
    let whom: Vec<_> = told.iter().map(|turn| (turn.1, turn.2)).collect();
    assert_eq!(whom, [(uid, 19); 3]);
    slay(&mut world, Some(uid), mob);
    assert_eq!(turns(&over(&mut world, a, 122)), []);
}

/// Nobody gets a curse again that it has from the same caster, nor a third one of it
/// [F OpenVSRO, e404152d5].
#[test]
fn two_different_curses_are_the_most() {
    let [other, third] = ["41", "42"].map(|id| BURN.replacen("40", id, 1));
    let (mut world, a, _, mob) = versed(&[BURN, &other, &third].join("\n"), arena(MANGNYANG));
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
    let (mut world, a, _, mob) = versed(BURN, arena(MANGNYANG));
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
    let refdata = arena(&(MANGNYANG.to_owned() + &more.concat()));
    let (mut world, a, ..) = versed(&row, refdata);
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

/// A curse without turns takes from what a monster parries and hits with for 10 s, brings it
/// upon its caster, and gives way to a later one of its group [F OpenVSRO, e404152d5].
#[test]
fn a_curse_weakens_a_monster() {
    let (mut world, a, _, mob) = versed(WEAKEN, lair(MANGNYANG, "0"));
    let has = |world: &World| [Value::Parry, Value::Hit].map(|v| world.boosts(mob).on(v, 100.0));
    let (mut told, mut seen) = (Vec::new(), Vec::new());
    for skill in [43, 44] {
        send(&mut world, a, cast(skill, mob));
        told.extend(over(&mut world, a, 60));
        seen.push(has(&world));
    }
    assert_eq!(seen, [[57.0, 100.0], [100.0, 40.0]]);
    let bites = |(_, packet): &(u64, Packet)| match packet {
        Packet::ObjectActionUpdate(ObjectActionUpdate::Success { source, .. }) => *source == mob,
        _ => false,
    };
    assert!(turns(&told).is_empty() && told.iter().any(bites));
    assert_eq!(world.monster(mob).unwrap().hp, 9000);
    over(&mut world, a, 260);
    assert_eq!(has(&world), [100.0; 2]);
}
