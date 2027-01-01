//! What a bot does in an academy: it founds one at a storekeeper, takes others in, by asking them or
//! through the board of academies that look for members, writes the notice and graduates.
//!
//! Idea: as in a party ([`crate::groups`]) a step is done when the server says that what it is
//! about is so. Each bot keeps its academy as the packets give it ([`Membership::hear`]), and
//! most steps are a question to that ([`Membership::is_so`]). The server lets nobody leave an
//! academy on the day it came in, and its founder not for a week: so a bot takes these steps once
//! in a world, and that the server refuses to let it go is a step too (`Step::Refused`).

use std::sync::Arc;
use std::time::Instant;

use bytes::Bytes;
use packets::agent::academy::{
    Academy, AcademyCreationRequest, AcademyExpelAck, AcademyExpelRequest, AcademyGraduateAck,
    AcademyGraduateRequest, AcademyInviteAck, AcademyLeaveAck, AcademyLeaveRequest,
    AcademyMemberChange, AcademyNoticeEditAck, AcademyNoticeEditRequest, AcademyUpdate,
    ACADEMY_EXPELLED, ACADEMY_LEADER, ACADEMY_LEFT,
};
use packets::agent::academy_match::{
    AcademyMatchCreationRequest, AcademyMatchDeleteRequest, AcademyMatchForm,
    AcademyMatchJoinRequest, AcademyMatchJoinResponse, AcademyMatchListPage,
    AcademyMatchListRequest,
};
use packets::agent::ingame::{AcademyInviteRequest, SelectEntityRequest};
use packets::Packet;
use serde::Deserialize;

use crate::ablauf::Board;
use crate::groups::{answered, refused, sends, Goes, AGAIN, WAITS};

/// What a bot reads of its academy: who asks to come in (0x747E), the academy (0x3C81) and its
/// changes (0x3C80), the NPC it selects (0xB045), and the answers to what it asks for.
const HEARD: [u16; 14] = [
    0x747E, 0x3C80, 0x3C81, 0xB045, 0xB470, 0xB472, 0xB473, 0xB474, 0xB475, 0xB477, 0xB47A, 0xB47C,
    0xB47D, 0xB47E,
];

/// Why somebody is not in the academy any more, besides what [`AcademyUpdate::Left`] says.
const GRADUATED: u8 = 0;
/// The refusal of an application while the leader has not answered another one yet.
const ASKED: u16 = 0x6827;

/// A step in an academy. A number with a sign names bot `n` plus it.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcademyStep {
    /// Founds an academy at the NPC of this model.
    Found(u32),
    /// Writes this as the title and the text of the notice.
    Notice(String),
    /// Asks that bot in. A bot that is asked says yes.
    Invite(isize),
    /// Puts an entry with this title on the board. Who applies comes in. The server refuses one
    /// that `seeks` (`ACADEMY_SEEKS_*`) a role the academy has no room for.
    Post {
        title: String,
        seeks: u8,
    },
    /// Takes its entry down.
    TakeDown,
    /// Looks for the entry of that bot on the board until it is there, and comes in through it.
    Apply(isize),
    /// So many are in the academy.
    Holds(usize),
    /// Throws that bot out.
    Expel(isize),
    Leave,
    /// Graduates and gives the academy this mark, 0 to 4.
    Graduate(u8),
    /// That bot has graduated.
    Graduated(isize),
    /// The bot itself has so many points of honor.
    Honor(u32),
}

/// One bot's place in an academy, and the step it takes there.
pub struct Membership {
    me: usize,
    board: Arc<Board>,
    academy: Option<Academy>,
    /// Who is not in it any more, and why.
    gone: Vec<(String, u8)>,
    /// The number of its entry on the board.
    entry: Option<u32>,
    doing: Option<AcademyStep>,
    /// Whether it applied and may come in.
    accepted: bool,
    again: Option<Instant>,
}

impl Membership {
    pub fn new(me: usize, board: &Arc<Board>) -> Membership {
        Membership {
            me,
            board: Arc::clone(board),
            academy: None,
            gone: Vec::new(),
            entry: None,
            doing: None,
            accepted: false,
            again: None,
        }
    }

    /// The bot takes `step` on.
    pub fn begin(&mut self, step: &AcademyStep) -> Goes {
        (self.accepted, self.again) = (false, None);
        self.doing = Some(step.clone());
        let goes = self.asks(step).unwrap_or_else(Goes::Not);
        self.ends(goes)
    }

    /// What the bot sends to begin with.
    fn asks(&self, step: &AcademyStep) -> Result<Goes, String> {
        let bot = |k: isize| self.board.after(self.me, k).ok_or("no such bot");
        Ok(match step {
            AcademyStep::Found(model) => {
                let unique_id = self.board.admin.npc(*model)?;
                sends(SelectEntityRequest { unique_id })
            }
            AcademyStep::Notice(text) => sends(AcademyNoticeEditRequest {
                title: text.clone(),
                notice: text.clone(),
            }),
            AcademyStep::Invite(k) => {
                let unique_id = bot(*k)?.0.ok_or("not in the world")?;
                sends(AcademyInviteRequest { unique_id })
            }
            AcademyStep::Post { title, seeks } => {
                let entry = AcademyMatchForm {
                    number: 0,
                    academy_id: 0,
                    seeks: *seeks,
                    title: title.clone(),
                };
                sends(AcademyMatchCreationRequest { entry })
            }
            AcademyStep::TakeDown => {
                let number = self.entry.ok_or("no entry")?;
                sends(AcademyMatchDeleteRequest { number })
            }
            AcademyStep::Apply(k) => {
                bot(*k)?;
                sends(AcademyMatchListRequest { page: 0 })
            }
            AcademyStep::Expel(k) => {
                let member_name = bot(*k)?.1;
                sends(AcademyExpelRequest { member_name })
            }
            AcademyStep::Leave => sends(AcademyLeaveRequest),
            AcademyStep::Graduate(rating) => sends(AcademyGraduateRequest { rating: *rating }),
            AcademyStep::Holds(_) | AcademyStep::Graduated(_) | AcademyStep::Honor(_) => WAITS,
        })
    }

    /// The time of its step is up: how far it came.
    pub fn gives_up(&mut self) -> Option<String> {
        let members = self.academy.as_ref().map_or(0, |its| its.members.len());
        let again = self.again.take();
        Some(match self.doing.take()? {
            AcademyStep::Holds(_) => format!("{members} in the academy"),
            AcademyStep::Honor(_) => format!("{} points", self.honor().unwrap_or(0)),
            AcademyStep::Apply(_) if again.is_some() => "not on the board".to_owned(),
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

    /// What it asks for again now: the board.
    pub fn again(&mut self, now: Instant) -> Goes {
        if self.again.is_none_or(|at| now < at) {
            return WAITS;
        }
        self.again = None;
        sends(AcademyMatchListRequest { page: 0 })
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
            (self.doing, self.again) = (None, None);
        }
        goes
    }

    fn is_so(&self, step: &AcademyStep) -> bool {
        let gone = |k: isize, why: u8| {
            let its = self.board.after(self.me, k);
            its.is_some_and(|(_, name)| self.gone.contains(&(name, why)))
        };
        let academy = self.academy.as_ref();
        match step {
            AcademyStep::Post { .. } | AcademyStep::TakeDown => false,
            AcademyStep::Found(_) => self.is_led_by(0),
            AcademyStep::Apply(k) => self.accepted && self.is_led_by(*k),
            AcademyStep::Notice(text) => academy.is_some_and(|its| its.notice == *text),
            AcademyStep::Invite(k) => self.role(*k).is_some(),
            AcademyStep::Holds(count) => academy.is_some_and(|its| its.members.len() == *count),
            AcademyStep::Expel(k) => gone(*k, ACADEMY_EXPELLED),
            AcademyStep::Leave => gone(0, ACADEMY_LEFT),
            AcademyStep::Graduate(_) => gone(0, GRADUATED),
            AcademyStep::Graduated(k) => gone(*k, GRADUATED),
            AcademyStep::Honor(points) => self.honor() == Some(*points),
        }
    }

    /// The role and the points of honor of that bot, if it is in the academy.
    fn role(&self, k: isize) -> Option<(u8, u32)> {
        let (_, name) = self.board.after(self.me, k)?;
        let mut members = self.academy.as_ref()?.members.iter();
        let its = members.find(|member| member.name == name)?;
        Some((its.role, its.honor_points))
    }

    fn is_led_by(&self, k: isize) -> bool {
        self.role(k).is_some_and(|(role, _)| role == ACADEMY_LEADER)
    }

    fn honor(&self) -> Option<u32> {
        self.role(0).map(|(_, points)| points)
    }

    /// What a packet says to the academy, and to the step that waits for it.
    fn reads(&mut self, now: Instant, packet: Packet) -> Goes {
        match (packet, self.doing.clone()) {
            (Packet::AcademyMatchJoinNotify(asks), _) => sends(AcademyMatchJoinResponse {
                request_id: asks.request_id,
                join_id: asks.join_id,
                accept: 1,
            }),
            (Packet::AcademyData(data), _) => {
                self.academy = Some(data.academy);
                WAITS
            }
            (Packet::AcademyUpdate(update), _) => {
                self.changes(update);
                WAITS
            }
            (Packet::SelectEntityResponse(answer), Some(AcademyStep::Found(_))) => {
                if answer.result != 1 {
                    return Goes::Not("the NPC cannot be selected".to_owned());
                }
                sends(AcademyCreationRequest {
                    npc_unique_id: answer.unique_id,
                })
            }
            (Packet::AcademyCreationResponse(answer), Some(AcademyStep::Found(_))) => {
                self.academy = answer.academy.or(self.academy.take());
                answer.error_code.map_or(WAITS, refused)
            }
            (
                Packet::AcademyMatchCreationResponse(answer),
                Some(AcademyStep::Post { title, seeks }),
            ) => match answer.entry {
                Some(entry) if (&entry.title, entry.seeks) == (&title, seeks) => {
                    self.entry = Some(entry.number);
                    Goes::Done
                }
                _ => answered(answer.error_code, "another entry than it asked for"),
            },
            (Packet::AcademyMatchDeleteResponse(answer), Some(AcademyStep::TakeDown)) => {
                match answer.number {
                    Some(number) if self.entry.take() == Some(number) => Goes::Done,
                    _ => answered(answer.error_code, "another entry than its own"),
                }
            }
            (Packet::AcademyMatchListResponse(answer), Some(AcademyStep::Apply(k))) => {
                match answer.page {
                    Some(page) => self.finds(now, k, page),
                    None => answered(answer.error_code, "no page"),
                }
            }
            (Packet::AcademyMatchJoinAck(answer), Some(AcademyStep::Apply(_))) => {
                self.accepted = answer.answer == Some(1);
                let asked = answer.error_code == Some(ASKED);
                self.again = asked.then_some(now + AGAIN);
                if self.accepted || asked {
                    return WAITS;
                }
                answered(answer.error_code, "the leader did not say yes")
            }
            (
                Packet::AcademyInviteAck(AcademyInviteAck { error_code, .. })
                | Packet::AcademyExpelAck(AcademyExpelAck { error_code, .. })
                | Packet::AcademyLeaveAck(AcademyLeaveAck { error_code, .. })
                | Packet::AcademyGraduateAck(AcademyGraduateAck { error_code, .. })
                | Packet::AcademyNoticeEditAck(AcademyNoticeEditAck { error_code, .. }),
                Some(_),
            ) => error_code.map_or(WAITS, refused),
            _ => WAITS,
        }
    }

    fn changes(&mut self, update: AcademyUpdate) {
        if let AcademyUpdate::Entered { entry } = update {
            self.academy = entry.academy;
            return;
        }
        let Some(academy) = &mut self.academy else {
            return;
        };
        match update {
            AcademyUpdate::Disbanded => self.academy = None,
            AcademyUpdate::Joined { member } => academy.members.push(member),
            AcademyUpdate::Left { member_id, reason } => self.goes(member_id, reason),
            AcademyUpdate::Graduated { member_id, .. } => self.goes(member_id, GRADUATED),
            AcademyUpdate::Notice { title, notice } => {
                (academy.notice_title, academy.notice) = (title, notice);
            }
            AcademyUpdate::Member {
                member_id,
                change: AcademyMemberChange::HonorPoints { points },
            } => {
                let mut members = academy.members.iter_mut();
                if let Some(its) = members.find(|member| member.member_id == member_id) {
                    its.honor_points = points;
                }
            }
            _ => {}
        }
    }

    /// The member is not in the academy any more. For the bot itself that is over then.
    fn goes(&mut self, member_id: u32, why: u8) {
        let Some(academy) = &mut self.academy else {
            return;
        };
        let mut members = academy.members.iter();
        let Some(nth) = members.position(|member| member.member_id == member_id) else {
            return;
        };
        let name = academy.members.remove(nth).name;
        if self
            .board
            .after(self.me, 0)
            .is_some_and(|(_, own)| own == name)
        {
            self.academy = None;
        }
        self.gone.push((name, why));
    }

    /// The bot applies for the entry of that bot if it is on this page of the board, or asks for
    /// the next page. After the last one it begins again.
    fn finds(&mut self, now: Instant, k: isize, page: AcademyMatchListPage) -> Goes {
        let leader = self.board.after(self.me, k).map(|(_, name)| name);
        let mut entries = page.entries.into_iter();
        if let Some(its) = entries.find(|its| Some(&its.leader) == leader.as_ref()) {
            return sends(AcademyMatchJoinRequest {
                number: its.entry.number,
            });
        }
        let next = page.page_index.saturating_add(1);
        if next < page.page_count {
            return sends(AcademyMatchListRequest { page: next });
        }
        self.again = Some(now + AGAIN);
        WAITS
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::academy::{
        AcademyCreationResponse, AcademyDate, AcademyEntry, AcademyMember, AcademyPlace,
        ACADEMY_APPRENTICE,
    };
    use packets::agent::academy_match::{
        AcademyMatchEntry, AcademyMatchJoinAck, AcademyMatchJoinNotify, AcademyMatchListResponse,
        ACADEMY_SEEKS_APPRENTICES,
    };
    use packets::agent::ingame::SelectEntityResponse;

    use super::*;
    use crate::ablauf::frame;

    /// The bots `a` and `b` with the unique ids 1 and 2.
    fn bots() -> [Membership; 2] {
        let board = Arc::new(Board::new(2));
        for (bot, name) in ["a", "b"].into_iter().enumerate() {
            board.enters(bot, name);
            board.is(bot, bot as u32 + 1);
        }
        [0, 1].map(|me| Membership::new(me, &board))
    }

    fn member(name: &str, role: u8) -> AcademyMember {
        AcademyMember {
            academy_id: 3,
            member_id: name.as_bytes()[0].into(),
            ref_id: 1907,
            name: name.to_owned(),
            role,
            joined_at_level: 20,
            joined: AcademyDate::default(),
            level: 20,
            highest_level: 20,
            honor_points: 0,
            offline: false,
            place: AcademyPlace::default(),
            shown_name: name.to_owned(),
        }
    }

    /// The academy that `a` leads.
    fn academy(members: Vec<AcademyMember>) -> Academy {
        Academy {
            academy_id: 3,
            founded: AcademyDate::default(),
            honor_rank: 5,
            notice_title: String::new(),
            notice: String::new(),
            members,
        }
    }

    fn hears(bot: &mut Membership, packet: impl Into<Packet>) -> Goes {
        let (opcode, body) = frame(packet);
        bot.hear(Instant::now(), opcode, &body)
    }

    #[test]
    fn an_academy_is_founded_at_the_npc_the_bot_selects_first() {
        let [mut lead, _] = bots();
        lead.doing = Some(AcademyStep::Found(2013));
        let selected = SelectEntityResponse {
            result: 1,
            unique_id: 70,
            tail: Bytes::new(),
        };
        let founds = sends(AcademyCreationRequest { npc_unique_id: 70 });
        assert_eq!(hears(&mut lead, selected), founds);
        let founded = AcademyCreationResponse {
            result: 1,
            academy: Some(academy(vec![member("a", ACADEMY_LEADER)])),
            error_code: None,
            seconds_left: None,
        };
        assert_eq!(hears(&mut lead, founded), Goes::Done);
        assert_eq!(lead.begin(&AcademyStep::Holds(1)), Goes::Done, "already");
    }

    #[test]
    fn an_entry_seeks_only_whom_the_step_names() {
        let [mut lead, _] = bots();
        let step = AcademyStep::Post {
            title: "Come".to_owned(),
            seeks: ACADEMY_SEEKS_APPRENTICES,
        };
        let entry = AcademyMatchForm {
            number: 0,
            academy_id: 0,
            seeks: ACADEMY_SEEKS_APPRENTICES,
            title: "Come".to_owned(),
        };
        let posts = sends(AcademyMatchCreationRequest { entry });
        assert_eq!(lead.begin(&step), posts);
    }

    #[test]
    fn who_applies_is_in_when_the_server_gives_it_the_academy_and_then_graduates() {
        let [mut lead, mut comes] = bots();
        lead.academy = Some(academy(vec![member("a", ACADEMY_LEADER)]));
        let looks = sends(AcademyMatchListRequest { page: 0 });
        assert_eq!(comes.begin(&AcademyStep::Apply(-1)), looks);
        let entry = AcademyMatchEntry {
            entry: AcademyMatchForm {
                number: 8,
                academy_id: 3,
                seeks: ACADEMY_SEEKS_APPRENTICES,
                title: "Come".to_owned(),
            },
            registered_at: 0,
            level: 60,
            highest_level: 60,
            leader_ref_id: 1907,
            leader: "a".to_owned(),
            graduates: 0,
            honor_rank: 5,
            guardians: 0,
            apprentices: 0,
        };
        let page = |entries: Vec<AcademyMatchEntry>| AcademyMatchListResponse {
            result: 1,
            page: Some(AcademyMatchListPage {
                page_count: 1,
                page_index: 0,
                entries,
            }),
            error_code: None,
        };
        assert_eq!(hears(&mut comes, page(Vec::new())), WAITS);
        assert_eq!(comes.again(Instant::now() + AGAIN), looks);
        let applies = sends(AcademyMatchJoinRequest { number: 8 });
        assert_eq!(hears(&mut comes, page(vec![entry])), applies);
        let asks = AcademyMatchJoinNotify {
            request_id: 5,
            join_id: 2,
            number: 8,
            applicant_id: 98,
            level: 20,
            highest_level: 20,
            ref_id: 1907,
            name: "b".to_owned(),
        };
        let yes = AcademyMatchJoinResponse {
            request_id: 5,
            join_id: 2,
            accept: 1,
        };
        assert_eq!(hears(&mut lead, asks), sends(yes));
        let accepted = AcademyMatchJoinAck {
            result: 1,
            answer: Some(1),
            error_code: None,
        };
        assert_eq!(hears(&mut comes, accepted), WAITS, "it is not in yet");
        let new = member("b", ACADEMY_APPRENTICE);
        let entry = AcademyEntry {
            result: 1,
            academy: Some(academy(vec![member("a", ACADEMY_LEADER), new.clone()])),
            error_code: None,
        };
        let entered = AcademyUpdate::Entered { entry };
        assert_eq!(hears(&mut comes, entered), Goes::Done);

        assert_eq!(lead.begin(&AcademyStep::Holds(2)), WAITS);
        let joined = AcademyUpdate::Joined { member: new };
        assert_eq!(hears(&mut lead, joined), Goes::Done);
        let graduates = sends(AcademyGraduateRequest { rating: 4 });
        assert_eq!(comes.begin(&AcademyStep::Graduate(4)), graduates);
        let graduated = AcademyUpdate::Graduated {
            member_id: b'b'.into(),
            by_itself: true,
        };
        assert_eq!(hears(&mut comes, graduated.clone()), Goes::Done);
        assert_eq!(hears(&mut lead, graduated), WAITS);
        assert_eq!(lead.begin(&AcademyStep::Graduated(1)), Goes::Done);
        assert_eq!(lead.begin(&AcademyStep::Honor(20)), WAITS);
        let honor = AcademyUpdate::Member {
            member_id: b'a'.into(),
            change: AcademyMemberChange::HonorPoints { points: 20 },
        };
        assert_eq!(hears(&mut lead, honor), Goes::Done);
    }
}
