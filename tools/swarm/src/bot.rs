//! One bot: the log-in through the gateway and the agent, and the stay in the world.
//!
//! Idea: the same packets, in the same order, that `client/src/netcheck.rs` and
//! the real client send (shard list, `LoginRequest`, agent login, character
//! list, join, `GameReady`); the answers are read through `packets`. Whatever
//! comes after the join is the scene's business (`scene.rs`).

use std::collections::HashSet;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use packets::agent::chat::{chat_type, ChatRequest};
use packets::agent::prelude::{
    AgentLoginRequest, AgentLoginResponse, CharacterActionRequest, CharacterJoinRequest,
    CharacterJoinResponse, CharacterSelectionAction, CharacterSelectionActionRequest,
    CharacterSelectionActionResponse, EmoteRequest, GameReady, GameResetComplete, MovementRequest,
    CHARACTER_ACTION_SIT_STAND,
};
use packets::gateway::{ShardListRequest, ShardListResponse};
use packets::global::KeepAlive;
use packets::login::{LoginRequest, LoginResponse};
use packets::region::REGION_SIZE;
use packets::Packet;

use crate::ablauf::{Runner, PETITION};
use crate::accounts::{Account, Place};
use crate::fight::Fighter;
use crate::jobs::Worker;
use crate::link::{Link, LinkError};
use crate::probe::{self, Probe};
use crate::scene::{Action, CueAction, Rng, Scene, Start};
use crate::shops::Shopper;
use crate::skills::Pupil;

/// The opcodes a bot in the world reacts to; every other packet is only counted.
const CHARACTER_DATA_END: u16 = 0x34A6;
const GAME_RESET: u16 = 0x34B5;
/// An emote played by someone in sight; the first one starts a scene's clock (`start = "first_emote"`).
const EMOTE_UPDATE: u16 = 0x3091;
/// The bot's own animal; its first four bytes are the number `{mount}` stands for in a probe.
const PET_DATA: u16 = 0x30C8;

/// The content id the client falls back to when it cannot read the division info.
const CONTENT_ID: u8 = 22;
const STEP: Duration = Duration::from_secs(10);
/// A bot that sent nothing for this long sends a heartbeat (0x2002); the client
/// sends one every 5 s (`client/src/plugins/net/plugin.rs`). The server ends an
/// agent connection that is silent for 60 s (`AGENT_IDLE` in
/// `server/src/runtime.rs`), and a bot that only stands sends nothing else.
const KEEP_ALIVE: Duration = Duration::from_secs(5);

/// How long each part of the log-in took.
#[derive(Clone, Copy, Debug, Default)]
pub struct Timings {
    pub gateway: Duration,
    pub agent: Duration,
    pub join: Duration,
}

/// A bot in the world.
pub struct Bot {
    pub link: Link,
    pub name: String,
    pub timings: Timings,
    /// Its part in the scene's fight.
    pub fighter: Option<Fighter>,
    /// Its part in the scene's ablauf.
    pub ablauf: Option<Runner>,
    /// Its job.
    pub worker: Option<Worker>,
    /// Its part among those who cast every skill.
    pub pupil: Option<Pupil>,
    /// Its shopping.
    pub shopper: Option<Shopper>,
    rng: Rng,
    sitting: bool,
    chat_index: u8,
    number: usize,
    place: Option<Place>,
    probe: Probe,
    /// The opcodes that arrived since the probe's last frame went out.
    seen: HashSet<u16>,
    first_emote: Option<Instant>,
    mount: Option<[u8; 4]>,
    script: Vec<(Duration, CueAction)>,
    script_next: usize,
    /// How many frames it had sent when the count last changed, and when.
    quiet: (u64, Instant),
}

/// A fresh Diffie-Hellman value per connection, from the clock and the bot's number.
pub fn private_value(bot: u64, salt: u64) -> u32 {
    let mut x = bot
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(salt)
        .wrapping_add(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos() as u64),
        );
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    (x >> 16) as u32 | 1
}

/// The next packet `pick` takes, within `within`; the others are dropped.
fn expect<T>(
    link: &mut Link,
    within: Duration,
    mut pick: impl FnMut(Packet) -> Option<T>,
) -> Result<T, String> {
    let end = Instant::now() + within;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        match link.poll(left).map_err(|e: LinkError| e.to_string())? {
            None => return Err("no answer in time".to_owned()),
            Some((opcode, data)) => {
                if let Some(found) = Packet::deserialize(opcode, data).ok().and_then(&mut pick) {
                    return Ok(found);
                }
            }
        }
    }
}

fn send(link: &mut Link, packet: impl Into<Packet>) -> Result<(), String> {
    link.send(packet).map_err(|e| e.to_string())
}

impl Bot {
    /// Logs in and joins the first character of the account; returns when the
    /// server has the bot's `GameReady`. A failure names the part it fell in:
    /// the probe, the gateway, the agent or the join.
    pub fn enter(
        gateway: SocketAddr,
        account: &Account,
        number: usize,
        scene: &Scene,
    ) -> Result<Bot, String> {
        let mut part = "probe";
        Self::enter_in(&mut part, gateway, account, number, scene)
            .map_err(|why| format!("{part}: {why}"))
    }

    fn enter_in(
        part: &mut &'static str,
        gateway: SocketAddr,
        account: &Account,
        number: usize,
        scene: &Scene,
    ) -> Result<Bot, String> {
        let probe = Probe::new(probe::parse(&account.probe)?);
        *part = "gateway";
        let started = Instant::now();
        let mut link =
            Link::connect(gateway, private_value(number as u64, 1)).map_err(|e| e.to_string())?;
        send(&mut link, ShardListRequest)?;
        let shard = expect(&mut link, STEP, |p| match p {
            Packet::ShardListResponse(ShardListResponse { shards, .. }) => shards
                .iter()
                .find(|s| s.is_operating)
                .or(shards.first())
                .map(|s| s.id),
            _ => None,
        })?;
        send(
            &mut link,
            LoginRequest {
                content_id: CONTENT_ID,
                username: account.user.clone(),
                password: account.password.clone(),
                shard_id: shard,
            },
        )?;
        let info = expect(&mut link, STEP, |p| match p {
            Packet::LoginResponse(LoginResponse { login_info, .. }) => Some(login_info),
            _ => None,
        })?
        .ok_or("the gateway refused the login")?;
        let gateway_time = started.elapsed();
        drop(link);

        *part = "agent";
        let agent: SocketAddr = format!("{}:{}", info.agent_ip, info.agent_port)
            .parse()
            .map_err(|e| format!("agent address {}:{}: {e}", info.agent_ip, info.agent_port))?;
        let started = Instant::now();
        let mut link =
            Link::connect(agent, private_value(number as u64, 2)).map_err(|e| e.to_string())?;
        send(
            &mut link,
            AgentLoginRequest {
                token: info.agent_token,
                username: account.user.clone(),
                password: account.password.clone(),
                content_id: CONTENT_ID,
                mac_address: [0; 6],
            },
        )?;
        let ok = expect(&mut link, STEP, |p| match p {
            Packet::AgentLoginResponse(AgentLoginResponse { error_code, .. }) => Some(error_code),
            _ => None,
        })?;
        if let Some(code) = ok {
            return Err(format!("the agent refused the login: code {code}"));
        }
        send(
            &mut link,
            CharacterSelectionActionRequest {
                action: CharacterSelectionAction::List,
                name: None,
                create: None,
            },
        )?;
        let name = expect(&mut link, STEP, |p| match p {
            Packet::CharacterSelectionActionResponse(CharacterSelectionActionResponse {
                action: CharacterSelectionAction::List,
                characters,
                ..
            }) => Some(characters.and_then(|c| c.characters.into_iter().next().map(|c| c.name))),
            _ => None,
        })?
        .ok_or("the account has no character")?;
        let agent_time = started.elapsed();

        *part = "join";
        let started = Instant::now();
        send(
            &mut link,
            CharacterJoinRequest {
                character_name: name.clone(),
            },
        )?;
        let joined = expect(&mut link, STEP, |p| match p {
            Packet::CharacterJoinResponse(CharacterJoinResponse { result, .. }) => Some(result),
            _ => None,
        })?;
        if joined != 1 {
            return Err(format!("the join of {name} was refused: result {joined}"));
        }
        // The world follows as a stream; GameReady goes out once its last packet is in.
        let end = Instant::now() + STEP;
        let mut seen = HashSet::new();
        let mut mount = None;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match link.poll(left).map_err(|e| e.to_string())? {
                None => return Err("the world did not arrive".to_owned()),
                Some((CHARACTER_DATA_END, _)) => break,
                Some((opcode, data)) => {
                    seen.insert(opcode);
                    if opcode == PET_DATA && data.len() >= 4 {
                        mount = Some([data[0], data[1], data[2], data[3]]);
                    }
                }
            }
        }
        send(&mut link, GameReady)?;
        Ok(Bot {
            link,
            name,
            rng: Rng::new(number as u64),
            sitting: false,
            chat_index: 0,
            number,
            place: account.place,
            probe,
            seen,
            first_emote: None,
            mount,
            script: scene.script(number),
            script_next: 0,
            quiet: (0, Instant::now()),
            fighter: None,
            ablauf: None,
            worker: None,
            pupil: None,
            shopper: None,
            timings: Timings {
                gateway: gateway_time,
                agent: agent_time,
                join: started.elapsed(),
            },
        })
    }

    /// Reads for `wait`, answers what the server asks of every client, and
    /// returns how many packets came in. Silent for [`KEEP_ALIVE`], it first
    /// sends a heartbeat.
    pub fn listen(&mut self, wait: Duration) -> Result<u64, String> {
        if self.link.sent != self.quiet.0 {
            self.quiet = (self.link.sent, Instant::now());
        } else if self.quiet.1.elapsed() >= KEEP_ALIVE {
            send(&mut self.link, KeepAlive)?;
        }
        let before = self.link.received;
        let end = Instant::now() + wait;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.link.poll(left).map_err(|e| e.to_string())? {
                None => break,
                Some((opcode, data)) => {
                    self.seen.insert(opcode);
                    // Its part in the ablauf answers an invitation. The server turns a second answer down.
                    let answered = opcode == PETITION && self.ablauf.is_some();
                    if let Some(fighter) = self.fighter.as_mut().filter(|_| !answered) {
                        fighter.hear(Instant::now(), opcode, &data);
                    }
                    if let Some(ablauf) = &mut self.ablauf {
                        ablauf.hear(Instant::now(), opcode, &data);
                    }
                    if let Some(worker) = &mut self.worker {
                        worker.hear(Instant::now(), opcode, &data);
                    }
                    if let Some(pupil) = &mut self.pupil {
                        pupil.hear(Instant::now(), opcode, &data);
                    }
                    if let Some(shopper) = &mut self.shopper {
                        shopper.hear(Instant::now(), opcode, &data);
                    }
                    match opcode {
                        PET_DATA if data.len() >= 4 => {
                            self.mount = Some([data[0], data[1], data[2], data[3]])
                        }
                        GAME_RESET => send(&mut self.link, GameResetComplete)?,
                        CHARACTER_DATA_END => send(&mut self.link, GameReady)?,
                        EMOTE_UPDATE => {
                            self.first_emote.get_or_insert_with(Instant::now);
                        }
                        _ => {}
                    }
                }
            }
        }
        Ok(self.link.received - before)
    }

    /// What a bot does once, as it stands in the world: it faces the centre of the scene.
    pub fn start(&mut self, scene: &Scene) -> Result<(), String> {
        let (Some(at), true) = (self.place, scene.face_step > 0.0) else {
            return Ok(());
        };
        let (dx, dz) = (f64::from(scene.x) - at.x, f64::from(scene.z) - at.z);
        let length = dx.hypot(dz);
        if length < 1.0 {
            return Ok(());
        }
        let step = scene.face_step.min(length);
        let (x, z) = (
            (at.x + dx / length * step).round() as i32,
            (at.z + dz / length * step).round() as i32,
        );
        send(
            &mut self.link,
            MovementRequest::ToLocation {
                region: at.region,
                x,
                y: at.y.round() as i32,
                z,
            },
        )
    }

    /// The frames of the probe that are due.
    pub fn play_probe(&mut self, now: Instant) -> Result<(), String> {
        if self.probe.done() {
            return Ok(());
        }
        let seen = &self.seen;
        let frames = self
            .probe
            .ready(now, |opcode| seen.contains(&opcode), self.mount);
        if !frames.is_empty() {
            self.seen.clear();
        }
        for (opcode, body) in frames {
            self.link
                .send_frame(opcode, body)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// When the scene's clock began to run.
    fn signal(&self, scene: &Scene, ready: Option<Instant>) -> Option<Instant> {
        match scene.start {
            Start::Ready => ready,
            Start::FirstEmote => self.first_emote,
        }
    }

    /// What it does for its job now, and only else what it does in the fight: a blow would end
    /// what it began.
    pub fn fight(
        &mut self,
        now: Instant,
        scene: &Scene,
        ready: Option<Instant>,
    ) -> Result<(), String> {
        let signal = self.signal(scene, ready);
        let mut out = Vec::new();
        if let Some(pupil) = &mut self.pupil {
            out = pupil.act(now, signal);
        }
        if let Some(worker) = &mut self.worker {
            let foes = worker.foes(now);
            let fights = self.fighter.as_mut().is_some_and(|f| f.meets(now, foes));
            out = worker.act(now, signal, fights);
        }
        let foes = self.ablauf.as_ref().and_then(Runner::foes);
        if let Some((foes, fighter)) = foes.zip(self.fighter.as_mut()) {
            fighter.meets(now, foes);
        }
        if let Some(fighter) = self.fighter.as_mut().filter(|_| out.is_empty()) {
            out = fighter.act(now, signal);
        }
        for packet in out {
            send(&mut self.link, packet)?;
        }
        Ok(())
    }

    /// Its answers and the step of the ablauf that is due.
    pub fn play_ablauf(
        &mut self,
        now: Instant,
        scene: &Scene,
        ready: Option<Instant>,
    ) -> Result<(), String> {
        let signal = self.signal(scene, ready);
        let frames = self
            .ablauf
            .iter_mut()
            .flat_map(|a| a.act(now, scene, signal));
        for (opcode, body) in frames {
            self.link
                .send_frame(opcode, body)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// The step of its shopping that is due.
    pub fn shop(
        &mut self,
        now: Instant,
        scene: &Scene,
        ready: Option<Instant>,
    ) -> Result<(), String> {
        let signal = self.signal(scene, ready);
        let Some(shopper) = &mut self.shopper else {
            return Ok(());
        };
        if let Some((opcode, body)) = shopper.act(now, signal)? {
            let sent = self.link.send_frame(opcode, body);
            sent.map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// The cues of the script that are due, `start` seconds after which the clock runs.
    pub fn play_script(
        &mut self,
        now: Instant,
        scene: &Scene,
        ready: Option<Instant>,
    ) -> Result<(), String> {
        let Some(start) = self.signal(scene, ready) else {
            return Ok(());
        };
        while let Some((at, cue)) = self.script.get(self.script_next).cloned() {
            if now < start + at {
                break;
            }
            self.script_next += 1;
            match cue {
                CueAction::Emote(emote) => send(&mut self.link, EmoteRequest { emote })?,
                CueAction::Say(line) => self.say(line)?,
                CueAction::Sit if !self.sitting => self.toggle_sitting()?,
                CueAction::Stand if self.sitting => self.toggle_sitting()?,
                CueAction::Sit | CueAction::Stand => {}
            }
        }
        Ok(())
    }

    fn say(&mut self, line: String) -> Result<(), String> {
        self.chat_index = self.chat_index.wrapping_add(1);
        let request = ChatRequest {
            chat_type: chat_type::ALL,
            chat_index: self.chat_index,
            receiver: None,
            message: line,
        };
        send(&mut self.link, request)
    }

    /// The number of this bot in the order of the accounts.
    pub fn number(&self) -> usize {
        self.number
    }

    /// A random number of milliseconds in `0..=most`, to keep the bots' beats apart.
    pub fn jitter(&mut self, most: u64) -> u64 {
        u64::from(self.rng.next()) % (most + 1)
    }

    /// One decision of the scene, carried out.
    pub fn act(&mut self, scene: &Scene) -> Result<Action, String> {
        let action = scene.action(self.rng.next());
        match action {
            Action::Stand => {}
            Action::Walk => {
                if self.sitting {
                    self.toggle_sitting()?;
                }
                let (region, x, y, z) = walk_target(&mut self.rng, self.place, scene);
                let to = MovementRequest::ToLocation { region, x, y, z };
                send(&mut self.link, to)?;
            }
            Action::Sit => self.toggle_sitting()?,
            Action::Say => {
                let line = scene.say[self.rng.next() as usize % scene.say.len()].clone();
                self.say(line)?;
            }
            Action::Emote => {
                let emote = scene.emotes[self.rng.next() as usize % scene.emotes.len()];
                send(&mut self.link, EmoteRequest { emote })?;
            }
        }
        Ok(action)
    }

    fn toggle_sitting(&mut self) -> Result<(), String> {
        self.sitting = !self.sitting;
        send(
            &mut self.link,
            CharacterActionRequest {
                action: CHARACTER_ACTION_SIT_STAND,
            },
        )
    }
}

/// Where a walk of the beat goes: a spot within the radius of the scene's centre
/// or, when the scene says `own_place`, of the bot's own place; that one stays in
/// the place's region.
pub(crate) fn walk_target(
    rng: &mut Rng,
    place: Option<Place>,
    scene: &Scene,
) -> (u16, i32, i32, i32) {
    let dx = rng.between(-scene.radius, scene.radius);
    let radius_z = scene.radius_z.unwrap_or(scene.radius);
    let dz = rng.between(-radius_z, radius_z);
    match place.filter(|_| scene.own_place) {
        Some(at) => {
            let inside = |v: f64, d: i32| (v.round() as i32 + d).clamp(0, REGION_SIZE as i32 - 1);
            let y = at.y.round() as i32;
            (at.region, inside(at.x, dx), y, inside(at.z, dz))
        }
        None => (scene.region, scene.x + dx, scene.y, scene.z + dz),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WALK: &str = r#"
name = "w"
region = 25000
x = 969
y = 0
z = 1419
own_place = true
radius = 300
beat_ms = 2500

[weights]
walk = 1
"#;

    #[test]
    fn a_bot_with_its_own_place_walks_about_it_and_stays_in_its_region() {
        let scene = Scene::parse(WALK).unwrap();
        let place = Place {
            region: 24999,
            x: 1900.0,
            y: 5.0,
            z: 10.0,
        };
        let mut rng = Rng::new(3);
        for _ in 0..100 {
            let (region, x, y, z) = walk_target(&mut rng, Some(place), &scene);
            assert_eq!((region, y), (24999, 5));
            assert!((1600..1920).contains(&x), "{x}");
            assert!((0..=310).contains(&z), "{z}");
        }
        assert_eq!(walk_target(&mut rng, None, &scene).0, 25000);
    }
}
