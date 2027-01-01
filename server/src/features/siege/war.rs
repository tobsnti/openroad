//! The war for the fortresses: what may be struck in it, and which guild takes a fortress.
//!
//! Idea: there is one war for all fortresses, and in peace [`War`] is empty. The guilds that
//! applied for a fortress and the one that holds it take part ([`fights`]). No list says for whom:
//! the holder and those of its union defend it ([`super::defenders`]), and the others attack it.
//! So a fortress that is taken changes its sides by its holder alone.

use std::collections::BTreeMap;

use packets::agent::ingame::CharacterDied;
use packets::agent::siege::SiegeUpdate;
use packets::Packet;
use sro_textdata::characterdata::StructureKind;
use sro_textdata::teleport::TeleportInfo;

use super::{
    announce, applications, are_kin, deeds, defenders, defends, fortress_of, hold, holder,
};
use super::{
    kin, ranks, reward, rise, status, structures, tell_all, tell_everybody, tell_those_in, those_in,
};
use crate::features::combat::api::rise_at;
use crate::features::travel::api::{arrival, start_teleport};
use crate::outfit::in_suit;
use crate::registrar::Registrar;
use crate::store::Position;
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::world::World;

/// Why a character may not strike a structure, each [F OpenVSRO, e404152d5]: there is no war.
const NO_WAR: u16 = 0x3041;
/// It is destroyed or not built yet.
const NO_TARGET: u16 = 0x3006;
/// It is a gate that is open or destroyed.
const OPEN: u16 = 0x3042;
/// It is a command post of the own guild or its union.
const OWN_POST: u16 = 0x303E;
/// It is another structure of the own guild or its union. They may strike their gates.
const OWN: u16 = 0x303F;
/// It is the heart, whose seal a tower still holds.
const SEALED: u16 = 0x3040;
/// It is the heart, whose seal broke less than [`SEAL_STEPS`] ago.
const SEAL_BREAKS: u16 = 0x3046;

/// Why a character may not attack another there [F OpenVSRO, e404152d5]: that is of its own
/// guild or its union.
const KIN: u16 = 0x303C;

/// Why a teleporter does not send a character into a fortress, each [F OpenVSRO, e404152d5]: it
/// wears the suit of a job.
const IN_SUIT: u16 = 0x1C1A;
/// There is war, and its side has no place left.
const FULL: u16 = 0x1C1B;
/// There is war, and its guild takes no part in it, or it has none.
const NOT_IN_IT: u16 = 0x1C1C;
/// It would attack, and somebody took the fortress less than [`SHUT_STEPS`] ago.
const SHUT: u16 = 0x1C1E;

/// These times are the original's [F OpenVSRO, e404152d5].
const SEAL_STEPS: u64 = 180 * STEPS_PER_SECOND;
const SHUT_STEPS: u64 = 300 * STEPS_PER_SECOND;
/// So long after the war began, whoever is not of the guild that holds a fortress is put out.
const OUST_STEPS: u64 = 5 * STEPS_PER_SECOND;
/// So often everybody in a fortress is told of its structures.
const LIST_STEPS: u64 = 30 * STEPS_PER_SECOND;
const MINUTE: u64 = 60 * STEPS_PER_SECOND;

pub(super) fn register(r: &mut Registrar) {
    r.state::<War>();
    r.structures(barred, struck);
    r.foes(CharacterDied::FORTRESS_WAR, foes);
    r.bars_attack(|world, by, target| (foes(world, by, target) == Some(false)).then_some(KIN));
    r.bars_gate(shut);
    r.on_enter(come_in);
    r.timer(Stage::World, tick);
}

#[derive(Default)]
struct War {
    /// The steps in which it began and in which it ends, `None` in peace.
    span: Option<(u64, u64)>,
    /// The fortresses that were held when it began, each with its guild.
    held: Vec<(u32, u32)>,
    fronts: BTreeMap<u32, Front>,
}

/// What the war has done to one fortress since it began or somebody took it.
#[derive(Default)]
struct Front {
    /// The step from which on the heart can be struck, once its last tower is destroyed.
    bare_from: Option<u64>,
    /// The damage to the heart by each guild, the first to strike it in front.
    damage: Vec<(u32, u64)>,
    /// The step in which attackers get in again, if somebody took it in this war.
    open_from: Option<u64>,
}

/// A war of `minutes` begins ([`start`]).
pub fn begin(world: &mut World, minutes: u32) -> bool {
    start(world, u64::from(minutes) * MINUTE)
}

/// A war of so many steps begins for all fortresses, whose structures stand as the last one has
/// left them. Whether it does: there is one at a time.
pub(super) fn start(world: &mut World, steps: u64) -> bool {
    let all = fortresses(world);
    if steps == 0 || all.is_empty() || is_on(world) {
        return false;
    }
    let now = world.steps();
    let held = all.iter().filter_map(|id| Some((*id, holder(world, *id)?)));
    let war = War {
        span: Some((now, now + steps)),
        held: held.collect(),
        fronts: BTreeMap::new(),
    };
    *world.state_mut() = war;
    tell_everybody(world, SiegeUpdate::WarBegins);
    true
}

/// The war ends: who took a fortress keeps it, and whoever does not defend one is put out of it.
/// Whether there was a war.
pub fn end(world: &mut World) -> bool {
    let war: War = std::mem::take(world.state_mut());
    if war.span.is_none() {
        return false;
    }
    tell_everybody(world, SiegeUpdate::WarEnds);
    for fortress in fortresses(world) {
        let before = war.held.iter().find(|(id, _)| *id == fortress);
        if before.map(|(_, guild)| *guild) == holder(world, fortress) {
            structures::rest(world, fortress);
        } else {
            super::renew(world, fortress);
        }
        reward::pay(world, fortress);
        oust(world, fortress, defends, in_town);
    }
    applications::clear(world);
    ranks::forget(world);
    deeds::forget(world);
    let taken = war
        .fronts
        .iter()
        .filter(|(_, front)| front.open_from.is_some());
    for (fortress, _) in taken {
        announce(world, *fortress);
    }
    true
}

pub(super) fn is_on(world: &World) -> bool {
    world.state::<War>().span.is_some()
}

/// For how many seconds more the war lets no attacker into the fortress, and then for how many
/// nobody may strike its heart, `None` where it does not mind.
pub(super) fn waits(world: &World, fortress: u32) -> [Option<u32>; 2] {
    let front = world.state::<War>().fronts.get(&fortress);
    let until = front.map_or([None; 2], |front| [front.open_from, front.bare_from]);
    until.map(|until| {
        let steps = until?.saturating_sub(world.steps());
        let seconds = u32::try_from(steps.div_ceil(STEPS_PER_SECOND)).ok()?;
        (seconds > 0).then_some(seconds)
    })
}

fn fortresses(world: &World) -> Vec<u32> {
    let rows = world.refdata().fortresses().iter();
    rows.map(|row| row.id).collect()
}

fn tick(world: &mut World) {
    let Some((from, until)) = world.state::<War>().span else {
        return;
    };
    let now = world.steps();
    if now >= until {
        end(world);
        return;
    }
    let left = until - now;
    let notice = [
        (30, SiegeUpdate::WarEndsInThirtyMinutes),
        (20, SiegeUpdate::WarEndsInTwentyMinutes),
        (10, SiegeUpdate::WarEndsInTenMinutes),
        (1, SiegeUpdate::WarEndsInOneMinute),
    ];
    for (minutes, notice) in notice {
        if left == minutes * MINUTE {
            tell_everybody(world, notice);
        }
    }
    for fortress in fortresses(world) {
        if now == from + OUST_STEPS {
            oust(world, fortress, is_holders, in_town);
            tell_defenders(world, fortress);
        }
        if (now - from) % LIST_STEPS == 0 {
            structures::tell(world, fortress);
        }
    }
}

/// Why `uid`, a character or a guard, may not attack `target`, a structure or a guard, if it may
/// not. A guard is the foe of everybody who is not of its guild or its union, of no guild at all too
/// [F OpenVSRO, e404152d5].
fn barred(world: &World, uid: u32, target: u32) -> Option<u16> {
    if !is_on(world) {
        return Some(NO_WAR);
    }
    let monster = world.monster(target)?;
    if let Some(guard) = monster.guard {
        let posted = world.monster(uid).and_then(|its| its.guard);
        let own = posted.map_or_else(|| world.guild_of(uid), |its| Some(its.guild));
        let is_own = own.is_some_and(|own| kin(world, own, guard.guild));
        return is_own.then_some(KIN);
    }
    let structure = monster.structure?;
    let own = defends(world, uid, structure.fortress);
    match structure.kind {
        StructureKind::Gate if structure.state != 0 => Some(OPEN),
        _ if monster.hp == 0 => Some(NO_TARGET),
        StructureKind::Gate => None,
        StructureKind::CommandPost => own.then_some(OWN_POST),
        _ if own => Some(OWN),
        StructureKind::Heart if structures::is_sealed(world, structure.fortress) => Some(SEALED),
        StructureKind::Heart => {
            let [_, bare] = waits(world, structure.fortress);
            bare.is_some().then_some(SEAL_BREAKS)
        }
        _ => None,
    }
}

/// A hit of the character `by` took `damage` HP of the structure `uid`, or killed the guard `uid`.
/// All that a guild does to the heart counts for it [F OpenVSRO, e404152d5].
fn struck(world: &mut World, by: u32, uid: u32, damage: u32) {
    let monster = world.monster(uid).expect("it was just struck");
    let (is_destroyed, structure) = (monster.hp == 0, monster.structure);
    if is_destroyed && is_on(world) {
        deeds::brought_down(world, by, uid);
    }
    let Some(structure) = structure else {
        return;
    };
    let (guild, now) = (world.guild_of(by), world.steps());
    if is_destroyed {
        structures::destroy(world, uid);
    }
    if !is_on(world) {
        return;
    }
    let is_bare = is_destroyed
        && structure.kind == StructureKind::Tower
        && !structures::is_sealed(world, structure.fortress);
    let fronts = &mut world.state_mut::<War>().fronts;
    let front = fronts.entry(structure.fortress).or_default();
    if is_bare {
        front.bare_from = Some(now + SEAL_STEPS);
        let fortress_id = structure.fortress;
        let broken = SiegeUpdate::SealBroken { fortress_id };
        return tell_those_in(world, fortress_id, broken);
    }
    if structure.kind != StructureKind::Heart {
        return;
    }
    if let Some(guild) = guild {
        match front.damage.iter_mut().find(|(of, _)| *of == guild) {
            Some((_, sum)) => *sum += u64::from(damage),
            None => front.damage.push((guild, u64::from(damage))),
        }
    }
    if is_destroyed {
        fall(world, structure.fortress);
    }
}

/// The heart of the fortress is destroyed. The guild that has done the most to it holds the
/// fortress now, of several the first to strike it. The structures stand whole again, a step
/// back, and attackers are put out, but the war goes on [F OpenVSRO, e404152d5].
fn fall(world: &mut World, fortress: u32) {
    let open_from = Some(world.steps() + SHUT_STEPS);
    let front = world.state_mut::<War>().fronts.entry(fortress).or_default();
    let most = front.damage.iter().map(|(_, sum)| *sum).max();
    let winner = front.damage.iter().find(|(_, sum)| Some(*sum) == most);
    let Some((winner, _)) = winner.copied() else {
        return;
    };
    *front = Front {
        open_from,
        ..Front::default()
    };
    hold(world, fortress, winner);
    let everyone: Vec<u32> = world.players().map(|(uid, _)| uid).collect();
    for uid in everyone {
        tell_all(world, uid);
    }
    structures::set_back(world, fortress);
    oust(world, fortress, defends, rise::outside);
    tell_defenders(world, fortress);
}

/// Whether the character is of the guild that holds the fortress.
pub(super) fn is_holders(world: &World, uid: u32, fortress: u32) -> bool {
    let holder = holder(world, fortress);
    holder.is_some() && world.guild_of(uid) == holder
}

/// Whoever comes into a fortress is told how its structures are, and in the war who defends it
/// [F OpenVSRO, e404152d5].
fn come_in(world: &mut World, uid: u32) {
    let Some(player) = world.player(uid) else {
        return;
    };
    let (session, region) = (player.session, player.character.position.region);
    let Some(fortress) = world.refdata().fortress_at(region) else {
        return;
    };
    let list = structures::list(world, fortress);
    world.send(session, Packet::SiegeUpdate(list));
    if is_on(world) {
        let list = defenders_of(world, fortress);
        world.send(session, Packet::SiegeUpdate(list));
    }
}

fn tell_defenders(world: &mut World, fortress: u32) {
    let list = defenders_of(world, fortress);
    tell_those_in(world, fortress, list);
}

fn defenders_of(world: &World, fortress_id: u32) -> SiegeUpdate {
    SiegeUpdate::Defenders {
        fortress_id,
        guilds: defenders(world, fortress_id),
    }
}

/// Whoever is in the fortress and not of those that stay is put out of it, to where `to` says.
/// The dead get up there.
fn oust(
    world: &mut World,
    fortress: u32,
    stays: fn(&World, u32, u32) -> bool,
    to: fn(&mut World, u32) -> Option<Position>,
) {
    let inside = those_in(world, fortress);
    let out: Vec<u32> = inside.filter(|uid| !stays(world, *uid, fortress)).collect();
    for uid in out {
        let Some(to) = to(world, fortress) else {
            return;
        };
        if world.player(uid).is_some_and(|player| player.dead) {
            rise_at(world, uid, to);
        } else {
            start_teleport(world, uid, to);
        }
    }
}

/// Before the teleporter of the town that the fortress is by.
fn in_town(world: &mut World, fortress: u32) -> Option<Position> {
    let refdata = world.refdata();
    let row = refdata.fortresses().iter().find(|row| row.id == fortress)?;
    let teleports = refdata.teleports();
    // Blanks follow some of these names in the user's data.
    let is_it = |point: &TeleportInfo| point.codename.trim_end() == row.gate_codename;
    let (id, _) = teleports.info.iter().find(|(_, point)| is_it(point))?;
    arrival(teleports, *id)
}

/// In a war, those in one fortress who take part in it ([`fights`]) are foes, unless they are
/// of one guild or one union [F OpenVSRO, e404152d5].
fn foes(world: &World, a: u32, b: u32) -> Option<bool> {
    let at = |uid| fortress_of(world, uid).filter(|fortress| fights(world, uid, *fortress));
    let are_there = is_on(world) && at(a)? == at(b)?;
    are_there.then(|| !are_kin(world, a, b))
}

/// Whether the guild of the character `uid` takes part in the war for the fortress: it has
/// applied, or it holds the fortress or did when the war began [F OpenVSRO, e404152d5].
fn fights(world: &World, uid: u32, fortress: u32) -> bool {
    let Some(guild) = world.guild_of(uid) else {
        return false;
    };
    let held = &world.state::<War>().held;
    holder(world, fortress) == Some(guild)
        || held.contains(&(fortress, guild))
        || applications::of(world, guild).is_some_and(|its| its.fortress == fortress)
}

/// Why no teleporter sends the character `uid` to the point `to`, if it is in a fortress.
fn shut(world: &World, uid: u32, to: &TeleportInfo) -> Option<u16> {
    let fortress = world.refdata().fortress_at(to.region)?;
    if in_suit(&world.player(uid)?.character) {
        return Some(IN_SUIT);
    }
    if !is_on(world) {
        return None;
    }
    if !fights(world, uid, fortress) {
        return Some(NOT_IN_IT);
    }
    let own = defends(world, uid, fortress);
    let [shut, _] = waits(world, fortress);
    if shut.is_some() && !own {
        return Some(SHUT);
    }
    is_full(world, fortress, own).then_some(FULL)
}

/// Whether those who defend the fortress, or the others, have no place left in it. Each side has
/// half of them, and the others have all while nobody holds it [F OpenVSRO, e404152d5].
fn is_full(world: &World, fortress: u32, defenders: bool) -> bool {
    let mut rows = world.refdata().fortresses().iter();
    let row = rows.find(|row| row.id == fortress);
    let places = row.map_or(0, |row| row.places as usize);
    let is_held = status(world, fortress).guild_id != 0;
    let side = those_in(world, fortress);
    let side = side.filter(|uid| defends(world, *uid, fortress) == defenders);
    side.count() >= if is_held { places / 2 } else { places }
}
