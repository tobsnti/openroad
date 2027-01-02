//! What a bot does in a guild: it founds one, asks others in, gives it skill points and raises it,
//! hands out rights and posts, and leads it into a union and into a war.
//!
//! Idea: each bot keeps its guild, the union and the wars as the packets show them ([`Picture`]).
//! A step is done when the picture shows what the step is about ([`Guild::is_so`]) and the server
//! has said yes. To an invitation, a union, a war and the end of one it only ever says no. A bot
//! gives the guild it founds its own name, so a step that names a bot names its guild too. Who has
//! left a guild comes into no other one for three days: a bot takes these steps once in a world.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use packets::agent::guild::{
    GuildCreateRequest, GuildData, GuildDisbandRequest, GuildDonateRequest, GuildKickRequest,
    GuildLeaveRequest, GuildMember, GuildMemberChange, GuildNoticeEditRequest,
    GuildPermissionChange, GuildPermissionUpdateRequest, GuildPromoteRequest, GuildUpdate,
};
use packets::agent::guild_leadership::GuildMasterTransferRequest;
use packets::agent::guild_union::{UnionData, UnionInviteRequest, UnionLeaveRequest, UnionLoss};
use packets::agent::guild_war::{
    GuildWar, GuildWarEndRequest, GuildWarPrizeRequest, GuildWarRewardRequest,
    GuildWarStartRequest, GuildWarTerms, SiegeAuthorityUpdateRequest,
};
use packets::agent::ingame::{CharacterPointsUpdate, GuildInviteRequest, SelectEntityRequest};
use packets::Packet;
use serde::Deserialize;

use crate::ablauf::{Board, WITHIN};
use crate::groups::{refused, sends, Goes, WAITS};

/// What shows a bot its guild: its gold (0x304E), the guild in parts (0x34B3, 0x3101, 0x34B4) and
/// its changes (0x38F5), the union (0x3102) and the wars (0x3109).
const SHOWN: [u16; 7] = [0x304E, 0x3101, 0x3102, 0x3109, 0x34B3, 0x34B4, 0x38F5];
/// How long a bot waits for the end of a war: one that is given up goes on for a minute.
const WAR_ENDS: Duration = Duration::from_secs(100);

/// A step in a guild. A number with a sign names bot `n` plus it, or the guild that bot founded; a
/// number for an NPC is its model.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuildStep {
    /// Founds a guild at this NPC.
    Found(u32),
    /// Asks that bot in. A bot that is asked says yes.
    Invite(isize),
    /// It is in the guild of that bot.
    Joined(isize),
    /// Gives the guild so many skill points.
    Donate(u32),
    /// Raises the guild by a level at this NPC.
    Rise(u32),
    /// Writes this as the title and the text of the notice.
    Notice(String),
    /// The notice says this.
    Reads(String),
    /// Gives that bot these rights and no others (`GuildPermissions`).
    Rights {
        of: isize,
        are: u32,
    },
    /// Gives that bot this post, or takes it away with a 0.
    Post {
        to: isize,
        post: u8,
    },
    /// Throws that bot out.
    Expel(isize),
    /// Leaves at this NPC.
    Leave(u32),
    /// Makes that bot the master at this NPC.
    HandOver {
        to: isize,
        at: u32,
    },
    /// Ends the guild at this NPC.
    Disband(u32),
    /// Asks the guild of that bot into a union.
    Ally(isize),
    LeaveUnion,
    /// Declares war on the guild of that bot for an hour. Both masters lay down the stake.
    War {
        on: isize,
        goal: u8,
        stake: u32,
    },
    /// Gives up the war with the guild of that bot.
    Yield(isize),
    /// Its guild has won the war with the guild of that bot.
    Won(isize),
    Lost(isize),
    /// Fetches at this NPC what its guild has won.
    Prize(u32),
    /// There are so many of each of these.
    Sees(BTreeMap<Of, u64>),
}

/// What a bot can count in its guild. In no guild there is 0 of each.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Of {
    Members,
    Level,
    Points,
    /// The points the bot itself has given.
    Given,
    /// The rights and the post of the bot itself.
    Rights,
    Post,
    /// The guilds in the union, its own one too.
    Allies,
    Wars,
    /// The gold of the bot itself, 0 as long as it has not changed.
    Gold,
}

impl Of {
    const ALL: [Of; 9] = [
        Of::Members,
        Of::Level,
        Of::Points,
        Of::Given,
        Of::Rights,
        Of::Post,
        Of::Allies,
        Of::Wars,
        Of::Gold,
    ];
}

impl GuildStep {
    pub fn within(&self) -> Duration {
        match self {
            GuildStep::Won(_) | GuildStep::Lost(_) => WAR_ENDS,
            _ => WITHIN,
        }
    }

    /// Whether the step is taken at an NPC, whose unique id the admin socket knows.
    pub fn needs_admin(&self) -> bool {
        matches!(
            self,
            GuildStep::Found(_)
                | GuildStep::Rise(_)
                | GuildStep::Leave(_)
                | GuildStep::HandOver { .. }
                | GuildStep::Disband(_)
                | GuildStep::Prize(_)
        )
    }

    /// Whether the server says yes to it.
    fn is_answered(&self) -> bool {
        match self {
            GuildStep::Donate(_)
            | GuildStep::Notice(_)
            | GuildStep::Rights { .. }
            | GuildStep::Post { .. }
            | GuildStep::Expel(_)
            | GuildStep::LeaveUnion => true,
            step => step.needs_admin(),
        }
    }
}

/// What the packets show a member of its guild, and its gold.
#[derive(Clone, Default)]
struct Picture {
    guild: Option<GuildData>,
    union: Option<UnionData>,
    wars: Vec<GuildWar>,
    gold: u64,
}

impl Picture {
    fn member(&self, name: &str) -> Option<&GuildMember> {
        let mut members = self.guild.as_ref()?.members.iter();
        members.find(|member| member.name == name)
    }

    fn war(&self, enemy: &str) -> Option<&GuildWar> {
        self.wars.iter().find(|war| war.enemy == enemy)
    }

    /// How many of these there are for the bot of this name.
    fn count(&self, of: Of, name: &str) -> u64 {
        let (guild, own) = (self.guild.as_ref(), self.member(name));
        let count = match of {
            Of::Members => guild.map(|guild| guild.members.len() as u64),
            Of::Level => guild.map(|guild| guild.level.into()),
            Of::Points => guild.map(|guild| guild.guild_points.into()),
            Of::Given => own.map(|own| own.guild_points.into()),
            Of::Rights => own.map(|own| own.permissions.into()),
            Of::Post => own.map(|own| own.fortress_position.into()),
            Of::Allies => self.union.as_ref().map(|union| union.guilds.len() as u64),
            Of::Wars => Some(self.wars.len() as u64),
            Of::Gold => Some(self.gold),
        };
        count.unwrap_or(0)
    }
}

/// One bot's guild, and the step it takes there.
pub struct Guild {
    me: usize,
    board: Arc<Board>,
    now: Picture,
    /// What there was to see when it took its step on.
    was: Picture,
    /// What the server has shown it any of. Only then it can see that none is left.
    had: BTreeSet<Of>,
    /// The guild record as far as it has come.
    record: BytesMut,
    /// The wars that are over, by the name of the enemy, and whether its guild won.
    over: Vec<(String, bool)>,
    /// The war that its guild gave up last.
    given_up: Option<u32>,
    doing: Option<GuildStep>,
    /// The opcode of the answer to what it asked for last, and whether that has said yes.
    answer: u16,
    agreed: bool,
    /// The NPC it selected.
    npc: u32,
    /// What there is to fetch, as the server says.
    prize: Option<u64>,
    /// Why a packet that came between two steps does not read.
    amiss: Option<String>,
}

impl Guild {
    pub fn new(me: usize, board: &Arc<Board>) -> Guild {
        Guild {
            me,
            board: Arc::clone(board),
            now: Picture::default(),
            was: Picture::default(),
            had: BTreeSet::new(),
            record: BytesMut::new(),
            over: Vec::new(),
            given_up: None,
            doing: None,
            answer: 0,
            agreed: false,
            npc: 0,
            prize: None,
            amiss: None,
        }
    }

    /// The bot takes `step` on.
    pub fn begin(&mut self, step: &GuildStep) -> Goes {
        (self.agreed, self.prize, self.was) = (false, None, self.now.clone());
        self.doing = Some(step.clone());
        let goes = match self.amiss.take() {
            Some(why) => Goes::Not(why),
            None => self.asks(step).unwrap_or_else(Goes::Not),
        };
        self.ends(goes)
    }

    /// What the bot sends to begin with.
    fn asks(&self, step: &GuildStep) -> Result<Goes, String> {
        let bot = |k: isize| self.board.after(self.me, k).ok_or("no such bot");
        let id = |k: isize| bot(k)?.0.ok_or("not in the world");
        let member_id = |k: isize| {
            let member = self.now.member(&bot(k)?.1);
            member.map(|its| its.member_id).ok_or("not in the guild")
        };
        Ok(match step {
            GuildStep::Found(npc)
            | GuildStep::Rise(npc)
            | GuildStep::Prize(npc)
            | GuildStep::Disband(npc) => {
                let unique_id = self.board.admin.npc(*npc)?;
                sends(SelectEntityRequest { unique_id })
            }
            GuildStep::Leave(npc) => {
                let npc_unique_id = self.board.admin.npc(*npc)?;
                sends(GuildLeaveRequest { npc_unique_id })
            }
            GuildStep::HandOver { to, at } => sends(GuildMasterTransferRequest {
                npc_unique_id: self.board.admin.npc(*at)?,
                member_id: member_id(*to)?,
            }),
            GuildStep::Invite(k) => sends(GuildInviteRequest { unique_id: id(*k)? }),
            GuildStep::Donate(amount) => sends(GuildDonateRequest { amount: *amount }),
            GuildStep::Notice(text) => sends(GuildNoticeEditRequest {
                title: text.clone(),
                message: text.clone(),
            }),
            GuildStep::Rights { of, are } => {
                let change = GuildPermissionChange {
                    member_id: member_id(*of)?,
                    permissions: *are,
                };
                sends(GuildPermissionUpdateRequest {
                    changes: vec![change],
                })
            }
            GuildStep::Post { to, post } => sends(SiegeAuthorityUpdateRequest {
                char_id: member_id(*to)?,
                authority: *post,
            }),
            GuildStep::Expel(k) => {
                let member_name = bot(*k)?.1;
                sends(GuildKickRequest { member_name })
            }
            GuildStep::Ally(k) => {
                let target_unique_id = id(*k)?;
                sends(UnionInviteRequest { target_unique_id })
            }
            GuildStep::LeaveUnion => sends(UnionLeaveRequest),
            GuildStep::War { on, goal, stake } => sends(GuildWarStartRequest {
                guild: bot(*on)?.1,
                terms: GuildWarTerms {
                    kind: 0,
                    period: GuildWarTerms::lasting(0, 1, 0),
                    goal: *goal,
                    stake: *stake,
                },
            }),
            GuildStep::Yield(k) => {
                let war = self.now.war(&bot(*k)?.1).ok_or("no war with it")?;
                let war_id = war.war_id;
                sends(GuildWarEndRequest { war_id })
            }
            GuildStep::Joined(_)
            | GuildStep::Reads(_)
            | GuildStep::Won(_)
            | GuildStep::Lost(_)
            | GuildStep::Sees(_) => WAITS,
        })
    }

    /// The time of its step is up: how far it came.
    pub fn gives_up(&mut self) -> Option<String> {
        let step = self.doing.take()?;
        let name = self.name(0);
        let count = |of: &Of| {
            if self.had.contains(of) {
                format!("{of:?} {}", self.now.count(*of, &name))
            } else {
                format!("no {of:?} so far")
            }
        };
        Some(match step {
            GuildStep::Sees(wanted) => wanted.keys().map(count).collect::<Vec<_>>().join(", "),
            _ if self.agreed => "the server said yes, but it is not so".to_owned(),
            _ => "no answer".to_owned(),
        })
    }

    /// A packet came in.
    pub fn hear(&mut self, opcode: u16, data: &[u8]) -> Goes {
        let is_answer = self.doing.is_some() && opcode == self.answer;
        if !is_answer && !SHOWN.contains(&opcode) {
            return WAITS;
        }
        let goes = match data {
            [2, lo, hi, ..] if is_answer => refused(u16::from_le_bytes([*lo, *hi])),
            _ => {
                self.agreed |= is_answer && data.starts_with(&[1]);
                match Packet::deserialize(opcode, Bytes::copy_from_slice(data)) {
                    Ok(packet) => self.reads(packet),
                    Err(why) => Goes::Not(format!("{opcode:#06X} does not read: {why}")),
                }
            }
        };
        let (name, now) = (self.name(0), &self.now);
        let shown = Of::ALL.into_iter().filter(|of| now.count(*of, &name) > 0);
        self.had.extend(shown);
        self.ends(goes)
    }

    /// A step that ends is not taken any more. What a step waits for may be so already.
    fn ends(&mut self, goes: Goes) -> Goes {
        let Some(step) = &self.doing else {
            if let Goes::Not(why) = goes {
                self.amiss = Some(why);
            }
            return WAITS;
        };
        let may_end = goes == WAITS && (self.agreed || !step.is_answered());
        let goes = if may_end && self.is_so(step) {
            Goes::Done
        } else {
            goes
        };
        match &goes {
            Goes::On(Some((opcode, _))) => (self.answer, self.agreed) = (opcode + 0x4000, false),
            Goes::On(None) => {}
            _ => self.doing = None,
        }
        goes
    }

    /// The name of that bot and of the guild it founded; none is empty.
    fn name(&self, k: isize) -> String {
        let bot = self.board.after(self.me, k);
        bot.map(|(_, name)| name).unwrap_or_default()
    }

    fn is_so(&self, step: &GuildStep) -> bool {
        let guild = self.now.guild.as_ref();
        let member = |k: isize| self.now.member(&self.name(k));
        let name = self.name(0);
        let more = |of: Of| {
            let was = self.was.count(of, &name);
            self.now.count(of, &name).checked_sub(was)
        };
        match step {
            GuildStep::Found(_) => guild.is_some_and(|its| its.name == name),
            GuildStep::Joined(k) => guild.is_some_and(|its| its.name == self.name(*k)),
            GuildStep::Invite(k) => member(*k).is_some(),
            GuildStep::Donate(amount) => {
                let amount = u64::from(*amount);
                more(Of::Given) == Some(amount) && more(Of::Points) >= Some(amount)
            }
            GuildStep::Rise(_) => more(Of::Level) == Some(1),
            GuildStep::Notice(text) | GuildStep::Reads(text) => {
                guild.is_some_and(|its| [&its.notice, &its.message] == [text; 2])
            }
            GuildStep::Rights { of, are } => member(*of).is_some_and(|m| m.permissions == *are),
            GuildStep::Post { to, post } => {
                member(*to).is_some_and(|its| its.fortress_position == *post)
            }
            GuildStep::Expel(k) => member(*k).is_none(),
            GuildStep::HandOver { to, .. } => member(*to).is_some_and(GuildMember::is_master),
            GuildStep::Leave(_) | GuildStep::Disband(_) => guild.is_none(),
            GuildStep::Ally(k) => {
                let (name, union) = (self.name(*k), self.now.union.as_ref());
                union.is_some_and(|its| its.guilds.iter().any(|guild| guild.name == name))
            }
            GuildStep::LeaveUnion => self.now.union.is_none(),
            GuildStep::War { on, goal, stake } => {
                let war = self.now.war(&self.name(*on));
                war.is_some_and(|war| (war.goal, war.prize) == (*goal, 2 * stake))
                    && self.now.gold + u64::from(*stake) == self.was.gold
            }
            GuildStep::Yield(k) => {
                let war = self.now.war(&self.name(*k)).map(|war| war.war_id);
                war.is_some() && war == self.given_up
            }
            GuildStep::Won(k) => self.over.contains(&(self.name(*k), true)),
            GuildStep::Lost(k) => self.over.contains(&(self.name(*k), false)),
            GuildStep::Prize(_) => more(Of::Gold) == self.prize,
            GuildStep::Sees(wanted) => {
                let is_there = |(of, many): (&Of, &u64)| {
                    self.had.contains(of) && self.now.count(*of, &name) == *many
                };
                wanted.iter().all(is_there)
            }
        }
    }

    /// What a packet shows, and what the bot asks for next in its step.
    fn reads(&mut self, packet: Packet) -> Goes {
        let npc_unique_id = self.npc;
        match packet {
            Packet::SelectEntityResponse(answer) => {
                let npc_unique_id = answer.unique_id;
                self.npc = npc_unique_id;
                let name = self.name(0);
                return match self.doing {
                    Some(GuildStep::Found(_)) => sends(GuildCreateRequest {
                        npc_unique_id,
                        name,
                    }),
                    Some(GuildStep::Rise(_)) => sends(GuildPromoteRequest { npc_unique_id }),
                    Some(GuildStep::Disband(_)) => sends(GuildDisbandRequest { npc_unique_id }),
                    _ => sends(GuildWarRewardRequest { npc_unique_id }),
                };
            }
            Packet::GuildWarRewardAck(answer) => {
                self.prize = answer.gold.map(u64::from);
                return sends(GuildWarPrizeRequest { npc_unique_id });
            }
            Packet::GuildCreatedData(answer) => self.now.guild = answer.data,
            Packet::GuildDataBegin(_) => self.record.clear(),
            Packet::GuildDataBody(part) => self.record.extend_from_slice(&part.data),
            Packet::GuildDataEnd(_) => match GuildData::parse(self.record.split().freeze()) {
                Ok(guild) => self.now.guild = Some(guild),
                Err(why) => return Goes::Not(format!("the guild does not read: {why}")),
            },
            Packet::GuildUpdate(update) => self.changes(update),
            Packet::UnionData(union) => self.now.union = Some(union),
            Packet::GuildWarInfo(info) => {
                self.now.wars = info.wars.into_iter().filter_map(|war| war.0).collect();
            }
            Packet::CharacterPointsUpdate(CharacterPointsUpdate::Gold { amount, .. }) => {
                self.now.gold = amount;
            }
            _ => {}
        }
        WAITS
    }

    fn changes(&mut self, update: GuildUpdate) {
        let own = self.now.member(&self.name(0)).map(|own| own.member_id);
        let is_out = match &update {
            GuildUpdate::Disbanded => true,
            GuildUpdate::Left { member_id, .. } => Some(*member_id) == own,
            _ => false,
        };
        if is_out {
            let gold = self.now.gold;
            self.now = Picture {
                gold,
                ..Picture::default()
            };
        }
        let Picture {
            guild: Some(guild),
            union,
            wars,
            ..
        } = &mut self.now
        else {
            return;
        };
        match update {
            GuildUpdate::Joined { member } => guild.members.push(member),
            GuildUpdate::Left { member_id, .. } => {
                guild.members.retain(|member| member.member_id != member_id);
            }
            GuildUpdate::Guild { change } => {
                set(&mut guild.level, change.level);
                set(&mut guild.guild_points, change.guild_points);
                set(&mut guild.notice, change.notice);
                set(&mut guild.message, change.message);
            }
            GuildUpdate::Member { member_id, change } => turns(guild, member_id, change),
            GuildUpdate::Members { changes } => {
                for (member_id, change) in changes.0 {
                    turns(guild, member_id, change);
                }
            }
            GuildUpdate::Permissions { changes } => {
                for its in changes {
                    let change = GuildMemberChange::permissions(its.permissions);
                    turns(guild, its.member_id, change);
                }
            }
            GuildUpdate::UnionJoined { guild: joins } => {
                if let Some(union) = union {
                    union.guilds.push(joins);
                }
            }
            GuildUpdate::UnionLost { loss } => match (loss, union) {
                (UnionLoss::Left { guild_id } | UnionLoss::Expelled { guild_id }, Some(union))
                    if guild_id != guild.guild_id =>
                {
                    union.guilds.retain(|its| its.guild_id != guild_id);
                }
                (_, union) => *union = None,
            },
            GuildUpdate::WarBegan { war } => wars.push(war),
            GuildUpdate::WarGivenUp { war_id } => self.given_up = Some(war_id),
            GuildUpdate::WarOver { war_id, winner } => {
                if let Some(nth) = wars.iter().position(|war| war.war_id == war_id) {
                    let won = winner == guild.guild_id;
                    self.over.push((wars.remove(nth).enemy, won));
                }
            }
            _ => {}
        }
    }
}

fn set<T>(what: &mut T, to: Option<T>) {
    if let Some(to) = to {
        *what = to;
    }
}

/// What changes at the member of this number.
fn turns(guild: &mut GuildData, member_id: u32, change: GuildMemberChange) {
    let mut members = guild.members.iter_mut();
    if let Some(member) = members.find(|member| member.member_id == member_id) {
        set(&mut member.class, change.class);
        set(&mut member.guild_points, change.guild_points);
        set(&mut member.permissions, change.permissions);
        set(&mut member.fortress_position, change.fortress_position);
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::guild::{
        GuildChange, GuildCreatedData, GuildDataBegin, GuildDataBody, GuildDataEnd,
        GuildDisbandAck, GuildDonateAck, GuildKickAck, GuildPermissionUpdateAck,
        GUILD_CLASS_MASTER, GUILD_CLASS_MEMBER, GUILD_LEFT,
    };
    use packets::agent::guild_union::UnionGuild;
    use packets::agent::guild_war::{GuildWarPrizeAck, GuildWarRewardAck};
    use packets::agent::ingame::SelectEntityResponse;

    use super::*;
    use crate::ablauf::frame;

    /// The bots `a` and `b` with the unique ids 1 and 2. `a` leads a guild with `members`.
    fn bots(members: &[&str]) -> [Guild; 2] {
        let board = Arc::new(Board::new(2));
        for (bot, name) in ["a", "b"].into_iter().enumerate() {
            board.enters(bot, name);
            board.is(bot, bot as u32 + 1);
        }
        let [mut lead, other] = [0, 1].map(|me| Guild::new(me, &board));
        lead.now.guild = Some(guild(members));
        [lead, other]
    }

    fn member((nth, name): (usize, &&str)) -> GuildMember {
        GuildMember {
            member_id: name.as_bytes()[0].into(),
            name: name.to_string(),
            class: [GUILD_CLASS_MASTER, GUILD_CLASS_MEMBER][nth.min(1)],
            level: 20,
            guild_points: 0,
            permissions: 0,
            contribution: 0,
            war_kills: 0,
            war_deaths: 0,
            nickname: String::new(),
            model_id: 1907,
            fortress_position: 0,
            is_offline: false,
        }
    }

    /// The guild that `a` founded.
    fn guild(members: &[&str]) -> GuildData {
        GuildData {
            guild_id: 7,
            name: "a".to_owned(),
            level: 1,
            guild_points: 0,
            notice: String::new(),
            message: String::new(),
            crest: 0,
            mercenary_attr: 0,
            member_count: members.len() as u8,
            members: members.iter().enumerate().map(member).collect(),
            elections: Vec::new(),
        }
    }

    fn founded() -> GuildCreatedData {
        GuildCreatedData {
            result: 1,
            data: Some(guild(&["a"])),
            error_code: None,
            penalty_time: None,
        }
    }

    fn selected(unique_id: u32) -> SelectEntityResponse {
        SelectEntityResponse {
            result: 1,
            unique_id,
            tail: Bytes::new(),
        }
    }

    fn hears(bot: &mut Guild, packet: impl Into<Packet>) -> Goes {
        let (opcode, body) = frame(packet);
        bot.hear(opcode, &body)
    }

    fn sees(of: Of, many: u64) -> GuildStep {
        GuildStep::Sees(BTreeMap::from([(of, many)]))
    }

    /// The bot takes on a step at an NPC that it has selected already.
    fn selects(bot: &mut Guild, step: GuildStep) {
        bot.was = bot.now.clone();
        (bot.doing, bot.answer) = (Some(step), 0xB045);
    }

    #[test]
    fn a_guild_is_founded_at_the_npc_the_bot_selects_first() {
        let [mut lead, _] = bots(&[]);
        lead.now.guild = None;
        selects(&mut lead, GuildStep::Found(2021));
        let founds = sends(GuildCreateRequest {
            npc_unique_id: 70,
            name: "a".to_owned(),
        });
        assert_eq!(hears(&mut lead, selected(70)), founds);
        assert_eq!(hears(&mut lead, founded()), Goes::Done);
    }

    #[test]
    fn a_guild_ends_at_the_npc_the_bot_selects_first() {
        let [mut lead, _] = bots(&["a"]);
        selects(&mut lead, GuildStep::Disband(2021));
        let ends = sends(GuildDisbandRequest { npc_unique_id: 70 });
        assert_eq!(hears(&mut lead, selected(70)), ends);
        assert_eq!(hears(&mut lead, GuildUpdate::Disbanded), WAITS);
        assert_eq!(hears(&mut lead, GuildDisbandAck::of(Ok(()))), Goes::Done);
    }

    #[test]
    fn a_step_is_done_when_the_guild_shows_it_and_the_server_says_yes() {
        let [mut lead, _] = bots(&["a", "b"]);
        lead.begin(&GuildStep::Donate(300));
        let given = GuildUpdate::Member {
            member_id: b'a'.into(),
            change: GuildMemberChange::points(300),
        };
        let change = GuildChange::points(300);
        assert_eq!(hears(&mut lead, given), WAITS);
        assert_eq!(hears(&mut lead, GuildUpdate::Guild { change }), WAITS);
        assert_eq!(hears(&mut lead, GuildDonateAck::of(Ok(300))), Goes::Done);

        lead.begin(&GuildStep::Rights { of: 1, are: 5 });
        let yes = GuildPermissionUpdateAck::of(Ok(()));
        assert_eq!(hears(&mut lead, yes), WAITS, "nobody has other rights");
        assert!(lead.gives_up().unwrap().contains("not so"));

        lead.begin(&GuildStep::Expel(1));
        let no = GuildKickAck::of(Err(0x4C11));
        assert_eq!(hears(&mut lead, no), refused(0x4C11));
    }

    #[test]
    fn who_is_asked_in_is_in_with_the_guild_record_and_out_when_it_has_left() {
        let [_, mut asked] = bots(&[]);
        assert_eq!(asked.begin(&GuildStep::Joined(-1)), WAITS);
        hears(&mut asked, GuildDataBegin);
        let record = Bytes::from(guild(&["a", "b"]));
        for data in [record.slice(..20), record.slice(20..)] {
            assert_eq!(hears(&mut asked, GuildDataBody { data }), WAITS);
        }
        assert_eq!(hears(&mut asked, GuildDataEnd), Goes::Done);
        assert_eq!(asked.begin(&sees(Of::Members, 2)), Goes::Done);
        assert_eq!(asked.begin(&sees(Of::Members, 0)), WAITS);
        let (member_id, reason) = (b'b'.into(), GUILD_LEFT);
        let left = GuildUpdate::Left { member_id, reason };
        assert_eq!(hears(&mut asked, left), Goes::Done);
    }

    #[test]
    fn none_is_left_only_of_what_there_was() {
        let [_, mut alone] = bots(&[]);
        for of in Of::ALL {
            assert_eq!(alone.begin(&sees(of, 0)), WAITS);
            assert_eq!(alone.gives_up(), Some(format!("no {of:?} so far")));
        }
    }

    #[test]
    fn a_union_has_the_guilds_that_came_and_did_not_go() {
        let [mut lead, _] = bots(&["a"]);
        let ally = |guild_id: u32, name: &str| UnionGuild {
            guild_id,
            name: name.to_owned(),
            level: 2,
            master: name.to_owned(),
            master_ref_id: 1907,
            member_count: 1,
        };
        lead.begin(&GuildStep::Ally(1));
        let union = UnionData {
            union_id: 7,
            crest: 0,
            master_guild: 7,
            guilds: vec![ally(7, "a"), ally(8, "b")],
        };
        assert_eq!(hears(&mut lead, union), Goes::Done);
        let guild = ally(9, "c");
        hears(&mut lead, GuildUpdate::UnionJoined { guild });
        let loss = UnionLoss::Left { guild_id: 8 };
        hears(&mut lead, GuildUpdate::UnionLost { loss });
        assert_eq!(lead.now.count(Of::Allies, "a"), 2);
        assert_eq!(lead.begin(&sees(Of::Allies, 0)), WAITS);
        let loss = UnionLoss::Dissolved;
        let lost = GuildUpdate::UnionLost { loss };
        assert_eq!(hears(&mut lead, lost), Goes::Done);
    }

    #[test]
    fn a_war_takes_the_stake_goes_on_when_it_is_given_up_and_has_a_winner() {
        let [mut lead, _] = bots(&["a"]);
        let purse = |amount| CharacterPointsUpdate::Gold { amount, display: 0 };
        hears(&mut lead, purse(5000));
        lead.begin(&GuildStep::War {
            on: 1,
            goal: 1,
            stake: 1000,
        });
        assert_eq!(hears(&mut lead, purse(4000)), WAITS);
        let war = GuildWar {
            war_id: 3,
            seconds_left: 3600,
            goal: 1,
            prize: 2000,
            declarer: 7,
            defender: 8,
            declarer_points: 0,
            defender_points: 0,
            enemy: "b".to_owned(),
        };
        assert_eq!(hears(&mut lead, GuildUpdate::WarBegan { war }), Goes::Done);
        let gives_up = sends(GuildWarEndRequest { war_id: 3 });
        assert_eq!(lead.begin(&GuildStep::Yield(1)), gives_up);
        let given_up = GuildUpdate::WarGivenUp { war_id: 3 };
        assert_eq!(hears(&mut lead, given_up), Goes::Done);
        assert_eq!(lead.begin(&GuildStep::Lost(1)), WAITS);
        let (war_id, winner) = (3, 8);
        let over = GuildUpdate::WarOver { war_id, winner };
        assert_eq!(hears(&mut lead, over), Goes::Done);
        assert_eq!(lead.begin(&sees(Of::Wars, 0)), Goes::Done);

        selects(&mut lead, GuildStep::Prize(2021));
        let npc_unique_id = 70;
        let asks = sends(GuildWarRewardRequest { npc_unique_id });
        assert_eq!(hears(&mut lead, selected(70)), asks);
        let fetches = sends(GuildWarPrizeRequest { npc_unique_id });
        let there_is = GuildWarRewardAck::of(Ok(2000));
        assert_eq!(hears(&mut lead, there_is), fetches);
        hears(&mut lead, purse(6000));
        let yes = GuildWarPrizeAck::of(Ok(()));
        assert_eq!(hears(&mut lead, yes), Goes::Done);
    }
}
