//! The fight of two teams, from the moment their copy of a world opens until it closes.
//!
//! Idea: those of different teams are foes as long as they fight. Before that and after it
//! everybody is safe from everybody. Who falls comes back where its team came in.

use std::collections::BTreeMap;
use std::f32::consts::TAU;
use std::ops::Range;

use packets::agent::barena::ArenaSide;
use packets::agent::entity_spawn::{SpawnKind, SpawnedEntity};
use packets::agent::ingame::CharacterDied;
use packets::Packet;

use crate::features::combat::api::{rise_at, spare};
use crate::features::party::api as party;
use crate::features::travel::api as travel;
use crate::layer::Layer;
use crate::registrar::Registrar;
use crate::store::{Character, Position};
use crate::tick::Stage;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Matches>();
    r.timer(Stage::Timers, tick);
    r.foes(CharacterDied::FREE_BATTLE, foes);
    r.matches(in_match, raises);
    r.on_enter(comes_in);
    r.on_leave(leaves);
    r.on_close(|world, layer| {
        world.state_mut::<Matches>().0.remove(&layer);
    });
    r.look(look);
    r.record(
        |record| Some(&mut record.extras.as_mut()?.team),
        |world, c| ArenaSide::byte(side_of(world, c)),
    );
}

/// The matches by their layers, until these close.
#[derive(Default)]
struct Matches(BTreeMap<Layer, Match>);

struct Match {
    rules: Rules,
    /// Who is in it, by the ids in the store. Who logs out is not any more.
    members: BTreeMap<u32, ArenaSide>,
    /// The step at which who fell comes back, by the ids in the store.
    rising: BTreeMap<u32, u64>,
}

/// What a game says of its match. All times are steps.
pub(crate) struct Rules {
    /// Where the teams come in, that of [`ArenaSide::A`] first, and how far from there at most.
    pub(crate) gates: [(Position, f32); 2],
    /// When they fight.
    pub(crate) fights: Range<u64>,
    /// How long who comes in is safe.
    pub(crate) safe: u64,
    /// How long it takes who fell to come back, and when that may be at the latest.
    pub(crate) back: u64,
    pub(crate) last_back: u64,
    /// What who fell is told as it asks for that.
    pub(crate) comes_back: Packet,
}

/// A match between the `members`, by their ids in the store, in a copy of its own of the world
/// `of`. They come in with [`gather`]. `None` if no copy can open.
pub(crate) fn open(
    world: &mut World,
    of: u16,
    members: BTreeMap<u32, ArenaSide>,
    rules: Rules,
) -> Option<Layer> {
    /// How long the copy is there at most, and how long with nobody in it, in milliseconds.
    const LASTS: u32 = 3_600_000;
    const LASTS_EMPTY: u32 = 120_000;
    let layer = travel::open(world, of, LASTS, LASTS_EMPTY)?;
    let its = Match {
        rules,
        members,
        rising: BTreeMap::new(),
    };
    world.state_mut::<Matches>().0.insert(layer, its);
    Some(layer)
}

/// The members come into the match in `layer`. They leave their parties for that, unless these
/// are the teams.
pub(crate) fn gather(world: &mut World, layer: Layer, parties: bool) {
    for (id, side) in members(world, layer) {
        let Some((uid, _)) = world.player_of(id) else {
            continue;
        };
        if !parties {
            party::leave(world, uid);
        }
        let gate = gate(world, layer, side);
        travel::start_teleport(world, uid, gate);
    }
}

/// The match in `layer` is over, and its copy of the world closes. Who fell and did not come
/// back stands up where it goes from there.
pub(crate) fn close(world: &mut World, layer: Layer) {
    for uid in world.characters_in(layer) {
        if world.player(uid).is_some_and(|player| player.dead) {
            leave(world, uid);
        }
    }
    travel::close(world, layer);
}

/// The character `uid` goes where it goes from its match. If it fell it stands up there.
pub(crate) fn leave(world: &mut World, uid: u32) {
    let player = world.player(uid).expect("it is in a match");
    let (dead, to) = (player.dead, player.character.lasting_place());
    if dead {
        rise_at(world, uid, to);
    } else {
        travel::start_teleport(world, uid, to);
    }
}

/// Whether they fight now in the match in `layer`.
pub(crate) fn runs(world: &World, layer: Layer) -> bool {
    let its = world.state::<Matches>().0.get(&layer);
    its.is_some_and(|its| its.rules.fights.contains(&world.steps()))
}

/// Who is in the match in `layer`, by the ids in the store.
pub(crate) fn members(world: &World, layer: Layer) -> Vec<(u32, ArenaSide)> {
    let its = world.state::<Matches>().0.get(&layer);
    let members = its.into_iter().flat_map(|its| &its.members);
    members.map(|(id, side)| (*id, *side)).collect()
}

/// The match that the character `uid` is in and there, and its team.
pub(crate) fn side(world: &World, uid: u32) -> Option<(Layer, ArenaSide)> {
    let c = &world.player(uid)?.character;
    Some((c.position.layer, side_of(world, c)?))
}

fn side_of(world: &World, c: &Character) -> Option<ArenaSide> {
    let its = world.state::<Matches>().0.get(&c.position.layer)?;
    its.members.get(&c.id).copied()
}

/// The unique id of the character with the `id` in the store, if it is in `layer`.
pub(crate) fn inside(world: &World, layer: Layer, id: u32) -> Option<u32> {
    let (uid, player) = world.player_of(id)?;
    (player.character.position.layer == layer).then_some(uid)
}

/// The members of the match in `layer` are told `packet`.
pub(crate) fn tell(world: &mut World, layer: Layer, packet: Packet) {
    let members = members(world, layer).into_iter();
    let sessions = members.filter_map(|(id, _)| Some(world.player_of(id)?.1.session));
    let sessions: Vec<_> = sessions.collect();
    world.broadcast(&sessions, packet);
}

/// Somewhere on the ground, `radius` units from `at` at most and with no wall in between.
pub(crate) fn near(world: &mut World, at: Position, radius: f32) -> Position {
    let chance = world.chance();
    let (angle, away) = (chance.f32() * TAU, chance.f32() * radius);
    let ground = &world.refdata().ground;
    let (Ok(there) | Err(there)) = ground.beside(ground.nearest(at), angle, away);
    there
}

/// Somewhere at the gate where the team `side` comes into `layer`.
fn gate(world: &mut World, layer: Layer, side: ArenaSide) -> Position {
    let its = &world.state::<Matches>().0[&layer];
    let (at, radius) = its.rules.gates[side as usize];
    near(world, at.in_layer(layer), radius)
}

/// Whoever comes into a match is safe for a moment, as after a death.
fn comes_in(world: &mut World, uid: u32) {
    if let Some((layer, _)) = side(world, uid) {
        let safe = world.state::<Matches>().0[&layer].rules.safe;
        spare(world, uid, safe);
    }
}

/// Who logs out is in no team any more, but who only goes to another place is.
fn leaves(world: &mut World, uid: u32) {
    if world.session_of(uid).is_some() {
        return;
    }
    let player = world.player(uid).expect("who leaves is a player");
    let id = player.character.id;
    for its in world.state_mut::<Matches>().0.values_mut() {
        its.members.remove(&id);
    }
}

/// In a match those of different teams are foes, as long as they fight. Nobody there is a foe
/// or a friend of who is not ([`Registrar::foes`]).
fn foes(world: &World, a: u32, b: u32) -> Option<bool> {
    let matches = &world.state::<Matches>().0;
    let [a, b] = [a, b].map(|uid| world.player(uid).map(|player| &player.character));
    let (a, b) = a.zip(b)?;
    let [here, there] = [a, b].map(|c| c.position.layer);
    if !matches.contains_key(&here) && !matches.contains_key(&there) {
        return None;
    }
    Some(here == there && side_of(world, a) != side_of(world, b) && runs(world, here))
}

/// Whether the match goes on that the character or the monster `uid` is in
/// ([`Registrar::matches`]).
fn in_match(world: &World, uid: u32) -> Option<bool> {
    let monster = world.monster(uid).map(|monster| monster.position);
    let at = monster.or_else(|| Some(world.player(uid)?.character.position))?;
    let matches = &world.state::<Matches>().0;
    matches
        .contains_key(&at.layer)
        .then(|| runs(world, at.layer))
}

/// Who fell in a match comes back a while after it asks for that ([`Registrar::matches`]). Near
/// the end it has to wait for that.
fn raises(world: &mut World, uid: u32) -> bool {
    let now = world.steps();
    let fell = world.player(uid).filter(|player| player.dead);
    let Some(c) = fell.map(|player| &player.character) else {
        return false;
    };
    let (id, layer, side) = (c.id, c.position.layer, side_of(world, c));
    let Some(its) = world.state_mut::<Matches>().0.get_mut(&layer) else {
        return false;
    };
    let back = now + its.rules.back;
    if side.is_some() && !its.rising.contains_key(&id) && back <= its.rules.last_back {
        its.rising.insert(id, back);
        let comes_back = its.rules.comes_back.clone();
        if let Some(session) = world.session_of(uid) {
            world.send(session, comes_back);
        }
    }
    true
}

fn tick(world: &mut World) {
    let now = world.steps();
    let mut up = vec![];
    for (layer, its) in &mut world.state_mut::<Matches>().0 {
        its.rising.retain(|id, at| {
            let waits = *at > now;
            if !waits {
                up.push((*layer, *id));
            }
            waits
        });
    }
    for (layer, id) in up {
        come_back(world, layer, id);
    }
}

/// The member with the `id` in the store comes back at its gate in `layer`, unless somebody
/// raised it already.
fn come_back(world: &mut World, layer: Layer, id: u32) -> Option<()> {
    let uid = inside(world, layer, id)?;
    let player = world.player(uid)?;
    if player.dead {
        let side = side_of(world, &player.character)?;
        let gate = gate(world, layer, side);
        rise_at(world, uid, gate);
    }
    Some(())
}

fn look(world: &World, uid: u32, shown: &mut SpawnedEntity) {
    let player = world.player(uid);
    if let (SpawnKind::Player { bytes, .. }, Some(player)) = (&mut shown.kind, player) {
        bytes.team = ArenaSide::byte(side_of(world, &player.character));
    }
}
