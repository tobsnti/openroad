//! 0x3C80: what changes in the academy lands in its record, and the player reads of it what the
//! original tells [F OpenVSRO, e404152d5].

use bevy::prelude::*;

use packets::agent::academy::{
    Academy, AcademyMemberChange, AcademyUpdate, ACADEMY_EXPELLED, ACADEMY_LEFT,
};

use super::news::{
    title, DISBANDED, ENTERED, EXPELLED, GRADUATED, JOINED, LEFT, NEW_NOTICE, NOTICE_TITLE,
    OFFLINE, ONLINE, OTHER_EXPELLED, OTHER_GRADUATED, OTHER_LEFT,
};
use super::{refuse, AcademyRoster, Membership};
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::net::news::{News, NewsTeller, Row};

pub fn on_academy_update(
    mut reader: MessageReader<AcademyUpdate>,
    vitals: Option<Res<PlayerVitals>>,
    mut roster: ResMut<AcademyRoster>,
    mut memberships: MessageWriter<Membership>,
    mut refusals: MessageWriter<Refusal>,
    mut news: NewsTeller,
) {
    let own = vitals.as_ref().map_or("", |vitals| vitals.name.as_str());
    for update in reader.read() {
        if let AcademyUpdate::Entered { entry } = update {
            if let Some(code) = entry.error_code {
                refuse("join", code, &mut refusals);
            }
        }
        let title = |role| {
            let (key, english) = title(role);
            news.text(key, english).to_owned()
        };
        let was_in = roster.0.is_some();
        if let Some(told) = roster.apply(update, own, title) {
            news.tell(told);
        }
        let is_in = roster.0.is_some();
        if is_in != was_in {
            memberships.write(if is_in {
                Membership::Entered
            } else {
                Membership::Over
            });
        }
    }
}

impl AcademyRoster {
    /// Enters `update` in the record, and returns what the player, the member `own`, reads of it.
    /// `title` names a role.
    fn apply(
        &mut self,
        update: &AcademyUpdate,
        own: &str,
        title: impl Fn(u8) -> String,
    ) -> Option<News> {
        if let AcademyUpdate::Entered { entry } = update {
            self.0 = Some(entry.academy.clone()?);
            return Some(News(ENTERED, Vec::new()));
        }
        let academy = self.0.as_mut()?;
        match update {
            AcademyUpdate::Disbanded => {
                self.0 = None;
                return Some(News(DISBANDED, Vec::new()));
            }
            AcademyUpdate::Joined { member } => {
                academy.members.push(member.clone());
                return Some(News(JOINED, vec![member.name.clone()]));
            }
            AcademyUpdate::Left { member_id, reason } => {
                let rows = match *reason {
                    ACADEMY_LEFT => Some((LEFT, OTHER_LEFT)),
                    ACADEMY_EXPELLED => Some((EXPELLED, OTHER_EXPELLED)),
                    _ => None,
                };
                return self.part_with(*member_id, own, rows);
            }
            AcademyUpdate::Graduated { member_id, .. } => {
                return self.part_with(*member_id, own, Some((GRADUATED, OTHER_GRADUATED)));
            }
            AcademyUpdate::Member { member_id, change } => {
                return change_member(academy, *member_id, change, own, title);
            }
            AcademyUpdate::Notice { title, notice } => {
                academy.notice_title.clone_from(title);
                academy.notice.clone_from(notice);
                return Some(News(NEW_NOTICE, Vec::new()));
            }
            AcademyUpdate::HonorRank { honor_rank } => academy.honor_rank = *honor_rank,
            AcademyUpdate::Moved {
                member_id,
                shown_name,
                place,
            } => {
                let mut members = academy.members.iter_mut();
                if let Some(member) = members.find(|member| member.member_id == *member_id) {
                    member.shown_name.clone_from(shown_name);
                    member.place = *place;
                }
            }
            AcademyUpdate::Other { kind } => {
                info!("academy: nothing reads the kind {kind} of 0x3C80 yet");
            }
            AcademyUpdate::Entered { .. } => {}
        }
        None
    }

    /// A member is gone. `rows` are for the member itself and for the others.
    fn part_with(&mut self, member_id: u32, own: &str, rows: Option<(Row, Row)>) -> Option<News> {
        let members = &mut self.0.as_mut()?.members;
        let place = members.iter().position(|m| m.member_id == member_id)?;
        let name = members.remove(place).name;
        if name == own {
            self.0 = None;
            return rows.map(|(to_itself, _)| News(to_itself, Vec::new()));
        }
        rows.map(|(_, to_others)| News(to_others, vec![name]))
    }
}

/// Only who logs on and off is told, and to who logs on itself the title of the notice.
fn change_member(
    academy: &mut Academy,
    member_id: u32,
    change: &AcademyMemberChange,
    own: &str,
    title: impl Fn(u8) -> String,
) -> Option<News> {
    let mut members = academy.members.iter_mut();
    let member = members.find(|member| member.member_id == member_id)?;
    match change {
        AcademyMemberChange::Offline { offline } => {
            let was_offline = std::mem::replace(&mut member.offline, *offline);
            let who = || vec![title(member.role), member.name.clone()];
            if member.name == own {
                let notice = Some(academy.notice_title.clone());
                let notice = notice.filter(|title| !*offline && !title.is_empty());
                return notice.map(|title| News(NOTICE_TITLE, vec![title]));
            }
            if *offline {
                return Some(News(OFFLINE, who()));
            }
            return was_offline.then(|| News(ONLINE, who()));
        }
        AcademyMemberChange::HighestLevel { level } => member.highest_level = *level,
        AcademyMemberChange::HonorPoints { points } => member.honor_points = *points,
        AcademyMemberChange::Name { name } => member.name.clone_from(name),
        AcademyMemberChange::Level { level } => member.level = *level,
        AcademyMemberChange::Model { ref_id } => member.ref_id = *ref_id,
    }
    None
}

#[cfg(test)]
mod tests {
    use packets::agent::academy::{
        AcademyEntry, AcademyPlace, ACADEMY_APPRENTICE, ACADEMY_LEADER, ACADEMY_REMOVED,
    };

    use super::super::tests::{academy, member};
    use super::*;

    const OWN: (u32, &str) = (7, "Me");
    const LEADER: (u32, &str) = (8, "Master");

    /// The academy that `LEADER` founded, and `OWN` learns in.
    fn roster() -> AcademyRoster {
        AcademyRoster(Some(academy(vec![
            member(LEADER.0, LEADER.1, ACADEMY_LEADER),
            member(OWN.0, OWN.1, ACADEMY_APPRENTICE),
        ])))
    }

    fn told(roster: &mut AcademyRoster, update: AcademyUpdate) -> Option<News> {
        roster.apply(&update, OWN.1, |role| title(role).1.to_owned())
    }

    fn offline((member_id, _): (u32, &str), offline: bool) -> AcademyUpdate {
        let change = AcademyMemberChange::Offline { offline };
        AcademyUpdate::Member { member_id, change }
    }

    fn news(row: Row, values: &[&str]) -> Option<News> {
        Some(News(
            row,
            values.iter().map(|value| value.to_string()).collect(),
        ))
    }

    #[test]
    fn who_comes_in_has_the_whole_record_from_then_on() {
        let entry = AcademyEntry {
            result: 1,
            academy: roster().0,
            error_code: None,
        };
        let mut roster = AcademyRoster::default();
        let entered = AcademyUpdate::Entered { entry };
        assert_eq!(told(&mut roster, entered), news(ENTERED, &[]));
        assert_eq!(roster.0, self::roster().0);

        let recruit = member(9, "Recruit", ACADEMY_APPRENTICE);
        let joined = AcademyUpdate::Joined { member: recruit };
        assert_eq!(told(&mut roster, joined), news(JOINED, &["Recruit"]));
        assert!(roster.member("Recruit").is_some());
    }

    #[test]
    fn who_goes_is_told_of_by_the_reason() {
        let left = |(member_id, _): (u32, &str), reason| AcademyUpdate::Left { member_id, reason };
        let graduated = AcademyUpdate::Graduated {
            member_id: OWN.0,
            by_itself: false,
        };
        for (update, expected, still_in_one) in [
            (left(OWN, ACADEMY_LEFT), news(LEFT, &[]), false),
            (left(OWN, ACADEMY_EXPELLED), news(EXPELLED, &[]), false),
            (left(OWN, ACADEMY_REMOVED), None, false),
            (
                left(LEADER, ACADEMY_LEFT),
                news(OTHER_LEFT, &["Master"]),
                true,
            ),
            (
                left(LEADER, ACADEMY_EXPELLED),
                news(OTHER_EXPELLED, &["Master"]),
                true,
            ),
            (graduated, news(GRADUATED, &[]), false),
            (AcademyUpdate::Disbanded, news(DISBANDED, &[]), false),
        ] {
            let mut roster = roster();
            let what = format!("{update:?}");
            assert_eq!(told(&mut roster, update), expected, "{what}");
            assert_eq!(roster.0.is_some(), still_in_one, "{what}");
        }
    }

    #[test]
    fn a_login_is_told_once_until_the_member_logs_off() {
        let mut roster = roster();
        let who = ["Guardian", "Master"];
        assert_eq!(told(&mut roster, offline(LEADER, false)), None);
        assert_eq!(
            told(&mut roster, offline(LEADER, true)),
            news(OFFLINE, &who)
        );
        assert_eq!(
            told(&mut roster, offline(LEADER, false)),
            news(ONLINE, &who)
        );
    }

    #[test]
    fn who_logs_in_reads_the_title_of_the_notice() {
        let mut roster = roster();
        assert_eq!(told(&mut roster, offline(OWN, false)), None);
        let notice = AcademyUpdate::Notice {
            title: "Hunt".into(),
            notice: "8pm".into(),
        };
        assert_eq!(told(&mut roster, notice), news(NEW_NOTICE, &[]));
        let login = told(&mut roster, offline(OWN, false));
        assert_eq!(login, news(NOTICE_TITLE, &["Hunt"]));
        assert_eq!(roster.0.map(|academy| academy.notice), Some("8pm".into()));
    }

    #[test]
    fn a_member_that_grows_or_moves_is_not_news() {
        let mut roster = roster();
        let place = AcademyPlace {
            world: 1,
            region: 25256,
            ..default()
        };
        let member_id = LEADER.0;
        let updates = [
            AcademyMemberChange::Level { level: 61 },
            AcademyMemberChange::HighestLevel { level: 62 },
            AcademyMemberChange::HonorPoints { points: 30 },
        ]
        .map(|change| AcademyUpdate::Member { member_id, change });
        let moved = AcademyUpdate::Moved {
            member_id,
            shown_name: "Trader".into(),
            place,
        };
        for update in updates.into_iter().chain([moved]) {
            assert_eq!(told(&mut roster, update), None);
        }
        let leader = roster.member(LEADER.1).expect("the leader");
        assert_eq!((leader.level, leader.highest_level), (61, 62));
        assert_eq!(leader.honor_points, 30);
        assert_eq!(
            (leader.shown_name.as_str(), leader.place),
            ("Trader", place)
        );
    }
}
