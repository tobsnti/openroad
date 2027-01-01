//! Click-to-talk: walk into range of a clicked NPC, then open its dialog.
//!
//! Idea: per vanilla, a single click on an NPC both selects it and starts the
//! talk approach. The way there is ordered like a click on the ground, since the
//! server looks where the character stands before it lets it talk. [`PendingTalk`]
//! steers the player until within [`TALK_GAP_STOP`] of the NPC, or to where the
//! way there ends if that is within [`TALK_REACH`], then
//! the close→select→talk packet sequence goes out (0x704B/0x7045/0x7046,
//! capture-informed) and a [`TalkStarted`] message hands over to the dialog
//! HUD (which opens immediately; the 0xB046 ack is logging-only). A manual
//! ground click, selecting something else, or Esc cancels the approach.
//!
//! A click on a player with a stall is the same approach with another end: from
//! [`STALL_REACH`] away, or from where the way there ends, it asks to enter
//! (0x70B3), and the stall window opens with the answer (`hud/stall/net.rs`).

use bevy::ecs::system::SystemParam;
use bevy::picking::mesh_picking::ray_cast::RayCastBackfaces;
use bevy::prelude::*;

use packets::agent::prelude::{
    CloseTalkRequest, SelectEntityRequest, StallTalkRequest, TalkRequest,
};

use crate::net::out::NetOut;
use crate::plugins::cursor::interactions::entity_select::{HitProxyVolume, SelectedEntity};
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::entities::{
    CharacterRef, GateVolumeNeeded, NetworkId, NpcTalkOptions, RemoteEntity,
};
use crate::plugins::net::stall::StallOwner;
use crate::plugins::player::{Player, PlayerCommands, PlayerMoveOrder};
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// Stop the approach this far (render units) from the NPC. Melee attacks stop
/// at 16; NPCs allow a little more standoff.
const TALK_GAP_STOP: f32 = 24.0;
/// Hysteresis so a marginally-out-of-range NPC doesn't retrigger walks.
const TALK_GAP_SLACK: f32 = 4.0;
/// From how far the server lets it deal with an NPC [F OpenVSRO, e404152d5]. A
/// gate building may be 20 farther away.
pub const TALK_REACH: f32 = 300.0;
/// How far from a stall's owner the original's client stops, and from how far
/// the server lets a visitor in [F OpenVSRO, 3fd41c714].
const STALL_GAP_STOP: f32 = 80.0;
const STALL_REACH: f32 = 100.0;

/// A dialog interaction kind. NOTE: playtests showed the spawn-record
/// option-bit list is NOT a reliable source for these (city guards advertise
/// trade-ish bits) — the dialog derives its options from the shop/teleport/
/// speech tables instead and only logs the raw bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TalkOption {
    /// Plain talk/gossip page.
    Talk,
    /// Open the NPC's store (buy/sell).
    Store,
    /// Open the storage (bank) — not implemented yet.
    Storage,
    /// Open the teleport destination list.
    Teleport,
    /// Open the goods that the NPC sells for the players.
    Consignment,
    /// Open the window in which a smith gives costumes magic options.
    MagicOption,
}

/// The world that all characters share. A dungeon, a fight and the like have one of their own.
const SHARED_WORLD: u32 = 0x0001_0001;

/// The NPCs with nothing to say, like a flagpole or a key in a fight of two teams: those that have
/// no options, in a world of its own. No window opens for them, and what a click on one does is up
/// to the server [F OpenVSRO, e404152d5: `CIF_NPCTalk::FinishMenu`].
#[derive(SystemParam)]
pub struct MuteNpcs<'w, 's> {
    player: Query<'w, 's, &'static CharacterInfo, With<Player>>,
    options: Query<'w, 's, &'static NpcTalkOptions>,
}

impl MuteNpcs<'_, '_> {
    pub fn contains(&self, npc: Entity) -> bool {
        let has_none = |options: &NpcTalkOptions| options.0.is_empty();
        let info = self.player.single().ok();
        let extras = info.and_then(|info| info.extras.as_ref());
        self.options.get(npc).is_ok_and(has_none)
            && extras.is_some_and(|extras| extras.world != SHARED_WORLD)
    }
}

/// "Walk to this NPC and talk", or to this player and into its stall — written
/// by the selection click handler.
#[derive(Message)]
pub struct TalkOrder(pub Entity);

/// The talk request for this NPC went out (0x7046) — the dialog HUD takes
/// over. The dialog opens on send via this message (client-driven); this server
/// does not answer 0x7046 with 0xB046, and the dialog does not depend on it.
#[derive(Message)]
pub struct TalkStarted {
    pub npc: Entity,
}

/// The NPC, or the player with a stall, being approached (at most one).
#[derive(Resource, Default)]
pub struct PendingTalk {
    target: Option<Entity>,
    /// Where the approach ordered the player to, if it has to walk.
    ordered: Option<Vec3>,
}

pub struct NpcInteractionPlugin;

impl Plugin for NpcInteractionPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PendingTalk>()
            .add_message::<TalkOrder>()
            .add_message::<TalkStarted>()
            .add_systems(
                Update,
                (
                    equip_gate_volumes,
                    on_talk_order,
                    cancel_talk_on_move,
                    cancel_talk_on_deselect,
                    approach_talk_target,
                )
                    .chain()
                    .run_if(in_state(SceneState::GameWorld)),
            );
    }
}

/// Ours: how far below its point in the table a gate can still be clicked. The stone stands on a
/// socket there, in the fountain of Hotan 68 units high.
const SOCKET: f32 = 70.0;
/// Ours: the most of a gate's radius that can be clicked. Some have that of the whole square, where
/// no click on the ground would lead anywhere any more.
const WIDEST: f32 = 15.0;

/// Give meshless interactables (teleport gates — their stones are static map
/// objects, the entity is just an anchor) an invisible clickable volume,
/// following the hit-proxy recipe. `maintain_hit_proxies` never touches
/// these roots (they have no mesh AABB sources).
pub fn equip_gate_volumes(
    gates: Query<(Entity, &CharacterRef), With<GateVolumeNeeded>>,
    tables: Res<Tables>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut unit_cube: Local<Option<Handle<Mesh>>>,
    mut commands: Commands,
) {
    if gates.is_empty() {
        return;
    }
    let unit_cube = unit_cube
        .get_or_insert_with(|| meshes.add(Cuboid::new(1.0, 1.0, 1.0)))
        .clone();
    for (gate, building) in &gates {
        let size = tables.teleport.owner_size(building.0 as i32);
        let (height, radius) = size.unwrap_or((30.0, 8.0));
        let width = 2.0 * radius.min(WIDEST);
        commands
            .entity(gate)
            .remove::<GateVolumeNeeded>()
            .with_children(|parent| {
                parent.spawn((
                    HitProxyVolume,
                    Mesh3d(unit_cube.clone()),
                    Transform::from_xyz(0.0, (height - SOCKET) / 2.0, 0.0).with_scale(Vec3::new(
                        width,
                        SOCKET + height,
                        width,
                    )),
                    Pickable::default(),
                    RayCastBackfaces,
                    Visibility::Hidden,
                ));
            });
    }
}

fn on_talk_order(mut orders: MessageReader<TalkOrder>, mut pending: ResMut<PendingTalk>) {
    for TalkOrder(npc) in orders.read() {
        // the second half of a double click changes nothing
        if pending.target != Some(*npc) {
            debug!("npc talk: approaching {:?}", npc);
            *pending = PendingTalk {
                target: Some(*npc),
                ordered: None,
            };
        }
    }
}

/// A manual ground click cancels the approach (matching the combat rule), the
/// approach's own order does not.
fn cancel_talk_on_move(
    mut moves: MessageReader<PlayerMoveOrder>,
    mut pending: ResMut<PendingTalk>,
) {
    let ordered = pending.ordered;
    let elsewhere = moves.read().filter(|order| Some(order.0) != ordered);
    if elsewhere.count() > 0 && pending.target.take().is_some() {
        debug!("npc talk: move order cancels the approach");
    }
}

/// Deselecting the NPC (Esc, selecting something else) cancels the approach.
fn cancel_talk_on_deselect(selected: Res<SelectedEntity>, mut pending: ResMut<PendingTalk>) {
    let Some(npc) = pending.target else {
        return;
    };
    if selected.0 != Some(npc) {
        pending.target = None;
    }
}

/// Steer toward the pending NPC; within range, send the talk request and hand
/// over to the dialog HUD. At a stall, ask to enter instead.
fn approach_talk_target(
    mut pending: ResMut<PendingTalk>,
    players: Query<&Transform, With<Player>>,
    targets: Query<(&Transform, &NetworkId, &RemoteEntity, Has<StallOwner>), Without<Player>>,
    mut player_commands: ResMut<PlayerCommands>,
    mut walks: MessageWriter<PlayerMoveOrder>,
    out: NetOut,
    mut started: MessageWriter<TalkStarted>,
) {
    let Some(npc) = pending.target else {
        return;
    };
    let Ok(player) = players.single() else {
        return;
    };
    let Ok((target_tf, network_id, kind, has_stall)) = targets.get(npc) else {
        // the NPC despawned/streamed out mid-approach
        pending.target = None;
        return;
    };
    let (gap, reach, heard) = if has_stall {
        (STALL_GAP_STOP, STALL_REACH, STALL_REACH)
    } else if matches!(kind, RemoteEntity::Player) {
        // the stall closed mid-approach
        pending.target = None;
        return;
    } else {
        (TALK_GAP_STOP, TALK_GAP_STOP + TALK_GAP_SLACK, TALK_REACH)
    };
    let target_xz = target_tf.translation.xz();
    let arrival = gap + TALK_GAP_SLACK;
    let goal = player_commands.move_destination();
    let on_the_way = goal.is_some_and(|goal| target_xz.distance(goal.xz()) <= arrival);
    // The gate of Jangan stands on a platform that ends the way there early.
    let stopped_short = pending.ordered.is_some() && goal.is_none();
    // On the way the server is a step behind, so it is asked at the end of it.
    let trigger = if on_the_way {
        arrival
    } else if stopped_short {
        heard
    } else {
        reach
    };

    if target_xz.distance(player.translation.xz()) > trigger {
        // mid-walk: leave a still-valid destination alone (NPCs don't move,
        // so no re-aiming logic is needed beyond issuing the walk once)
        if on_the_way {
            return;
        }
        let delta = target_xz - player.translation.xz();
        let distance = delta.length().max(f32::EPSILON);
        let stop = target_xz - (delta / distance) * gap;
        let stop = Vec3::new(stop.x, player.translation.y, stop.y);
        player_commands.move_to(stop);
        // Once: in front of a wall the line above starts over every other frame.
        if pending.ordered.is_none() {
            pending.ordered = Some(stop);
            walks.write(PlayerMoveOrder(stop));
        }
        return;
    }

    *pending = PendingTalk::default();
    if has_stall {
        let unique_id = network_id.0;
        info!("stall: asking to enter the stall of {unique_id} (0x70B3)");
        out.send(StallTalkRequest { unique_id });
        return;
    }
    if request_talk(&out, network_id.0, 1) {
        started.write(TalkStarted { npc });
    }
}

/// Asks the NPC `unique_id` for its option `talk_flag`. Three packets
/// back-to-back on the ordered stream (capture-informed): a close first — the
/// server answers `02 0b1c` ("session already open") when a previous talk was
/// never properly closed — then a re-select so the talk never races an
/// unprocessed selection (`02 0500`), then the talk itself.
pub fn request_talk(out: &NetOut, unique_id: u32, talk_flag: u8) -> bool {
    info!("npc talk: asking uid {unique_id} for option {talk_flag} (0x7046)");
    out.send(CloseTalkRequest { unique_id });
    out.send(SelectEntityRequest { unique_id });
    out.send(TalkRequest {
        unique_id,
        talk_flag,
    })
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::assets::textdata::teleport::{GateBuilding, TeleportTable};
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::textdata::ClientTeleport;
    use bevy::ecs::message::{MessageCursor, Messages};
    use bevy::ecs::system::RunSystemOnce;
    use std::net::TcpStream;

    /// A player at the origin and `target` 300 to the east of it.
    fn scene(target: impl Bundle) -> (App, Entity, Entity, TcpStream, Entity) {
        let (connection, peer) = SilkroadConnection::loopback();
        let mut app = App::new();
        app.init_resource::<PendingTalk>()
            .init_resource::<PlayerCommands>()
            .add_message::<TalkOrder>()
            .add_message::<TalkStarted>()
            .add_message::<PlayerMoveOrder>()
            .add_systems(
                Update,
                (on_talk_order, cancel_talk_on_move, approach_talk_target).chain(),
            );
        let world = app.world_mut();
        let agent = world.spawn((connection, AgentConnection)).id();
        let player = world.spawn((Player, Transform::default())).id();
        let there = Transform::from_xyz(300.0, 0.0, 0.0);
        let target = world.spawn((NetworkId(7), there, target)).id();
        (app, agent, player, peer, target)
    }

    /// The gate of Hotan is at 305, the floor of its fountain at 237 and the top of its stone at
    /// 355. Its radius of 30 would take the walk around it.
    #[test]
    fn a_gate_can_be_clicked_from_its_socket_to_its_top() {
        const HOTAN: u32 = 2096;
        let building = GateBuilding {
            codename: "STORE_KT_GATE".into(),
            name_key: "SN_NPC_KT_GATE".into(),
            kind: 0,
            place: None,
            height: 50.0,
            radius: 30.0,
            model: None,
            fortress: Some("FORTRESS_HOTAN".into()),
        };
        let table = TeleportTable {
            buildings: [(HOTAN as i32, building)].into(),
            ..default()
        };
        let mut world = World::new();
        world.init_resource::<Assets<Mesh>>();
        world.insert_resource(Tables {
            teleport: ClientTeleport::from_table(table),
            ..default()
        });
        world.spawn((CharacterRef(HOTAN), GateVolumeNeeded));
        world.run_system_once(equip_gate_volumes).unwrap();
        let mut volumes = world.query_filtered::<&Transform, With<HitProxyVolume>>();
        let volume = volumes.single(&world).unwrap();
        let (middle, half) = (305.0 + volume.translation.y, volume.scale / 2.0);
        assert!(middle - half.y <= 237.0 && middle + half.y == 355.0);
        assert_eq!((half.x, half.z), (WIDEST, WIDEST));
    }

    /// The click on a player with a stall walks up to it, on the server too, and
    /// asks to enter from the end of the way.
    #[test]
    fn a_stall_is_entered_from_within_its_reach() {
        let shop = StallOwner {
            title: "Shop".into(),
            decoration_id: 0,
        };
        let (mut app, agent, player, _peer, owner) = scene((RemoteEntity::Player, shop));
        // Where the player is ordered to and what is sent as it clicks the stall at `x`.
        let mut read = MessageCursor::<PlayerMoveOrder>::default();
        let mut click = |app: &mut App, x: f32| {
            let world = app.world_mut();
            world.get_mut::<Transform>(player).unwrap().translation.x = x;
            world.write_message(TalkOrder(owner));
            app.update();
            let orders = app.world().resource::<Messages<PlayerMoveOrder>>();
            let orders: Vec<Vec3> = read.read(orders).map(|order| order.0).collect();
            let connection = app.world().get::<SilkroadConnection>(agent);
            (orders, connection.expect("connected").queued())
        };
        let approached = |app: &App| app.world().resource::<PendingTalk>().target;
        let entered = || vec![(0x70B3, vec![7, 0, 0, 0])];

        let stop = Vec3::new(220.0, 0.0, 0.0);
        assert_eq!(click(&mut app, 0.0), (vec![stop], vec![]));
        assert_eq!(click(&mut app, 201.0), (vec![], vec![]));
        assert_eq!(click(&mut app, 217.0), (vec![], entered()));
        assert_eq!(approached(&app), None);

        // who stands near enough asks at once
        app.world_mut().resource_mut::<PlayerCommands>().stop();
        assert_eq!(click(&mut app, 201.0), (vec![], entered()));

        // a click on the ground ends the approach, and so does the stall's end
        click(&mut app, 0.0);
        assert_eq!(approached(&app), Some(owner));
        app.world_mut().write_message(PlayerMoveOrder(Vec3::X));
        app.update();
        assert_eq!(approached(&app), None);
        click(&mut app, 0.0);
        app.world_mut().entity_mut(owner).remove::<StallOwner>();
        app.update();
        assert_eq!(approached(&app), None);
    }

    #[test]
    fn he_asks_from_where_his_way_ends() {
        let (mut app, agent, player, _peer, gate) = scene(RemoteEntity::Npc);
        app.world_mut().write_message(TalkOrder(gate));
        app.update();
        // What he asks once something at `x` has stopped him.
        let mut stopped = |x: f32| {
            let world = app.world_mut();
            world.get_mut::<Transform>(player).unwrap().translation.x = x;
            world.resource_mut::<PlayerCommands>().stop();
            app.update();
            let connection = app.world().get::<SilkroadConnection>(agent);
            let sent = connection.expect("connected").queued();
            sent.iter().map(|(opcode, _)| *opcode).collect::<Vec<_>>()
        };
        assert!(stopped(-50.0).is_empty());
        assert_eq!(stopped(50.0), [0x704B, 0x7045, 0x7046]);
    }
}
