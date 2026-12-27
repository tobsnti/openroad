//! Who sees whom. The original takes a leaving character back from the
//! observers of its block and of the neighbouring blocks [V original server].
//! In a dungeon this server has the blocks of the original, squares of 320
//! units; on the land it takes a region for a block.
//!
//! The original client asserts on the spawn of an id it knows and on any
//! other frame about an id it does not [V original handler], so the world
//! keeps, per session, the ids its client was shown ([`World::show`]), and
//! takes them back with 0x3016 when the character leaves its sight.
//!
//! What a character rides comes and goes with it: a client that knows the
//! rider knows the mount, and the rider's own client knows it too.

use std::collections::{BTreeMap, BTreeSet};

use bytes::Bytes;
use packets::agent::character_data::{EntityMovement, EntityState};
use packets::agent::entity_spawn::{
    Interaction, PlayerBytes, SingleTail, SpawnKind, SpawnedEntity,
};
use packets::agent::ingame::{
    BODY_STATE_GM_INVINCIBLE, BODY_STATE_GM_INVISIBLE, BODY_STATE_NONE, LIFE_STATE_ALIVE,
    LIFE_STATE_DEAD,
};
use packets::agent::pet::CosKind;
use packets::agent::prelude::SingleEntitySpawn;
use packets::agent::spawn_writer::{write_group_spawn, write_single_spawn};
use packets::region::is_dungeon;
use packets::Packet;
use sro_formats::nvm::REGION_SIZE;

use crate::mount::Mount;
use crate::store::Position;
use crate::walk::{in_region, in_world, Walk};
use crate::world::{Phase, Player, SessionId, World};
use crate::{companion, monster, placed};

/// Brings who sees the character `uid`, and whom it sees, in line with where
/// everyone is: what came into sight is shown, what left it is taken back,
/// both ways. Run when it enters the game and when it crosses into another
/// square.
pub(crate) fn update(world: &mut World, uid: u32) {
    let Some(me) = world.player(uid).cloned() else {
        return;
    };
    let here = square(me.character.position);
    let others: Vec<(u32, Square)> = world
        .players()
        .filter(|(other, _)| *other != uid)
        .map(|(other, p)| (other, square(p.character.position)))
        .collect();
    for (other, there) in others {
        let near = in_sight(here, there);
        if near == world.knows(me.session, other) {
            continue;
        }
        let Some(player) = world.player(other).cloned() else {
            continue;
        };
        if near {
            show(world, me.session, other, &player);
            show(world, player.session, uid, &me);
        } else {
            hide(world, me.session, other);
            hide(world, player.session, uid);
        }
    }
    // NPCs and monsters are only seen, and come and go in groups, as the vSRO
    // server sends them (every NPC and monster record in 0x3019)
    // [V capture, peer vSRO].
    let near: BTreeSet<u32> = within(here, 1)
        .flat_map(|square| world.placed_in(square).iter().copied())
        .collect();
    let gone: Vec<u32> = world
        .shown_placed(me.session)
        .into_iter()
        .filter(|uid| !near.contains(uid))
        .collect();
    world.hide_group(me.session, gone);
    let new: Vec<(u32, Bytes)> = near
        .into_iter()
        .filter(|uid| !world.knows(me.session, *uid))
        .map(|uid| (uid, placed_record(world, uid)))
        .collect();
    world.show_group(me.session, new);
}

/// Shows the character `uid` to `session`, after what it rides: its record
/// names that one.
fn show(world: &mut World, session: SessionId, uid: u32, player: &Player) {
    let mut character = character(world, uid, player);
    if let Some(mount) = world.mount(uid) {
        let spawn = single(world, &under(world, &mut character, mount));
        world.show(session, mount.uid, spawn);
    }
    let spawn = single(world, &character);
    world.show(session, uid, spawn);
}

/// Takes the character `uid` back from `session`, and what it rides.
fn hide(world: &mut World, session: SessionId, uid: u32) {
    world.hide(session, uid);
    if let Some(mount) = world.mount(uid) {
        world.hide(session, mount.uid);
    }
}

/// The character `uid` has a new mount: whoever sees the character is shown that
/// one too, its own client among them.
pub(crate) fn mount_came(world: &mut World, uid: u32) {
    let player = world.player(uid).cloned().expect("who rides is a player");
    let mount = world.mount(uid).expect("it was just given one");
    let mut rider = character(world, uid, &player);
    let spawn = single(world, &under(world, &mut rider, mount));
    for observer in world.observers(uid) {
        world.show(observer, mount.uid, spawn.clone());
    }
}

/// Each monster or companion of `crossed` walked from the square beside its id
/// into another: the clients in the game that now see it are shown it alone
/// ([`alone`]), and those that no longer see it are told it is gone (0x3016), as
/// the vSRO server does for a monster that walks into or out of sight.
pub(crate) fn walkers_crossed(world: &mut World, crossed: Vec<(u32, Square)>) {
    if crossed.is_empty() {
        return;
    }
    let players = in_game(world);
    for (uid, from) in crossed {
        let monster = world.monster(uid).map(|m| m.position);
        let at = monster.or_else(|| world.companion(uid).map(|c| c.position));
        let Some(to) = at.map(square) else {
            continue;
        };
        world.move_placed(uid, from, to);
        for session in world.observers(uid) {
            let at = players.get(&session);
            if at.is_some_and(|at| !in_sight(*at, to)) {
                world.hide(session, uid);
            }
        }
        let raw = alone(world, uid);
        show_alone(world, &players, uid, to, raw);
    }
}

/// Monster `uid` came up: the clients in the game that see its square are shown
/// it alone ([`alone`]).
pub(crate) fn monster_returned(world: &mut World, uid: u32) {
    if let Some(at) = world.monster(uid).map(|m| m.position) {
        came_up(world, uid, at);
    }
}

/// The same for the companion `uid`, which its owner called.
pub(crate) fn companion_came(world: &mut World, uid: u32) {
    if let Some(at) = world.companion(uid).map(|c| c.position) {
        came_up(world, uid, at);
    }
}

fn came_up(world: &mut World, uid: u32, at: Position) {
    let (players, raw) = (in_game(world), alone(world, uid));
    show_alone(world, &players, uid, square(at), raw);
}

/// Item `uid` fell to the ground: the clients in the game that see where it
/// lies are shown it alone. Behind its record is who dropped it, after source 5
/// a monster and after 6 a character [F OpenVSRO, e404152d5]. The vSRO server
/// sent 5 with 2310 of 2311 drops, and 6 with a sword that a player threw away
/// [V capture, peer vSRO].
pub(crate) fn item_dropped(world: &mut World, uid: u32) {
    let Some(&item) = world.ground_item(uid) else {
        return;
    };
    let thrown_away = world.player(item.dropper).is_some();
    let tail = SingleTail::Item {
        source: if thrown_away { 6 } else { 5 },
        dropper: Some(item.dropper),
    };
    let entity = placed::item_entity(uid, &item, world.refdata());
    let raw = write_single_spawn(&entity, &tail, &world.refdata().spawn_tables())
        .expect("a dropped item has its itemdata row")
        .into();
    let players = in_game(world);
    show_alone(world, &players, uid, square(item.position), raw);
}

/// The sessions in the game and the square each one's character is in.
fn in_game(world: &World) -> BTreeMap<SessionId, Square> {
    let players = world.players().map(|(_, p)| p);
    let players = players.map(|p| (p.session, square(p.character.position)));
    let in_game = |session| matches!(world.phase(session), Some(Phase::Game { .. }));
    players.filter(|(session, _)| in_game(*session)).collect()
}

/// Shows entity `uid`, which is in square `at`, alone (`raw`, a single spawn) to
/// those of `players` ([`in_game`]) that see that square.
fn show_alone(
    world: &mut World,
    players: &BTreeMap<SessionId, Square>,
    uid: u32,
    at: Square,
    raw: Bytes,
) {
    for (session, _) in players.iter().filter(|(_, from)| in_sight(**from, at)) {
        let spawn = SingleEntitySpawn { raw: raw.clone() };
        world.show(*session, uid, Packet::SingleEntitySpawn(spawn));
    }
}

/// The monster or companion `uid` alone, as a single spawn (0x3015). Its last
/// byte follows its movement, 1 standing and 4 walking, as behind every monster
/// the vSRO server spawned alone (878 of 878 standing, 446 of 446 walking)
/// [V capture, peer vSRO]; what the byte means is [U].
fn alone(world: &World, uid: u32) -> Bytes {
    let (entity, walks) = if let Some(c) = world.companion(uid) {
        (companion::entity(uid, c, world), c.walk.is_some())
    } else {
        let m = world.monster(uid).expect("a placed monster");
        let entity = monster::entity(uid, m, &world.refdata().ground);
        (entity, m.walk.is_some())
    };
    let last = if walks { 4 } else { 1 };
    write_single_spawn(
        &entity,
        &SingleTail::Figure(last),
        &world.refdata().spawn_tables(),
    )
    .expect("a placed monster has its model's record")
    .into()
}

/// The group spawn record of NPC, monster, companion, gate building or item on
/// the ground `uid`.
fn placed_record(world: &World, uid: u32) -> Bytes {
    let entity = if let Some(npc) = world.npc(uid) {
        placed::npc_entity(uid, npc, world.refdata())
    } else if let Some(m) = world.monster(uid) {
        monster::entity(uid, m, &world.refdata().ground)
    } else if let Some(c) = world.companion(uid) {
        companion::entity(uid, c, world)
    } else if let Some(gate) = world.gate(uid) {
        placed::gate_entity(uid, gate)
    } else {
        let item = world.ground_item(uid);
        let item = item.expect("only these five kinds are placed");
        placed::item_entity(uid, item, world.refdata())
    };
    let record = write_group_spawn(&[entity], &world.refdata().spawn_tables());
    record
        .expect("a placed entity has its model's record (World::with, features/loot)")
        .into()
}

/// A part of the world whose inmates see it and the eight around it: a region of
/// the land, or 320 by 320 units of a dungeon, which is one region however large
/// it is. Its floors do not count [F OpenVSRO, e404152d5]. The squares of the
/// land are in the order of their regions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Square {
    z: u16,
    x: u16,
}

/// The square that `at` is in.
pub(crate) fn square(at: Position) -> Square {
    let side = if is_dungeon(at.region) {
        320.0
    } else {
        REGION_SIZE
    };
    let at = in_world(at);
    Square {
        z: (at.z / side) as u16,
        x: (at.x / side) as u16,
    }
}

/// The squares at most `reach` squares from `square`.
pub(crate) fn within(square: Square, reach: u16) -> impl Iterator<Item = Square> {
    let near = move |at: u16| at.saturating_sub(reach)..=at + reach;
    let rows = near(square.z);
    rows.flat_map(move |z| near(square.x).map(move |x| Square { z, x }))
}

/// The squares with a place at most `reach` units from `at`.
pub(crate) fn around(at: Position, reach: f32) -> impl Iterator<Item = Square> {
    let corner = |by: f32| {
        square(Position {
            x: at.x + by,
            z: at.z + by,
            ..at
        })
    };
    let (low, high) = (corner(-reach), corner(reach));
    let rows = low.z..=high.z;
    rows.flat_map(move |z| (low.x..=high.x).map(move |x| Square { z, x }))
}

/// Whether who is in square `a` sees who is in square `b`.
pub(crate) fn in_sight(a: Square, b: Square) -> bool {
    a.z.abs_diff(b.z) <= 1 && a.x.abs_diff(b.x) <= 1
}

/// The movement block of a character standing, facing `heading`, as the vSRO
/// server sends it [V capture, peer vSRO].
pub(crate) fn standing(heading: u16) -> EntityMovement {
    EntityMovement {
        has_destination: false,
        move_type: 1,
        source: Some(0),
        angle: Some(heading),
        ..Default::default()
    }
}

/// The movement block of a character or a monster on its `walk`. It names the
/// goal, though a wall may be in the way, as for 32 of 3,508 monsters
/// [V capture, peer vSRO].
pub(crate) fn walking(walk: Walk, move_type: u8) -> EntityMovement {
    let (region, to) = in_region(walk.goal);
    EntityMovement {
        has_destination: true,
        move_type,
        dest_region: Some(region),
        dest_x: Some(to.x as i32),
        dest_y: Some(to.y as i32),
        dest_z: Some(to.z as i32),
        ..Default::default()
    }
}

/// The record of a character, with the items it wears as
/// [`crate::store::Character::shown_equipment`] lists them, and with what the
/// modules know of it ([`crate::registrar::Registrar::look`]). The interact
/// mode is its occupation [F OpenVSRO, 3fd41c714]. What the server holds no
/// state for yet is empty (mask) or carries what the vSRO server sends for an
/// ordinary player (0x3015 player records) [V capture, peer vSRO]: Hwan speed
/// 100, 5 avatar slots; no level or flags before the inventory size; behind the
/// name 0, 1 and 0; PK flag 0xFF.
fn character(world: &World, uid: u32, p: &Player) -> SpawnedEntity {
    let c = &p.character;
    let movement = match p.walk {
        Some(walk) => walking(walk, 1),
        None => standing(c.position.heading),
    };
    let mut entity = SpawnedEntity {
        ref_id: c.ref_id,
        unique_id: uid,
        position: world.refdata().ground.place(p.walk, c.position).into(),
        name: Some(c.name.clone()),
        guild: None,
        movement: Some(movement),
        state: Some(EntityState {
            life_state: if p.dead {
                LIFE_STATE_DEAD
            } else {
                LIFE_STATE_ALIVE
            },
            unk: 0,
            motion_state: 0,
            body_state: world.body_state(uid),
            walk_speed: p.walk_speed,
            run_speed: p.run_speed,
            hwan_speed: 100.0,
            buffs: Vec::new(),
        }),
        spawn_rarity: None,
        talk_options: Vec::new(),
        interaction: None,
        kind: SpawnKind::Player {
            equipment: c.shown_equipment(),
            avatar: c.shown_avatar(),
            riding: u8::from(world.rides(uid)),
            riding_uid: world.mount(uid).map(|mount| mount.uid),
            mask: None,
            interact_mode: world.occupation(uid),
            stall: None,
            guild_after_name: 0,
            guild_tail: [0; 14],
            bytes: PlayerBytes {
                scale: c.scale,
                berserk_level: 0,
                pvp_cape: 0,
                name_flags: 0,
                inventory_size: c.inventory_size,
                between_lists: 5,
                after_name: [0, 1, 0],
                fighting: 0,
                around_mode: [0, 0],
                outfit_seconds: 0,
                tail: 0xFF,
            },
        },
    };
    world.complete_look(uid, &mut entity);
    entity
}

/// The record of the `mount` under a character, out of the `rider`'s own: it is
/// where that one is and has its way and gait, while the rider stands
/// [F OpenVSRO, 3fd41c714]. With an invincible or invisible game master on it, it
/// is so too [F OpenVSRO, e404152d5]. The rest is as in the record of the captured horse:
/// alive, Hwan speed 100, no interaction [V capture, peer vSRO].
fn under(world: &World, rider: &mut SpawnedEntity, mount: Mount) -> SpawnedEntity {
    let model = world.refdata().mount(mount.ref_id);
    let model = model.expect("what is ridden has a mount's model");
    let state = rider.state.as_mut().expect("a character has a state");
    let body_state = match state.body_state {
        own @ (BODY_STATE_GM_INVINCIBLE | BODY_STATE_GM_INVISIBLE) => own,
        _ => BODY_STATE_NONE,
    };
    let movement = rider.movement.as_mut().expect("a character has a way");
    let stands = EntityMovement {
        move_type: movement.move_type,
        ..standing(rider.position.heading)
    };
    SpawnedEntity {
        ref_id: mount.ref_id,
        unique_id: mount.uid,
        position: rider.position,
        name: None,
        guild: None,
        movement: Some(std::mem::replace(movement, stands)),
        state: Some(EntityState {
            life_state: LIFE_STATE_ALIVE,
            motion_state: std::mem::take(&mut state.motion_state),
            body_state,
            walk_speed: model.walk_speed,
            run_speed: model.run_speed,
            buffs: Vec::new(),
            ..*state
        }),
        spawn_rarity: None,
        talk_options: Vec::new(),
        interaction: Some(Interaction::default()),
        kind: SpawnKind::Cos {
            kind: CosKind::Vehicle,
            pet_name: None,
            owner_name: None,
            owner_bytes: None,
            owner_uid: None,
        },
    }
}

/// The single spawn (0x3015) of a character or a mount: the last byte is 1, as
/// the vSRO server sent it for both [V capture, peer vSRO].
fn single(world: &World, entity: &SpawnedEntity) -> Packet {
    let tables = world.refdata().spawn_tables();
    let raw = write_single_spawn(entity, &SingleTail::Figure(1), &tables);
    let raw = raw.expect("a player's model (join) or a mount's, and a stall where it has one");
    Packet::SingleEntitySpawn(SingleEntitySpawn { raw: raw.into() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(region: u16, x: f32, z: f32) -> Square {
        square(Position {
            region,
            x,
            y: 0.0,
            z,
            heading: 0,
        })
    }

    /// On the land, who is in one of the regions around is in sight, wherever in
    /// it; but the rows of regions do not go on at the other end of the world.
    #[test]
    fn on_the_land_the_regions_around_are_in_sight() {
        for (a, b, seen) in [
            (0x61A8, 0x62A9, true),
            (0x61A8, 0x61AA, false),
            (0x0000, 0x0101, true),
            (0x00FF, 0x0100, false),
            (0x7FFF, 0x7EFE, true),
        ] {
            let (from, to) = (at(a, 0.0, 0.0), at(b, 1919.0, 1919.0));
            assert_eq!(in_sight(from, to), seen, "{a:#06x} sees {b:#06x}");
            assert_eq!(within(from, 1).any(|near| near == to), seen);
        }
    }

    /// In a dungeon it is who is in one of the squares around, and nobody in
    /// another dungeon or on the land.
    #[test]
    fn in_a_dungeon_the_squares_around_are_in_sight() {
        let from = at(0x8001, 10.0, 10.0);
        for (to, seen) in [
            (at(0x8001, 639.0, -319.0), true),
            (at(0x8001, 641.0, 10.0), false),
            (at(0x8001, 10.0, -321.0), false),
            (at(0x8002, 10.0, 10.0), false),
            (at(0x0001, 10.0, 10.0), false),
        ] {
            assert_eq!(in_sight(from, to), seen, "{from:?} sees {to:?}");
            assert_eq!(within(from, 1).any(|near| near == to), seen);
        }
    }

    /// A search goes over the border of its square as far as it reaches.
    #[test]
    fn a_search_goes_through_the_squares_in_its_reach() {
        let here = Position {
            region: 0x8001,
            x: 10.0,
            y: 0.0,
            z: 100.0,
            heading: 0,
        };
        for (reach, squares) in [(5.0, 1), (15.0, 2), (105.0, 4), (400.0, 12)] {
            assert_eq!(around(here, reach).count(), squares, "{reach}");
        }
    }
}
