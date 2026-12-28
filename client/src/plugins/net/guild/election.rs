//! The election of a new master: 0x3908, and the answers to what a member does in it
//! [F OpenVSRO, e404152d5].

use std::time::Duration;

use bevy::prelude::*;

use packets::agent::guild_leadership::{
    ElectionEnd, GuildElection, GuildElectionEntry, GuildElectionRoster, GuildElectionStartAck,
    GuildElectionUpdate, GuildElectionVoteAck, GUILD_ELECTION_NOT_VOTE_TIME,
};

use super::news::{ELECTED, ELECTION_BEGAN, NOBODY_ELECTED, NOT_VOTE_TIME};
use super::{refuse, GuildRoster};
use crate::plugins::error_text::Refusal;
use crate::plugins::net::news::{News, NewsTeller};

/// An election that runs in the guild of the player.
#[derive(Clone, Debug, PartialEq)]
pub struct Election {
    pub election_id: u32,
    /// When it is over, on the clock of the app.
    pub ends: Duration,
    /// Who can be elected, in the order of the server. Empty until the player asked (0xB106).
    pub candidates: Vec<GuildElectionEntry>,
}

impl Election {
    pub(super) fn of(election: &GuildElection, now: Duration) -> Self {
        Self {
            election_id: election.election_id,
            ends: end(election.left_ms, now),
            candidates: Vec::new(),
        }
    }
}

fn end(left_ms: u32, now: Duration) -> Duration {
    now + Duration::from_millis(left_ms.into())
}

impl GuildRoster {
    /// What 0x3908 changes, and what the player reads of it.
    fn election_changes(&mut self, update: &GuildElectionUpdate, now: Duration) -> Option<News> {
        match update {
            GuildElectionUpdate::Began { election } => {
                self.election = Some(Election::of(election, now));
                None
            }
            GuildElectionUpdate::Over { end, .. } => {
                self.election = None;
                let ElectionEnd::Elected { member_id } = end else {
                    return Some(News(NOBODY_ELECTED, Vec::new()));
                };
                let guild = self.data.as_ref()?;
                let mut members = guild.members.iter();
                let master = members.find(|member| member.member_id == *member_id)?;
                let names = vec![guild.name.clone(), master.name.clone()];
                Some(News(ELECTED, names))
            }
            GuildElectionUpdate::Voted {
                from, to, votes, ..
            } => {
                let candidates = &mut self.election.as_mut()?.candidates;
                // nobody has the place `NO_CHOICE`
                if let Some(left) = candidates.get_mut(usize::from(*from)) {
                    left.votes = left.votes.saturating_sub(1);
                }
                candidates.get_mut(usize::from(*to))?.votes = *votes;
                None
            }
            GuildElectionUpdate::Time { left_ms, .. } => {
                self.election.as_mut()?.ends = end(*left_ms, now);
                None
            }
        }
    }
}

pub fn on_election_updates(
    mut updates: MessageReader<GuildElectionUpdate>,
    time: Res<Time>,
    mut roster: ResMut<GuildRoster>,
    mut news: NewsTeller,
) {
    for update in updates.read() {
        if let Some(told) = roster.election_changes(update, time.elapsed()) {
            news.tell(told);
        }
    }
}

/// 0xB105, 0xB106 and 0xB107. The window opens by the second
/// (`hud::community::new_master`), and a vote shows in 0x3908.
pub fn on_election_acks(
    mut started: MessageReader<GuildElectionStartAck>,
    mut lists: MessageReader<GuildElectionRoster>,
    mut votes: MessageReader<GuildElectionVoteAck>,
    time: Res<Time>,
    mut roster: ResMut<GuildRoster>,
    mut refusals: MessageWriter<Refusal>,
    mut news: NewsTeller,
) {
    for ack in started.read() {
        match ack.error_code {
            None => news.tell(News(ELECTION_BEGAN, Vec::new())),
            Some(GUILD_ELECTION_NOT_VOTE_TIME) => news.tell(News(NOT_VOTE_TIME, Vec::new())),
            Some(code) => refuse("start an election", code, &mut refusals),
        }
    }
    for list in lists.read() {
        if let Some(code) = list.error_code {
            refuse("see who can be elected", code, &mut refusals);
        } else if let Some(election) = &mut roster.election {
            election.ends = end(list.left_ms, time.elapsed());
            election.candidates = list.entries.clone();
        }
    }
    for code in votes.read().filter_map(|ack| ack.error_code) {
        refuse("vote", code, &mut refusals);
    }
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use packets::agent::guild::{GuildData, GuildDataBegin, GuildDataBody, GuildDataEnd};
    use packets::agent::guild_leadership::NO_CHOICE;

    use super::super::news::ELECTION_RUNS;
    use super::super::tests::{app, member, record};
    use super::*;
    use crate::plugins::hud::system_message::alarm::Alarm;

    const ELECTION: u32 = 42;
    const RUNS: GuildElection = GuildElection {
        election_id: ELECTION,
        kind: 0,
        left_ms: 600_000,
    };

    fn candidate(member_id: u32, votes: u8) -> GuildElectionEntry {
        GuildElectionEntry { member_id, votes }
    }

    /// The guild of the member 7, "Me", which chooses between the members 7 and 8.
    fn electing() -> GuildRoster {
        let mut roster = GuildRoster::of(record(3, vec![member("Me", 0)]));
        roster.election = Some(Election {
            candidates: vec![candidate(7, 1), candidate(8, 0)],
            ..Election::of(&RUNS, Duration::ZERO)
        });
        roster
    }

    #[test]
    fn a_vote_counts_for_the_new_one_and_no_more_for_the_old() {
        let mut roster = electing();
        let mut voted = |from, to, votes| {
            let update = GuildElectionUpdate::Voted {
                election_id: ELECTION,
                from,
                to,
                votes,
            };
            assert_eq!(roster.election_changes(&update, Duration::ZERO), None);
            let candidates = &roster.election.as_ref().unwrap().candidates;
            Vec::from_iter(candidates.iter().map(|entry| entry.votes))
        };
        assert_eq!(voted(NO_CHOICE, 1, 1), [1, 1]);
        assert_eq!(voted(0, 1, 2), [0, 2]);
    }

    #[test]
    fn the_end_of_an_election_names_the_new_master() {
        let over = |end| {
            let mut roster = electing();
            let update = GuildElectionUpdate::Over {
                election_id: ELECTION,
                end,
            };
            let told = roster.election_changes(&update, Duration::ZERO);
            assert_eq!(roster.election, None);
            told
        };
        let elected = over(ElectionEnd::Elected { member_id: 7 });
        let names = vec!["Wanderers".into(), "Me".into()];
        assert_eq!(elected, Some(News(ELECTED, names)));
        let broken = over(ElectionEnd::Broken);
        assert_eq!(broken, Some(News(NOBODY_ELECTED, Vec::new())));
    }

    #[test]
    fn the_list_of_the_candidates_comes_after_the_election_began() {
        let mut app = app();
        *app.world_mut().resource_mut::<GuildRoster>() = GuildRoster::of(record(3, vec![]));
        app.world_mut()
            .write_message(GuildElectionUpdate::Began { election: RUNS });
        app.world_mut().write_message(GuildElectionRoster {
            result: 1,
            election_id: ELECTION,
            left_ms: 540_000,
            entries: vec![candidate(7, 0)],
            error_code: None,
        });
        app.update();
        let expected = Election {
            election_id: ELECTION,
            ends: Duration::from_secs(540),
            candidates: vec![candidate(7, 0)],
        };
        let roster = app.world().resource::<GuildRoster>();
        assert_eq!(roster.election, Some(expected));
    }

    #[test]
    fn who_logs_in_is_told_of_the_election_that_runs() {
        let mut app = app();
        app.add_message::<Alarm>();
        let data: Bytes = GuildData {
            elections: vec![RUNS],
            ..record(3, vec![member("Me", 0)])
        }
        .into();
        app.world_mut().write_message(GuildDataBegin);
        app.world_mut().write_message(GuildDataBody { data });
        app.world_mut().write_message(GuildDataEnd);
        app.update();
        let expected = Election::of(&RUNS, Duration::ZERO);
        let roster = app.world().resource::<GuildRoster>();
        assert_eq!(roster.election, Some(expected));
        let mut alarms = app.world_mut().resource_mut::<Messages<Alarm>>();
        let told = Vec::from_iter(alarms.drain().map(|alarm| alarm.text));
        assert_eq!(told, [ELECTION_RUNS.2]);
    }
}
