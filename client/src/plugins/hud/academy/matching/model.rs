//! What the player knows of the board where academies look for members, and what the server tells
//! of it [F OpenVSRO, e404152d5].

use std::time::Duration;

use bevy::prelude::*;

use packets::agent::academy::{Academy, ACADEMY_APPRENTICE, ACADEMY_GUARDIAN};
use packets::agent::academy_match::{
    AcademyMatchCreationResponse, AcademyMatchDeleteRequest, AcademyMatchDeleteResponse,
    AcademyMatchEditedResponse, AcademyMatchEntry, AcademyMatchForm, AcademyMatchJoinAck,
    AcademyMatchListPage, AcademyMatchListResponse, ACADEMY_SEEKS_APPRENTICES,
    ACADEMY_SEEKS_GUARDIANS,
};

use crate::net::out::NetOut;
use crate::plugins::error_text::{Refusal, Shown};
use crate::plugins::hud::academy::ROOM;
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::net::academy::{refuse, AcademyRoster};
use crate::plugins::net::news::{News, NewsTeller, Row};

/// How long the leader has to answer who asks to join.
pub const ANSWER_TIME: Duration = Duration::from_secs(15);

/// The code of 0xB47C when the board has no such entry.
const NO_ENTRY: u16 = 2;

const WRITTEN: Row = Row(
    Shown::Notice,
    "UIIT_STT_TC_MACHING_ENTRY",
    "Academy has been registered to the matching system.",
);
const CHANGED: Row = Row(
    Shown::Notice,
    "UIIT_STT_TC_MACHING_CORRECT",
    "Matching registration has been modified.",
);
const DELETED: Row = Row(
    Shown::Notice,
    "UIIT_STT_TC_MACHING_DELETE",
    "Academy that has been registered to the matching system has been deleted.",
);
const WITHDRAWN: Row = Row(
    Shown::Notice,
    "UIIT_STT_TC_MACHING_PULL_DELETE",
    "Registered Academy will be deleted from the matching system because no additional members can be recruited.",
);
const ACCEPTED: Row = Row(
    Shown::Notice,
    "UIIT_STT_TC_MACHING_COMPLETE",
    "Registration has been completed.",
);
const DECLINED: Row = Row(
    Shown::Line,
    "UIIT_MSG_TC_JOIN_CANCEL",
    "Request has been cancelled.",
);
const UNANSWERED: Row = Row(
    Shown::Line,
    "UIIT_MSG_TC_JOIN_NOREPLY",
    "Reply time has passed, thus registration has been cancelled.",
);

/// What a row of the board shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub number: u32,
    pub seeks: u8,
    pub title: String,
    pub leader: String,
    /// The number of the leader's model, which tells its race.
    pub model: u32,
    pub level: u8,
    pub highest_level: u8,
    pub graduates: u32,
    pub honor_rank: u8,
    pub members: u32,
}

impl From<&AcademyMatchEntry> for Entry {
    fn from(listed: &AcademyMatchEntry) -> Self {
        Self {
            number: listed.entry.number,
            seeks: listed.entry.seeks,
            title: listed.entry.title.clone(),
            leader: listed.leader.clone(),
            model: listed.leader_ref_id,
            level: listed.level,
            highest_level: listed.highest_level,
            graduates: listed.graduates,
            honor_rank: listed.honor_rank,
            // the leader is one more
            members: listed.guardians + listed.apprentices + 1,
        }
    }
}

impl Entry {
    /// What the player, the member `own`, has written on the board for its academy.
    fn written(
        form: &AcademyMatchForm,
        graduates: u32,
        academy: &Academy,
        own: &str,
    ) -> Option<Self> {
        let leader = academy.members.iter().find(|member| member.name == own)?;
        Some(Self {
            number: form.number,
            seeks: form.seeks,
            title: form.title.clone(),
            leader: leader.name.clone(),
            model: leader.ref_id,
            level: leader.level,
            highest_level: leader.highest_level,
            graduates,
            honor_rank: academy.honor_rank,
            members: academy.members.len() as u32,
        })
    }
}

/// What the rows can be sorted by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Number,
    Level,
    Race,
    Leader,
    Graduates,
    Members,
    HonorRank,
}

/// What the player looks for. A field that is empty takes all.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Search {
    pub leader: String,
    pub honor_rank: Option<u8>,
    pub seeks: Option<u8>,
}

impl Search {
    fn finds(&self, entry: &Entry) -> bool {
        (self.leader.is_empty() || self.leader == entry.leader)
            && self.honor_rank.is_none_or(|rank| rank == entry.honor_rank)
            && self.seeks.is_none_or(|seeks| seeks & entry.seeks != 0)
    }
}

#[derive(Resource, Debug, Default)]
pub struct Matching {
    pub open: bool,
    /// The entry of the academy that the player leads.
    pub own: Option<Entry>,
    /// The other entries of the page, by their numbers.
    pub others: Vec<Entry>,
    pub pages: u8,
    pub picked: Option<u32>,
    /// What the rows are sorted by, and whether it rises.
    order: Option<(Column, bool)>,
    search: Search,
    /// Whether a leader has not answered yet if the player may join.
    pub asks: bool,
    /// Whether the own entry is to go because the academy is full.
    withdraws: bool,
}

impl Matching {
    /// Takes over a page. Its first entry is the player's own, if the player leads that academy.
    /// Another member finds the entry of its academy there and once more in its place.
    fn read(&mut self, page: &AcademyMatchListPage, own: &str) {
        let mut entries: Vec<_> = page.entries.iter().map(Entry::from).collect();
        self.own = entries.first().filter(|entry| entry.leader == own).cloned();
        let own = self.own.as_ref().map(|entry| entry.number);
        entries.retain(|entry| Some(entry.number) != own);
        entries.sort_by_key(|entry| entry.number);
        entries.dedup_by_key(|entry| entry.number);
        self.others = entries;
        self.pages = page.page_count;
        self.picked = None;
        self.order = None;
        self.search = Search::default();
    }

    /// The other entries that the search finds, in their order.
    pub fn found(&self, is_european: impl Fn(u32) -> bool) -> Vec<&Entry> {
        let others = self.others.iter();
        let mut found: Vec<_> = others.filter(|entry| self.search.finds(entry)).collect();
        let Some((column, rises)) = self.order else {
            return found;
        };
        found.sort_by(|a, b| {
            let order = match column {
                Column::Number => a.number.cmp(&b.number),
                Column::Level => a.highest_level.cmp(&b.highest_level),
                Column::Race => is_european(a.model).cmp(&is_european(b.model)),
                Column::Leader => a.leader.to_lowercase().cmp(&b.leader.to_lowercase()),
                Column::Graduates => a.graduates.cmp(&b.graduates),
                Column::Members => a.members.cmp(&b.members),
                Column::HonorRank => a.honor_rank.cmp(&b.honor_rank),
            };
            if rises {
                order
            } else {
                order.reverse()
            }
        });
        found
    }

    /// Shows only what `search` finds, and says whether that is anything.
    pub fn look_for(&mut self, search: Search) -> bool {
        self.search = search;
        self.picked = None;
        self.others.iter().any(|entry| self.search.finds(entry))
    }

    /// The first press on a column has its rows fall, and each other one turns them around.
    pub fn sort_by(&mut self, column: Column) {
        let falls = self.order == Some((column, false));
        self.order = Some((column, falls));
        self.picked = None;
    }

    pub fn picked_entry(&self) -> Option<&Entry> {
        let number = self.picked?;
        self.others.iter().find(|entry| entry.number == number)
    }
}

/// Whether somebody whom an entry looks for still fits into the academy.
pub fn has_room(roster: &AcademyRoster, seeks: u8) -> bool {
    let Some(academy) = &roster.0 else {
        return false;
    };
    ROOM.iter().any(|&(role, room)| {
        let sought = match role {
            ACADEMY_GUARDIAN => ACADEMY_SEEKS_GUARDIANS,
            ACADEMY_APPRENTICE => ACADEMY_SEEKS_APPRENTICES,
            _ => 0,
        };
        let members = academy.members.iter();
        let there = members.filter(|member| member.role == role).count();
        seeks & sought != 0 && there < room
    })
}

/// 0xB47D: a page of the board.
pub fn on_page(
    mut answers: MessageReader<AcademyMatchListResponse>,
    vitals: Res<PlayerVitals>,
    mut matching: ResMut<Matching>,
    mut refusals: MessageWriter<Refusal>,
) {
    for answer in answers.read() {
        if let Some(page) = &answer.page {
            matching.read(page, &vitals.name);
        }
        if let Some(code) = answer.error_code {
            refuse("read the board", code, &mut refusals);
        }
    }
}

/// 0xB47A and 0xB47B: the entry as the board has it now.
pub fn on_written(
    mut written: MessageReader<AcademyMatchCreationResponse>,
    mut changed: MessageReader<AcademyMatchEditedResponse>,
    (roster, vitals): (Res<AcademyRoster>, Res<PlayerVitals>),
    mut matching: ResMut<Matching>,
    mut refusals: MessageWriter<Refusal>,
    mut news: NewsTeller,
) {
    let written = written.read().map(|answer| {
        let AcademyMatchCreationResponse {
            entry,
            graduates,
            error_code,
            ..
        } = answer;
        (entry, *graduates, *error_code, WRITTEN)
    });
    let changed = changed
        .read()
        .map(|answer| (&answer.entry, None, answer.error_code, CHANGED));
    for (form, graduates, code, told) in written.chain(changed) {
        if let (Some(form), Some(academy)) = (form, &roster.0) {
            let before = matching.own.as_ref().map(|entry| entry.graduates);
            let graduates = graduates.or(before).unwrap_or_default();
            matching.own = Entry::written(form, graduates, academy, &vitals.name);
            news.tell(News(told, Vec::new()));
        }
        if let Some(code) = code {
            refuse("write on the board", code, &mut refusals);
        }
    }
}

/// 0xB47C: the own entry is gone. The server may have been the first to take off that of a full
/// academy, and has none then.
pub fn on_deleted(
    mut answers: MessageReader<AcademyMatchDeleteResponse>,
    mut matching: ResMut<Matching>,
    mut refusals: MessageWriter<Refusal>,
    mut news: NewsTeller,
) {
    for answer in answers.read() {
        let withdrew = std::mem::take(&mut matching.withdraws);
        match answer.error_code {
            Some(code) if !withdrew || code != NO_ENTRY => {
                refuse("take the entry off the board", code, &mut refusals);
            }
            _ => {
                matching.own = None;
                let told = if withdrew { WITHDRAWN } else { DELETED };
                news.tell(News(told, Vec::new()));
            }
        }
    }
}

/// 0xB47E: what the leader said. A yes goes to both.
pub fn on_join_ack(
    mut answers: MessageReader<AcademyMatchJoinAck>,
    mut matching: ResMut<Matching>,
    mut refusals: MessageWriter<Refusal>,
    mut news: NewsTeller,
) {
    for answer in answers.read() {
        matching.asks = false;
        let told = answer.answer.map(|answer| match answer {
            0 => DECLINED,
            1 => ACCEPTED,
            _ => UNANSWERED,
        });
        if let Some(told) = told {
            news.tell(News(told, Vec::new()));
        }
        if let Some(code) = answer.error_code {
            refuse("ask to join", code, &mut refusals);
        }
    }
}

/// The entry goes when nobody else fits in, and with the academy.
pub fn withdraw_entry(
    (roster, vitals): (Res<AcademyRoster>, Res<PlayerVitals>),
    mut matching: ResMut<Matching>,
    out: NetOut,
) {
    let Some(own) = &matching.own else {
        return;
    };
    let (number, seeks) = (own.number, own.seeks);
    if !roster.is_led_by(&vitals.name) {
        matching.own = None;
    } else if !matching.withdraws && !has_room(&roster, seeks) {
        matching.withdraws = true;
        out.send(AcademyMatchDeleteRequest { number });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rows_are_sorted_and_searched() {
        let entry = |number, leader: &str, seeks, honor_rank| Entry {
            number,
            seeks,
            title: "Join".into(),
            leader: leader.into(),
            model: number,
            level: 60,
            highest_level: 60 + number as u8,
            graduates: 0,
            honor_rank,
            members: 1,
        };
        let mut matching = Matching {
            others: vec![
                entry(1, "beta", 1, 0),
                entry(2, "Alpha", 2, 3),
                entry(3, "Gamma", 3, 3),
            ],
            ..default()
        };
        let shown = |matching: &Matching| -> Vec<u32> {
            let found = matching.found(|model| model == 2);
            found.iter().map(|entry| entry.number).collect()
        };
        for (column, order) in [
            (Column::Leader, [3, 1, 2]),
            (Column::Leader, [2, 1, 3]),
            (Column::Race, [2, 1, 3]),
            (Column::Level, [3, 2, 1]),
            (Column::Number, [3, 2, 1]),
            (Column::Number, [1, 2, 3]),
        ] {
            matching.sort_by(column);
            assert_eq!(shown(&matching), order, "{column:?}");
        }
        let leader = |name: &str| Search {
            leader: name.into(),
            ..default()
        };
        let seeks = Search {
            seeks: Some(2),
            ..default()
        };
        let honored = Search {
            honor_rank: Some(3),
            seeks: Some(1),
            ..default()
        };
        for (search, found) in [
            (leader("Alpha"), &[2][..]),
            (leader("Alph"), &[]),
            (seeks, &[2, 3]),
            (honored, &[3]),
        ] {
            assert_eq!(matching.look_for(search.clone()), !found.is_empty());
            assert_eq!(shown(&matching), found, "{search:?}");
        }
    }
}
