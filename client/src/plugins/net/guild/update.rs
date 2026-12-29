//! 0x38F5: what changes in the guild lands in the record, and the player reads
//! of it what the original tells [F OpenVSRO, e404152d5].

use std::time::Duration;

use bevy::prelude::*;

use packets::agent::guild::{
    GuildChange, GuildData, GuildMemberChange, GuildUpdate, GUILD_EXPELLED, GUILD_LEFT,
};
use packets::agent::guild_mercenary::GuildMercenaryAbilityAck;

use super::news::{
    DISBANDED, EXPELLED, JOINED, LEFT, NEW_LEVEL, NEW_NOTICE, NOTICE_TITLE, OFFLINE, ONLINE,
};
use super::{refuse, GuildRoster};
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::net::news::{News, NewsTeller};

/// 0x38F5: something changed in the player's guild.
pub fn on_guild_update(
    mut reader: MessageReader<GuildUpdate>,
    vitals: Option<Res<PlayerVitals>>,
    time: Res<Time>,
    mut roster: ResMut<GuildRoster>,
    mut news: NewsTeller,
) {
    let own = vitals.as_ref().map_or("", |vitals| vitals.name.as_str());
    for update in reader.read() {
        for told in roster.apply(update, own, time.elapsed()) {
            news.tell(told);
        }
    }
}

/// 0xB259: the answer to a [`Strengthen`](super::GuildAction::Strengthen).
pub fn on_mercenary_abilities(
    mut reader: MessageReader<GuildMercenaryAbilityAck>,
    mut roster: ResMut<GuildRoster>,
    mut refusals: MessageWriter<Refusal>,
) {
    for ack in reader.read() {
        if let Some(abilities) = ack.abilities {
            let guild = roster.data.iter_mut();
            guild.for_each(|guild| strengthen(guild, abilities));
        }
        if let Some(code) = ack.error_code {
            refuse("strengthen the mercenaries", code, &mut refusals);
        }
    }
}

impl GuildRoster {
    /// Enters `update` in the record, and returns what the player, the member
    /// `own`, reads of it. Who is in no guild has nothing to enter it in.
    fn apply(&mut self, update: &GuildUpdate, own: &str, now: Duration) -> Vec<News> {
        let Some(guild) = &mut self.data else {
            return Vec::new();
        };
        match update {
            GuildUpdate::Disbanded => {
                let told = News(DISBANDED, vec![guild.name.clone()]);
                *self = Self::default();
                vec![told]
            }
            GuildUpdate::Joined { member } => {
                guild.members.push(member.clone());
                guild.member_count = guild.members.len() as u8;
                self.newcomer = Some(member.member_id);
                Vec::new()
            }
            GuildUpdate::Left { member_id, reason } => {
                Vec::from_iter(self.part_with(*member_id, *reason, own))
            }
            GuildUpdate::Guild { change } => change_guild(guild, change),
            GuildUpdate::Member { member_id, change } => {
                Vec::from_iter(self.change_member(*member_id, change, own))
            }
            GuildUpdate::Permissions { changes } => {
                for rights in changes {
                    let change = GuildMemberChange::permissions(rights.permissions);
                    self.change_member(rights.member_id, &change, own);
                }
                Vec::new()
            }
            GuildUpdate::Members { changes } => {
                let mut told = Vec::new();
                for (member_id, change) in &changes.0 {
                    told.extend(self.change_member(*member_id, change, own));
                }
                told
            }
            GuildUpdate::UnionJoined { guild } => Vec::from_iter(self.guild_joins_the_union(guild)),
            GuildUpdate::UnionChanged { change } => {
                self.guild_of_the_union_changes(change);
                Vec::new()
            }
            GuildUpdate::UnionLost { loss } => Vec::from_iter(self.guild_leaves_the_union(loss)),
            GuildUpdate::WarBegan { war } => Vec::from_iter(self.war_begins(war, now)),
            GuildUpdate::WarGivenUp { war_id } | GuildUpdate::WarYielded { war_id } => {
                Vec::from_iter(self.war_closes(*war_id, now))
            }
            GuildUpdate::WarOver { war_id, winner } => {
                Vec::from_iter(self.war_ends(*war_id, *winner))
            }
            GuildUpdate::WarKill { kill } => Vec::from_iter(self.war_kill(kill)),
            GuildUpdate::WarTime {
                war_id,
                seconds_left,
            } => {
                self.war_lasts(*war_id, *seconds_left, now);
                Vec::new()
            }
            GuildUpdate::Other { kind } => {
                info!("guild: nothing reads the kind {kind} of 0x38F5 yet");
                Vec::new()
            }
        }
    }

    /// A member is gone. Everybody is told of one thrown out, and only who left
    /// is told that.
    fn part_with(&mut self, member_id: u32, reason: u8, own: &str) -> Option<News> {
        let guild = self.data.as_mut()?;
        let mut members = guild.members.iter();
        let place = members.position(|member| member.member_id == member_id)?;
        let name = guild.members.remove(place).name;
        guild.member_count = guild.members.len() as u8;
        let is_own = name == own;
        let told = match reason {
            GUILD_LEFT if is_own => Some(News(LEFT, vec![guild.name.clone()])),
            GUILD_EXPELLED => Some(News(EXPELLED, vec![name])),
            _ => None,
        };
        if is_own {
            *self = Self::default();
        }
        told
    }

    /// Only that a member comes or goes is told. The first login of a new one is
    /// told as its joining, and to who logs in itself the title of the notice.
    fn change_member(
        &mut self,
        member_id: u32,
        change: &GuildMemberChange,
        own: &str,
    ) -> Option<News> {
        let guild = self.data.as_mut()?;
        let mut members = guild.members.iter_mut();
        let member = members.find(|member| member.member_id == member_id)?;
        set(&mut member.level, &change.level);
        set(&mut member.is_offline, &change.is_offline);
        set(&mut member.class, &change.class);
        set(&mut member.guild_points, &change.guild_points);
        set(&mut member.permissions, &change.permissions);
        set(&mut member.name, &change.name);
        set(&mut member.fortress_position, &change.fortress_position);

        let is_own = member.name == own;
        let name = vec![member.name.clone()];
        if change.is_offline? {
            self.greeted.remove(&member_id);
            return (!is_own).then_some(News(OFFLINE, name));
        }
        if !self.greeted.insert(member_id) {
            return None;
        }
        if self.newcomer == Some(member_id) {
            self.newcomer = None;
            return Some(News(JOINED, name));
        }
        if !is_own {
            return Some(News(ONLINE, name));
        }
        let title = guild.notice.clone();
        (!title.is_empty()).then(|| News(NOTICE_TITLE, vec![title]))
    }
}

/// A new level and a new notice are told.
fn change_guild(guild: &mut GuildData, change: &GuildChange) -> Vec<News> {
    set(&mut guild.guild_id, &change.guild_id);
    set(&mut guild.name, &change.name);
    set(&mut guild.level, &change.level);
    set(&mut guild.guild_points, &change.guild_points);
    set(&mut guild.notice, &change.notice);
    set(&mut guild.message, &change.message);
    set(&mut guild.crest, &change.crest);
    if let Some(abilities) = change.mercenary_attr {
        strengthen(guild, abilities);
    }
    let level = change.level.map(|level| level.to_string());
    let level = level.map(|level| News(NEW_LEVEL, vec![level]));
    let notice = change.notice.is_some();
    let notice = notice.then_some(News(NEW_NOTICE, Vec::new()));
    level.into_iter().chain(notice).collect()
}

/// The mercenaries of `guild` have `abilities` on top of those they had, or for 0 none any more.
fn strengthen(guild: &mut GuildData, abilities: u8) {
    guild.mercenary_attr = match abilities {
        0 => 0,
        _ => guild.mercenary_attr | abilities,
    };
}

/// Gives `field` the value a change names for it, if it names one.
pub(super) fn set<T: Clone>(field: &mut T, value: &Option<T>) {
    if let Some(value) = value {
        field.clone_from(value);
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::guild::{
        GuildMember, GuildMembersChange, GuildPermissionChange, GuildPermissions,
        GUILD_CLASS_MASTER,
    };

    use super::super::tests::{app, member, record};
    use super::*;
    use crate::plugins::hud::system_message::model::SystemMessageLog;
    use crate::plugins::net::news::Row;

    const OWN: (u32, &str) = (7, "Me");
    const OTHER: (u32, &str) = (8, "Grunt");

    fn named((member_id, name): (u32, &str)) -> GuildMember {
        GuildMember {
            member_id,
            ..member(name, 0)
        }
    }

    /// The guild of `OWN` and `OTHER`.
    fn roster() -> GuildRoster {
        GuildRoster::of(record(2, vec![named(OWN), named(OTHER)]))
    }

    fn offline((member_id, _): (u32, &str), is_offline: bool) -> GuildUpdate {
        GuildUpdate::Member {
            member_id,
            change: GuildMemberChange::offline(is_offline),
        }
    }

    fn tell(roster: &mut GuildRoster, update: &GuildUpdate) -> Vec<News> {
        roster.apply(update, OWN.1, Duration::ZERO)
    }

    fn news(row: Row, value: &str) -> Vec<News> {
        vec![News(row, vec![value.into()])]
    }

    #[test]
    fn who_joins_is_told_of_at_the_first_login() {
        let mut roster = roster();
        let recruit = (9, "Recruit");
        let joined = GuildUpdate::Joined {
            member: named(recruit),
        };
        assert_eq!(tell(&mut roster, &joined), []);
        let count = roster.data.as_ref().map(|guild| guild.member_count);
        assert_eq!(count, Some(3));

        let login = offline(recruit, false);
        assert_eq!(tell(&mut roster, &login), news(JOINED, "Recruit"));
        assert_eq!(tell(&mut roster, &login), []);
    }

    #[test]
    fn a_login_is_told_once_until_the_member_logs_off() {
        let mut roster = roster();
        let mut apply = |update| tell(&mut roster, &update);
        assert_eq!(apply(offline(OTHER, false)), news(ONLINE, "Grunt"));
        assert_eq!(apply(offline(OTHER, false)), []);
        assert_eq!(apply(offline(OTHER, true)), news(OFFLINE, "Grunt"));
        assert_eq!(apply(offline(OTHER, false)), news(ONLINE, "Grunt"));
    }

    #[test]
    fn who_logs_in_reads_the_title_of_the_notice() {
        for (title, told) in [("", vec![]), ("Raid", news(NOTICE_TITLE, "Raid"))] {
            let mut guild = record(2, vec![named(OWN)]);
            guild.notice = title.into();
            let mut roster = GuildRoster::of(guild);
            assert_eq!(tell(&mut roster, &offline(OWN, false)), told);
            assert_eq!(tell(&mut roster, &offline(OWN, true)), []);
        }
    }

    #[test]
    fn who_goes_is_told_of_by_the_reason() {
        for ((member_id, name), reason, told, members) in [
            (OTHER, GUILD_LEFT, vec![], Some(1)),
            (OTHER, GUILD_EXPELLED, news(EXPELLED, "Grunt"), Some(1)),
            (OWN, GUILD_LEFT, news(LEFT, "Wanderers"), None),
            (OWN, GUILD_EXPELLED, news(EXPELLED, "Me"), None),
        ] {
            let mut roster = roster();
            let left = GuildUpdate::Left { member_id, reason };
            assert_eq!(tell(&mut roster, &left), told, "{name} {reason}");
            let left = roster.data.map(|guild| guild.members.len());
            assert_eq!(left, members, "{name} {reason}");
        }
    }

    #[test]
    fn a_new_level_and_a_new_notice_are_told() {
        let mut roster = roster();
        let change = GuildChange {
            mask: 0x14,
            level: Some(3),
            ..GuildChange::notice("Raid".into(), "8pm".into())
        };
        let mut told = news(NEW_LEVEL, "3");
        told.push(News(NEW_NOTICE, vec![]));
        assert_eq!(tell(&mut roster, &GuildUpdate::Guild { change }), told);
        let guild = roster.data.expect("the guild");
        assert_eq!(
            (guild.level, guild.notice.as_str(), guild.message.as_str()),
            (3, "Raid", "8pm")
        );
    }

    #[test]
    fn a_new_ability_of_the_mercenaries_joins_the_others() {
        let mut app = app();
        *app.world_mut().resource_mut::<GuildRoster>() = roster();
        for (told, has) in [(4, 4), (1, 5), (0, 0)] {
            app.world_mut().write_message(GuildMercenaryAbilityAck {
                result: 1,
                abilities: Some(told),
                error_code: None,
            });
            app.update();
            let guild = app.world().resource::<GuildRoster>().data.as_ref();
            assert_eq!(guild.map(|guild| guild.mercenary_attr), Some(has));
        }
    }

    /// The master sets rights and hands over without a word to the others.
    #[test]
    fn rights_and_a_new_master_land_in_the_rows() {
        let mut roster = roster();
        let rights = GuildUpdate::Permissions {
            changes: vec![GuildPermissionChange {
                member_id: OTHER.0,
                permissions: 3,
            }],
        };
        assert_eq!(tell(&mut roster, &rights), []);
        let master = GuildMember {
            class: GUILD_CLASS_MASTER,
            permissions: GuildPermissions::MASTER,
            ..named(OTHER)
        };
        let changes = [named(OWN), master.clone()]
            .iter()
            .map(|member| (member.member_id, GuildMemberChange::role(member)))
            .collect();
        let update = GuildUpdate::Members {
            changes: GuildMembersChange(changes),
        };
        let before = roster
            .data
            .clone()
            .map(|guild| guild.members[1].permissions);
        assert_eq!(before, Some(3));
        assert_eq!(tell(&mut roster, &update), []);
        assert_eq!(
            roster.data.map(|guild| guild.members[1].clone()),
            Some(master)
        );
    }

    #[test]
    fn the_end_of_the_guild_reaches_the_player_and_the_window() {
        let mut app = app();
        app.init_resource::<SystemMessageLog>();
        *app.world_mut().resource_mut::<GuildRoster>() = roster();
        app.world_mut().write_message(GuildUpdate::Disbanded);
        app.update();
        assert_eq!(app.world().resource::<GuildRoster>().data, None);
        let log = app.world().resource::<SystemMessageLog>();
        let lines: Vec<_> = log.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(lines, ["[Wanderers]guild has been disbanded."]);
    }
}
