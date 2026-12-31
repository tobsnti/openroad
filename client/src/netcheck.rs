//! Headless net-check client: drives the full login → join → in-game network
//! roundtrip with no window/GPU, so real server packets can be captured and
//! verified fast (e.g. the group-spawn packets 0x3017/18/19).
//!
//! Idea: reuse the exact framing/handshake/dispatch stack the GUI uses
//! ([`NetworkCorePlugin`] + the `packets` crate) under `MinimalPlugins`, and
//! replace the UI-driven login/join handlers with tiny config-driven ones. The
//! gateway shard-list systems are reused verbatim; everything else is a headless
//! port of the `intro_v2`/`game_scene` packet handlers. Every inbound and
//! outbound frame is dumped (the `packets_in`/`packets_out` trace targets wired
//! in `plugins/net/plugin.rs`), and group-spawn payloads are hex-dumped
//! explicitly.
//!
//! Run with `make netcheck` (or `NETCHECK=1 cargo run -p client`). Credentials
//! come from `config.dev_fast_login`; the captcha is answered with
//! `dev_fast_login.captcha_answer` when set, first operating shard
//! and first character are chosen automatically.
//!
//! With `NETCHECK_ACTIONS=1` the client also *drives* actions after join — it
//! says one line in local chat (0x7025 → 0xB025), walks a short square (0x7021 → 0xB021), selects a nearby entity
//! (0x7045 → 0xB045) and attacks that same entity (0x7074 → 0xB074) — so those
//! C→S/response pairs are captured live without a GUI. The attack step exists
//! so the chain `select → attack → Started → Ended` can be proved by a run
//! instead of by a human at a mouse click; it is also what makes
//! `combat::action_slot`'s busy timeout checkable
//! (`grep -c 'releasing the slot'` over a run's log). Item-use (0x704C) is
//! intentionally not driven here (needs itemdata from Data.pk2; see
//! `docs/planning/ROADMAP_V2.md` Phase 2).

use std::env;
use std::time::Duration;

use bevy::app::ScheduleRunnerPlugin;
use bevy::log::{Level, LogPlugin};
use bevy::prelude::*;
use bytes::Bytes;
use mac_address::get_mac_address;

use packets::agent::character_data::parse_character_data;
use packets::agent::chat::{chat_type, ChatRequest, ChatResponse};
use packets::agent::prelude::{
    ActionCommand, ActionTarget, CelestialPosition, CharacterDataBody, CharacterDataEnd,
    CharacterJoinRequest, CharacterJoinResponse, CharacterSelectionAction,
    CharacterSelectionActionRequest, CharacterSelectionActionResponse, EntityStateUpdate,
    GameReady, GameReset, GameResetComplete, GroupEntitySpawnBegin, GroupEntitySpawnData,
    GroupEntitySpawnEnd, MovementRequest, MovementResponse, ObjectActionRequest,
    ObjectActionResponse, SelectEntityRequest, SelectEntityResponse, SingleEntitySpawn,
    BODY_STATE_UNTOUCHABLE,
};

use crate::assets::textdata::characterdata::CharacterData;
use crate::assets::textdata::decode::decode_textdata;
use crate::assets::textdata::itemdata::ItemData;
use crate::assets::textdata::skilldata::SkillData;
use crate::assets::textdata::teleport::TeleportTable;
use crate::net::{log_spawn_notes, read_single_spawn, GroupSpawnBuffer};
use crate::plugins::textdata::TextdataResolver;
use packets::agent::entity_spawn::{
    parse_group_spawn, RefResolver, RefType, SpawnKind, SpawnedEntity,
};
use packets::agent::pet::PetData;
use packets::agent::{AgentLoginRequest, AgentLoginResponse};
use packets::identity::Service;
use packets::login::{
    LoginCaptchaChallenge, LoginCaptchaConfirmRequest, LoginRequest, LoginResponse,
};
use packets::Packet;

use crate::net::connection::{AgentConnection, GatewayConnection, SilkroadConnection};
use crate::net::out::NetOut;
use crate::net::response_lock::ResponseLock;
use crate::plugins::assets::sro::open_media_pk2;
use crate::plugins::config::division::DivisionInfo;
use crate::plugins::config::ClientConfig;
use crate::plugins::dev::build_info::build_label;
use crate::plugins::net::agent::AgentConnectionBundle;
use crate::plugins::net::gateway::shard_list::{
    on_shardlist_ping_response, on_shardlist_response, ShardList,
};
use crate::plugins::net::gateway::systems::{init_gateway_service, poll_gateway_connection};
use crate::plugins::net::plugin::{ArrivedOpcodes, NetworkCorePlugin, NetworkState};
use crate::plugins::textdata::{
    ClientCharacterData, ClientItemData, ClientSkillData, ClientTeleport,
};
use packets::hexdump;
use packets::region::{is_dungeon, sector, REGION_SIZE};

/// Build and run the headless net-check app. Blocks until the process is killed.
pub fn run_headless(config: ClientConfig) -> AppExit {
    App::new()
        .add_plugins(MinimalPlugins.set(ScheduleRunnerPlugin::run_loop(Duration::from_millis(5))))
        .add_plugins(LogPlugin {
            // Everything at info, plus the per-frame packet dumps at trace.
            level: Level::TRACE,
            filter: "info,packets_in=trace,packets_out=trace".to_string(),
            ..default()
        })
        .insert_resource(config)
        .insert_resource(DivisionInfo::load_or_fallback())
        .insert_resource(GameData::load())
        .insert_resource(ActionDriver {
            enabled: env::var("NETCHECK_ACTIONS").is_ok(),
            ..default()
        })
        .insert_resource(OpcodeProbe::from_env())
        .init_resource::<ArrivedOpcodes>()
        .add_plugins(NetworkCorePlugin)
        .add_systems(Startup, log_build)
        // Kick off the (asynchronous) gateway connect. `poll_gateway_connection`
        // delivers the established connection and fires the shard-list ping, so
        // `netcheck_login` (which already waits for both the shard list and the
        // connection) proceeds once they arrive.
        .add_systems(Startup, init_gateway_service)
        .add_systems(
            Update,
            (
                // reused gateway reactions (poll connect -> ping -> shard list)
                poll_gateway_connection,
                on_shardlist_ping_response,
                on_shardlist_response,
                // headless login/join driver
                netcheck_login,
                netcheck_captcha,
                netcheck_on_login_response,
                netcheck_request_char_list,
                netcheck_join_first_character,
                netcheck_on_join_response,
                netcheck_game_ready,
                netcheck_dump_group_spawns,
            ),
        )
        // Action driver (only active with NETCHECK_ACTIONS=1); every system
        // early-returns when disabled.
        .add_systems(
            Update,
            (
                netcheck_capture_local_uid,
                netcheck_capture_local_pos,
                netcheck_drive_actions,
                netcheck_select_target,
                netcheck_attack_target,
                netcheck_press_attack,
                netcheck_pick_up_loot,
                netcheck_finish_pickup,
                netcheck_log_action_responses,
                netcheck_fire_probe,
            ),
        )
        .run()
}

/// Name the build in the run's own log: a bench result can only be tied to a
/// commit by the binary that produced it, not by the path it was started from.
fn log_build() {
    info!("netcheck: client build {}", build_label());
}

/// Once the shard list and gateway connection are ready, send the login request
/// with the configured credentials on the first operating shard. Fires once.
fn netcheck_login(
    mut fired: Local<bool>,
    config: Res<ClientConfig>,
    shard_list: Option<Res<ShardList>>,
    out: NetOut,
    division: Res<DivisionInfo>,
) {
    if *fired || !out.connected(Service::Gateway) {
        return;
    }
    let Some(shard_list) = shard_list else {
        return;
    };
    let Some(shard) = shard_list
        .0
        .shards
        .iter()
        .find(|s| s.is_operating)
        .or_else(|| shard_list.0.shards.first())
    else {
        warn!("netcheck: shard list is empty");
        return;
    };

    out.send(LoginRequest {
        content_id: division.content_id,
        username: config.dev_fast_login.username.clone(),
        password: config.dev_fast_login.password.clone(),
        shard_id: shard.id,
    });
    info!(
        "netcheck: sent LoginRequest for '{}' on shard {} ({})",
        config.dev_fast_login.username, shard.id, shard.name
    );
    *fired = true;
}

/// Answer the captcha with the configured `dev_fast_login.captcha_answer`.
///
/// Headless has no modal to fall back on, so with no code configured this can
/// only say so — the old hardcoded `"1"` merely hid that by guessing.
fn netcheck_captcha(
    mut events: MessageReader<LoginCaptchaChallenge>,
    config: Res<ClientConfig>,
    out: NetOut,
) {
    if events.read().count() == 0 {
        return;
    }
    let Some(code) = config.dev_fast_login.captcha_answer.clone() else {
        error!(
            "netcheck: server sent an IBUV captcha but dev_fast_login.captcha_answer is unset; \
             login cannot continue"
        );
        return;
    };
    if out.send(LoginCaptchaConfirmRequest { code }) {
        info!("netcheck: submitted the configured captcha answer");
    }
}

/// Port of `intro_v2::net::on_gateway_login_response`: open the agent connection
/// from the gateway's login info and send the agent login.
fn netcheck_on_login_response(
    mut reader: MessageReader<LoginResponse>,
    config: Res<ClientConfig>,
    mut network_state: ResMut<NetworkState>,
    gateway: Query<Entity, With<GatewayConnection>>,
    division: Res<DivisionInfo>,
    mut commands: Commands,
) {
    for res in reader.read() {
        if let Some(err) = &res.login_error {
            error!(
                "netcheck: login failed: {} ({:?})",
                packets::login::describe_login_error(err.error_code),
                err.failure()
            );
            continue;
        }
        let Some(info) = res.login_info.clone() else {
            continue;
        };

        if let Ok(gw) = gateway.single() {
            commands.entity(gw).despawn();
            network_state.gateway = false;
        }

        match SilkroadConnection::new(&format!("{}:{}", info.agent_ip, info.agent_port)) {
            Ok(conn) => {
                network_state.agent = true;
                let mac = get_mac_address()
                    .ok()
                    .flatten()
                    .map(|m| m.bytes())
                    .unwrap_or([0; 6]);
                let conn = conn.opening_with(AgentLoginRequest {
                    token: info.agent_token,
                    username: config.dev_fast_login.username.clone(),
                    password: config.dev_fast_login.password.clone(),
                    content_id: division.content_id,
                    mac_address: mac,
                });
                commands.spawn(AgentConnectionBundle::new(conn));
                info!(
                    "netcheck: opened agent connection to {}:{}",
                    info.agent_ip, info.agent_port
                );
            }
            Err(e) => error!("netcheck: failed to connect to agent server: {}", e),
        }
    }
}

/// On a successful agent login, request the character list.
fn netcheck_request_char_list(mut reader: MessageReader<AgentLoginResponse>, out: NetOut) {
    let mut ok = false;
    for res in reader.read() {
        if res.error_code.is_none() {
            ok = true;
        } else {
            if let Some(code) = res.error_code {
                error!(
                    "netcheck: agent login failed: code {} ({})",
                    code,
                    packets::agent::describe_agent_auth_error(code)
                );
            }
        }
    }
    let list = CharacterSelectionActionRequest {
        action: CharacterSelectionAction::List,
        name: None,
        create: None,
    };
    if ok && out.send(list) {
        info!("netcheck: requested character list");
    }
}

/// Join the first character from the list response. Fires once.
fn netcheck_join_first_character(
    mut fired: Local<bool>,
    mut reader: MessageReader<CharacterSelectionActionResponse>,
    out: NetOut,
) {
    if *fired {
        return;
    }
    let mut name = None;
    for res in reader.read() {
        if let Some(characters) = &res.characters {
            if let Some(first) = characters.characters.first() {
                name = Some(first.name.clone());
            }
        }
    }
    let Some(name) = name else {
        return;
    };
    let join = CharacterJoinRequest {
        character_name: name.clone(),
    };
    if out.send(join) {
        info!("netcheck: joining first character '{}'", name);
        *fired = true;
    }
}

/// Log the join outcome.
fn netcheck_on_join_response(mut reader: MessageReader<CharacterJoinResponse>) {
    for res in reader.read() {
        if res.result == 1 {
            info!("netcheck: joined the world — now capturing in-game packets (Ctrl-C to stop)");
        } else {
            error!("netcheck: join failed with error {:?}", res.error);
        }
    }
}

/// After the character-data stream ends, send `GameReady` so the server proceeds
/// to stream the surrounding entities, once per stream.
///
/// A teleport restarts the stream, as in the game scene's `on_game_reset`: the
/// server sends `GameReset` (0x34B5) and waits for `GameResetComplete`
/// (0x34B6), then replays the character data with a new unique id and waits
/// for a second `GameReady` (vSRO capture: `0x34b5.log:1`, `c2s/0x34b6.log:1`,
/// `c2s/0x3012.log:51`).
fn netcheck_game_ready(
    mut sent: Local<bool>,
    mut resets: MessageReader<GameReset>,
    mut ends: MessageReader<CharacterDataEnd>,
    out: NetOut,
) {
    for reset in resets.read() {
        if !out.send(GameResetComplete) {
            continue;
        }
        info!(
            "netcheck: GAME_RESET (0x34B5) to region {:#06x}; sent GameResetComplete (0x34B6)",
            reset.region
        );
        *sent = false;
    }
    if ends.read().count() == 0 || *sent {
        return;
    }
    if !out.send(GameReady) {
        return;
    }
    info!("netcheck: sent GameReady (0x3012)");
    info!("spielbar: angemeldet");
    *sent = true;
}

/// Explicitly surface the group-spawn packets we are verifying, hex-dumping the
/// data payload (cross-check against `packets::agent::entity_spawn`).
fn netcheck_dump_group_spawns(
    mut begins: MessageReader<GroupEntitySpawnBegin>,
    mut datas: MessageReader<GroupEntitySpawnData>,
    mut ends: MessageReader<GroupEntitySpawnEnd>,
) {
    for b in begins.read() {
        info!(
            "netcheck: GroupEntitySpawnBegin (0x3017) kind={} count={}",
            b.kind, b.count
        );
    }
    for d in datas.read() {
        info!(
            "netcheck: GroupEntitySpawnData (0x3019) {} bytes: {}",
            d.raw.len(),
            hexdump(&d.raw, 512)
        );
    }
    for _ in ends.read() {
        info!("netcheck: GroupEntitySpawnEnd (0x3018)");
    }
}

// ---------------------------------------------------------------------------
// Action driver (NETCHECK_ACTIONS=1)
//
// Idea: once joined, "play" a little so the server's C->S responses are
// captured live — walk a short square (0x7021 -> 0xB021), select a nearby
// entity (0x7045 -> 0xB045) and attack it (0x7074 -> 0xB074). Item-use (0x704C) is deliberately NOT driven
// here: resolving a real consumable slot -> packed type_id needs the client's
// itemdata tables (Data.pk2), which the headless harness does not load, so it
// belongs to a GUI play session (see docs/planning/ROADMAP_V2.md, Phase 2).
// ---------------------------------------------------------------------------

/// Shared state for the post-join action sequence.
#[derive(Resource, Default)]
struct ActionDriver {
    enabled: bool,
    local_uid: Option<u32>,
    pos_known: bool,
    region: u16,
    base_x: i32,
    base_y: i32,
    base_z: i32,
    moves_sent: u8,
    /// Wall-clock (elapsed secs) at which the next move may be sent; `None`
    /// until the settle delay after position is known has been scheduled.
    next_move_at: Option<f64>,
    /// Every selectable entity seen so far: uid, region, x, z.
    candidates: Vec<(u32, u16, f32, f32)>,
    select_sent: bool,
    /// The uid the select named, kept so the attack step can act on the same
    /// entity the server just confirmed.
    selected_uid: Option<u32>,
    select_confirmed: bool,
    /// The own character is untouchable (0x30BF), as at first in the world.
    untouchable: bool,
    attack_sent: bool,
    /// The chat line of the `spielbar` script has gone out.
    chat_sent: bool,
    /// Swings sent so far, and when the next one may go out. The stub refuses a
    /// second swing inside the server-side cooldown ("basic-attack on cooldown,
    /// dropping"), so the follow-up swings are paced rather than burst.
    swings: u8,
    next_swing_at: Option<f64>,
    /// Set when a ground drop appears, which only happens on a kill — the
    /// harness uses the drop itself as the death signal rather than guessing at
    /// a life-state packet.
    pickup_sent: bool,
    /// Drop we walked towards; the pickup goes out once we have arrived.
    pending_pickup: Option<u32>,
    pickup_due_at: Option<f64>,
    /// A CHARACTER_DATA body that arrived before the unique id did, kept so the
    /// scan can be retried once `CelestialPosition` names the id (#728).
    pending_body: Option<Bytes>,
}

/// The user's own characterdata, itemdata, skilldata and teleport tables, read straight
/// out of their Media.pk2 when there is one (decision 0007): spawn records then
/// resolve through the same [`TextdataResolver`] the game uses, so NPCs,
/// players and every drop read as they do on screen. Without data the harness
/// falls back to [`HeadlessResolver`].
#[derive(Resource, Default)]
struct GameData(Option<Tables>);

struct Tables {
    characters: ClientCharacterData,
    items: ClientItemData,
    teleport: ClientTeleport,
    skills: ClientSkillData,
}

impl GameData {
    /// Read the tables and name what was read: a bench result is only
    /// comparable with another run on the same data.
    fn load() -> Self {
        match read_tables() {
            Ok((tables, report)) => {
                info!("netcheck: game data {report}");
                Self(Some(tables))
            }
            Err(why) => {
                info!("netcheck: no game data ({why}) — spawn records are read only where the batch decides their kind");
                Self(None)
            }
        }
    }

    fn resolver(&self) -> SpawnResolver<'_> {
        match &self.0 {
            Some(t) => SpawnResolver::Data(TextdataResolver {
                char_data: &t.characters,
                item_data: &t.items,
                teleport: &t.teleport,
                skill_data: &t.skills,
            }),
            None => SpawnResolver::Headless(HeadlessResolver),
        }
    }
}

/// The four tables as the asset loader assembles them: each master list names
/// its shards, and a missing file fails the whole read rather than leaving a
/// table that silently misclassifies.
fn read_tables() -> Result<(Tables, String), String> {
    let (path, archive) = open_media_pk2()?;
    let read = std::cell::Cell::new(0usize);
    let text = |name: &str| {
        archive
            .read_file_bytes(&std::path::Path::new("server_dep/silkroad/textdata").join(name))
            .map(|bytes| {
                read.set(read.get() + bytes.len());
                decode_textdata(&bytes)
            })
            .ok_or_else(|| format!("{name} not in {}", path.display()))
    };
    let shards = |master: &str| -> Result<Vec<String>, String> {
        Ok(text(master)?
            .lines()
            .map(|l| l.trim().to_lowercase())
            .filter(|l| !l.is_empty())
            .collect())
    };
    let mut characters = CharacterData(Default::default());
    for shard in shards("characterdata.txt")? {
        characters.0.extend(
            CharacterData::parse_shard(&text(&shard)?)
                .map_err(|e| e.to_string())?
                .0,
        );
    }
    let mut items = ItemData(Default::default());
    for shard in shards("itemdata.txt")? {
        items.0.extend(
            ItemData::parse_shard(&text(&shard)?)
                .map_err(|e| e.to_string())?
                .0,
        );
    }
    let mut skills = SkillData(Default::default());
    for shard in shards("skilldata.txt")? {
        skills.0.extend(
            SkillData::parse_shard(&text(&shard)?)
                .map_err(|e| e.to_string())?
                .0,
        );
    }
    let teleport = TeleportTable::parse(
        &text("teleportdata.txt")?,
        &text("teleportlink.txt")?,
        &text("teleportbuilding.txt")?,
    )
    .map_err(|error| error.to_string())?;
    let report = format!(
        "from {}: characterdata {} rows, itemdata {} rows, skilldata {} rows, {} bytes of textdata",
        path.display(),
        characters.0.len(),
        items.0.len(),
        skills.0.len(),
        read.get()
    );
    Ok((
        Tables {
            characters: ClientCharacterData::from_table(characters),
            items: ClientItemData::from_data(items),
            teleport: ClientTeleport::from_table(teleport),
            skills: ClientSkillData::from_data(skills),
        },
        report,
    ))
}

/// [`GameData::resolver`]'s answer: the game's resolver, or the fallback.
enum SpawnResolver<'a> {
    Data(TextdataResolver<'a>),
    Headless(HeadlessResolver),
}

impl RefResolver for SpawnResolver<'_> {
    fn resolve(&self, ref_id: u32) -> RefType {
        match self {
            Self::Data(r) => r.resolve(ref_id),
            Self::Headless(r) => r.resolve(ref_id),
        }
    }
    fn item_is_equipment(&self, ref_id: u32) -> bool {
        match self {
            Self::Data(r) => r.item_is_equipment(ref_id),
            Self::Headless(r) => r.item_is_equipment(ref_id),
        }
    }
    fn item_is_suit(&self, ref_id: u32) -> bool {
        match self {
            Self::Data(r) => r.item_is_suit(ref_id),
            Self::Headless(r) => r.item_is_suit(ref_id),
        }
    }
    fn skill_is_aura(&self, skill_id: u32) -> bool {
        match self {
            Self::Data(r) => r.skill_is_aura(skill_id),
            Self::Headless(r) => r.skill_is_aura(skill_id),
        }
    }
}

/// The [`RefResolver`] without game data. Without characterdata it
/// cannot tell an NPC from a monster and says so (`RefType::Character`), so a
/// record is read only where the batch's length settles it; measured over the
/// captured vSRO groups of NPCs or monsters (2026-11-16, 1207 frames), every
/// one settles and reads as the tables read it. Player records still cannot be
/// read without itemdata.
struct HeadlessResolver;

impl RefResolver for HeadlessResolver {
    fn resolve(&self, ref_id: u32) -> RefType {
        // Ref id 1 is `ITEM_ETC_GOLD_01` in the user's itemdata, and our stub
        // drops every gold pile as ref 1 — so it is the one ref this harness
        // can name without the tables. A vSRO server uses ref 2 for larger
        // piles (from 2,850 gold, 276 of 478 captured drops), which stays
        // unnamed here. Measured 2026-11-09: read as anything but an item, the
        // stub's gold drop parsed to nothing and was invisible to the driver.
        if ref_id == GOLD_REF_ID {
            return RefType::Item {
                equipment: false,
                gold: true,
                named: false,
            };
        }
        RefType::Character
    }
    fn item_is_equipment(&self, _ref_id: u32) -> bool {
        false
    }
    fn item_is_suit(&self, _ref_id: u32) -> bool {
        false
    }
    fn skill_is_aura(&self, _skill_id: u32) -> bool {
        false
    }
}

/// `ITEM_ETC_GOLD_01`; see [`HeadlessResolver::resolve`].
const GOLD_REF_ID: u32 = 1;

/// Record the local player's in-world id from the celestial-position packet.
fn netcheck_capture_local_uid(
    mut driver: ResMut<ActionDriver>,
    mut reader: MessageReader<CelestialPosition>,
) {
    if !driver.enabled {
        return;
    }
    for p in reader.read() {
        if driver.local_uid.is_none() {
            driver.local_uid = Some(p.unique_id);
            info!("netcheck: local player unique_id = {}", p.unique_id);
            // The body almost always arrived first (see `netcheck_capture_local_pos`),
            // and its message is gone by now — retry the stashed copy with the id
            // the scan was missing.
            if let Some(raw) = driver.pending_body.take() {
                lock_position(&mut driver, &raw);
            }
        }
    }
}

/// Parse the local player's spawn position out of the CHARACTER_DATA body so we
/// have a valid region + coords to move from. Resolver-free (uses the anchor
/// scanner), so it works without any itemdata.
fn netcheck_capture_local_pos(
    mut driver: ResMut<ActionDriver>,
    mut reader: MessageReader<CharacterDataBody>,
) {
    if !driver.enabled || driver.pos_known {
        return;
    }
    for body in reader.read() {
        if lock_position(&mut driver, &body.raw) {
            continue;
        }
        // No position yet. On the live server the body (0x3013) beats
        // `CelestialPosition` (0x3020) by ~20 ms — `packet_dump/0x3013.log`
        // 2026-08-16T09:21:39.127Z vs `0x3020.log` …:39.149Z — so the scan ran
        // WITHOUT a unique id, and the id-less scan deliberately refuses a body
        // that offers more than one plausible position
        // (`packets/src/agent/character_data.rs:696-703`). A real body offers
        // dozens. Keep it until the id arrives instead of dropping it: the
        // message itself does not survive to the next frame.
        driver.pending_body = Some(body.raw.clone());
    }
}

/// Try to pin the driver's spawn position from a CHARACTER_DATA body. Returns
/// whether the position is now known, so the caller can decide whether to stash
/// the body for a retry.
fn lock_position(driver: &mut ActionDriver, raw: &Bytes) -> bool {
    if driver.pos_known {
        return true;
    }
    let Some(pc) = parse_character_data(raw, driver.local_uid) else {
        return false;
    };
    if driver.local_uid.is_none() {
        driver.local_uid = Some(pc.unique_id);
    }
    driver.region = pc.region;
    driver.base_x = pc.x.round() as i32;
    driver.base_y = pc.y.round() as i32;
    driver.base_z = pc.z.round() as i32;
    driver.pos_known = true;
    info!(
        "netcheck: local position region={} ({}, {}, {}) — driving actions",
        pc.region, driver.base_x, driver.base_y, driver.base_z
    );
    true
}

/// Walk a small square around the spawn point (four legs, ~150 region-local
/// units each, paced ~1.5 s apart after a 2 s settle), sending one
/// [`MovementRequest`] per leg.
fn netcheck_drive_actions(mut driver: ResMut<ActionDriver>, time: Res<Time>, out: NetOut) {
    if !driver.enabled || !driver.pos_known || driver.moves_sent >= 4 {
        return;
    }
    let now = time.elapsed_secs_f64();
    let due = *driver.next_move_at.get_or_insert(now + 2.0);
    if now < due || !out.connected(Service::Agent) {
        return;
    }
    const STEP: i32 = 150;
    let (dx, dz) = match driver.moves_sent {
        0 => (STEP, 0),
        1 => (0, STEP),
        2 => (-STEP, 0),
        _ => (0, -STEP),
    };
    let (region, x, y, z) = (
        driver.region,
        driver.base_x + dx,
        driver.base_y,
        driver.base_z + dz,
    );
    out.send(MovementRequest::ToLocation { region, x, y, z });
    info!(
        "netcheck: sent MovementRequest #{} -> region={} ({}, {}, {})",
        driver.moves_sent + 1,
        region,
        x,
        y,
        z
    );
    driver.moves_sent += 1;
    driver.next_move_at = Some(now + 1.5);
    // The chat step of the `spielbar` script, after the first move: one line in
    // the local channel. The server's ack (0xB025) is what counts, see
    // `netcheck_log_action_responses`.
    if !driver.chat_sent {
        out.send(ChatRequest {
            chat_type: chat_type::ALL,
            chat_index: 0,
            receiver: None,
            message: "spielbar".to_string(),
        });
        info!("netcheck: sent ChatRequest (0x7025) \"spielbar\"");
        driver.chat_sent = true;
    }
}

/// The candidate nearest to the player `(region, x, z)`. A position is
/// region-local, so it is placed on the region grid ([`packets::region`])
/// before two regions are compared; a dungeon is on no grid, so there only its
/// own region's candidates count.
fn nearest_candidate(
    candidates: &[(u32, u16, f32, f32)],
    (region, x, z): (u16, f64, f64),
) -> Option<(u32, u16)> {
    let on_grid = |region: u16, x: f64, z: f64| {
        let (sx, sz) = sector(region);
        let size = f64::from(REGION_SIZE);
        (!is_dungeon(region)).then(|| (f64::from(sx) * size + x, f64::from(sz) * size + z))
    };
    let distance = |&(_, at, cx, cz): &(u32, u16, f32, f32)| {
        let (cx, cz) = (f64::from(cx), f64::from(cz));
        let ((ax, az), (bx, bz)) = if at == region {
            ((x, z), (cx, cz))
        } else {
            (on_grid(region, x, z)?, on_grid(at, cx, cz)?)
        };
        Some((ax - bx).hypot(az - bz))
    };
    candidates
        .iter()
        .filter_map(|c| distance(c).map(|d| (d, c)))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, c)| (c.0, c.1))
}

/// Select the nearest monster from the spawns seen so far, once.
fn netcheck_select_target(
    mut driver: ResMut<ActionDriver>,
    mut reader: MessageReader<SingleEntitySpawn>,
    mut packets: MessageReader<Packet>,
    // A `Local` so a group split across frames stays whole.
    mut group: Local<GroupSpawnBuffer>,
    game_data: Res<GameData>,
    out: NetOut,
) {
    if !driver.enabled || driver.select_sent {
        return;
    }
    // A server may deliver the initial view either way, and this step used to
    // read only the single-spawn message. Measured against our own stub on
    // 2026-11-09: after it moved every spawn onto the group triple, 0x3015
    // stopped arriving entirely, so the selection step never fired and the
    // 0x7045 -> 0xB045 -> 0x7074 -> 0xB074 chain this driver exists to prove
    // was silently skipped — the run still looked clean.
    //
    // Groups are read as the game scene reads them, through the buffer that
    // joins a group's data packets (a record may straddle two); only a spawn
    // group is a source of targets, not a despawn batch.
    let resolver = game_data.resolver();
    let mut group_spawns = Vec::new();
    for packet in packets.read() {
        if let Some((true, count, raw)) = group.read(packet) {
            let parsed = parse_group_spawn(raw, true, count, &resolver);
            log_spawn_notes(&parsed);
            group_spawns.push(parsed);
        }
    }
    // A single spawn is read with its own reader: its record has a tail the
    // group frame lacks, and without game data that tail is what tells an NPC
    // from a monster (read as a one-record batch, an NPC came out a monster).
    let single_spawns: Vec<_> = reader
        .read()
        .filter_map(|spawn| read_single_spawn(&spawn.raw, &game_data.resolver()))
        .map(|(entity, _)| entity)
        .collect();
    // Remember every candidate; choose when the local position is known.
    // Measured 2026-11-09: the spawn batch and the join land in the same frame,
    // and the position arrives after it — so a nearest-pick done at collection
    // time compares against nothing and degenerates to "first". The first
    // record of our stub's batch sits 311 units out, and the server refused the
    // attack with "Basic attack - out of range (311 > 190)": a correct refusal
    // that left the 0x7074 -> 0xB074 half of the chain unproven.
    // Only a monster can be attacked, killed and looted; the town's NPCs used
    // to be candidates as soon as they parsed.
    for entity in single_spawns
        .iter()
        .chain(group_spawns.iter().flat_map(|parsed| parsed.spawns.iter()))
        .filter(|entity| entity.unique_id != 0 && matches!(entity.kind, SpawnKind::Monster { .. }))
    {
        driver.candidates.push((
            entity.unique_id,
            entity.position.region,
            entity.position.x,
            entity.position.z,
        ));
    }
    if !driver.pos_known {
        return;
    }
    let own = (
        driver.region,
        f64::from(driver.base_x),
        f64::from(driver.base_z),
    );
    let Some((uid, region)) = nearest_candidate(&driver.candidates, own) else {
        return;
    };
    if !out.connected(Service::Agent) {
        return;
    }
    out.send(SelectEntityRequest { unique_id: uid });
    info!("netcheck: sent SelectEntityRequest for nearby entity uid={uid} at region={region}");
    driver.select_sent = true;
    driver.selected_uid = Some(uid);
}

/// Attack the entity the select just confirmed, once.
///
/// Waits for the `0xB045` ack rather than firing straight after the request:
/// the point of this step is the closed chain `0x7045 -> 0xB045 -> 0x7074 ->
/// 0xB074`, and an attack sent before the server acknowledged the selection
/// would prove the first half of it by accident.
///
/// **Builds the frame directly instead of writing an `AttackOrder`.** That
/// message is consumed by `combat::send_attack_request`, which the headless
/// app does not register — it runs `MinimalPlugins + NetworkCorePlugin` and no
/// combat plugin, so an `AttackOrder` here would be written and never read.
/// The select step one function up builds its request the same way and for the
/// same reason.
///
/// Who comes into the world is untouchable for some seconds, and the server
/// refuses its attacks until they are over. So the attack waits for them.
fn netcheck_attack_target(
    mut driver: ResMut<ActionDriver>,
    mut states: MessageReader<EntityStateUpdate>,
    mut reader: MessageReader<SelectEntityResponse>,
    out: NetOut,
) {
    if !driver.enabled || driver.attack_sent {
        return;
    }
    let own = driver.local_uid;
    for state in states.read().filter(|state| Some(state.unique_id) == own) {
        if let Some(body) = state.body_state_value() {
            driver.untouchable = body == BODY_STATE_UNTOUCHABLE;
        }
    }
    for ack in reader.read() {
        // `result != 1` is a refused selection; attacking what the server did
        // not give us would be a different test than the one this drives.
        if ack.result == 1 && driver.selected_uid == Some(ack.unique_id) {
            driver.select_confirmed = true;
        }
    }
    let ready = driver.select_confirmed && !driver.untouchable;
    let Some(uid) = driver.selected_uid.filter(|_| ready) else {
        return;
    };
    let request = ObjectActionRequest::Execute(ActionCommand::Attack(ActionTarget::Entity {
        unique_id: uid,
    }));
    if !out.send(request) {
        return;
    }
    info!("netcheck: sent attack (0x7074 Execute/Attack) on uid={uid}");
    driver.attack_sent = true;
}

/// Keep swinging until the target drops something, or the bound is reached.
///
/// Idea: one swing proves `0x7074 -> 0xB074` and nothing beyond it. The link
/// after that — a kill, the ground drop it produces, and the pickup — needs the
/// target's health to actually reach zero, and a monster does not die to a
/// single hit. Measured 2026-11-09 against our stub: one swing took 1000 HP to
/// 853, and a burst of twelve frames landed exactly one ("basic-attack on
/// cooldown, dropping", eleven times). So the swings are PACED, not batched.
///
/// The bound exists because a harness must terminate against a server that
/// never lets the target die.
fn netcheck_press_attack(mut driver: ResMut<ActionDriver>, time: Res<Time>, out: NetOut) {
    const MAX_SWINGS: u8 = 20;
    /// Our stub's basic-attack cooldown is 1 s (30 ticks); 0.2 s over it, a
    /// paced swing never lands on the cooldown.
    const SWING_INTERVAL: f64 = 1.2;
    // Stop once a drop is being walked to: the target is dead, and every
    // swing after that hits a corpse.
    if !driver.enabled
        || !driver.attack_sent
        || driver.pickup_sent
        || driver.pending_pickup.is_some()
    {
        return;
    }
    if driver.swings >= MAX_SWINGS {
        return;
    }
    let now = time.elapsed_secs_f64();
    let due = *driver.next_swing_at.get_or_insert(now + SWING_INTERVAL);
    if now < due || !out.connected(Service::Agent) {
        return;
    }
    let Some(uid) = driver.selected_uid else {
        return;
    };
    out.send(ObjectActionRequest::Execute(ActionCommand::Attack(
        ActionTarget::Entity { unique_id: uid },
    )));
    driver.swings += 1;
    driver.next_swing_at = Some(now + SWING_INTERVAL);
    info!(
        "netcheck: swing {}/{} on uid={uid}",
        driver.swings, MAX_SWINGS
    );
}

/// Whether a single spawn after the attack is a drop to pick up: an item, and
/// not the entity the driver attacked. A player or a monster walking into view
/// arrives as a single spawn too, and was walked to as if it were the loot.
fn is_drop(entity: &SpawnedEntity, attacked: Option<u32>) -> bool {
    matches!(entity.kind, SpawnKind::Item { .. })
        && entity.unique_id != 0
        && Some(entity.unique_id) != attacked
}

/// Pick up the first ground drop that appears, which is the kill's own receipt.
///
/// A drop arrives as a single-record spawn, and picking it up is the same
/// `0x7074` envelope as the attack with command 2 — no separate opcode and no
/// separate ack, so the whole chain stays on one pair of packets.
fn netcheck_pick_up_loot(
    mut driver: ResMut<ActionDriver>,
    mut reader: MessageReader<SingleEntitySpawn>,
    game_data: Res<GameData>,
    out: NetOut,
) {
    if !driver.enabled
        || !driver.attack_sent
        || driver.pickup_sent
        || driver.pending_pickup.is_some()
    {
        return;
    }
    for spawn in reader.read() {
        // A frame that does not read has been reported by `read_single_spawn`;
        // without game data that is every drop but gold, so no pickup follows.
        let Some((entity, _)) = read_single_spawn(&spawn.raw, &game_data.resolver()) else {
            continue;
        };
        if !is_drop(&entity, driver.selected_uid) {
            continue;
        }
        // Walk onto the pile first. The server gates an explicit pickup on a
        // radius (80 units in our stub), and the driver's movement square
        // leaves the player ~150 away from where the mob died — so the pickup
        // was refused with `picked=false` and the chain proved only that the
        // request arrives, not that it works.
        let (uid, drop_pos) = (entity.unique_id, entity.position);
        if !out.send(MovementRequest::ToLocation {
            region: drop_pos.region,
            x: drop_pos.x as i32,
            y: drop_pos.y as i32,
            z: drop_pos.z as i32,
        }) {
            return;
        }
        info!("netcheck: walking onto drop uid={uid} before picking it up");
        driver.pending_pickup = Some(uid);
        break;
    }
}

/// Send the explicit pickup once we have had time to arrive at the pile.
///
/// A short wall-clock wait rather than a movement ack: the ack says the server
/// accepted the destination, not that the walk finished, and the driver only
/// needs to be inside the server's pickup radius.
fn netcheck_finish_pickup(mut driver: ResMut<ActionDriver>, time: Res<Time>, out: NetOut) {
    /// The movement square leaves the player about 150 units from where the
    /// mob died (measured 2026-11-09); running, that is well under 3 s, and
    /// the pickup then lands inside the server's 80-unit radius.
    const WALK_ALLOWANCE: f64 = 3.0;
    if !driver.enabled || driver.pickup_sent {
        return;
    }
    let Some(uid) = driver.pending_pickup else {
        return;
    };
    let now = time.elapsed_secs_f64();
    let due = *driver.pickup_due_at.get_or_insert(now + WALK_ALLOWANCE);
    if now < due || !out.connected(Service::Agent) {
        return;
    }
    out.send(ObjectActionRequest::Execute(ActionCommand::Pickup(
        ActionTarget::Entity { unique_id: uid },
    )));
    info!("netcheck: sent pickup (0x7074 Execute/Pickup) on drop uid={uid}");
    driver.pickup_sent = true;
}

/// Surface the action responses explicitly (they are also in the raw frame
/// trace, but this annotates the capture).
fn netcheck_log_action_responses(
    driver: Res<ActionDriver>,
    mut moves: MessageReader<MovementResponse>,
    mut selects: MessageReader<SelectEntityResponse>,
    mut actions: MessageReader<ObjectActionResponse>,
    mut chats: MessageReader<ChatResponse>,
) {
    if !driver.enabled {
        return;
    }
    for c in chats.read() {
        if c.result == 1 {
            info!("spielbar: chat_gesendet");
        }
    }
    for m in moves.read() {
        if Some(m.unique_id) == driver.local_uid {
            if (m.x as i32, m.z as i32) != (driver.base_x, driver.base_z) {
                info!("spielbar: position_geaendert");
            }
            info!(
                "netcheck: MovementResponse (0xB021) local: has_dest={} region={} ({}, {}, {}) angle={}",
                m.has_destination, m.region, m.x, m.y, m.z, m.angle
            );
        }
    }
    for s in selects.read() {
        info!(
            "netcheck: SelectEntityResponse (0xB045) result={} uid={} tail={}B",
            s.result,
            s.unique_id,
            s.tail.len()
        );
    }
    // The other half of the chain this driver now closes. `Started` means the
    // server took the attack; `Ended` is the one a missing implementation used
    // to withhold, which is what `combat::action_slot`'s timeout guards.
    for a in actions.read() {
        info!("netcheck: ObjectActionResponse (0xB074) {a:?}");
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::prelude::{BODY_STATE_NONE, STATE_KIND_BODY};

    use super::*;

    /// Probe frames go out in order, and a talk ends a batch: the frames behind
    /// it wait until the lock frees the talk, by its answer or after two
    /// seconds, and a talk waits while the game's own talk is held. So the lock
    /// holds none of them back, and nothing passes a talk it may need (a buy
    /// before its shop talk). Each frame sent is admitted as `send_packets`
    /// would admit it.
    #[test]
    fn probe_frames_wait_behind_a_held_request() {
        fn send(probe: &mut OpcodeProbe, lock: &mut ResponseLock, now: Duration) -> Vec<(u16, u8)> {
            let ready = probe.take_ready(lock, now.as_secs_f64(), &[]);
            for (opcode, _) in &ready {
                assert!(lock.admit(*opcode, now), "{opcode:#06X} would be held back");
            }
            ready
                .into_iter()
                .map(|(opcode, body)| (opcode, body[0]))
                .collect()
        }
        let mut probe = OpcodeProbe {
            frames: [(0x7046, 1), (0x7034, 2), (0x7046, 3), (0x7046, 4)]
                .into_iter()
                .map(|(opcode, tag)| ProbeFrame {
                    opcode,
                    body: Bytes::from(vec![tag]),
                    mount: None,
                    drop: false,
                    wait: None,
                })
                .collect(),
            ..OpcodeProbe::default()
        };
        let mut lock = ResponseLock::default();
        let t0 = Duration::from_secs(10);

        // the game's own talk is out: the probe's first talk waits for it
        assert!(lock.admit(0x7046, t0));
        assert_eq!(send(&mut probe, &mut lock, t0), []);
        lock.release(0xB046);
        assert_eq!(send(&mut probe, &mut lock, t0), [(0x7046, 1)]);
        // the buy behind the talk waits for the talk's answer
        assert_eq!(send(&mut probe, &mut lock, t0), []);
        lock.release(0xB046);
        assert_eq!(send(&mut probe, &mut lock, t0), [(0x7034, 2), (0x7046, 3)]);
        // no answer this time: the lock gives the talk back after two seconds
        let later = t0 + Duration::from_secs(2);
        assert_eq!(lock.expire(later), Some(0x7046));
        assert_eq!(send(&mut probe, &mut lock, later), [(0x7046, 4)]);
        assert!(probe.frames.is_empty());
    }

    /// The opcodes the probe hands out at `now` seconds with `arrived` just in,
    /// the answer lock holding nothing.
    fn ready(probe: &mut OpcodeProbe, now: f64, arrived: &[u16]) -> Vec<u16> {
        probe
            .take_ready(&ResponseLock::default(), now, arrived)
            .into_iter()
            .map(|(opcode, _)| opcode)
            .collect()
    }

    /// The warnings `run` logs on this thread. `with_default`, never
    /// `set_default`: that also installs the process-wide `log` bridge.
    fn warnings(run: impl FnOnce()) -> Vec<String> {
        use std::sync::{Arc, Mutex};

        #[derive(Clone, Default)]
        struct Lines(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Lines {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.lock().expect("lines").extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let lines = Lines::default();
        let writer = lines.clone();
        let subscriber = bevy::log::tracing_subscriber::fmt()
            .with_max_level(Level::WARN)
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        bevy::log::tracing::subscriber::with_default(subscriber, run);
        let text = String::from_utf8(lines.0.lock().expect("lines").clone()).expect("utf-8");
        text.lines().map(str::to_string).collect()
    }

    /// A `wait` holds the frames behind it, tick after tick, until its reply
    /// or its deadline. Time is the `now` a test passes, so nothing sleeps.
    #[test]
    fn a_wait_holds_the_frames_behind_it_until_its_reply_or_its_deadline() {
        let mut probe = OpcodeProbe::parse("7060:aa,wait:B060:35,7062:bb");
        for (now, sent) in [(0.0, vec![0x7060]), (10.0, vec![]), (34.0, vec![])] {
            assert_eq!(
                ready(&mut probe, now, &[]),
                sent,
                "a frame behind the wait went out before its reply or its deadline (at {now} s)"
            );
        }
    }

    /// The opcode a wait names ends it, and every frame behind it goes out: the
    /// invitations after a party's first. It counts in the tick the frame
    /// before the wait went out as well, so a quick answer is not lost. A wait
    /// that comes first, the invitee's side, ends on it too.
    #[test]
    fn a_wait_ends_when_its_opcode_arrives() {
        let mut probe = OpcodeProbe::parse("7060:aa,wait:B060:35,7062:bb,7062:cc");
        assert_eq!(ready(&mut probe, 0.0, &[]), [0x7060]);
        assert_eq!(
            ready(&mut probe, 12.0, &[0xB060]),
            [0x7062, 0x7062],
            "the wait did not end when its opcode arrived"
        );

        let mut probe = OpcodeProbe::parse("7060:aa,wait:B060:35,7062:bb");
        assert_eq!(
            ready(&mut probe, 0.0, &[0xB060]),
            [0x7060, 0x7062],
            "the wait did not end when its opcode arrived in its frame's tick"
        );

        let mut probe = OpcodeProbe::parse("wait:3080:90,3080:0101");
        assert_eq!(ready(&mut probe, 0.0, &[]), Vec::<u16>::new());
        assert_eq!(
            ready(&mut probe, 20.0, &[0x3080]),
            [0x3080],
            "the wait that comes first did not end when its opcode arrived"
        );
    }

    /// A wait that comes first counts a reply that arrived before the probe
    /// started: the invitee's question may come while its probe still waits out
    /// its delay. Only the wait's own opcode counts, and its seconds run from
    /// the probe's start.
    #[test]
    fn a_leading_wait_counts_a_reply_that_came_before_the_probe_started() {
        let mut probe = OpcodeProbe::parse("wait:3080:90,3080:0101");
        probe.arrived_before_start(&[0xB062, 0x3080]);
        assert_eq!(
            ready(&mut probe, 5.0, &[]),
            [0x3080],
            "a wait that comes first missed its reply from before the probe started"
        );

        let mut probe = OpcodeProbe::parse("wait:3080:90,3080:0101");
        probe.arrived_before_start(&[0xB062]);
        for now in [5.0, 94.0] {
            assert_eq!(
                ready(&mut probe, now, &[]),
                Vec::<u16>::new(),
                "a wait that comes first ended before its opcode or its deadline (at {now} s)"
            );
        }
    }

    /// A reply that never comes ends the wait at its deadline: the frames
    /// behind it go out then, and one warning names the wait that ran out.
    #[test]
    fn a_wait_ends_at_its_deadline_and_says_so() {
        let mut probe = OpcodeProbe::parse("7060:aa,wait:B060:35,7062:bb");
        let mut sent = Vec::new();
        let lines = warnings(|| {
            for now in [0.0, 36.0, 40.0] {
                sent.push(ready(&mut probe, now, &[]));
            }
        });
        assert_eq!(
            sent,
            [vec![0x7060], vec![0x7062], vec![]],
            "the wait did not end at its deadline"
        );
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(
            lines[0].contains("PROBE wait for 0xB060 timed out after 35 s"),
            "{lines:?}"
        );
    }

    /// Nobody knows the uid of a drop beforehand, so the frame takes the one
    /// of the last drop as it goes out.
    #[test]
    fn a_body_takes_the_uid_of_the_last_drop() {
        let mut probe = OpcodeProbe::parse("7045:drop,wait:B045:5,7074:010201drop");
        let lock = ResponseLock::default();
        assert_eq!(
            probe.take_ready(&lock, 0.0, &[]),
            [(0x7045, Bytes::from_static(&[0; 4]))]
        );
        probe.last_drop = 0x0102_0304;
        assert_eq!(
            probe.take_ready(&lock, 1.0, &[0xB045]),
            [(0x7074, Bytes::from_static(&[1, 2, 1, 4, 3, 2, 1]))]
        );
    }

    /// Nor that of a pet, which stands in the middle of a body too.
    #[test]
    fn a_body_takes_the_uid_of_the_pet() {
        let mut probe = OpcodeProbe::parse("70C5:01mount09");
        probe.mount = 0x0102_0304;
        assert_eq!(
            probe.take_ready(&ResponseLock::default(), 0.0, &[]),
            [(0x70C5, Bytes::from_static(&[1, 4, 3, 2, 1, 9]))]
        );
    }

    /// A teleport is acknowledged, and the character data the server replays
    /// after it gets a second `GameReady`; without a teleport there is no
    /// second one. The order is the vSRO capture's (see `netcheck_game_ready`).
    #[test]
    fn a_teleport_is_acknowledged_and_its_replayed_stream_gets_a_second_game_ready() {
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_message::<GameReset>()
            .add_message::<CharacterDataEnd>()
            .add_systems(Update, netcheck_game_ready);
        let agent = app
            .world_mut()
            .spawn(AgentConnectionBundle::new(connection))
            .id();
        let sent = |app: &mut App| -> Vec<u16> {
            app.update();
            let connection = app.world().get::<SilkroadConnection>(agent);
            let queued = connection.expect("the connection").queued();
            queued.into_iter().map(|(opcode, _)| opcode).collect()
        };

        app.world_mut().write_message(CharacterDataEnd);
        assert_eq!(sent(&mut app), [0x3012]);
        app.world_mut().write_message(GameReset { region: 0x6a63 });
        assert_eq!(sent(&mut app), [0x34B6]);
        app.world_mut().write_message(CharacterDataEnd);
        assert_eq!(sent(&mut app), [0x3012]);
        app.world_mut().write_message(CharacterDataEnd);
        assert_eq!(sent(&mut app), Vec::<u16>::new());
    }

    /// The first attack goes out when the own character is untouchable no longer, although the
    /// select was confirmed before. What another character's body does is not about it.
    #[test]
    fn the_first_attack_waits_until_the_untouchable_time_is_over() {
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_message::<EntityStateUpdate>()
            .add_message::<SelectEntityResponse>()
            .insert_resource(ActionDriver {
                enabled: true,
                local_uid: Some(1),
                selected_uid: Some(2),
                ..Default::default()
            })
            .add_systems(Update, netcheck_attack_target);
        let agent = app
            .world_mut()
            .spawn(AgentConnectionBundle::new(connection))
            .id();
        let sent_after = |app: &mut App, unique_id: u32, value: u8| -> Vec<u16> {
            app.world_mut().write_message(EntityStateUpdate {
                unique_id,
                kind: STATE_KIND_BODY,
                value,
                unk_u8_00: None,
            });
            app.update();
            let connection = app.world().get::<SilkroadConnection>(agent);
            let queued = connection.expect("the connection").queued();
            queued.into_iter().map(|(opcode, _)| opcode).collect()
        };

        app.world_mut().write_message(SelectEntityResponse {
            result: 1,
            unique_id: 2,
            tail: Bytes::new(),
        });
        assert!(sent_after(&mut app, 1, BODY_STATE_UNTOUCHABLE).is_empty());
        assert!(sent_after(&mut app, 3, BODY_STATE_NONE).is_empty());
        assert_eq!(sent_after(&mut app, 1, BODY_STATE_NONE), [0x7074]);
    }

    /// Build `[u32 id][u16 region][f32 x][f32 y][f32 z][u16 heading]`.
    fn id_and_position(id: u32, region: u16, x: f32, y: f32, z: f32) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&id.to_le_bytes());
        v.extend_from_slice(&region.to_le_bytes());
        v.extend_from_slice(&x.to_le_bytes());
        v.extend_from_slice(&y.to_le_bytes());
        v.extend_from_slice(&z.to_le_bytes());
        v.extend_from_slice(&0u16.to_le_bytes());
        v
    }

    /// Two NPCs, 100 bytes (`packet_dump/0x3019.log`, 2026-08-10T18:19:22.552Z).
    const VSRO_NPCS: &str = "dd070000b8000000a861333375447f6f02c252487744b540000100b540010000\
        0000000000000000000000c8420002020103de070000b9000000a86166167544\
        7f6f02c2294c7744b540000100b5400100000000000000000000000000c84200\
        02020103";

    /// Three walking monsters, 165 bytes (`packet_dump/0x3019.log`,
    /// 2026-08-11T09:44:05.799Z).
    const VSRO_MONSTERS: &str = "8d07000077a00100a860220ba04458a89cc162f43d44676c0100a8600005edff\
        f70201000000000000410000b0410000c84200020105008d070000bba00100a8\
        60985dae44bf4423c284d03d448bcb0100a8607205d8fff70201000000000000\
        410000b0410000c84200020105008d070000d1a00100a8608bc6a944c7bff5c1\
        acae45445b5a0100a8604e05e2ff160301000000000000410000b0410000c842\
        0002010500";

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect()
    }

    /// `(unique id, kind)` of each record `resolver` reads from a group.
    fn read(hex: &str, count: u16, resolver: &impl RefResolver) -> Vec<(u32, SpawnKind)> {
        parse_group_spawn(&bytes(hex), true, count, resolver)
            .spawns
            .into_iter()
            .map(|e| (e.unique_id, e.kind))
            .collect()
    }

    fn two_npcs_three_monsters() -> [Vec<(u32, SpawnKind)>; 2] {
        let monster = SpawnKind::Monster { extra: None };
        [
            vec![(184, SpawnKind::Npc), (185, SpawnKind::Npc)],
            vec![
                (106_615, monster.clone()),
                (106_683, monster.clone()),
                (106_705, monster),
            ],
        ]
    }

    /// Two groups a vSRO server sent, read without the game tables: each
    /// settles on its length and reads as the tables read it. Measured over
    /// every captured vSRO group of NPCs or monsters (2026-11-16, 1207 frames),
    /// each settles so; a record nothing settles reads nothing
    /// (`entity_spawn::test::an_undecided_record_reads_nothing`).
    #[test]
    fn headless_spawns_are_read_only_where_the_batch_decides() {
        let got = [
            read(VSRO_NPCS, 2, &HeadlessResolver),
            read(VSRO_MONSTERS, 3, &HeadlessResolver),
        ];
        assert_eq!(got, two_npcs_three_monsters());
    }

    /// With the user's own tables the same two groups read the same.
    #[test]
    #[ignore = "reads the user's Media.pk2 (SRO_PK2_PATH, SRO_PATH or ./assets)"]
    fn with_game_data_the_captured_groups_read_the_same() {
        let data = GameData::load();
        assert!(data.0.is_some(), "no game data could be read");
        let got = [
            read(VSRO_NPCS, 2, &data.resolver()),
            read(VSRO_MONSTERS, 3, &data.resolver()),
        ];
        assert_eq!(got, two_npcs_three_monsters());
    }

    /// A single spawn (0x3015) is one record and a tail byte, and without game
    /// data that tail is what decides: one byte behind the NPC reading is an
    /// NPC's tail, two are a monster's rarity and its tail. Read as a
    /// one-record batch instead, the NPC came out a monster and the monster
    /// undecided, so the driver aimed at the NPC. The records are the first of
    /// each captured group above.
    #[test]
    fn a_single_spawn_without_game_data_makes_only_the_monster_a_target() {
        let mut app = App::new();
        app.add_message::<SingleEntitySpawn>()
            .add_message::<Packet>()
            .insert_resource(ActionDriver {
                enabled: true,
                ..Default::default()
            })
            .insert_resource(GameData(None))
            .add_systems(Update, netcheck_select_target);
        for (group, count) in [(VSRO_NPCS, 2), (VSRO_MONSTERS, 3)] {
            let group = bytes(group);
            // the records of each group are of one length
            let mut raw = group[..group.len() / count].to_vec();
            raw.push(0); // the single spawn's tail
            app.world_mut()
                .write_message(SingleEntitySpawn { raw: raw.into() });
        }
        app.update();
        let targets: Vec<u32> = app
            .world()
            .resource::<ActionDriver>()
            .candidates
            .iter()
            .map(|candidate| candidate.0)
            .collect();
        assert_eq!(targets, [106_615]);
    }

    /// A spawn group whose records straddle its two data packets, the second
    /// one a frame later, gives the target step every monster in it. Read per
    /// packet with the whole group's count, the step lost the record across the
    /// cut and everything behind it, with one warning per part (qa-lab run
    /// 03812bfd with `BENCH_GROUP_PART_BYTES=100`).
    #[test]
    fn a_group_split_across_packets_and_frames_gives_every_target() {
        let mut app = App::new();
        app.add_message::<SingleEntitySpawn>()
            .add_message::<Packet>()
            .insert_resource(ActionDriver {
                enabled: true,
                ..Default::default()
            })
            .insert_resource(GameData(None))
            .add_systems(Update, netcheck_select_target);
        let monsters = bytes(VSRO_MONSTERS);
        // three records of 55 bytes; the cut is inside the second
        let (first, second) = monsters.split_at(80);
        app.world_mut()
            .write_message(Packet::from(GroupEntitySpawnBegin { kind: 1, count: 3 }));
        app.world_mut()
            .write_message(Packet::from(GroupEntitySpawnData {
                raw: Bytes::copy_from_slice(first),
            }));
        app.update();
        app.world_mut()
            .write_message(Packet::from(GroupEntitySpawnData {
                raw: Bytes::copy_from_slice(second),
            }));
        app.world_mut()
            .write_message(Packet::from(GroupEntitySpawnEnd));
        app.update();

        let targets: Vec<u32> = app
            .world()
            .resource::<ActionDriver>()
            .candidates
            .iter()
            .map(|candidate| candidate.0)
            .collect();
        assert_eq!(targets, [106_615, 106_683, 106_705]);
    }

    /// #728's root cause, pinned: a CHARACTER_DATA body that offers more than
    /// one plausible position is REFUSED by the id-less scan
    /// (`packets/src/agent/character_data.rs:696-703` — "a second match means we
    /// can't tell the real spawn from a coincidence"). That is correct
    /// behaviour, and it is why the headless driver never started: on the live
    /// server the body (0x3013) beats `CelestialPosition` (0x3020) by ~20 ms, so
    /// the scan always ran without the id. The real 2026-08-16 body offers 46
    /// candidates; two are enough to reproduce it.
    #[test]
    fn a_body_without_the_unique_id_cannot_be_pinned() {
        let mut raw = vec![0u8; 8];
        raw.extend(id_and_position(119_948, 25_000, 800.0, 20.0, 900.0));
        raw.extend(id_and_position(4_242, 24_000, 700.0, 10.0, 600.0));
        let raw = Bytes::from(raw);

        assert!(parse_character_data(&raw, None).is_none());
        assert!(parse_character_data(&raw, Some(119_948)).is_some());
    }

    /// The fix: the body is kept and re-scanned when the id arrives, so the
    /// out-of-order arrival stops being fatal.
    #[test]
    fn the_stashed_body_is_pinned_once_the_unique_id_arrives() {
        let mut raw = vec![0u8; 8];
        raw.extend(id_and_position(119_948, 25_000, 800.0, 20.0, 900.0));
        raw.extend(id_and_position(4_242, 24_000, 700.0, 10.0, 600.0));
        let raw = Bytes::from(raw);

        let mut driver = ActionDriver {
            enabled: true,
            ..default()
        };
        // Body first, id unknown: refused, so the caller stashes it.
        assert!(!lock_position(&mut driver, &raw));
        assert!(!driver.pos_known);

        // CelestialPosition names the id; the retry succeeds.
        driver.local_uid = Some(119_948);
        assert!(lock_position(&mut driver, &raw));
        assert!(driver.pos_known);
        assert_eq!(driver.region, 25_000);
        assert_eq!(
            (driver.base_x, driver.base_y, driver.base_z),
            (800, 20, 900)
        );
    }

    /// A monster in the region south of the player can be nearer by its local
    /// coordinates and still farther in the world: the region grid decides.
    #[test]
    fn the_nearest_target_is_measured_on_the_region_grid() {
        let own = (25_000, 964.0, 369.0);
        let south = packets::region::region_id(0xA8, 0x60);
        let candidates = [
            (1, south, 964.0, 369.0), // locally 0 away, 1,920 in the world
            (2, 25_000, 1_100.0, 369.0),
        ];
        assert_eq!(nearest_candidate(&candidates, own), Some((2, 25_000)));

        // Live on the new server with its monsters (qa-lab, 2026-11-20): from
        // the start spot the local rule chose the monster in region 24745,
        // 738 locally and about 3,295 in the world, over the one 1,050 away
        // in the player's own region.
        let start = (25_000, 969.0, 1_419.0);
        let live = [(29, 24_745, 995.8, 680.8), (12_356, 25_000, 969.0, 369.0)];
        assert_eq!(nearest_candidate(&live, start), Some((12_356, 25_000)));
    }

    /// A gold pile our stub dropped (bench run 2026-11-20), as a single spawn.
    const STUB_GOLD_DROP: &str = "010000002B0000000000B000A86100407244000000000080B8430000000000";

    /// Only an item is a drop. In a two-client run on the new server, the
    /// second player walking into view after the attack was walked to as the
    /// loot; without game data a monster stands in for anything not an item.
    #[test]
    fn only_an_item_is_a_drop() {
        let read = |raw: &[u8]| {
            read_single_spawn(raw, &HeadlessResolver)
                .expect("reads to its end")
                .0
        };
        let gold = read(&bytes(STUB_GOLD_DROP));
        let mut monster = bytes(VSRO_MONSTERS)[..55].to_vec();
        monster.push(0); // the single spawn's tail
        let monster = read(&monster);
        assert!(is_drop(&gold, None));
        assert!(!is_drop(&gold, Some(gold.unique_id)));
        assert!(!is_drop(&monster, None));
    }
}

// ---------------------------------------------------------------------------
// Raw opcode probe (NETCHECK_PROBE=<opcode-hex>:<body-hex>[,<opcode>:<body>…])
//
// Idea: some questions about this server can only be answered by sending one
// exact frame and watching what comes back — #215's item-use gate is the
// standing example ("0x704C resets the connection, in any body form"), and that
// claim was last measured before the #454 body fix. A typed request cannot
// express the negative control the experiment needs (an opcode the server has
// no handler for at all), so this sends a frame built by hand: opcode + body
// bytes, encryption flag 0, exactly like the original's own sender.
//
// It starts `NETCHECK_PROBE_DELAY` seconds after the world join (default 5),
// sends the frames in order, and logs the wire bytes with a millisecond
// timestamp so the send can be lined up against the dumps and against a
// connection reset.
//
// An entry `wait:<opcode-hex>:<seconds>` holds the frames behind it until that
// opcode arrives, whatever its body. After the seconds it logs a line and goes
// on without it. The wait begins when the frame before it is sent, so a quick
// answer is not missed. One that comes first has no such frame: its seconds run
// from the probe's start, and an opcode that arrived since the agent connection
// counts, so a question asked while the probe waits out its delay is not lost:
// `7060:<body>,wait:B060:35,7062:<body>` sends the second invitation after the
// first one's answer, `wait:3080:90,3080:0101` accepts a petition once it comes.
//
// `drop` at the end of a body stands for the uid of the item that fell last, or
// 0 before one did: `7074:010201drop` picks it up. `mount` anywhere in one stands
// for that of the pet or transport the character called last: `70CB:00mount` gets
// off it.
// ---------------------------------------------------------------------------

/// A `wait:<opcode-hex>:<seconds>` entry: the frames behind it go out once
/// `opcode` has arrived, or after `secs` seconds, whichever comes first.
#[derive(Clone, Copy)]
struct Wait {
    opcode: u16,
    secs: u32,
}

impl Wait {
    /// What follows `wait:`, `<opcode-hex>:<seconds>`.
    fn parse(entry: &str) -> Self {
        let (op, secs) = entry.split_once(':').unwrap_or_else(|| {
            panic!("NETCHECK_PROBE: a wait needs <opcode>:<seconds>, got {entry:?}")
        });
        Self {
            opcode: probe_opcode(op),
            secs: secs
                .parse()
                .unwrap_or_else(|e| panic!("NETCHECK_PROBE: bad wait seconds {secs:?}: {e}")),
        }
    }
}

/// One frame of the probe, and the wait that begins when it goes out.
struct ProbeFrame {
    opcode: u16,
    body: Bytes,
    /// Where in the body the uid of the character's pet goes.
    mount: Option<usize>,
    /// Whether the uid of the last drop goes behind the body.
    drop: bool,
    wait: Option<Wait>,
}

/// An opcode as `NETCHECK_PROBE` writes it, in hex with or without `0x`.
fn probe_opcode(op: &str) -> u16 {
    u16::from_str_radix(op.trim_start_matches("0x"), 16)
        .unwrap_or_else(|e| panic!("NETCHECK_PROBE: bad opcode {op:?}: {e}"))
}

/// One parsed probe plus the schedule state for firing it.
#[derive(Resource, Default)]
struct OpcodeProbe {
    /// The frames not sent yet, in order.
    frames: Vec<ProbeFrame>,
    /// A wait that comes first: its seconds run from the probe's start.
    first_wait: Option<Wait>,
    /// Whether the opcode of `first_wait` arrived before the probe started.
    first_wait_met: bool,
    delay: f64,
    due: Option<f64>,
    /// The paired request the rest waits behind, once it went out.
    waiting_on: Option<u16>,
    /// The wait the rest is held behind, and the time it began, in seconds.
    waiting_for: Option<(Wait, f64)>,
    /// The uid of the item that fell last.
    last_drop: u32,
    /// The uid of the pet or transport that the character called last.
    mount: u32,
}

impl OpcodeProbe {
    /// Read `NETCHECK_PROBE` and its delay.
    fn from_env() -> Self {
        let Ok(spec) = env::var("NETCHECK_PROBE") else {
            return Self::default();
        };
        Self {
            delay: env::var("NETCHECK_PROBE_DELAY")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(5.0),
            ..Self::parse(&spec)
        }
    }

    /// The probe `spec` describes; an unparsable entry is a hard error rather
    /// than a silent skip — a probe that quietly did not fire would be read as
    /// "the server accepted it".
    fn parse(spec: &str) -> Self {
        let mut frames: Vec<ProbeFrame> = Vec::new();
        let mut first_wait = None;
        for entry in spec.split(',').filter(|s| !s.is_empty()) {
            if let Some(wait) = entry.strip_prefix("wait:") {
                let behind = frames.last_mut().map_or(&mut first_wait, |f| &mut f.wait);
                assert!(
                    behind.replace(Wait::parse(wait)).is_none(),
                    "NETCHECK_PROBE: {entry:?} follows another wait"
                );
                continue;
            }
            let (op, body) = entry.split_once(':').unwrap_or((entry, ""));
            let opcode = probe_opcode(op);
            let body = body.trim();
            let (body, drop) = match body.strip_suffix("drop") {
                Some(body) => (body, true),
                None => (body, false),
            };
            let (body, mount) = match body.split_once("mount") {
                Some((front, back)) => (format!("{front}{back}"), Some(front.len() / 2)),
                None => (body.to_owned(), None),
            };
            let bytes: Vec<u8> = (0..body.len())
                .step_by(2)
                .map(|i| {
                    u8::from_str_radix(&body[i..(i + 2).min(body.len())], 16)
                        .unwrap_or_else(|e| panic!("NETCHECK_PROBE: bad body {body:?}: {e}"))
                })
                .collect();
            frames.push(ProbeFrame {
                opcode,
                body: Bytes::from(bytes),
                mount,
                drop,
                wait: None,
            });
        }
        Self {
            frames,
            first_wait,
            ..Self::default()
        }
    }

    /// Notes what arrived before the probe started. A wait that comes first
    /// counts its opcode among it, so a reply the probe was not up for yet is
    /// not lost; nothing else is kept.
    fn arrived_before_start(&mut self, arrived: &[u16]) {
        if let Some(wait) = self.first_wait {
            self.first_wait_met |= arrived.contains(&wait.opcode);
        }
    }

    /// The frames to send now, in order: up to and including the next request
    /// of a pair the connection's [`ResponseLock`] holds, and none while that
    /// request still waits for its answer. A frame whose own request is held
    /// waits too. A frame with a wait ends the batch the same way until the
    /// wait is over. `arrived` are the opcodes received since the last call;
    /// the wait counts them from the call that sends the frame before it, or
    /// from the first call when it comes first.
    fn take_ready(&mut self, lock: &ResponseLock, now: f64, arrived: &[u16]) -> Vec<(u16, Bytes)> {
        if let Some(wait) = self.first_wait.take() {
            if !self.first_wait_met {
                self.waiting_for = Some((wait, now));
            }
        }
        if !self.wait_over(now, arrived)
            || self.waiting_on.is_some_and(|request| lock.held(request))
        {
            return Vec::new();
        }
        self.waiting_on = None;
        let mut ready = Vec::new();
        while let Some(frame) = self.frames.first() {
            if lock.held(frame.opcode) {
                break;
            }
            let frame = self.frames.remove(0);
            let ProbeFrame { opcode, wait, .. } = frame;
            let mut body = Vec::from(frame.body);
            if let Some(at) = frame.mount {
                body.splice(at..at, self.mount.to_le_bytes());
            }
            if frame.drop {
                body.extend(self.last_drop.to_le_bytes());
            }
            ready.push((opcode, body.into()));
            self.waiting_for = wait.map(|wait| (wait, now));
            let waiting = !self.wait_over(now, arrived);
            if ResponseLock::is_request(opcode) {
                self.waiting_on = Some(opcode);
                break;
            }
            if waiting {
                break;
            }
        }
        ready
    }

    /// Whether the wait in progress, if any, is over: its opcode is among the
    /// `arrived`, or its seconds are up, which is said once on the log. An
    /// over wait is dropped.
    fn wait_over(&mut self, now: f64, arrived: &[u16]) -> bool {
        let Some((wait, since)) = self.waiting_for else {
            return true;
        };
        if !arrived.contains(&wait.opcode) {
            if now < since + f64::from(wait.secs) {
                return false;
            }
            warn!(
                "netcheck: PROBE wait for {:#06X} timed out after {} s",
                wait.opcode, wait.secs
            );
        }
        self.waiting_for = None;
        true
    }
}

/// Fire the configured probe frames after the join has settled, in order.
///
/// A talk (`0x7046`) or a stall leave (`0x70B5`) ends a batch: the frames
/// behind it wait until the lock frees it, by its answer or after two seconds,
/// as they would behind the original's own send path. Fired all at once, the
/// lock held back every further talk, and a buy went out before the talk it
/// needs.
///
/// A `wait` ends a batch too. The opcodes that arrived are taken every tick,
/// before anything else, and handed to the probe. A wait counts those from the
/// send of the frame before it; one that comes first counts those since the
/// agent connection, also from before the probe starts.
fn netcheck_fire_probe(
    mut probe: ResMut<OpcodeProbe>,
    mut arrivals: ResMut<ArrivedOpcodes>,
    (mut spawns, mut pets): (MessageReader<SingleEntitySpawn>, MessageReader<PetData>),
    game_data: Res<GameData>,
    time: Res<Time>,
    conn: Query<&SilkroadConnection, With<AgentConnection>>,
    out: NetOut,
) {
    if let Some(pet) = pets.read().last() {
        probe.mount = pet.unique_id;
    }
    if probe.frames.iter().any(|frame| frame.drop) {
        let resolver = game_data.resolver();
        let spawns = spawns.read();
        let spawned = spawns.filter_map(|spawn| read_single_spawn(&spawn.raw, &resolver));
        let spawned = spawned.map(|(entity, _)| entity);
        if let Some(drop) = spawned.filter(|entity| is_drop(entity, None)).last() {
            probe.last_drop = drop.unique_id;
        }
    }
    let arrived = std::mem::take(&mut arrivals.0);
    if probe.frames.is_empty() {
        return;
    }
    let Ok(conn) = conn.single() else {
        return;
    };
    let now = time.elapsed_secs_f64();
    let delay = probe.delay;
    let due = *probe.due.get_or_insert(now + delay);
    if now < due {
        probe.arrived_before_start(&arrived);
        return;
    }
    let frames = probe.take_ready(&conn.response_lock, now, &arrived);
    if let (Some(request), false) = (probe.waiting_on, frames.is_empty()) {
        if !probe.frames.is_empty() {
            info!(
                "netcheck: PROBE holds {} frame(s) until {request:#06x} is answered",
                probe.frames.len()
            );
        }
    }
    for (opcode, data) in frames {
        info!(
            "netcheck: PROBE sending opcode {:#06x} body [{}] ({} bytes)",
            opcode,
            hexdump(&data, 64),
            data.len()
        );
        out.send_raw(opcode, data);
    }
}
