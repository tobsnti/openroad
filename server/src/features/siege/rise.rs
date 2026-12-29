//! Where whoever dies in the war for a fortress comes back to [F OpenVSRO, e404152d5].
//!
//! Idea: each side has gates of its own, and the user's data tell them apart by the kind of their
//! building and by where they stand. The guild that holds the fortress has one in it, its union
//! the others in it, and whoever attacks those before it, or the command post of its guild.

use std::f32::consts::TAU;

use packets::agent::ingame::LOGOUT_ERROR_IN_BATTLE;
use sro_textdata::characterdata::StructureKind;
use sro_textdata::teleport::TeleportInfo;

use super::{defends, part, structures, war};
use crate::features::travel::api::arrival;
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::store::Position;
use crate::world::World;

/// The kinds of the gates (`teleportbuilding.txt`): one that leads into a fortress or stands in
/// it, and the one by which its holder comes back.
const GATE: u8 = 1;
const HOLDERS_GATE: u8 = 2;

/// How far from its command post a guild comes back, if no wall is nearer.
const FROM_POST: f32 = 250.0;

pub(super) fn register(r: &mut Registrar) {
    r.fortress_war(in_war, comes_back, part);
    r.bars_logout(|world, uid| in_war(world, uid).then_some(LOGOUT_ERROR_IN_BATTLE));
}

fn in_war(world: &World, uid: u32) -> bool {
    war::is_on(world) && fortress_of(world, uid).is_some()
}

fn fortress_of(world: &World, uid: u32) -> Option<u32> {
    let region = world.player(uid)?.character.position.region;
    world.refdata().fortress_at(region)
}

fn comes_back(world: &mut World, uid: u32) -> Option<Position> {
    let fortress = fortress_of(world, uid)?;
    if war::is_holders(world, uid, fortress) {
        return holders_gate(world, fortress);
    }
    if defends(world, uid, fortress) {
        let gates = gates_in(world.refdata(), fortress, GATE);
        return before_one_of(world, gates);
    }
    by_the_post(world, uid, fortress).or_else(|| outside(world, fortress))
}

/// Before the gate by which the guild that holds the fortress comes back.
pub(super) fn holders_gate(world: &mut World, fortress: u32) -> Option<Position> {
    let gates = gates_in(world.refdata(), fortress, HOLDERS_GATE);
    before_one_of(world, gates)
}

/// Somewhere around the command post that the guild of the character has in the fortress.
fn by_the_post(world: &mut World, uid: u32, fortress: u32) -> Option<Position> {
    let guild = world.guild_of(uid)?;
    let post = structures::of(world, fortress).find(|(_, post, structure)| {
        structure.kind == StructureKind::CommandPost && structure.guild == guild && post.hp > 0
    });
    let post = post?.1.position;
    let angle = world.chance().f32() * TAU;
    let way = world.refdata().ground.beside(post, angle, FROM_POST);
    Some(way.unwrap_or_else(|wall| wall))
}

/// Before one of the gates that lead into the fortress.
pub(super) fn outside(world: &mut World, fortress: u32) -> Option<Position> {
    let refdata = world.refdata();
    let table = refdata.teleports();
    let within = gates_in(refdata, fortress, GATE);
    let leads_in = |id: &u32| {
        let links = table.links.get(id).into_iter().flatten();
        links
            .map(|link| link.destination)
            .any(|to| within.contains(&to))
    };
    let mut gates = gates(refdata, None, GATE);
    gates.retain(leads_in);
    before_one_of(world, gates)
}

fn gates_in(refdata: &RefData, fortress: u32, kind: u8) -> Vec<u32> {
    gates(refdata, Some(fortress), kind)
}

/// The gates of this kind that stand in the fortress, or in none, by their numbers.
fn gates(refdata: &RefData, fortress: Option<u32>, kind: u8) -> Vec<u32> {
    let table = refdata.teleports();
    let is_one = |gate: &TeleportInfo| {
        let building = table.buildings.get(&gate.owner_ref);
        building.is_some_and(|building| building.kind == kind)
            && refdata.fortress_at(gate.region) == fortress
    };
    let gates = table.info.iter().filter(|(_, gate)| is_one(gate));
    let mut gates: Vec<u32> = gates.map(|(id, _)| *id).collect();
    gates.sort_unstable();
    gates
}

fn before_one_of(world: &mut World, gates: Vec<u32>) -> Option<Position> {
    let gate = world.chance().choice(gates)?;
    arrival(world.refdata().teleports(), gate)
}
