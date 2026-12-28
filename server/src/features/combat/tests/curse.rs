//! Curses: a cast that hits nobody, and the hits that come on its target from there.

use packets::agent::ingame::{ActionKind, ObjectActionUpdate, SkillEvent};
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
            let amount = |hits: &[_]| -> u32 { sum(hits) };
            let hits = damage.entities.iter();
            hits.map(|e| (*step, e.target, amount(&e.hits))).collect()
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
