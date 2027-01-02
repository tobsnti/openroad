//! The ablauf of a scene: what the bots of a role do one after another, the way
//! a player founds a party, asks others in, talks in it and leaves.
//!
//! Idea: a role (`[[ablauf]]`) picks its bots as a cue does and lists steps: a
//! request of the client, a wait for a packet, or a pause. A bot waits for the
//! answer to a step before its next one and counts how it went: done (and how
//! long it took), refused (and the server's code), no answer within [`WITHIN`],
//! or no such bot. A refusal is the request's opcode plus 0x4000 with a 2 and a
//! code, as everywhere in the protocol; what says "done" is named per step,
//! since the server answers a founding itself but an invitation only by telling
//! the party who came, and then it has to be the bot that was asked. Steps name
//! other bots by their distance in the order of the accounts; the unique ids
//! and names are in one table that all bots share ([`Board`]). Asked into a party, an academy, a guild, a union or a war a bot says yes, to any
//! other question no. What else a bot does in a party is in [`crate::groups`], in an academy in
//! [`crate::academies`], in a guild in [`crate::guilds`].

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use packets::agent::barena::{ArenaGame, ArenaKind, ArenaRequest};
use packets::agent::chat::{chat_type, ChatRequest};
use packets::agent::flagwar::FlagWarRequest;
use packets::agent::ingame::{
    InviteResponse, PARTY_SETUP_EXP_SHARED, PARTY_SETUP_ITEM_SHARED, PETITION_ACADEMY,
    PETITION_GUILD, PETITION_GUILD_WAR, PETITION_PARTY_CREATION, PETITION_PARTY_INVITATION,
    PETITION_UNION,
};
use packets::agent::party::PartyCreationRequest;
use packets::Packet;
use serde::Deserialize;

use crate::academies::{AcademyStep, Membership};
use crate::groups::{Admin, Goes, Group, PartyStep, WAITS};
use crate::guilds::{Guild, GuildStep};
use crate::scene::{picks, Scene};
use crate::sieges::{Siege, SiegeStep, Sieges};
use crate::worlds::{Visitor, WorldStep, Worlds};

/// Leads with the bot's own unique id; it comes right after the world
/// (`server/src/features/travel/loading.rs`).
const OWN_ID: u16 = 0x3020;
/// A question to the bot, its kind in the first byte.
pub const PETITION: u16 = 0x3080;
/// What says that a request went through: an opcode and the first bytes it may
/// lead with, [`ANY`] for every packet of the opcode. The founder hears 0xB060
/// with a 1, who talks 0xB025 with a 1 (`server/src/features/chat/mod.rs`).
const FOUNDED: Done = (0xB060, &[1]);
const SAID: Done = (0xB025, &[1]);
const ANY: &[u8] = &[];
/// Who registers for a round hears yes and no in one notice: a 0, or why it may not
/// (`ArenaNotice`, `FlagWarNotice`).
const NOTICE: &[u8] = &[0xFF];
const ARENA: Done = (0x34D2, NOTICE);
const FLAG_WAR: Done = (0x34B1, NOTICE);
/// No packet says so: [`Group`], [`Membership`], [`Guild`], [`Siege`] or [`Visitor`] says whether its
/// step is done.
const GROUP: Done = (0, ANY);
/// Longer than the server lets a question wait (30 s, `server/src/question.rs`),
/// so that its refusal is still counted.
pub const WITHIN: Duration = Duration::from_secs(35);
/// Experience and items shared: only with the experience shared does a party
/// take eight.
pub const SETUP: u8 = PARTY_SETUP_EXP_SHARED | PARTY_SETUP_ITEM_SHARED;

type Done = (u16, &'static [u8]);
/// An opcode and a body, as `Link::send_frame` takes them.
pub type Frame = (u16, Bytes);

pub fn frame(packet: impl Into<Packet>) -> Frame {
    packet.into().into_serialize()
}

/// How a step is counted that the server refused with this code.
pub fn refusal(code: u16) -> String {
    format!("refused {code:#06X}")
}

/// One role. It takes bot `n` (the number in the order of the accounts) as a
/// cue does; a bot plays the first role that takes it. Bot `n` begins
/// `at + each * n` seconds after the clock starts and runs the steps over and
/// over.
#[derive(Debug, Deserialize)]
pub struct Role {
    pub name: String,
    pub who: Option<Vec<usize>>,
    pub every: Option<usize>,
    #[serde(default)]
    pub from: usize,
    #[serde(default)]
    pub at: f64,
    #[serde(default)]
    pub each: f64,
    pub steps: Vec<Step>,
}

/// One step. A number names bot `n` plus it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Found(usize),
    Invite(usize),
    Say(String),
    SayParty(String),
    Whisper {
        to: usize,
        say: String,
    },
    Leave,
    /// A packet of this opcode, as the roster (0x3065) of the party it was asked into.
    Wait(u16),
    Pause(f64),
    /// Registers for a round of the Battle Arena that is open: the bot alone, or its party if it
    /// leads one. No bot can name those of its guild yet, so for a guild the server says no.
    Arena {
        #[serde(with = "KindName")]
        kind: ArenaKind,
        #[serde(with = "GameName")]
        game: ArenaGame,
    },
    /// Registers for Capture the Flag.
    FlagWar,
    /// A packet of this opcode that begins with `lead`, for as many seconds as `within` says:
    /// a round takes longer than [`WITHIN`].
    Until {
        opcode: u16,
        #[serde(default)]
        lead: Vec<u8>,
        within: f64,
    },
    SayAcademy(String),
    SayGuild(String),
    SayUnion(String),
    Party(PartyStep),
    Academy(AcademyStep),
    Guild(GuildStep),
    Siege(SiegeStep),
    World(WorldStep),
    /// The admin socket gives the bot so much experience.
    Exp(u32),
    /// The step is done when the server refuses it with this code.
    Refused {
        code: u16,
        step: Box<Step>,
    },
}

#[derive(Deserialize)]
#[serde(remote = "ArenaKind", rename_all = "snake_case")]
enum KindName {
    Random,
    Party,
    Guild,
    Job,
}

#[derive(Deserialize)]
#[serde(remote = "ArenaGame", rename_all = "snake_case")]
enum GameName {
    Score,
    Flag,
}

pub fn check(roles: &[Role]) -> Result<(), String> {
    let back = |s: &Step| matches!(s, Step::Pause(p) | Step::Until { within: p, .. } if *p < 0.0);
    let bad = |r: &Role| r.steps.is_empty() || r.every == Some(0) || r.at < 0.0 || r.each < 0.0;
    match roles.iter().find(|r| bad(r) || r.steps.iter().any(back)) {
        Some(r) => Err(format!(
            "ablauf {}: a step or more, every above 0, no time below 0",
            r.name
        )),
        None => Ok(()),
    }
}

impl Step {
    /// Whether no packet tells the bot what it needs for the step, but the admin socket does.
    pub fn needs_admin(&self) -> bool {
        match self {
            Step::Party(PartyStep::Shares) | Step::Academy(AcademyStep::Found(_)) => true,
            Step::Exp(_) | Step::Siege(_) | Step::World(_) => true,
            Step::Guild(step) => step.needs_admin(),
            Step::Refused { step, .. } => step.needs_admin(),
            _ => false,
        }
    }
}

/// The role that bot `me` plays: the first one that takes it.
fn role_of(scene: &Scene, me: usize) -> Option<usize> {
    let takes = |role: &Role| picks(role.who.as_deref(), role.every, role.from, me);
    scene.ablauf.iter().position(takes)
}

/// What all bots share: by bot number its unique id, once it is in the world,
/// and its name; by role and step how the steps went.
pub struct Board {
    who: Mutex<Vec<(Option<u32>, String)>>,
    counts: Mutex<BTreeMap<(usize, usize), Count>>,
    pub admin: Admin,
    pub siege: Sieges,
    pub worlds: Worlds,
}

/// The times of the steps that were done, and how often each other end came.
#[derive(Default)]
pub struct Count {
    done: Vec<Duration>,
    not_done: BTreeMap<String, u64>,
}

impl Count {
    pub fn add(&mut self, how: Result<Duration, String>) {
        match how {
            Ok(took) => self.done.push(took),
            Err(why) => *self.not_done.entry(why).or_default() += 1,
        }
    }
}

impl fmt::Display for Count {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut ms: Vec<u128> = self.done.iter().map(Duration::as_millis).collect();
        ms.sort_unstable();
        let at = |share: usize| ms.get(ms.len().saturating_sub(1) * share / 100).copied();
        write!(
            f,
            "done {} (ms p50 {} p99 {}) not done {:?}",
            ms.len(),
            at(50).unwrap_or(0),
            at(99).unwrap_or(0),
            self.not_done
        )
    }
}

impl Board {
    pub fn new(bots: usize) -> Board {
        Board {
            who: Mutex::new(vec![(None, String::new()); bots]),
            counts: Mutex::default(),
            admin: Admin::default(),
            siege: Sieges::default(),
            worlds: Worlds::default(),
        }
    }

    pub fn bots(&self) -> usize {
        self.who.lock().expect("who").len()
    }

    /// The bot with the character of this name.
    pub fn named(&self, name: &str) -> Option<usize> {
        let who = self.who.lock().expect("who");
        who.iter().position(|(_, its)| its == name)
    }

    /// The bot has a character of this name.
    pub fn enters(&self, bot: usize, name: &str) {
        self.who.lock().expect("who")[bot].1 = name.to_owned();
    }

    /// The bot is in the world with this unique id.
    pub fn is(&self, bot: usize, unique_id: u32) {
        self.who.lock().expect("who")[bot].0 = Some(unique_id);
    }

    /// The unique id and the name of the bot `k` after bot `me`.
    pub fn after(&self, me: usize, k: isize) -> Option<(Option<u32>, String)> {
        self.who(me.checked_add_signed(k)?)
    }

    /// The unique id and the name of the bot, if it has got a character.
    pub fn who(&self, bot: usize) -> Option<(Option<u32>, String)> {
        let who = self.who.lock().expect("who");
        who.get(bot).filter(|(_, name)| !name.is_empty()).cloned()
    }

    fn count(&self, role: usize, step: usize, how: Result<Duration, String>) {
        let mut counts = self.counts.lock().expect("counts");
        counts.entry((role, step)).or_default().add(how);
    }

    /// One line for each step that ran.
    pub fn print(&self, scene: &Scene) {
        for (&(role, step), count) in self.counts.lock().expect("counts").iter() {
            println!("ablauf {} step {step}: {count}", scene.ablauf[role].name);
        }
    }

    /// Whether each bot with a role has done all its steps once. A pause is none.
    pub fn is_through(&self, scene: &Scene) -> bool {
        self.has_each_step(scene, |count| count.done.len())
    }

    /// Whether each of them has come to the end of its steps, done or not.
    pub fn is_over(&self, scene: &Scene) -> bool {
        let ends = |count: &Count| count.not_done.values().sum::<u64>() as usize;
        self.has_each_step(scene, |count| count.done.len() + ends(count))
    }

    /// Whether `of` counts each step of each role at least once for every bot that has it.
    fn has_each_step(&self, scene: &Scene, of: impl Fn(&Count) -> usize) -> bool {
        let counts = self.counts.lock().expect("counts");
        let times = |role, step| counts.get(&(role, step)).map_or(0, &of);
        scene.ablauf.iter().enumerate().all(|(role, its)| {
            let bots = (0..self.bots()).filter(|bot| role_of(scene, *bot) == Some(role));
            let bots = bots.count();
            let mut steps = its.steps.iter().enumerate();
            steps.all(|(nth, step)| matches!(step, Step::Pause(_)) || times(role, nth) >= bots)
        })
    }
}

/// One bot's part in the ablauf.
pub struct Runner {
    me: usize,
    board: Arc<Board>,
    role: Option<usize>,
    next: usize,
    /// When it may take the next step, once the clock runs.
    due: Option<Instant>,
    waits: Option<Waiting>,
    answers: Vec<Frame>,
    chat_index: u8,
    group: Group,
    academy: Membership,
    guild: Guild,
    siege: Siege,
    visitor: Visitor,
}

/// The answer that `step`, taken at `since`, waits for: what says it is done,
/// and the opcode of a refusal, if it sent a request.
struct Waiting {
    step: usize,
    since: Instant,
    within: Duration,
    done: Done,
    /// What the packet of `done` begins with.
    lead: Vec<u8>,
    refused: Option<u16>,
    /// The code of the refusal that the step is about.
    refusal: Option<u16>,
}

impl Runner {
    /// Bot `me`, whose character is `name`.
    pub fn new(scene: &Scene, board: &Arc<Board>, me: usize, name: &str) -> Runner {
        board.enters(me, name);
        Runner {
            me,
            board: Arc::clone(board),
            role: role_of(scene, me),
            next: 0,
            due: None,
            waits: None,
            answers: Vec::new(),
            chat_index: 0,
            group: Group::new(me, board),
            academy: Membership::new(me, board),
            guild: Guild::new(me, board),
            siege: Siege::new(me, board),
            visitor: Visitor::new(me, board),
        }
    }

    /// Whom the bot strikes in a war for a fortress or in a world with copies, each with how far it
    /// is.
    pub fn foes(&self) -> Option<Vec<(u32, f64)>> {
        self.siege.foes().or_else(|| self.visitor.foes())
    }

    /// A packet came in: the answer it waits for, its own unique id or a question.
    pub fn hear(&mut self, now: Instant, opcode: u16, data: &[u8]) {
        let how = self.waits.as_ref().and_then(|w| match data {
            [2, lo, hi, ..] if w.refused == Some(opcode) => {
                Some(Err(refusal(u16::from_le_bytes([*lo, *hi]))))
            }
            [0xFF, why @ 1..=0xFF, ..] if w.done == (opcode, NOTICE) => {
                Some(Err(format!("refused {why}")))
            }
            [lead, ..]
                if opcode == w.done.0
                    && data.starts_with(&w.lead)
                    && (w.done.1.is_empty() || w.done.1.contains(lead)) =>
            {
                Some(Ok(()))
            }
            _ => None,
        });
        if let Some(how) = how {
            self.settle(now, how);
        }
        let party = self.group.hear(now, opcode, data);
        let academy = self.academy.hear(now, opcode, data);
        let guild = self.guild.hear(opcode, data);
        let siege = self.siege.hear(now, opcode, data);
        let world = self.visitor.hear(now, opcode, data);
        self.goes(now, [party, academy, guild, siege, world]);
        match (opcode, data) {
            (OWN_ID, [a, b, c, d, ..]) => {
                let id = u32::from_le_bytes([*a, *b, *c, *d]);
                self.board.is(self.me, id);
            }
            (
                PETITION,
                [PETITION_PARTY_CREATION
                | PETITION_PARTY_INVITATION
                | PETITION_ACADEMY
                | PETITION_GUILD
                | PETITION_UNION
                | PETITION_GUILD_WAR, ..],
            ) => self.answers.push(frame(InviteResponse::ACCEPT)),
            (PETITION, _) => self.answers.push(frame(InviteResponse::DECLINE)),
            _ => {}
        }
    }

    /// The frames it sends now: its answers, then the next step of its role,
    /// whose clock runs from `signal` on.
    pub fn act(&mut self, now: Instant, scene: &Scene, signal: Option<Instant>) -> Vec<Frame> {
        let goes = [
            self.group.again(now),
            self.academy.again(now),
            self.siege.again(now),
            self.visitor.again(now),
        ];
        self.goes(now, goes);
        let mut out = std::mem::take(&mut self.answers);
        let (Some(index), Some(signal)) = (self.role, signal) else {
            return out;
        };
        let role = &scene.ablauf[index];
        let begin = Duration::from_secs_f64(role.at + role.each * self.me as f64);
        let due = *self.due.get_or_insert(signal + begin);
        if let Some(end) = self.waits.as_ref().map(|w| w.since + w.within) {
            if now < end {
                return out;
            }
            let why = self.group.gives_up();
            let why = why.or_else(|| self.academy.gives_up());
            let why = why.or_else(|| self.guild.gives_up());
            let why = why.or_else(|| self.siege.gives_up());
            let why = why.or_else(|| self.visitor.gives_up());
            self.settle(now, Err(why.unwrap_or_else(|| "no answer".to_owned())));
        }
        if now < due {
            return out;
        }
        let step = self.next;
        if step == 0 {
            self.group.starts_over();
        }
        self.next = (step + 1) % role.steps.len();
        self.due = Some(now);
        let (asked, refusal) = match &role.steps[step] {
            Step::Refused { code, step } => (&**step, Some(*code)),
            asked => (asked, None),
        };
        let (done, refused) = match asked {
            Step::Pause(seconds) => {
                self.due = Some(now + Duration::from_secs_f64(*seconds));
                return out;
            }
            Step::Wait(opcode) | Step::Until { opcode, .. } => ((*opcode, ANY), None),
            Step::Invite(_)
            | Step::Leave
            | Step::Party(_)
            | Step::Academy(_)
            | Step::Guild(_)
            | Step::Siege(_)
            | Step::World(_) => (GROUP, None),
            Step::Exp(experience) => {
                let own = self.board.after(self.me, 0).and_then(|(id, _)| id);
                let own = own.ok_or_else(|| "not in the world".to_owned());
                let how = own.and_then(|id| self.board.admin.grant(id, *experience));
                self.board.count(index, step, how.map(|()| Duration::ZERO));
                return out;
            }
            request => match self.request(request) {
                Some((packet, done)) => {
                    let (opcode, body) = packet.into_serialize();
                    out.push((opcode, body));
                    (done, Some(opcode.wrapping_add(0x4000)))
                }
                None => {
                    self.board.count(index, step, Err("no such bot".to_owned()));
                    return out;
                }
            },
        };
        let (lead, within) = match asked {
            Step::Until { lead, within, .. } => (lead.clone(), Duration::from_secs_f64(*within)),
            Step::Party(step) => (Vec::new(), step.within()),
            Step::Guild(step) => (Vec::new(), step.within()),
            Step::Siege(step) => (Vec::new(), step.within()),
            Step::World(step) => (Vec::new(), step.within()),
            _ => (Vec::new(), WITHIN),
        };
        self.waits = Some(Waiting {
            step,
            since: now,
            within,
            done,
            lead,
            refused,
            refusal,
        });
        let goes = match asked {
            Step::Invite(k) => self.group.begin(now, &PartyStep::Invite(*k as isize)),
            Step::Leave => self.group.begin(now, &PartyStep::Leave),
            Step::Party(step) => self.group.begin(now, step),
            Step::Academy(step) => self.academy.begin(step),
            Step::Guild(step) => self.guild.begin(step),
            Step::Siege(step) => self.siege.begin(*step),
            Step::World(step) => self.visitor.begin(now, *step),
            _ => WAITS,
        };
        self.goes(now, [goes]);
        out.append(&mut self.answers);
        out
    }

    /// Its step goes on, or ends.
    fn goes(&mut self, now: Instant, goes: impl IntoIterator<Item = Goes>) {
        for goes in goes {
            match goes {
                Goes::On(frame) => self.answers.extend(frame),
                Goes::Done => self.settle(now, Ok(())),
                Goes::Not(why) => self.settle(now, Err(why)),
            }
        }
    }

    /// The request of a step and what says it is done; `None` where the bot it
    /// names is not in the world.
    fn request(&mut self, step: &Step) -> Option<(Packet, Done)> {
        let who = |k: usize| self.board.who(self.me + k);
        let (chat_type, receiver, line) = match step {
            Step::Found(k) => {
                let (unique_id, setup) = (who(*k)?.0?, SETUP);
                return Some((PartyCreationRequest { unique_id, setup }.into(), FOUNDED));
            }
            Step::Arena { kind, game } => {
                let (kind, game, members) = (*kind, *game, Vec::new());
                let request = ArenaRequest::Register {
                    kind,
                    game,
                    members,
                };
                return Some((request.into(), ARENA));
            }
            Step::FlagWar => return Some((FlagWarRequest.into(), FLAG_WAR)),
            Step::Say(line) => (chat_type::ALL, None, line),
            Step::SayParty(line) => (chat_type::PARTY, None, line),
            Step::SayAcademy(line) => (chat_type::ACADEMY, None, line),
            Step::SayGuild(line) => (chat_type::GUILD, None, line),
            Step::SayUnion(line) => (chat_type::UNION, None, line),
            Step::Whisper { to, say } => (chat_type::PM, Some(who(*to)?.1), say),
            _ => return None,
        };
        self.chat_index = self.chat_index.wrapping_add(1);
        let (chat_index, message) = (self.chat_index, line.clone());
        let chat = ChatRequest {
            chat_type,
            chat_index,
            receiver,
            message,
        };
        Some((chat.into(), SAID))
    }

    fn settle(&mut self, now: Instant, how: Result<(), String>) {
        let (Some(role), Some(waits)) = (self.role, self.waits.take()) else {
            return;
        };
        let how = match (waits.refusal, how) {
            (Some(code), Err(why)) if why == refusal(code) => Ok(()),
            (Some(_), Ok(())) => Err("not refused".to_owned()),
            (_, how) => how,
        };
        let took = now.saturating_duration_since(waits.since);
        self.board.count(role, waits.step, how.map(|()| took));
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::academy::AcademyLeaveRequest;
    use packets::agent::ingame::{PartyInviteRequest, PETITION_EXCHANGE};

    use super::*;

    /// Bot `me` of the party scene, in the world with the unique id `me + 1`.
    fn bot(scene: &Scene, board: &Arc<Board>, me: usize) -> Runner {
        let mut bot = Runner::new(scene, board, me, &format!("bot{me}"));
        bot.hear(Instant::now(), OWN_ID, &[me as u8 + 1, 0, 0, 0]);
        bot
    }

    #[test]
    fn a_leader_founds_asks_two_in_and_each_bot_counts_how_its_steps_went() {
        let scene = Scene::parse(include_str!("../szenen/party.toml")).unwrap();
        let board = Arc::new(Board::new(3));
        let (mut lead, mut asked) = (bot(&scene, &board, 0), bot(&scene, &board, 1));
        bot(&scene, &board, 2);
        let now = Instant::now();
        let t = now + Duration::from_secs(2);
        let act = |bot: &mut Runner, at: Instant| bot.act(at, &scene, Some(now));
        let found = PartyCreationRequest {
            unique_id: 2,
            setup: SETUP,
        };
        assert_eq!(act(&mut lead, t), [frame(found)]);
        assert!(act(&mut lead, t).is_empty(), "it waits");
        asked.hear(now, PETITION, &[PETITION_PARTY_CREATION, 1, 0, 0, 0]);
        asked.hear(now, PETITION, &[PETITION_EXCHANGE, 1, 0, 0, 0]);
        let answers = act(&mut asked, now);
        assert_eq!(answers[0], frame(InviteResponse::ACCEPT));
        assert_eq!(answers[1..], [frame(InviteResponse::DECLINE)]);
        lead.hear(t, 0xB060, &[1, 7, 0, 0, 0]);
        let invite = PartyInviteRequest { unique_id: 3 };
        assert_eq!(act(&mut lead, t), [frame(invite)]);
        lead.hear(t, 0xB062, &[2, 0x17, 0x2C]);
        assert!(act(&mut lead, t).is_empty(), "there is no bot 3");
        assert_eq!(act(&mut lead, t).len(), 1, "a line to the party");
        assert_eq!(act(&mut lead, t + WITHIN).len(), 1, "late: the whisper");
        assert!(act(&mut asked, t).is_empty(), "it waits for its party");
        asked.hear(t, 0x3065, &[0xFF]);
        assert_eq!(act(&mut asked, t).len(), 1, "a line to the party");
        let counts = board.counts.lock().unwrap();
        let ended = |role: usize, step: usize, why: &str| counts[&(role, step)].not_done[why];
        assert_eq!(counts[&(0, 0)].done.len(), 1);
        assert_eq!(ended(0, 1, "refused 0x2C17"), 1);
        assert_eq!(ended(0, 2, "no such bot"), 1);
        assert_eq!(ended(0, 3, "no answer"), 1);
        assert_eq!(counts[&(1, 0)].done.len(), 1);
    }
    /// The bots 0 and 1 of the arena's scene play the two games.
    #[test]
    fn a_bot_registers_for_a_round_as_it_opens_and_waits_for_it_as_long_as_that_takes() {
        let scene = Scene::parse(include_str!("../szenen/arena.toml")).unwrap();
        let board = Arc::new(Board::new(2));
        let now = Instant::now();
        let act = |bot: &mut Runner, at: Instant| bot.act(at, &scene, Some(now));
        for (me, game) in [ArenaGame::Score, ArenaGame::Flag].into_iter().enumerate() {
            let mut bot = bot(&scene, &board, me);
            assert!(act(&mut bot, now).is_empty(), "it waits for a round");
            bot.hear(now, 0x34D2, &[2, 1, 3, 0]);
            let later = now + 2 * WITHIN;
            assert!(act(&mut bot, later).is_empty(), "that one is for parties");
            bot.hear(later, 0x34D2, &[2, 0, 3, 0]);
            let register = ArenaRequest::Register {
                kind: ArenaKind::Random,
                game,
                members: vec![],
            };
            assert_eq!(act(&mut bot, later), [frame(register)]);
            // It may not, or it may.
            let answer = [[0xFF, 5], [0xFF, 0]][me];
            bot.hear(later, 0x34D2, &answer);
            assert!(
                act(&mut bot, later).is_empty(),
                "it waits until it comes in"
            );
        }
        let counts = board.counts.lock().unwrap();
        assert_eq!(counts[&(0, 1)].not_done["refused 5"], 1);
        assert_eq!(counts[&(1, 1)].done.len(), 1);
    }

    #[test]
    fn a_run_is_over_when_each_bot_tried_each_step_and_through_when_it_did_them() {
        let scene = Scene::parse(include_str!("../szenen/grab.toml")).unwrap();
        for (how, is_through) in [(Ok(Duration::ZERO), true), (Err("no answer".into()), false)] {
            let board = Board::new(4);
            for (role, bots) in [(0, 1), (1, 3)] {
                let steps = scene.ablauf[role].steps.iter().enumerate();
                for (nth, _) in steps.filter(|(_, step)| !matches!(step, Step::Pause(_))) {
                    assert!(!board.is_over(&scene));
                    (0..bots).for_each(|_| board.count(role, nth, how.clone()));
                }
            }
            assert!(board.is_over(&scene));
            assert_eq!(board.is_through(&scene), is_through);
        }
    }

    #[test]
    fn the_other_scenes_of_matches_are_right_too() {
        Scene::parse(include_str!("../szenen/arena_party.toml")).unwrap();
        Scene::parse(include_str!("../szenen/flaggenkrieg.toml")).unwrap();
    }

    /// A scene of one role that takes this step over and over.
    fn over_and_over(step: &str) -> Scene {
        let scene = format!(
            r#"
            name = "one step"
            region = 25000
            x = 969
            y = 0
            z = 1419

            [[ablauf]]
            name = "all"
            steps = [{step}]
            "#
        );
        Scene::parse(&scene).unwrap()
    }

    #[test]
    fn what_the_server_said_in_one_round_does_not_count_in_the_next() {
        let scene = over_and_over("{ party = { holds = 0 } }");
        let board = Arc::new(Board::new(1));
        let mut bot = bot(&scene, &board, 0);
        let now = Instant::now();
        bot.act(now, &scene, Some(now));
        // The party is over.
        bot.hear(now, 0x3864, &[1, 11, 0]);
        for at in [now, now + WITHIN] {
            bot.act(at, &scene, Some(now));
        }
        let counts = board.counts.lock().unwrap();
        assert_eq!(counts[&(0, 0)].done.len(), 1);
        assert_eq!(counts[&(0, 0)].not_done["no answer"], 1);
    }

    #[test]
    fn a_step_that_is_to_be_refused_is_done_when_the_server_refuses_it_with_that_code() {
        let step = r#"{ refused = { code = 0x6821, step = { academy = "leave" } } }"#;
        let scene = over_and_over(step);
        let board = Arc::new(Board::new(1));
        let mut new = bot(&scene, &board, 0);
        let now = Instant::now();
        for code in [0x6821u16, 0x6829] {
            let leaves = new.act(now, &scene, Some(now));
            assert_eq!(leaves, [frame(AcademyLeaveRequest)]);
            let [lo, hi] = code.to_le_bytes();
            new.hear(now, 0xB474, &[2, lo, hi]);
        }
        let counts = board.counts.lock().unwrap();
        assert_eq!(counts[&(0, 0)].done.len(), 1);
        assert_eq!(counts[&(0, 0)].not_done["refused 0x6829"], 1);
    }
}
