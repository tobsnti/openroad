//! The wars of the player's guild: 0x3109 has them behind the record of the guild, and 0x38F5
//! what changes [F OpenVSRO, e404152d5].

use std::time::Duration;

use bevy::prelude::*;

use packets::agent::guild_war::{
    GuildWar, GuildWarEndAck, GuildWarInfo, GuildWarKill, GuildWarPrizeAck, GuildWarRewardAck,
    GuildWarStartAck, GUILD_WAR_ENDLESS, GUILD_WAR_NO_COMPENSATION,
};

use super::news::{
    NO_PRIZE, NO_STAKE, WAR_BEGAN, WAR_CLOSES, WAR_KILL, WAR_LOST, WAR_SECONDS, WAR_WON,
};
use super::{refuse, GuildRoster};
use crate::plugins::error_text::{Refusal, Shown, GUILD_NO_STAKE};
use crate::plugins::net::news::{News, NewsTeller};

/// How much longer a war lasts that one side gave up.
const CLOSES_AFTER: Duration = Duration::from_secs(60);

/// A war of the player's guild, as that sees it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct War {
    /// The name of the other guild.
    pub enemy: String,
    pub points: u32,
    pub enemy_points: u32,
    /// Its place in [`GUILD_WAR_GOALS`](packets::agent::guild_war::GUILD_WAR_GOALS).
    pub goal: u8,
    pub prize: u32,
    /// When it ends, on the clock of the app, if it has an end.
    pub ends: Option<Duration>,
}

impl War {
    /// `None` for a war of two other guilds than `own`.
    fn of(war: &GuildWar, own: u32, now: Duration) -> Option<Self> {
        let (points, enemy_points) = if own == war.declarer {
            (war.declarer_points, war.defender_points)
        } else if own == war.defender {
            (war.defender_points, war.declarer_points)
        } else {
            return None;
        };
        Some(Self {
            enemy: war.enemy.clone(),
            points,
            enemy_points,
            goal: war.goal,
            prize: war.prize,
            ends: end(war.seconds_left, now),
        })
    }
}

fn end(seconds_left: u32, now: Duration) -> Option<Duration> {
    let left = Duration::from_secs(seconds_left.into());
    (seconds_left < GUILD_WAR_ENDLESS).then_some(now + left)
}

impl GuildRoster {
    /// Whether the player's guild is at war with the one of this name, which is how the
    /// original looks for it too [F OpenVSRO, e404152d5].
    pub fn is_enemy(&self, guild: &str) -> bool {
        self.wars.values().any(|war| war.enemy == guild)
    }

    fn enter_war(&mut self, war: &GuildWar, now: Duration) -> Option<()> {
        let own = self.data.as_ref()?.guild_id;
        self.wars.insert(war.war_id, War::of(war, own, now)?);
        Some(())
    }

    pub(super) fn war_begins(&mut self, war: &GuildWar, now: Duration) -> Option<News> {
        self.enter_war(war, now)?;
        let own = self.data.as_ref()?.name.clone();
        Some(News(WAR_BEGAN, vec![own, war.enemy.clone()]))
    }

    /// One of the two guilds gave the war up.
    pub(super) fn war_closes(&mut self, war_id: u32, now: Duration) -> Option<News> {
        let own = self.data.as_ref()?.name.clone();
        let enemy = self.wars.get(&war_id)?.enemy.clone();
        self.closes = Some(now + CLOSES_AFTER);
        Some(News(WAR_CLOSES, vec![own, enemy]))
    }

    pub(super) fn war_ends(&mut self, war_id: u32, winner: u32) -> Option<News> {
        let war = self.wars.remove(&war_id)?;
        self.closes = None;
        let won = self.data.as_ref()?.guild_id == winner;
        Some(News(if won { WAR_WON } else { WAR_LOST }, vec![war.enemy]))
    }

    /// A member killed an enemy, or an enemy a member. Of who is dressed for its job,
    /// or whose pet it was, only the alias is known.
    pub(super) fn war_kill(&mut self, kill: &GuildWarKill) -> Option<News> {
        let war = self.wars.get_mut(&kill.war_id)?;
        let mut members = self.data.as_mut()?.members.iter_mut();
        let member = members.find(|member| member.member_id == kill.member_id)?;
        let alias = kill.alias.as_ref().map(|alias| format!("*{alias}"));
        let enemy = alias.unwrap_or_else(|| kill.name.clone());
        let (killer, killed) = if kill.side == GuildWarKill::KILLED {
            war.points += kill.points;
            member.contribution += kill.points;
            member.war_kills += 1;
            (member.name.clone(), enemy)
        } else {
            war.enemy_points += kill.points;
            member.war_deaths += 1;
            (enemy, member.name.clone())
        };
        Some(News(WAR_KILL, vec![killer, killed.clone(), killed]))
    }

    pub(super) fn war_lasts(&mut self, war_id: u32, seconds_left: u32, now: Duration) {
        if let Some(war) = self.wars.get_mut(&war_id) {
            war.ends = end(seconds_left, now);
        }
    }
}

/// 0x3109. The player is not told.
pub fn on_guild_wars(
    mut reader: MessageReader<GuildWarInfo>,
    time: Res<Time>,
    mut roster: ResMut<GuildRoster>,
) {
    for info in reader.read() {
        for war in info.wars.iter().filter_map(|entry| entry.0.as_ref()) {
            roster.enter_war(war, time.elapsed());
        }
    }
}

/// The last minute of a war that was given up is told second by second.
pub fn count_down(
    roster: Res<GuildRoster>,
    time: Res<Time>,
    mut told: Local<u32>,
    mut news: NewsTeller,
) {
    let closes = roster.closes.unwrap_or_default();
    let left = closes.saturating_sub(time.elapsed());
    let seconds = left.as_secs_f32().ceil() as u32;
    if seconds != *told && seconds > 0 {
        news.tell(News(WAR_SECONDS, vec![seconds.to_string()]));
    }
    *told = seconds;
}

/// 0xB110, 0xB112, 0xB113 and 0xB114. What a success changes comes in 0x38F5, and how much
/// there is to fetch is asked about in a box (`hud::npc_dialog::guild`).
pub fn on_war_acks(
    mut declared: MessageReader<GuildWarStartAck>,
    mut given_up: MessageReader<GuildWarEndAck>,
    mut fetched: MessageReader<GuildWarPrizeAck>,
    mut asked: MessageReader<GuildWarRewardAck>,
    mut refusals: MessageWriter<Refusal>,
    mut news: NewsTeller,
) {
    for code in declared.read().filter_map(|ack| ack.error_code) {
        if code == GUILD_NO_STAKE {
            let lines = NO_STAKE.map(|(key, english)| news.text(key, english).to_owned());
            news.show(Shown::Alarm, lines.join("\n"));
        } else {
            refuse("declare a war", code, &mut refusals);
        }
    }
    for code in given_up.read().filter_map(|ack| ack.error_code) {
        refuse("give a war up", code, &mut refusals);
    }
    for code in fetched.read().filter_map(|ack| ack.error_code) {
        refuse("fetch the prize", code, &mut refusals);
    }
    for code in asked.read().filter_map(|ack| ack.error_code) {
        if code == GUILD_WAR_NO_COMPENSATION {
            news.tell(News(NO_PRIZE, Vec::new()));
        } else {
            refuse("ask for the prize", code, &mut refusals);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::guild::{GuildUpdate, GUILD_CLASS_MASTER};
    use packets::agent::guild_war::GuildWarEntry;

    use super::super::tests::{app, member, record};
    use super::*;

    const OWN: u32 = 42;
    const WAR: u32 = 5;
    const NOW: Duration = Duration::from_secs(100);

    /// The war with this number that the guild 42 declared on the "Wolves".
    pub fn war(war_id: u32) -> GuildWar {
        GuildWar {
            war_id,
            seconds_left: 3600,
            goal: 1,
            prize: 2000,
            declarer: OWN,
            defender: 7,
            declarer_points: 10,
            defender_points: 20,
            enemy: "Wolves".into(),
        }
    }

    /// The guild of "Me" in this war.
    fn at_war(war: &GuildWar) -> GuildRoster {
        let mut me = member("Me", 0);
        me.class = GUILD_CLASS_MASTER;
        let mut roster = GuildRoster::of(record(3, vec![me]));
        roster.enter_war(war, NOW);
        roster
    }

    fn words(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn a_war_is_seen_from_the_own_side() {
        let defended = GuildWar {
            declarer: 7,
            defender: OWN,
            seconds_left: GUILD_WAR_ENDLESS,
            ..war(WAR)
        };
        let foreign = GuildWar {
            declarer: 8,
            ..war(WAR)
        };
        let seen = |war: &GuildWar| {
            let roster = at_war(war);
            let war = roster.wars.get(&WAR)?;
            Some((war.points, war.enemy_points, war.ends))
        };
        let ends = NOW + Duration::from_secs(3600);
        assert_eq!(seen(&war(WAR)), Some((10, 20, Some(ends))));
        assert_eq!(seen(&defended), Some((20, 10, None)));
        assert_eq!(seen(&foreign), None);
    }

    #[test]
    fn who_wins_is_told_and_the_guild_is_no_enemy_any_more() {
        for (winner, row) in [(OWN, WAR_WON), (7, WAR_LOST)] {
            let mut roster = at_war(&war(WAR));
            assert!(roster.is_enemy("Wolves"));
            let told = roster.war_ends(WAR, winner);
            assert_eq!(told, Some(News(row, words(&["Wolves"]))));
            assert!(!roster.is_enemy("Wolves"));
            assert_eq!(roster.war_ends(WAR, winner), None);
        }
    }

    /// A kill counts for the guild and the member, a death for the enemy.
    #[test]
    fn a_kill_counts_for_who_made_it() {
        let mut roster = at_war(&war(WAR));
        let mut kill = GuildWarKill {
            side: GuildWarKill::KILLED,
            war_id: WAR,
            points: 100,
            member_id: member("Me", 0).member_id,
            name: "Wolf".into(),
            alias: None,
        };
        let told = roster.war_kill(&kill);
        let names = words(&["Me", "Wolf", "Wolf"]);
        assert_eq!(told, Some(News(WAR_KILL, names)));

        kill.side = GuildWarKill::DIED;
        kill.name.clear();
        kill.alias = Some("Shade".into());
        let told = roster.war_kill(&kill);
        assert_eq!(told, Some(News(WAR_KILL, words(&["*Shade", "Me", "Me"]))));

        let war = &roster.wars[&WAR];
        assert_eq!((war.points, war.enemy_points), (110, 120));
        let me = &roster.data.as_ref().unwrap().members[0];
        let count = (me.contribution, me.war_kills, me.war_deaths);
        assert_eq!(count, (100, 1, 1));
    }

    #[test]
    fn a_login_brings_the_wars_and_a_war_given_up_closes() {
        let mut app = app();
        *app.world_mut().resource_mut::<GuildRoster>() = GuildRoster::of(record(3, vec![]));
        app.world_mut().write_message(GuildWarInfo {
            wars: vec![GuildWarEntry(None), GuildWarEntry(Some(war(WAR)))],
        });
        app.world_mut()
            .write_message(GuildUpdate::WarGivenUp { war_id: WAR });
        app.update();
        let closes = |app: &mut App| {
            let read = |roster: Res<GuildRoster>| (roster.wars.len(), roster.closes);
            app.world_mut().run_system_once(read).unwrap()
        };
        assert_eq!(closes(&mut app), (1, Some(CLOSES_AFTER)));
        let over = GuildUpdate::WarOver {
            war_id: WAR,
            winner: 7,
        };
        app.world_mut().write_message(over);
        app.update();
        assert_eq!(closes(&mut app), (0, None));
    }
}
