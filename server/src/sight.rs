//! Who sees whom. The world is cut into squares of 320 units, and one sees the
//! square one is in and the eight around it, as in the original [V original
//! server; F OpenVSRO, e404152d5]: of 3,953 monsters that the vSRO server showed,
//! 3,938 were in these [V capture, peer vSRO].
//!
//! The original client asserts on the spawn of an id it knows and on any
//! other frame about an id it does not [V original handler], so the world
//! keeps, per session, the ids its client was shown ([`World::show`]), and
//! takes them back with 0x3016 when the character leaves its sight.
//!
//! What a character rides comes and goes with it: a client that knows the
//! rider knows the mount, and the rider's own client knows it too.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use bytes::Bytes;
use packets::agent::barena::ArenaSide;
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
use packets::Packet;
use sro_formats::nvm::REGION_SIZE;

use crate::boosts::Value;
use crate::layer::Layer;
use crate::mount::Mount;
use crate::store::Position;
use crate::walk::{in_region, in_world, Walk};
use crate::world::{Player, SessionId, World};
use crate::{companion, monster, placed, skill_object};

/// Brings who sees each of the characters `moved`, and whom it sees, in line with
/// where everyone is: what came into sight is shown, what left it is taken back,
/// both ways. Run when they enter the game and when they cross into another
/// square.
pub(crate) fn update(world: &mut World, moved: &[u32]) {
    if moved.is_empty() {
        return;
    }
    let players = in_game(world);
    // Whoever sees a character gets the same bytes, put together once: where hundreds
    // stand on one square, each who arrives is shown to all of them.
    let mut spawns = BTreeMap::new();
    for &uid in moved {
        let Some(me) = world.player(uid) else {
            continue;
        };
        let (session, here) = (me.session, square(me.character.position));
        let known = world.known(session);
        for (&theirs, &(other, there)) in &players {
            let near = in_sight(here, there);
            if other == uid || near == known.binary_search(&other).is_ok() {
                continue;
            }
            if near {
                for (seer, seen) in [(session, other), (theirs, uid)] {
                    let spawns = spawns.entry(seen);
                    for (uid, spawn) in spawns.or_insert_with(|| spawns_of(world, seen)) {
                        world.show(seer, *uid, spawn.clone());
                    }
                }
            } else {
                hide(world, session, other);
                hide(world, theirs, uid);
            }
        }
        if update_placed(world, session, here) {
            world.npcs_shown(uid);
        }
    }
}

/// The same for NPCs and monsters, which are only seen, by the character of
/// `session` in the square `here`. They come and go in groups, as the vSRO server
/// sends them (every NPC and monster record in 0x3019) [V capture, peer vSRO].
/// Whether an NPC came.
fn update_placed(world: &mut World, session: SessionId, here: Square) -> bool {
    let near: BTreeSet<u32> = seen_from(here)
        .flat_map(|square| world.placed_in(square).iter().copied())
        .collect();
    let gone: Vec<u32> = world
        .shown_placed(session)
        .into_iter()
        .filter(|uid| !near.contains(uid))
        .collect();
    world.hide_group(session, gone);
    let new: Vec<(u32, Bytes)> = near
        .into_iter()
        .filter(|uid| !world.knows(session, *uid))
        .map(|uid| (uid, placed_record(world, uid)))
        .collect();
    let npcs = new.iter().any(|(uid, _)| world.npc(*uid).is_some());
    world.show_group(session, new);
    npcs
}

/// What shows the character `uid`: the spawn of what it rides, which its own
/// record names, and then its own.
fn spawns_of(world: &World, uid: u32) -> Vec<(u32, Packet)> {
    let player = world.player(uid).expect("who is shown is a player");
    let mut character = character(world, uid, player);
    let mount = world.mount(uid);
    let mount = mount.map(|m| (m.uid, single(world, &under(world, &mut character, m))));
    let own = (uid, single(world, &character));
    mount.into_iter().chain([own]).collect()
}

/// Takes the character `uid` back from `session`, and what it rides.
fn hide(world: &mut World, session: SessionId, uid: u32) {
    world.hide(session, uid);
    if let Some(mount) = world.mount(uid) {
        world.hide(session, mount.uid);
    }
}

/// The character `uid` is in the saddle: whoever sees the character is shown its mount
/// too, its own client among them, and nobody else sees that one any longer.
pub(crate) fn mount_came(world: &mut World, uid: u32) {
    let player = world.player(uid).expect("who rides is a player");
    let mount = world.mount(uid).expect("it was just given one");
    let mut rider = character(world, uid, player);
    let spawn = single(world, &under(world, &mut rider, mount));
    let observers = world.observers(uid);
    for observer in world.observers(mount.uid) {
        if !observers.contains(&observer) {
            world.hide(observer, mount.uid);
        }
    }
    for observer in observers {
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
            if at.is_some_and(|(_, at)| !in_sight(*at, to)) {
                world.hide(session, uid);
            }
        }
        let raw = alone(world, uid);
        show_alone(world, &players, uid, to, raw);
    }
}

/// The character on foot, the monster or the companion `uid`, which stands, is at `place` at
/// once, and who sees it comes in line with that. It tells nobody where that is.
pub(crate) fn put(world: &mut World, uid: u32, place: Position) {
    if let Some(monster) = world.monster_mut(uid) {
        let from = square(monster.position);
        monster.position = place;
        walkers_crossed(world, vec![(uid, from)]);
    } else if let Some(companion) = world.companion_mut(uid) {
        let from = square(companion.position);
        companion.position = place;
        walkers_crossed(world, vec![(uid, from)]);
    } else if let Some(player) = world.player_mut(uid) {
        player.character.position = place;
        update(world, &[uid]);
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

pub(crate) fn came_up(world: &mut World, uid: u32, at: Position) {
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
    let entity = placed::item_entity(uid, &item, world);
    let raw = write_single_spawn(&entity, &tail, &world.refdata().spawn_tables())
        .expect("a dropped item has its itemdata row")
        .into();
    let players = in_game(world);
    show_alone(world, &players, uid, square(item.position), raw);
}

/// The sessions in the game, the character of each and the square that is in.
fn in_game(world: &World) -> BTreeMap<SessionId, (u32, Square)> {
    let place = |(uid, p): (u32, &Player)| (p.session, (uid, square(p.character.position)));
    world.players().map(place).collect()
}

/// Shows entity `uid`, which is in square `at`, alone (`raw`, a single spawn) to
/// those of `players` ([`in_game`]) that see that square.
fn show_alone(
    world: &mut World,
    players: &BTreeMap<SessionId, (u32, Square)>,
    uid: u32,
    at: Square,
    raw: Bytes,
) {
    let see = players.iter().filter(|(_, (_, from))| in_sight(*from, at));
    for (session, _) in see {
        let spawn = SingleEntitySpawn { raw: raw.clone() };
        world.show(*session, uid, Packet::SingleEntitySpawn(spawn));
    }
}

/// The monster, the companion, the gate or what a skill left on the ground `uid` alone, as
/// a single spawn (0x3015). Its last byte follows its movement, 1 standing and 4 walking, as
/// behind every monster
/// the vSRO server spawned alone (878 of 878 standing, 446 of 446 walking)
/// [V capture, peer vSRO]; what the byte means is [U].
fn alone(world: &World, uid: u32) -> Bytes {
    let (entity, walks) = if let Some(c) = world.companion(uid) {
        (companion::entity(uid, c, world), c.walk.is_some())
    } else if let Some(object) = world.skill_object(uid) {
        (skill_object::entity(uid, object), false)
    } else if let Some(gate) = world.gate(uid) {
        (placed::gate_entity(uid, gate), false)
    } else {
        let m = world.monster(uid).expect("a placed monster");
        let entity = monster::entity(uid, m, world);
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

/// The group spawn record of NPC, monster, companion, gate building, item or what a
/// skill left on the ground `uid`.
fn placed_record(world: &World, uid: u32) -> Bytes {
    let entity = if let Some(npc) = world.npc(uid) {
        placed::npc_entity(uid, npc, world.refdata())
    } else if let Some(m) = world.monster(uid) {
        monster::entity(uid, m, world)
    } else if let Some(c) = world.companion(uid) {
        companion::entity(uid, c, world)
    } else if let Some(gate) = world.gate(uid) {
        placed::gate_entity(uid, gate)
    } else if let Some(object) = world.skill_object(uid) {
        skill_object::entity(uid, object)
    } else {
        let item = world.ground_item(uid);
        let item = item.expect("only these six kinds are placed");
        placed::item_entity(uid, item, world)
    };
    let record = write_group_spawn(&[entity], &world.refdata().spawn_tables());
    record
        .expect("a placed entity has its model's record (World::with, features/loot)")
        .into()
}

/// How many squares one sees in every direction besides the one that one is in.
const RING: u16 = 1;

/// The side of a [`Square`].
const SIDE: f32 = 320.0;

/// A square of the land or of a dungeon in one layer. The floors of a dungeon do not
/// count [F OpenVSRO, e404152d5]. In their order those of a region follow each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Square {
    pub(crate) region: Region,
    z: u16,
    x: u16,
}

/// The layer, the row and the column of a region, or of a part of a dungeon as large
/// as one.
pub(crate) type Region = (Layer, u16, u16);

impl Square {
    /// The one in row `z` and column `x` of its layer.
    fn new((layer, z, x): (Layer, u16, u16)) -> Square {
        const IN_A_ROW: u16 = (REGION_SIZE / SIDE) as u16;
        let region = (layer, z / IN_A_ROW, x / IN_A_ROW);
        Square { region, z, x }
    }

    pub(crate) fn layer(self) -> Layer {
        self.region.0
    }
}

/// The squares of `region`, from the first to the last.
pub(crate) fn squares(region: Region) -> RangeInclusive<Square> {
    let [first, last] = [0, u16::MAX].map(|at| Square {
        region,
        z: at,
        x: at,
    });
    first..=last
}

/// The square that `at` is in.
pub(crate) fn square(at: Position) -> Square {
    let there = in_world(at);
    Square::new((at.layer, (there.z / SIDE) as u16, (there.x / SIDE) as u16))
}

/// The rows and columns at most `reach` from these, in the same layer.
pub(crate) fn within(
    (layer, z, x): (Layer, u16, u16),
    reach: u16,
) -> impl Iterator<Item = (Layer, u16, u16)> {
    let near = move |at: u16| at.saturating_sub(reach)..=at + reach;
    near(z).flat_map(move |z| near(x).map(move |x| (layer, z, x)))
}

/// The squares that who is in `square` sees.
fn seen_from(square: Square) -> impl Iterator<Item = Square> {
    within((square.layer(), square.z, square.x), RING).map(Square::new)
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
    rows.flat_map(move |z| (low.x..=high.x).map(move |x| Square::new((at.layer, z, x))))
}

/// Whether who is in square `a` sees who is in square `b`.
pub(crate) fn in_sight(a: Square, b: Square) -> bool {
    a.layer() == b.layer() && a.z.abs_diff(b.z) <= RING && a.x.abs_diff(b.x) <= RING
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

/// What the others read over the head of the character `uid`, which is in the game: its
/// alias in the suit of a job.
pub(crate) fn shown_name(world: &World, uid: u32) -> String {
    let player = world.player(uid);
    let player = player.expect("a character in the game has a player");
    character(world, uid, player).name.unwrap_or_default()
}

/// The record of a character, with the items it wears as
/// [`crate::store::Character::shown_equipment`] lists them, and with what the
/// modules know of it ([`crate::registrar::Registrar::look`]). The interact
/// mode is its occupation [F OpenVSRO, 3fd41c714]. What the server holds no
/// state for yet is empty (mask) or carries what the vSRO server sends for an
/// ordinary player (0x3015 player records) [V capture, peer vSRO]: Hwan speed
/// 100, 5 avatar slots; no level or flags before the inventory size; behind the
/// name 0, 1 and 0; PK flag 0xFF.
pub(crate) fn character(world: &World, uid: u32, p: &Player) -> SpawnedEntity {
    let c = &p.character;
    let movement = match p.walk {
        // No capture has the record of one that goes in a direction.
        Some(walk) if walk.onward => EntityMovement {
            source: Some(1),
            ..standing(c.position.heading)
        },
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
                job: 0,
                job_level: 1,
                mark: 0,
                fighting: 0,
                before_mode: 0,
                trade_stage: 0,
                outfit_seconds: 0,
                team: ArenaSide::byte(None),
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
/// alive, Hwan speed 100, no interaction [V capture, peer vSRO]. A transport's says whose
/// it is, a horse's does not.
fn under(world: &World, rider: &mut SpawnedEntity, mount: Mount) -> SpawnedEntity {
    let model = world.refdata().mount(mount.ref_id);
    let model = model.expect("what is ridden has a mount's model");
    let boosts = world.boosts(mount.uid);
    let kind = match world.refdata().companion(mount.ref_id) {
        Some((kind, _)) => companion::owned(world, kind, rider.unique_id, Some(rider)),
        None => SpawnKind::Cos {
            kind: CosKind::Vehicle,
            pet_name: None,
            owner_name: None,
            owner_bytes: None,
            owner_uid: None,
        },
    };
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
            walk_speed: boosts.on(Value::Speed, model.walk_speed),
            run_speed: boosts.on(Value::Speed, model.run_speed),
            buffs: Vec::new(),
            ..*state
        }),
        spawn_rarity: None,
        talk_options: Vec::new(),
        interaction: Some(Interaction::default()),
        kind,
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
        square(Position::at(region, x, 0.0, z))
    }

    /// Who is in one of the squares around is in sight, wherever in it, on the land
    /// also over the border of a region. From a dungeon one sees neither another
    /// one nor the land.
    #[test]
    fn the_squares_around_are_in_sight() {
        for (a, b, seen) in [
            (at(0x61A8, 10.0, 10.0), at(0x61A8, 639.0, 639.0), true),
            (at(0x61A8, 10.0, 10.0), at(0x61A8, 641.0, 10.0), false),
            (at(0x61A8, 10.0, 10.0), at(0x60A7, 1601.0, 1601.0), true),
            (at(0x61A8, 10.0, 10.0), at(0x61A7, 1599.0, 10.0), false),
            (at(0x0000, 10.0, 10.0), at(0x0000, 639.0, 10.0), true),
            (at(0x8001, 10.0, 10.0), at(0x8001, 639.0, -319.0), true),
            (at(0x8001, 10.0, 10.0), at(0x8001, 10.0, -321.0), false),
            (at(0x8001, 10.0, 10.0), at(0x8002, 10.0, 10.0), false),
            (at(0x8001, 10.0, 10.0), at(0x0001, 10.0, 10.0), false),
        ] {
            assert_eq!(in_sight(a, b), seen, "{a:?} sees {b:?}");
            assert_eq!(seen_from(a).any(|near| near == b), seen);
        }
    }

    /// Nobody sees out of a layer, or finds anything there, however near it is.
    #[test]
    fn a_layer_has_squares_of_its_own() {
        let here = Position::at(0x61A8, 10.0, 0.0, 10.0);
        let copies = [1, 2].map(|copy| here.in_layer(Layer::copy(63, copy)));
        for (a, b) in [(here, copies[0]), (copies[0], copies[1])] {
            assert!(!in_sight(square(a), square(b)));
            assert!(seen_from(square(a)).all(|near| near.layer() == a.layer));
            assert!(around(a, 400.0).all(|near| near.layer() == a.layer));
        }
        assert!(in_sight(square(copies[0]), square(copies[0])));
    }

    /// A search goes over the border of its square as far as it reaches.
    #[test]
    fn a_search_goes_through_the_squares_in_its_reach() {
        let here = Position::at(0x8001, 10.0, 0.0, 100.0);
        for (reach, squares) in [(5.0, 1), (15.0, 2), (105.0, 4), (400.0, 12)] {
            assert_eq!(around(here, reach).count(), squares, "{reach}");
        }
    }
}
