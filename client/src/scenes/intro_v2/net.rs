use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui::{InteractionDisabled, Pressed};
use bevy::ui_widgets::Activate;
use crossbeam::channel::{Receiver, TryRecvError};
use mac_address::get_mac_address;

use packets::agent::{describe_agent_auth_error, AgentLoginRequest, AgentLoginResponse};
use packets::login::{LoginFailure, LoginRequest, LoginResponse};
use packets::Packet;

use crate::net::connection::{PendingConnection, SilkroadConnection};
use crate::plugins::config::division::DivisionInfo;
use crate::plugins::config::ClientConfig;
use crate::plugins::net::agent::AgentConnectionBundle;
use crate::plugins::net::gateway::systems::init_gateway_service;
use crate::plugins::net::gateway::{GatewayConnection, GatewayConnectionStatus};
use crate::plugins::net::plugin::{networking_enabled, NetworkState};
use crate::plugins::settings::options::GameOptions;
use crate::plugins::textdata::ClientUiStrings;

use super::assets::IntroV2Assets;
use super::chrome::InfoTextV2Update;
use super::error_text::login_failure_line;
use super::fade::{FadeToBlack, FadeToBlackTimer};
use super::login_form::{ConnectButton, IdInput, PwInput};
use super::server_select::SelectedShardV2;
use super::IntroV2State;

/// The credentials used to log in, set by [`on_connect_activate`] from the form
/// inputs (or by dev_fast_login from config). [`on_gateway_login_response`] reads
/// them for the follow-up agent login instead of re-reading the widgets, which
/// lets dev_fast_login drive the flow without touching the `EditableText` inputs.
#[derive(Resource, Clone)]
pub struct LoginCredentials {
    pub username: String,
    pub password: String,
}

/// Clears the disabled state left on the Connect button by
/// [`on_connect_activate`] when the login form is (re-)entered, e.g. after
/// cancelling out of the character selection. Also strips a stale `Pressed`:
/// the button's release observer skips its removal on disabled buttons, which
/// would leave the press art stuck.
pub fn reenable_connect_button(
    query: Query<
        Entity,
        (
            With<ConnectButton>,
            Or<(With<InteractionDisabled>, With<Pressed>)>,
        ),
    >,
    mut commands: Commands,
) {
    for entity in query.iter() {
        commands
            .entity(entity)
            .remove::<(InteractionDisabled, Pressed)>();
    }
}

/// The original's row for a gateway connection that has ended
/// (`textuisystem.txt:97`), and its shipped English for a player without the
/// data.
const GATEWAY_ENDED_KEY: &str = "UILM_MSG_SERVICE_GATEWAY_CONNECT";
const GATEWAY_ENDED_FALLBACK: &str = "Connection to the server has ended. Please try again later.";

/// Our own words: no `textuisystem.txt` row asks for a server —
/// `UIIT_STT_SERVER_SELECT` (`:5337`) is an unfilled `0`.
const SELECT_A_SERVER_FIRST: &str = "Select a server first (the Server row's list button).";

/// `Activate` observer of the Connect button: sends the gateway login
/// request. Port of the old `on_connect_button_clicked_system`.
///
/// A click that cannot be sent says what it lacks. The original leaves it
/// silent, and a button that does nothing at all was the playtest report
/// (deliberate deviation, ADR 0009). The gateway comes first: without it no
/// shard list arrives, so asking for a server would point at an empty list.
pub fn on_connect_activate(
    activate: On<Activate>,
    id_query: Query<&EditableText, With<IdInput>>,
    pw_query: Query<&EditableText, With<PwInput>>,
    mut info_text_writer: MessageWriter<InfoTextV2Update>,
    selected_shard: Res<SelectedShardV2>,
    gateway_query: Query<&SilkroadConnection, With<GatewayConnection>>,
    assets: Res<IntroV2Assets>,
    division: Res<DivisionInfo>,
    options: Res<GameOptions>,
    ui_strings: Res<ClientUiStrings>,
    config: Option<Res<ClientConfig>>,
    mut commands: Commands,
) {
    let Ok(id_input) = id_query.single() else {
        return;
    };
    let Ok(pw_input) = pw_query.single() else {
        return;
    };

    let username = id_input.value().to_string().trim().to_string();
    let password = pw_input.value().to_string().trim().to_string();

    // When the server drops the gateway socket (seen in a playtest after an
    // `already connected` refusal), nothing rebuilds it while the player stays
    // here: `init_gateway_service` runs on entering this screen. So the click
    // starts it again. It returns early while a connection or a connect in
    // flight exists, and it is gated like its `OnEnter` call in `mod.rs`.
    let Ok(connection) = gateway_query.single() else {
        info_text_writer.write(InfoTextV2Update(
            ui_strings.get_message_or(GATEWAY_ENDED_KEY, GATEWAY_ENDED_FALLBACK),
        ));
        if networking_enabled(config) {
            commands.run_system_cached(init_gateway_service);
        }
        return;
    };

    let Some(shard_id) = selected_shard.0 else {
        info_text_writer.write(InfoTextV2Update(SELECT_A_SERVER_FIRST.to_string()));
        return;
    };

    // Remembered for the follow-up agent login (see `on_gateway_login_response`).
    commands.insert_resource(LoginCredentials {
        username: username.clone(),
        password: password.clone(),
    });

    info!("[Login] user = {}, shard_id = {}", username, shard_id);
    // Also clear Pressed: the button's release observer won't remove it once
    // the button is disabled, leaving the press art stuck.
    commands
        .entity(activate.entity)
        .insert(InteractionDisabled)
        .remove::<Pressed>();
    if let Some(playback) = options.audio.fx_playback() {
        commands.spawn((AudioPlayer::new(assets.sound_error.clone()), playback));
    }
    info_text_writer.write(InfoTextV2Update(String::from(
        "...Requesting user confirmation...",
    )));

    let frame = Packet::from(LoginRequest {
        content_id: division.content_id,
        username,
        password,
        shard_id,
    })
    .into();

    if let Err(e) = connection.get_sender().send(frame) {
        error!("failed to send frame: {}", e.0);
    }
}

/// Surfaces an asynchronous gateway connect failure as intro info text. Because
/// the connect runs off-thread, the failure can arrive after the login form is
/// already visible; this runs both on login-form entry (to show a failure that
/// was already pending) and whenever [`GatewayConnectionStatus`] changes.
pub fn surface_gateway_error(
    status: Res<GatewayConnectionStatus>,
    mut info_text_writer: MessageWriter<InfoTextV2Update>,
) {
    if let GatewayConnectionStatus::Failed(msg) = &*status {
        info_text_writer.write(InfoTextV2Update(msg.clone()));
    }
}

/// Handles the gateway's login response: surfaces errors on the info text or
/// opens the agent connection. Port of the old `on_gateway_login_response`.
pub fn on_gateway_login_response(
    mut event_reader: MessageReader<LoginResponse>,
    mut info_text_writer: MessageWriter<InfoTextV2Update>,
    mut commands: Commands,
    mut network_state: ResMut<NetworkState>,
    credentials: Option<Res<LoginCredentials>>,
    gateway_query: Query<Entity, With<GatewayConnection>>,
    connect_button_query: Query<Entity, With<ConnectButton>>,
    division: Res<DivisionInfo>,
    ui_strings: Res<ClientUiStrings>,
) {
    let Some(credentials) = credentials else {
        return;
    };

    let Some(res) = event_reader.read().next() else {
        return;
    };

    let Ok(gateway_entity) = gateway_query.single() else {
        return;
    };

    let Ok(connect_button) = connect_button_query.single() else {
        return;
    };

    let username = credentials.username.clone();
    let password = credentials.password.clone();

    if let Some(err) = &res.login_error {
        commands
            .entity(connect_button)
            .remove::<InteractionDisabled>();
        error!("[Login Error]: {:?}", err);
        if let Some(blocked_err) = &err.account_blocked_err {
            if let Some(ban_info) = &blocked_err.ban_info {
                info_text_writer.write(InfoTextV2Update(ban_info.reason.clone()));
            }
        }

        if let Some(wrong_attempt) = &err.wrong_attempt {
            let msg = format!(
                "Password entry has failed {} out of {} times.",
                wrong_attempt.cur_attempts, wrong_attempt.max_attempts
            );
            info_text_writer.write(InfoTextV2Update(msg));
        }

        // Codes with a payload rendered their own message above; the rest now
        // read the original's own row for the code instead of our prose.
        match err.failure() {
            LoginFailure::WrongPassword(_) | LoginFailure::Blocked(_) => {}
            _ => {
                if let Some(line) = login_failure_line(&ui_strings, err.error_code) {
                    info_text_writer.write(InfoTextV2Update(line));
                }
            }
        }
    } else if let Some(info) = res.login_info.clone() {
        commands.entity(gateway_entity).despawn();
        network_state.gateway = false;

        // Both the agent connect (TCP + handshake) and the MAC lookup (an adapter
        // enumeration on Windows) block; run inline here they froze the frame for
        // ~0.6 s at login. `poll_agent_login` finishes the handoff once both land.
        commands.spawn((
            PendingAgentLogin {
                connection: SilkroadConnection::connect_async(&format!(
                    "{}:{}",
                    info.agent_ip, info.agent_port
                )),
                mac: spawn_mac_lookup(),
                mac_address: None,
                token: info.agent_token,
                username,
                password,
                content_id: division.content_id,
            },
            Name::from("AgentLogin (connecting)"),
        ));
    } else {
        // Result 3 brings the server's own sentence, any other value nothing.
        warn!("the gateway answered the login with result {}", res.result);
        commands
            .entity(connect_button)
            .remove::<InteractionDisabled>();
        let line = match &res.custom {
            Some(custom) => custom.message.clone(),
            None => "The server refused the login.".to_string(),
        };
        info_text_writer.write(InfoTextV2Update(line));
    }
}

/// An agent-server handoff in flight: the connect + handshake and the MAC lookup
/// both run on worker threads, and [`poll_agent_login`] sends the
/// [`AgentLoginRequest`] once both have delivered. Kept on its own entity rather
/// than on an [`AgentConnection`](crate::plugins::net::agent::AgentConnection)
/// so nothing that queries agent connections ever sees one without its socket.
#[derive(Component)]
pub struct PendingAgentLogin {
    connection: PendingConnection,
    mac: Receiver<[u8; 6]>,
    mac_address: Option<[u8; 6]>,
    token: u32,
    username: String,
    password: String,
    content_id: u8,
}

/// Looks up the local MAC address on a worker thread. A machine without one
/// (or a failed lookup) sends zeros, as the headless net-check client does.
fn spawn_mac_lookup() -> Receiver<[u8; 6]> {
    let (tx, rx) = crossbeam::channel::bounded(1);
    let spawned = std::thread::Builder::new()
        .name("sro-mac-lookup".to_string())
        .spawn(move || {
            let mac = get_mac_address().ok().flatten().map(|m| m.bytes());
            if mac.is_none() {
                warn!("no MAC address found; sending zeros in the agent login");
            }
            let _ = tx.send(mac.unwrap_or([0; 6]));
        });
    if spawned.is_err() {
        // The closure (and `tx`) was dropped; `poll_agent_login` sees the
        // disconnect and falls back to zeros instead of waiting forever.
        warn!("failed to spawn the MAC lookup thread");
    }
    rx
}

/// Completes a [`PendingAgentLogin`]: once the MAC is known and the agent
/// connection is established, sends the agent login and replaces the pending
/// entity with the [`AgentConnectionBundle`].
pub fn poll_agent_login(
    mut pending: Query<(Entity, &mut PendingAgentLogin)>,
    mut network_state: ResMut<NetworkState>,
    mut info_text_writer: MessageWriter<InfoTextV2Update>,
    mut commands: Commands,
) {
    for (entity, mut login) in pending.iter_mut() {
        if login.mac_address.is_none() {
            login.mac_address = match login.mac.try_recv() {
                Ok(mac) => Some(mac),
                Err(TryRecvError::Empty) => continue,
                Err(TryRecvError::Disconnected) => Some([0; 6]),
            };
        }
        let Some(result) = login.connection.poll() else {
            continue;
        };
        commands.entity(entity).despawn();
        let conn = match result {
            Ok(conn) => conn,
            Err(err) => {
                error!("failed to connect to agent server: {}", err);
                info_text_writer.write(InfoTextV2Update(format!(
                    "Failed to connect to server: {err}"
                )));
                continue;
            }
        };
        network_state.agent = true;
        let frame = Packet::from(AgentLoginRequest {
            token: login.token,
            username: std::mem::take(&mut login.username),
            password: std::mem::take(&mut login.password),
            content_id: login.content_id,
            mac_address: login.mac_address.unwrap_or([0; 6]),
        })
        .into();
        if let Err(e) = conn.get_sender().send(frame) {
            error!("failed to send frame: {}", e.0);
        }
        commands.spawn(AgentConnectionBundle::new(conn));
    }
}

/// On successful agent login, fade to black and enter character selection.
/// Port of the old `on_agent_login_response`.
pub fn on_agent_login_response(
    mut reader: MessageReader<AgentLoginResponse>,
    mut info_text_writer: MessageWriter<InfoTextV2Update>,
    mut fade_writer: MessageWriter<FadeToBlack>,
    connect_button_query: Query<Entity, With<ConnectButton>>,
    mut commands: Commands,
) {
    for res in reader.read() {
        if let Some(e) = &res.error_code {
            error!("[Agent]: Login failed because of {:?}", e);
            // A failed agent login used to end here. The screen then kept the
            // "requesting user confirmation" line and a Connect button that
            // stays disabled — the re-enable lives in the *gateway* branch,
            // and the gateway login had succeeded. Nothing but Alt+F4 got the
            // player out, while the headless netcheck named the code all
            // along.
            info_text_writer.write(InfoTextV2Update(format!(
                "Login to the game server failed: {}.",
                describe_agent_auth_error(*e)
            )));
            if let Ok(connect_button) = connect_button_query.single() {
                commands
                    .entity(connect_button)
                    .remove::<InteractionDisabled>();
            }
        } else {
            info_text_writer.write(InfoTextV2Update(String::new()));
            commands.insert_resource(FadeToBlackTimer::to(IntroV2State::CharacterList));
            fade_writer.write(FadeToBlack);
        }
    }
}

/// Enter presses Connect on the login form.
///
/// IDEA. The same trick the HUD uses for its dialogs (`hud::focus`): the key
/// does not re-implement what the button does, it triggers `Activate` on the
/// button itself. Connect already carries the whole login path, so the key and
/// the click cannot drift apart. Without this the pre-game had exactly one
/// key handler in fourteen files, and the tab ring could not reach Connect at
/// all — you could not log in without a mouse.
pub fn enter_presses_connect(
    keys: Res<ButtonInput<KeyCode>>,
    connect_button: Query<Entity, (With<ConnectButton>, Without<InteractionDisabled>)>,
    mut commands: Commands,
) {
    if !keys.just_pressed(KeyCode::Enter) && !keys.just_pressed(KeyCode::NumpadEnter) {
        return;
    }
    let Ok(entity) = connect_button.single() else {
        return;
    };
    commands.trigger(Activate { entity });
}

#[cfg(test)]
mod login_deadend_test {
    use super::*;

    /// The dead end this slice closes: a failed agent login used to leave the
    /// Connect button disabled, because the only re-enable sits in the gateway
    /// branch — and the gateway login had succeeded. Asserting the message
    /// path here would need a full app; what is worth pinning is that every
    /// code the client can receive produces a line with content, so the player
    /// never gets an empty info bar in place of a frozen one.
    #[test]
    fn every_agent_auth_code_names_something() {
        for code in 0u8..=16 {
            let text = describe_agent_auth_error(code);
            assert!(!text.is_empty(), "code {code} has no description");
        }
        // The three the packet crate classifies, so a renamed arm shows up here
        // rather than silently degrading to "unknown error" on screen.
        assert_eq!(describe_agent_auth_error(3), "already connected");
        assert_eq!(describe_agent_auth_error(4), "server full");
        assert_eq!(describe_agent_auth_error(5), "IP limit reached");
        assert_eq!(describe_agent_auth_error(2), "unknown error");
    }
}

#[cfg(test)]
mod connect_click_test {
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, Mutex, RwLock};

    use bevy::ecs::message::Messages;
    use packets::login::CustomError;
    use sro_net::security::SilkroadSecurityState;

    use super::*;

    /// `textuisystem.txt:97` in the file's own format, with a sentence of its
    /// own: the line can only have come through the key.
    const GATEWAY_ROW: &str =
        "1\tUILM_MSG_SERVICE_GATEWAY_CONNECT\t\t\t\t\t\t\t\tThe gateway row, from the data.\r\n";
    const GATEWAY_LINE: &str = "The gateway row, from the data.";

    /// The login form as the click sees it, without a gateway; each test adds
    /// the connection state it is about.
    fn login_form(shard: Option<u16>, networking: bool) -> (App, Entity) {
        let mut config = ClientConfig::from_file(
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../config.example")
                .to_str()
                .expect("the example path is utf-8"),
        )
        .expect("config.example.yaml matches ClientConfig");
        config.network_settings.enabled = networking;
        // Fails while parsing, without DNS or a socket, so a connect the click
        // starts never leaves the test.
        config.network_settings.gateway_address = Some("not-an-addr".to_string());

        let mut app = App::new();
        app.add_message::<InfoTextV2Update>()
            .init_resource::<IntroV2Assets>()
            .init_resource::<GameOptions>()
            .init_resource::<DivisionInfo>()
            .init_resource::<GatewayConnectionStatus>()
            .insert_resource(ClientUiStrings::from_tsv(GATEWAY_ROW))
            .insert_resource(SelectedShardV2(shard))
            .insert_resource(config);
        app.world_mut()
            .spawn((IdInput, EditableText::new("admin4")));
        app.world_mut().spawn((PwInput, EditableText::new("1234")));
        let connect = app
            .world_mut()
            .spawn(ConnectButton)
            .observe(on_connect_activate)
            .id();
        (app, connect)
    }

    /// A gateway whose connection is live as far as the click can tell: a
    /// loopback socket nobody reads, and the channels `establish` makes. The
    /// listener is handed back so the peer stays open while the test runs.
    fn spawn_live_gateway(world: &mut World) -> (Entity, TcpListener) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
        let stream = TcpStream::connect(listener.local_addr().expect("listener addr"))
            .expect("connect to the loopback listener");
        let (i_sender, i_receiver) = crossbeam::channel::unbounded();
        let (o_sender, o_receiver) = crossbeam::channel::unbounded();
        let (dc_sender, dc_receiver) = crossbeam::channel::bounded(1);
        let connection = SilkroadConnection {
            security: Arc::new(RwLock::new(SilkroadSecurityState::new())),
            i_receiver,
            i_sender,
            o_receiver,
            o_sender,
            dc_receiver,
            dc_sender,
            stream: Arc::new(Mutex::new(stream)),
            read_buf: Vec::new(),
            write_buf: Vec::new(),
            peer: String::new(),
            response_lock: Default::default(),
        };
        (world.spawn((connection, GatewayConnection)).id(), listener)
    }

    /// Clicks Connect and applies what the observer queued.
    fn click(app: &mut App, connect: Entity) {
        app.world_mut().trigger(Activate { entity: connect });
        app.world_mut().flush();
    }

    fn lines(app: &App) -> Vec<String> {
        app.world()
            .resource::<Messages<InfoTextV2Update>>()
            .iter_current_update_messages()
            .map(|line| line.0.clone())
            .collect()
    }

    fn gateways(app: &mut App) -> usize {
        let mut query = app
            .world_mut()
            .query_filtered::<(), With<GatewayConnection>>();
        query.iter(app.world()).count()
    }

    fn connecting(app: &App) -> bool {
        matches!(
            app.world().resource::<GatewayConnectionStatus>(),
            GatewayConnectionStatus::Connecting
        )
    }

    /// The playtest report: the gateway socket is gone, the player clicks
    /// Connect and nothing happens at all. Now the click names the missing
    /// connection and starts the connect again — with or without a server,
    /// because without a gateway no shard list arrives to pick one from.
    #[test]
    fn a_click_without_a_gateway_says_so_and_reconnects() {
        for shard in [None, Some(64)] {
            let (mut app, connect) = login_form(shard, true);
            click(&mut app, connect);
            assert_eq!(lines(&app), [GATEWAY_LINE], "shard {shard:?}");
            assert_eq!(gateways(&mut app), 1, "no connect started, shard {shard:?}");
            assert!(connecting(&app), "shard {shard:?}");
        }

        // Networking off: still said, but nothing started. The poller ships
        // with `GatewayPlugin`, so the status would hang on `Connecting`.
        let (mut app, connect) = login_form(Some(64), false);
        click(&mut app, connect);
        assert_eq!(lines(&app), [GATEWAY_LINE]);
        assert_eq!(gateways(&mut app), 0);
        assert!(!connecting(&app));
    }

    /// The line `server_select` and `mod.rs` quote, which nothing wrote.
    #[test]
    fn a_click_without_a_server_says_so() {
        let (mut app, connect) = login_form(None, true);
        let _gateway = spawn_live_gateway(app.world_mut());
        click(&mut app, connect);
        assert_eq!(lines(&app), [SELECT_A_SERVER_FIRST]);
        assert_eq!(gateways(&mut app), 1);
        assert!(!connecting(&app));
    }

    /// Negative control: with gateway and server the click says neither line,
    /// starts no connect, and the login request is what leaves.
    #[test]
    fn a_click_with_gateway_and_server_only_sends_the_login() {
        let (mut app, connect) = login_form(Some(64), true);
        let (gateway, _peer) = spawn_live_gateway(app.world_mut());
        click(&mut app, connect);
        let lines = lines(&app);
        assert!(
            !lines
                .iter()
                .any(|line| line == GATEWAY_LINE || line == SELECT_A_SERVER_FIRST),
            "{lines:?}"
        );
        assert_eq!(gateways(&mut app), 1);
        assert!(!connecting(&app));
        let sent = app
            .world()
            .get::<SilkroadConnection>(gateway)
            .expect("the gateway is still live")
            .o_receiver
            .try_recv();
        assert!(sent.is_ok(), "the login request was not sent");
    }

    /// An answer that is neither a session nor an error used to take the client
    /// down. Result 3 shows the server's own sentence, any other value ours; the
    /// gateway stays and the button works again.
    #[test]
    fn an_answer_without_a_session_is_shown_and_frees_the_button() {
        let closed = CustomError {
            unk_u8_0: 0,
            unk_u8_1: 0,
            message: "Closed for an hour.".to_string(),
            unk_u16: 0,
        };
        for (result, custom, expected) in [
            (3, Some(closed), "Closed for an hour."),
            (4, None, "The server refused the login."),
        ] {
            let (mut app, connect) = login_form(Some(64), true);
            let _gateway = spawn_live_gateway(app.world_mut());
            app.add_message::<LoginResponse>()
                .init_resource::<NetworkState>()
                .insert_resource(LoginCredentials {
                    username: "admin4".to_string(),
                    password: "1234".to_string(),
                })
                .add_systems(Update, on_gateway_login_response);
            app.world_mut()
                .entity_mut(connect)
                .insert(InteractionDisabled);
            app.world_mut().write_message(LoginResponse {
                result,
                login_info: None,
                login_error: None,
                custom,
            });
            app.update();

            assert_eq!(lines(&app), [expected], "result {result}");
            assert_eq!(gateways(&mut app), 1, "result {result}");
            let button = app.world().entity(connect);
            assert!(!button.contains::<InteractionDisabled>(), "result {result}");
        }
    }
}
