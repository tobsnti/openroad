//! Who sees whom. The original takes a leaving character back from the
//! observers of its block and of the neighbouring blocks [V original server];
//! how large a block is is open [U]. This server takes a region for a block,
//! so a character sees the others and the NPCs in its region and the eight
//! around it; in a dungeon, in its region.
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
use packets::region::{is_dungeon, region_id, sector};
use packets::Packet;

use crate::mount::Mount;
use crate::walk::{in_region, Walk};
use crate::world::{Phase, Player, SessionId, World};
use crate::{monster, placed};

/// Brings who sees the character `uid`, and whom it sees, in line with where
/// everyone is: what came into sight is shown, what left it is taken back,
/// both ways. Run when it enters the game and when it crosses into another
/// region.
pub(crate) fn update(world: &mut World, uid: u32) {
    let Some(me) = world.player(uid).cloned() else {
        return;
    };
    let others: Vec<(u32, u16)> = world
        .players()
        .filter(|(other, _)| *other != uid)
        .map(|(other, p)| (other, p.character.position.region))
        .collect();
    for (other, region) in others {
        let near = in_sight(me.character.position.region, region);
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
    let near: BTreeSet<u32> = around(me.character.position.region)
        .flat_map(|region| world.placed_in(region).iter().copied())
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

/// Each monster of `crossed` walked from the region beside its id into another:
/// the clients in the game that now see it are shown it alone ([`alone`]), and
/// those that no longer see it are told it is gone (0x3016), as the vSRO server
/// does for a monster that walks into or out of sight.
pub(crate) fn monsters_crossed(world: &mut World, crossed: Vec<(u32, u16)>) {
    if crossed.is_empty() {
        return;
    }
    let players = in_game(world);
    for (uid, from) in crossed {
        let Some(region) = world.monster(uid).map(|m| m.position.region) else {
            continue;
        };
        world.move_placed(uid, from, region);
        for session in world.observers(uid) {
            let at = players.get(&session);
            if at.is_some_and(|at| !in_sight(*at, region)) {
                world.hide(session, uid);
            }
        }
        let raw = alone(world, uid);
        show_alone(world, &players, uid, region, raw);
    }
}

/// Monster `uid` came up: the clients in the game that see its region are shown
/// it alone ([`alone`]).
pub(crate) fn monster_returned(world: &mut World, uid: u32) {
    let Some(region) = world.monster(uid).map(|m| m.position.region) else {
        return;
    };
    let (players, raw) = (in_game(world), alone(world, uid));
    show_alone(world, &players, uid, region, raw);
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
    show_alone(world, &players, uid, item.position.region, raw);
}

/// The sessions in the game and the region each one's character is in.
fn in_game(world: &World) -> BTreeMap<SessionId, u16> {
    let players = world.players().map(|(_, p)| p);
    let players = players.map(|p| (p.session, p.character.position.region));
    let in_game = |session| matches!(world.phase(session), Some(Phase::Game { .. }));
    players.filter(|(session, _)| in_game(*session)).collect()
}

/// Shows entity `uid`, which is in `region`, alone (`raw`, a single spawn) to
/// those of `players` ([`in_game`]) that see that region.
fn show_alone(
    world: &mut World,
    players: &BTreeMap<SessionId, u16>,
    uid: u32,
    region: u16,
    raw: Bytes,
) {
    for (session, _) in players.iter().filter(|(_, at)| in_sight(**at, region)) {
        let spawn = SingleEntitySpawn { raw: raw.clone() };
        world.show(*session, uid, Packet::SingleEntitySpawn(spawn));
    }
}

/// Placed monster `uid` alone, as a single spawn (0x3015). Its last byte
/// follows its movement, 1 standing and 4 walking, as behind every monster the
/// vSRO server spawned alone (878 of 878 standing, 446 of 446 walking)
/// [V capture, peer vSRO]; what the byte means is [U].
fn alone(world: &World, uid: u32) -> Bytes {
    let m = world.monster(uid).expect("a placed monster");
    let entity = monster::entity(uid, m, &world.refdata().ground);
    let last = if m.walk.is_some() { 4 } else { 1 };
    write_single_spawn(
        &entity,
        &SingleTail::Figure(last),
        &world.refdata().spawn_tables(),
    )
    .expect("a placed monster has its model's record")
    .into()
}

/// The group spawn record of NPC, monster, gate building or item on the
/// ground `uid`.
fn placed_record(world: &World, uid: u32) -> Bytes {
    let entity = if let Some(npc) = world.npc(uid) {
        placed::npc_entity(uid, npc, world.refdata())
    } else if let Some(m) = world.monster(uid) {
        monster::entity(uid, m, &world.refdata().ground)
    } else if let Some(gate) = world.gate(uid) {
        placed::gate_entity(uid, gate)
    } else {
        let item = world.ground_item(uid);
        let item = item.expect("only these four kinds are placed");
        placed::item_entity(uid, item, world.refdata())
    };
    let record = write_group_spawn(&[entity], &world.refdata().spawn_tables());
    record
        .expect("a placed entity has its model's record (World::with, features/loot)")
        .into()
}

/// The regions a character in `region` sees: its own and, in the overworld,
/// the eight around it.
fn around(region: u16) -> impl Iterator<Item = u16> {
    within(region, 1)
}

/// The regions at most `reach` regions from `region`; from a dungeon only
/// itself.
pub(crate) fn within(region: u16, reach: u8) -> impl Iterator<Item = u16> {
    let dungeon = is_dungeon(region);
    let reach = if dungeon { 0 } else { reach };
    let (x, z) = sector(region);
    let rows = z.saturating_sub(reach)..=(z + reach).min(0x7F);
    let columns = x.saturating_sub(reach)..=x.saturating_add(reach);
    let near = rows.flat_map(move |z| columns.clone().map(move |x| region_id(x, z)));
    near.map(move |near| if dungeon { region } else { near })
}

/// Whether a character in region `a` sees one in region `b`: whether that is one
/// of those [`around`] it.
fn in_sight(a: u16, b: u16) -> bool {
    if is_dungeon(a) || is_dungeon(b) {
        return a == b;
    }
    let ((x, z), (to_x, to_z)) = (sector(a), sector(b));
    x.abs_diff(to_x) <= 1 && z.abs_diff(to_z) <= 1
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
/// 100, 5 avatar slots; no level, cape or flags before the inventory size;
/// behind the name 0, 1 and 0; PK flag 0xFF.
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
                tail: [0, 0xFF],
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

    #[test]
    fn who_is_in_sight_is_in_a_region_around() {
        // The corners of the overworld, a region in it, and two dungeons.
        for a in [0x0000, 0x00FF, 0x7F00, 0x7FFF, 0x61A8, 0x8000, 0x8001] {
            for b in 0..=u16::MAX {
                let near = around(a).any(|region| region == b);
                assert_eq!(in_sight(a, b), near, "{a:#06x} sees {b:#06x}");
            }
        }
    }
}
