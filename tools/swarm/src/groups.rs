//! What a bot does in a party beyond founding one: it asks others in and leaves, comes into one
//! through the board of parties that look for members, throws out, leads after another, and gets
//! its share of the experience and of what is picked up.
//!
//! Idea: a step is done when the server says that what it is about is so, not when the server only
//! answers. So each bot keeps the list of its party as the packets give it ([`Group::hear`]), and
//! most steps are a question to that list: who is in, who leads, who went and why, who got
//! something ([`Group::is_so`]). What a bot asks for more than once, the board or a thing on the
//! ground, it asks for again every second ([`Group::again`]).

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use packets::agent::ingame::{
    ActionCommand, ActionTarget, ObjectActionRequest, ObjectActionUpdate, PartyInviteRequest,
};
use packets::agent::inventory::InventoryOperationResult;
use packets::agent::party::{
    PartyKickRequest, PartyLeave, PartyMatchCreationRequest, PartyMatchDeleteRequest,
    PartyMatchJoinRequest, PartyMatchJoinResponse, PartyMatchListPage, PartyMatchListRequest,
    PartyMemberCore, PartyUpdate, PARTY_PURPOSE_HUNTING,
};
use packets::Packet;
use serde::Deserialize;
use serde_json::Value;

use crate::ablauf::{frame, refusal, Board, Frame, SETUP, WITHIN};
use crate::fight::ask;

/// What a bot reads of its party: who asks to come in (0x706D), the list (0x3065) and its changes
/// (0x3864), the answer to an invitation (0xB062), those of the board (0xB069, 0xB06B, 0xB06C,
/// 0xB06D), whom it strikes (0xB070), the experience it gains (0x3056), and what it (0xB034) or
/// another gets (0x3068).
const HEARD: [u16; 12] = [
    0x706D, 0x3065, 0x3864, 0xB062, 0xB069, 0xB06B, 0xB06C, 0xB06D, 0xB070, 0x3056, 0xB034, 0x3068,
];

/// How long a bot waits before it asks for the same again.
pub const AGAIN: Duration = Duration::from_secs(1);
/// How long a bot has to get to a thing on the ground before it asks for another one.
const REACHES: Duration = Duration::from_secs(3);
/// How long a step may take for which monsters have to fall.
const FIGHT: Duration = Duration::from_secs(300);

/// Why somebody went, as [`PartyUpdate::removal_code`] says it: it was thrown out.
const EXPELLED: u8 = 4;
/// Everybody went, for which there is no such code: the party is over.
const OVER: u8 = 0;
/// The leader said yes to an application at the board (`PartyMatchJoinAck::join_result`).
const ACCEPTED: u16 = 1;
/// The leader has not answered another one yet.
const ASKED: u16 = 0x2C1F;

/// A step in a party. A number with a sign names bot `n` plus it.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartyStep {
    /// Asks that bot in. A bot that is asked says yes.
    Invite(isize),
    Leave,
    /// Puts an entry with this title on the board. Who applies comes in.
    Post(String),
    /// Takes its entry down.
    TakeDown,
    /// Looks for the entry of that bot on the board until it is there, and comes in through it.
    Apply(isize),
    /// So many are in the party. It holds none once the server says that the bot is out of it, not
    /// while the bot has come into none.
    Holds(usize),
    /// That bot leads the party.
    Leads(isize),
    /// Throws that bot out.
    Expel(isize),
    /// The bot itself was thrown out.
    Expelled,
    /// The bot got experience from so many monsters that it did not strike.
    Gains(usize),
    /// Picks up what the monsters of its party drop until each in the party has got something.
    Shares,
    /// The bot got something, which another picked up: itself it picks up nothing.
    Gets,
}

impl PartyStep {
    pub fn within(&self) -> Duration {
        match self {
            PartyStep::Gains(_) | PartyStep::Shares | PartyStep::Gets => FIGHT,
            _ => WITHIN,
        }
    }
}

/// How a step goes on.
#[derive(Debug, PartialEq)]
pub enum Goes {
    /// It is not done yet. The bot sends this for it, if anything.
    On(Option<Frame>),
    Done,
    /// It is not done and will not be, for this reason.
    Not(String),
}

impl Goes {
    /// What is left of it if no step waits for it: what there is to send.
    pub fn unasked(self) -> Goes {
        match self {
            Goes::On(frame) => Goes::On(frame),
            _ => WAITS,
        }
    }
}

pub const WAITS: Goes = Goes::On(None);

pub fn sends(packet: impl Into<Packet>) -> Goes {
    Goes::On(Some(frame(packet)))
}

pub fn refused(code: u16) -> Goes {
    Goes::Not(refusal(code))
}

/// The answer is not what the step asks for: a refusal with this code, or `other`.
pub fn answered(code: Option<u16>, other: &str) -> Goes {
    code.map_or_else(|| Goes::Not(other.to_owned()), refused)
}

/// The server's admin socket, for what no packet tells a bot.
#[derive(Default)]
pub struct Admin {
    pub socket: Option<String>,
    /// What lies on the ground, each thing with who dropped it, and when that was asked for.
    loot: Mutex<Option<(Instant, Vec<(u32, u32)>)>>,
}

impl Admin {
    pub fn ask(&self, command: &str) -> Result<Value, String> {
        ask(self.socket.as_deref().ok_or("no admin socket")?, command)
    }

    /// The unique id of the NPC of this model.
    pub fn npc(&self, model: u32) -> Result<u32, String> {
        let answer = self.ask("npcs")?;
        let mut npcs = answer["npcs"].as_array().into_iter().flatten();
        let its = npcs.find(|npc| npc["ref"] == model);
        its.and_then(|npc| id(npc, "uid"))
            .ok_or_else(|| format!("no NPC {model}"))
    }

    /// Gives that character so much experience.
    pub fn grant(&self, unique_id: u32, experience: u32) -> Result<(), String> {
        let answer = self.ask(&format!("grant-exp {unique_id} {experience}"))?;
        let why = answer["error"].as_str();
        why.map_or(Ok(()), |why| Err(why.to_owned()))
    }

    /// What lies on the ground. The socket is asked once a second at most, for all bots.
    fn loot(&self, now: Instant) -> Result<Vec<(u32, u32)>, String> {
        let mut loot = self.loot.lock().expect("the loot");
        if let Some((_, known)) = loot.as_ref().filter(|(at, _)| now < *at + AGAIN) {
            return Ok(known.clone());
        }
        let known = drops(&self.ask("loot")?);
        *loot = Some((now, known.clone()));
        Ok(known)
    }
}

fn id(row: &Value, key: &str) -> Option<u32> {
    u32::try_from(row[key].as_u64()?).ok()
}

/// The unique ids of what lies on the ground and of who dropped it, in the answer to `loot`.
fn drops(answer: &Value) -> Vec<(u32, u32)> {
    let one = |drop: &Value| Some((id(drop, "uid")?, id(drop, "from")?));
    let drops = answer["drops"].as_array().into_iter().flatten();
    drops.filter_map(one).collect()
}

/// One bot's party, and the step it takes there.
pub struct Group {
    me: usize,
    board: Arc<Board>,
    /// Who is in, by the ids of the list and by name.
    members: Vec<(u32, String)>,
    leader: Option<u32>,
    /// The number of its entry on the board.
    entry: Option<u32>,
    /// Who went last, and why.
    went: Option<(u32, u8)>,
    /// Why the bot itself is out of its party, if the server said so since its round began.
    out: Option<u8>,
    /// The monsters it struck.
    struck: HashSet<u32>,
    /// The monsters that brought it experience, the last one last.
    fell: Vec<u32>,
    /// Who got something since it last asked itself who did.
    got: HashSet<u32>,
    doing: Option<PartyStep>,
    /// Whom the step throws out.
    target: Option<u32>,
    /// Whether it applied and may come in.
    accepted: bool,
    /// How many monsters had fallen as the step began.
    before: usize,
    /// How often it asked for each thing on the ground.
    asked: HashMap<u32, usize>,
    again: Option<Instant>,
}

impl Group {
    pub fn new(me: usize, board: &Arc<Board>) -> Group {
        Group {
            me,
            board: Arc::clone(board),
            members: Vec::new(),
            leader: None,
            entry: None,
            went: None,
            out: None,
            struck: HashSet::new(),
            fell: Vec::new(),
            got: HashSet::new(),
            doing: None,
            target: None,
            accepted: false,
            before: 0,
            asked: HashMap::new(),
            again: None,
        }
    }

    /// The name of the bot that is `k` after this one.
    fn name(&self, k: isize) -> Option<String> {
        self.board.after(self.me, k).map(|(_, name)| name)
    }

    /// That bot's id in the list of the party.
    fn id(&self, k: isize) -> Option<u32> {
        let name = self.name(k)?;
        let its = self.members.iter().find(|(_, member)| *member == name);
        its.map(|(id, _)| *id)
    }

    /// The bot begins with its first step again: what the server said in the round before does not
    /// count in this one.
    pub fn starts_over(&mut self) {
        self.out = None;
    }

    /// The bot takes `step` on.
    pub fn begin(&mut self, now: Instant, step: &PartyStep) -> Goes {
        (self.accepted, self.target, self.again) = (false, None, None);
        self.before = self.fell.len();
        self.doing = Some(step.clone());
        let goes = match step {
            PartyStep::Invite(k) => match self.board.after(self.me, *k) {
                Some((Some(unique_id), _)) => sends(PartyInviteRequest { unique_id }),
                _ => Goes::Not("no such bot".to_owned()),
            },
            PartyStep::Leave => {
                self.out = None;
                sends(PartyLeave)
            }
            PartyStep::Post(title) => sends(PartyMatchCreationRequest {
                party_number: 0,
                unknown: 0,
                setup: SETUP,
                purpose: PARTY_PURPOSE_HUNTING,
                level_min: 1,
                level_max: u8::MAX,
                title: title.clone(),
            }),
            PartyStep::TakeDown => match self.entry {
                Some(number) => sends(PartyMatchDeleteRequest { number }),
                None => Goes::Not("no entry".to_owned()),
            },
            PartyStep::Apply(k) => match self.name(*k) {
                Some(_) => sends(PartyMatchListRequest { page_index: 0 }),
                None => Goes::Not("no such bot".to_owned()),
            },
            PartyStep::Expel(k) => match self.id(*k) {
                Some(join_id) => {
                    (self.target, self.went) = (Some(join_id), None);
                    sends(PartyKickRequest { join_id })
                }
                None => Goes::Not("not in the party".to_owned()),
            },
            PartyStep::Shares => {
                self.again = Some(now);
                WAITS
            }
            _ => WAITS,
        };
        self.ends(goes)
    }

    /// The time of its step is up: how far it came.
    pub fn gives_up(&mut self) -> Option<String> {
        let (got, members) = (self.got.len(), self.members.len());
        let again = self.again.take();
        Some(match self.doing.take()? {
            PartyStep::Holds(count) if count != members => format!("{members} in the party"),
            PartyStep::Gains(_) => format!("{} monsters", self.helped()),
            PartyStep::Shares => format!("{got} of {members} got something"),
            PartyStep::Apply(_) if again.is_some() => "not on the board".to_owned(),
            _ => "no answer".to_owned(),
        })
    }

    /// A packet came in.
    pub fn hear(&mut self, now: Instant, opcode: u16, data: &[u8]) -> Goes {
        if !HEARD.contains(&opcode) {
            return WAITS;
        }
        let goes = match Packet::deserialize(opcode, Bytes::copy_from_slice(data)) {
            Ok(packet) => self.reads(now, packet),
            Err(why) => Goes::Not(format!("{opcode:#06X} does not read: {why}")),
        };
        self.ends(goes)
    }

    /// What it asks for again now.
    pub fn again(&mut self, now: Instant) -> Goes {
        if self.again.is_none_or(|at| now < at) {
            return WAITS;
        }
        self.again = None;
        let goes = match self.doing {
            Some(PartyStep::Apply(_)) => sends(PartyMatchListRequest { page_index: 0 }),
            Some(PartyStep::Shares) => {
                let goes = self.picks_up(now);
                let soon = if goes == WAITS { AGAIN } else { REACHES };
                self.again = Some(now + soon);
                goes
            }
            _ => WAITS,
        };
        self.ends(goes)
    }

    /// A step that ends is not taken any more. What a step waits for may be so already.
    fn ends(&mut self, goes: Goes) -> Goes {
        let Some(step) = &self.doing else {
            return goes.unasked();
        };
        let goes = if goes == WAITS && self.is_so(step) {
            Goes::Done
        } else {
            goes
        };
        if !matches!(goes, Goes::On(_)) {
            if matches!(step, PartyStep::Shares | PartyStep::Gets) {
                self.got.clear();
            }
            (self.doing, self.again) = (None, None);
        }
        goes
    }

    fn is_so(&self, step: &PartyStep) -> bool {
        let has_got = |(id, _): &(u32, String)| self.got.contains(id);
        match step {
            PartyStep::Post(_) | PartyStep::TakeDown => false,
            PartyStep::Apply(k) => self.accepted && self.is_so(&PartyStep::Leads(*k)),
            PartyStep::Invite(k) => self.id(*k).is_some(),
            PartyStep::Leave | PartyStep::Holds(0) => self.out.is_some(),
            PartyStep::Holds(count) => self.members.len() == *count,
            PartyStep::Leads(k) => self.leader.is_some() && self.leader == self.id(*k),
            PartyStep::Expel(_) => self.target.map(|id| (id, EXPELLED)) == self.went,
            PartyStep::Expelled => self.out == Some(EXPELLED),
            PartyStep::Gains(count) => self.helped() >= *count,
            PartyStep::Shares => !self.members.is_empty() && self.members.iter().all(has_got),
            PartyStep::Gets => self.id(0).is_some_and(|own| self.got.contains(&own)),
        }
    }

    /// How many monsters brought it experience since the step began, though it struck them not.
    fn helped(&self) -> usize {
        let since = self.fell[self.before..].iter();
        since
            .filter(|monster| !self.struck.contains(monster))
            .count()
    }

    /// The bot asks for a thing that a monster of its party dropped: for the one it asked for the
    /// least so far, and of these for one of the monster that fell last.
    fn picks_up(&mut self, now: Instant) -> Goes {
        let loot = match self.board.admin.loot(now) {
            Ok(loot) => loot,
            Err(why) => return Goes::Not(why),
        };
        let fell = |from: u32| self.fell.iter().rposition(|monster| *monster == from);
        let own = loot
            .iter()
            .filter_map(|(id, from)| Some((*id, fell(*from)?)));
        let often = |id: &u32| self.asked.get(id).copied().unwrap_or_default();
        let next = own.min_by_key(|(id, fell)| (often(id), Reverse(*fell)));
        let Some((unique_id, _)) = next else {
            return WAITS;
        };
        *self.asked.entry(unique_id).or_default() += 1;
        let thing = ActionTarget::Entity { unique_id };
        sends(ObjectActionRequest::Execute(ActionCommand::Pickup(thing)))
    }

    /// What a packet says to the list of the party, and to the step that waits for it.
    fn reads(&mut self, now: Instant, packet: Packet) -> Goes {
        match (packet, self.doing.clone()) {
            (Packet::PartyMatchJoinNotify(asks), _) => sends(PartyMatchJoinResponse {
                request_id: asks.request_id,
                join_id: asks.join_id,
                accept: 1,
            }),
            (Packet::PartyData(party), _) => {
                self.leader = party.master_join_id.or(self.leader);
                if party.has_roster() {
                    self.members = party.members.into_iter().filter_map(listed).collect();
                }
                (self.went, self.out) = (None, None);
                WAITS
            }
            (Packet::PartyUpdate(update), _) => {
                self.changes(update);
                WAITS
            }
            (Packet::ObjectActionUpdate(ObjectActionUpdate::Success { source, target, .. }), _) => {
                if self.own() == Some(source) {
                    self.struck.insert(target);
                }
                WAITS
            }
            (Packet::ReceiveExperience(gain), _) => {
                let from = gain.exp_origin;
                if gain.experience > 0 && from != 0 && self.own() != Some(from) {
                    self.fell.push(from);
                }
                WAITS
            }
            (Packet::InventoryOperationResponse(answer), _) => {
                let got = answer.operation;
                let got = got.filter(|got| matches!(got, InventoryOperationResult::Pickup { .. }));
                if got.is_some_and(|got| got.pickup_gold().is_none()) {
                    self.got.extend(self.id(0));
                }
                WAITS
            }
            (Packet::PartyDistribution(got), _) => {
                self.got.insert(got.join_id);
                WAITS
            }
            (Packet::PartyInviteResponse(answer), Some(PartyStep::Invite(_))) => {
                answer.error_code.map_or(WAITS, refused)
            }
            (Packet::PartyMatchCreationResponse(answer), Some(PartyStep::Post(title))) => {
                match answer.entry {
                    Some(entry) if entry.title == title && entry.setup == SETUP => {
                        self.entry = Some(entry.party_number);
                        Goes::Done
                    }
                    _ => answered(answer.error_code, "another entry than it asked for"),
                }
            }
            (Packet::PartyMatchDeleteResponse(answer), Some(PartyStep::TakeDown)) => {
                match answer.number {
                    Some(number) if self.entry.take() == Some(number) => Goes::Done,
                    _ => answered(answer.error_code, "another entry than its own"),
                }
            }
            (Packet::PartyMatchListResponse(answer), Some(PartyStep::Apply(k))) => {
                match answer.page {
                    Some(page) => self.finds(now, k, page),
                    None => answered(answer.error_code, "no page"),
                }
            }
            (Packet::PartyMatchJoinAck(answer), Some(PartyStep::Apply(_))) => {
                self.accepted = answer.join_result == Some(ACCEPTED);
                let asked = answer.error_code == Some(ASKED);
                self.again = asked.then_some(now + AGAIN);
                if self.accepted || asked {
                    return WAITS;
                }
                answered(answer.error_code, "the leader did not say yes")
            }
            _ => WAITS,
        }
    }

    /// Its unique id.
    fn own(&self) -> Option<u32> {
        self.board.who(self.me).and_then(|(id, _)| id)
    }

    fn changes(&mut self, update: PartyUpdate) {
        let own = self.id(0);
        match update.update_type {
            1 => self.goes_out(Some(OVER)),
            2 => self.members.extend(update.joined.and_then(listed)),
            3 => {
                self.went = update.member_id.zip(update.removal_code);
                if update.member_id == own {
                    self.goes_out(update.removal_code);
                }
                self.members.retain(|(id, _)| Some(*id) != update.member_id);
            }
            9 => self.leader = update.leader_id,
            _ => {}
        }
    }

    /// The bot is out of its party, for this reason.
    fn goes_out(&mut self, why: Option<u8>) {
        (self.members, self.leader, self.out) = (Vec::new(), None, why);
    }

    /// The bot applies for the entry of that bot if it is on this page of the board, or asks for
    /// the next page. After the last one it begins again.
    fn finds(&mut self, now: Instant, k: isize, page: PartyMatchListPage) -> Goes {
        let leader = self.name(k).unwrap_or_default();
        let mut entries = page.parties.iter();
        if let Some(entry) = entries.find(|entry| entry.master_name == leader) {
            return sends(PartyMatchJoinRequest {
                number: entry.number,
            });
        }
        let page_index = page.page_index.saturating_add(1);
        if page_index < page.page_count {
            return sends(PartyMatchListRequest { page_index });
        }
        self.again = Some(now + AGAIN);
        WAITS
    }
}

/// The id and the name of a member in the list.
fn listed(member: PartyMemberCore) -> Option<(u32, String)> {
    Some((member.member_id?, member.name?))
}

#[cfg(test)]
mod tests {
    use packets::agent::ingame::ReceiveExperience;
    use packets::agent::party::{
        PartyData, PartyDistribution, PartyMatchEntry, PartyMatchJoinAck, PartyMatchJoinNotify,
        PartyMatchListResponse,
    };

    use super::*;

    /// The bots `a`, `b` and `c` with the unique ids 1, 2 and 3. In the list of a party their
    /// ids are 11, 12 and 13.
    fn bots() -> [Group; 3] {
        let board = Arc::new(Board::new(3));
        for (bot, name) in ["a", "b", "c"].into_iter().enumerate() {
            board.enters(bot, name);
            board.is(bot, bot as u32 + 1);
        }
        [0, 1, 2].map(|me| Group::new(me, &board))
    }

    fn member(bot: u32) -> PartyMemberCore {
        PartyMemberCore {
            presence: 0x11,
            member_id: Some(bot + 11),
            name: Some(["a", "b", "c"][bot as usize].to_owned()),
            model_id: Some(1907),
            ..Default::default()
        }
    }

    /// The list of a party of the first so many bots, which the first leads.
    fn party(count: u32) -> Packet {
        let party = PartyData {
            presence: 3,
            party_number: 1,
            master_join_id: Some(11),
            setup: Some(SETUP),
            member_count: Some(count as u8),
            members: (0..count).map(member).collect(),
        };
        party.into()
    }

    fn update(update_type: u8, id: u32) -> Packet {
        let is = |kind: u8| (update_type == kind).then_some(id);
        let update = PartyUpdate {
            update_type,
            dismiss_reason: is(1).map(|_| 11),
            joined: is(2).map(|id| member(id - 11)),
            member_id: is(3),
            removal_code: is(3).map(|_| EXPELLED),
            member_update: None,
            leader_id: is(9),
        };
        update.into()
    }

    fn hears(bot: &mut Group, packet: impl Into<Packet>) -> Goes {
        let (opcode, body) = frame(packet);
        bot.hear(Instant::now(), opcode, &body)
    }

    fn board_of(leaders: &[&str]) -> PartyMatchListResponse {
        let entry = |(number, name): (u32, &&str)| PartyMatchEntry {
            number,
            registered_at: 0,
            master_name: name.to_string(),
            race_type: 0,
            member_count: 1,
            setup: SETUP,
            purpose: PARTY_PURPOSE_HUNTING,
            level_min: 1,
            level_max: 100,
            title: "Come".to_owned(),
        };
        let page = PartyMatchListPage {
            page_count: 1,
            page_index: 0,
            party_count: leaders.len() as u8,
            parties: (7..).zip(leaders).map(entry).collect(),
        };
        PartyMatchListResponse {
            result: 1,
            page: Some(page),
            error_code: None,
        }
    }

    #[test]
    fn who_applies_looks_until_the_entry_is_there_and_is_done_once_it_is_in() {
        let [mut lead, mut comes, _] = bots();
        let now = Instant::now();
        let looks = sends(PartyMatchListRequest { page_index: 0 });
        assert_eq!(comes.begin(now, &PartyStep::Apply(-1)), looks);
        assert_eq!(hears(&mut comes, board_of(&["x"])), WAITS);
        assert_eq!(comes.again(now), WAITS, "not at once");
        assert_eq!(comes.again(now + 2 * AGAIN), looks);
        let applies = sends(PartyMatchJoinRequest { number: 8 });
        assert_eq!(hears(&mut comes, board_of(&["x", "a"])), applies);
        let asks = PartyMatchJoinNotify {
            request_id: 5,
            join_id: 12,
            match_number: 8,
            mastery_primary: 0,
            mastery_secondary: 0,
            job: 0,
            applicant: member(1),
        };
        let yes = PartyMatchJoinResponse {
            request_id: 5,
            join_id: 12,
            accept: 1,
        };
        assert_eq!(hears(&mut lead, asks), sends(yes));
        let accepted = PartyMatchJoinAck {
            result: 1,
            join_result: Some(ACCEPTED),
            error_code: None,
        };
        assert_eq!(hears(&mut comes, accepted), WAITS, "it is not in yet");
        assert_eq!(hears(&mut comes, party(2)), Goes::Done);
    }

    #[test]
    fn a_step_is_done_when_the_party_is_as_it_says() {
        let [_, mut next, mut last] = bots();
        let now = Instant::now();
        for bot in [&mut next, &mut last] {
            assert_eq!(hears(bot, party(3)), WAITS);
            assert_eq!(bot.begin(now, &PartyStep::Holds(3)), Goes::Done, "already");
        }
        assert_eq!(next.begin(now, &PartyStep::Leads(0)), WAITS);
        assert_eq!(hears(&mut next, update(3, 11)), WAITS, "the first goes");
        assert_eq!(hears(&mut next, update(9, 12)), Goes::Done);
        let out = sends(PartyKickRequest { join_id: 13 });
        assert_eq!(next.begin(now, &PartyStep::Expel(1)), out);
        assert_eq!(hears(&mut next, update(3, 13)), Goes::Done);
        assert_eq!(last.begin(now, &PartyStep::Expelled), WAITS);
        assert_eq!(hears(&mut last, update(3, 12)), WAITS, "it was another");
        assert_eq!(hears(&mut last, update(3, 13)), Goes::Done);
        assert_eq!(last.begin(now, &PartyStep::Holds(3)), WAITS);
        assert_eq!(last.gives_up().as_deref(), Some("0 in the party"));
    }

    #[test]
    fn who_asks_in_or_leaves_is_done_when_that_very_bot_comes_or_goes() {
        let [mut lead, _, _] = bots();
        let now = Instant::now();
        hears(&mut lead, party(1));
        let asks = sends(PartyInviteRequest { unique_id: 3 });
        assert_eq!(lead.begin(now, &PartyStep::Invite(2)), asks);
        assert_eq!(hears(&mut lead, update(2, 12)), WAITS, "another came");
        assert_eq!(hears(&mut lead, update(2, 13)), Goes::Done);
        assert_eq!(lead.begin(now, &PartyStep::Leave), sends(PartyLeave));
        assert_eq!(hears(&mut lead, update(3, 12)), WAITS, "another went");
        assert_eq!(hears(&mut lead, update(3, 11)), Goes::Done);
    }

    #[test]
    fn a_bot_is_out_of_its_party_once_the_server_says_so_and_only_for_that_round() {
        let [mut lead, mut comes, _] = bots();
        let now = Instant::now();
        let (none, expelled) = (PartyStep::Holds(0), PartyStep::Expelled);
        assert_eq!(lead.begin(now, &none), WAITS, "it has come into none");
        assert_eq!(lead.gives_up().as_deref(), Some("no answer"));
        for bot in [&mut lead, &mut comes] {
            assert_eq!(hears(bot, party(2)), WAITS);
            assert_eq!(bot.begin(now, &none), WAITS);
        }
        assert_eq!(hears(&mut lead, update(1, 0)), Goes::Done, "it is over");
        assert_eq!(lead.begin(now, &expelled), WAITS, "nobody threw it out");
        assert_eq!(hears(&mut comes, update(3, 12)), Goes::Done, "it went");
        assert_eq!(comes.begin(now, &expelled), Goes::Done, "already");
        comes.starts_over();
        for step in [none, expelled] {
            assert_eq!(comes.begin(now, &step), WAITS, "that was the last round");
        }
    }

    #[test]
    fn what_monsters_bring_and_drop_is_shared() {
        let [mut lead, mut other, _] = bots();
        let now = Instant::now();
        let gain = |monster: u32| ReceiveExperience {
            exp_origin: monster,
            experience: 40,
            sp_exp: 0,
            flags: 0,
            cumulated: None,
            accumulated: None,
            stat_points: None,
        };
        let got = |id: u32| PartyDistribution {
            join_id: id,
            ref_item_id: 4,
            raw_count: Bytes::new(),
        };
        for bot in [&mut lead, &mut other] {
            hears(bot, party(2));
            assert_eq!(bot.begin(now, &PartyStep::Gains(1)), WAITS);
        }
        other.struck.insert(70);
        assert_eq!(hears(&mut other, gain(70)), WAITS, "it struck that itself");
        assert_eq!(hears(&mut other, gain(71)), Goes::Done);
        assert_eq!(hears(&mut lead, gain(70)), Goes::Done);
        assert_eq!(other.begin(now, &PartyStep::Gets), WAITS);
        assert_eq!(hears(&mut other, got(11)), WAITS, "that went to the first");
        // What lies there is of a monster of another party (69) and of one of its own (70).
        let loot = Some((now, vec![(80, 69), (81, 70), (82, 70)]));
        *lead.board.admin.loot.lock().unwrap() = loot;
        assert_eq!(lead.begin(now, &PartyStep::Shares), WAITS);
        let picks = |unique_id: u32| {
            let thing = ActionTarget::Entity { unique_id };
            sends(ObjectActionRequest::Execute(ActionCommand::Pickup(thing)))
        };
        assert_eq!(lead.again(now), picks(81));
        *lead.board.admin.loot.lock().unwrap() = Some((now + REACHES, vec![(81, 70), (82, 70)]));
        assert_eq!(lead.again(now + AGAIN), WAITS, "it is on its way");
        assert_eq!(lead.again(now + REACHES), picks(82), "then the other one");
        assert_eq!(hears(&mut lead, got(12)), WAITS);
        assert_eq!(hears(&mut lead, got(11)), Goes::Done);
    }
}
