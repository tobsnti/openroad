//! Who goes into the hall in front of the shrines from the desert, and what the gates there say
//! of it [F OpenVSRO, e404152d5].
//!
//! Idea: the way into the hall is an ordinary link of the user's data between two teleporters, with
//! its level and its ban on a transport. What the hall asks on top is its own: a job suit of the
//! side of the gate, no mount and no cape, and that neither side fills it. That is turned down
//! where a teleporter looks for a gate that is barred ([`Registrar::bars_gate`]).

use bytes::BytesMut;
use packets::agent::ingame::DesertGateUsers;
use packets::agent::job::Job;
use sro_textdata::teleport::TeleportInfo;

use super::{career, character, region, HALL, SHRINES};
use crate::outfit::{in_suit, wears_cape, worn_suit};
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.bars_gate(barred);
    r.greeting(greeting);
}

/// The two gates in the desert that lead into the hall, and the points that they lead to.
const MERCHANT_HUNTER_GATE: &str = "STORE_DESERT_MERCHANT_HUNTER_GATE";
const THIEF_GATE: &str = "STORE_DESERT_THIEF_GATE";
const MERCHANT_HUNTER_POINT: &str = "GATE_TEMPLE_MERCHANT_HUNTER_GATE";
const THIEF_POINT: &str = "GATE_TEMPLE_THIEF_GATE";

/// What a character is told who may not come into the hall [F OpenVSRO, e404152d5]: it has no
/// job suit on, it rides, it wears a cape, so many of its side are in the temples already, and
/// the suit is not that of the gate.
const NO_SUIT: u16 = 0x1C2E;
const RIDES: u16 = 0x1C30;
const CAPE: u16 = 0x1C2B;
const SIDE_IS_FULL: u16 = 0x1C2D;
const OTHER_GATE: u16 = 0x1C2F;

/// From so many characters in the hall and the temples, a trader or a hunter in its suit is
/// turned away if the traders and the hunters are `SHARE` of each 100 of them or more, and a
/// thief likewise [V PK2, gameworldconfigdata.txt, GROUP_TEMPLE_DEFAULT].
const AT_LEAST: usize = 30;
const SHARE: usize = 70;

/// Why the character `uid` may not go to the point `to`, if that is in the hall. The checks that
/// its link makes, the level and a transport, come on top.
fn barred(world: &World, uid: u32, to: &TeleportInfo) -> Option<u16> {
    if to.region != HALL {
        return None;
    }
    let c = character(world, uid);
    let suit = worn_suit(world.refdata(), c);
    let for_the_gate = match to.codename.as_str() {
        MERCHANT_HUNTER_POINT => matches!(suit, Some(Job::Trader | Job::Hunter)),
        THIEF_POINT => suit == Some(Job::Thief),
        _ => true,
    };
    let (traders_and_hunters, thieves) = in_the_temples(world);
    [
        (!in_suit(c), NO_SUIT),
        (world.rides(uid), RIDES),
        (wears_cape(world, uid), CAPE),
        (
            side_is_full(traders_and_hunters, thieves, suit),
            SIDE_IS_FULL,
        ),
        (!for_the_gate, OTHER_GATE),
    ]
    .into_iter()
    .find_map(|(barred, code)| barred.then_some(code))
}

/// Whether the side of `suit` is too much of the characters in the hall and the temples, which
/// are `traders_and_hunters` and `thieves` by their jobs.
pub(super) fn side_is_full(traders_and_hunters: usize, thieves: usize, suit: Option<Job>) -> bool {
    let all = traders_and_hunters + thieves;
    let share = |side: usize| 100 * side / all.max(1);
    let side = match suit {
        Some(Job::Trader | Job::Hunter) => traders_and_hunters,
        Some(Job::Thief) => thieves,
        None => return false,
    };
    all >= AT_LEAST && share(side) >= SHARE
}

/// How many characters are in the hall and in the temples: the traders and the hunters together,
/// and the thieves, by the job that each has.
fn in_the_temples(world: &World) -> (usize, usize) {
    let mut count = (0, 0);
    for (uid, _) in world.players() {
        if !SHRINES.contains(&region(world, uid)) {
            continue;
        }
        match career(world, character(world, uid).id).job {
            Some(Job::Trader | Job::Hunter) => count.0 += 1,
            Some(Job::Thief) => count.1 += 1,
            None => {}
        }
    }
    count
}

/// What a character hears of the gates in the desert as it selects one: how many of each side are
/// in the hall and the temples, as two numbers [F OpenVSRO, e404152d5].
fn greeting(world: &World, _: u32, gate: u32) -> Vec<u8> {
    let Some(gate) = world.gate(gate) else {
        return Vec::new();
    };
    let buildings = &world.refdata().teleports().buildings;
    let named = i32::try_from(gate.ref_id)
        .ok()
        .and_then(|id| buildings.get(&id));
    if !named.is_some_and(|it| [MERCHANT_HUNTER_GATE, THIEF_GATE].contains(&it.codename.as_str())) {
        return Vec::new();
    }
    let (traders_and_hunters, thieves) = in_the_temples(world);
    let number = |side: usize| u16::try_from(side).unwrap_or(u16::MAX);
    let users = DesertGateUsers {
        hunter_side: number(traders_and_hunters),
        thief_side: number(thieves),
    };
    let mut tail = BytesMut::new();
    users.write(&mut tail);
    tail.to_vec()
}
