//! The union the player's guild is in. 0x3102 has all of it, and 0x38F5 what
//! changes [F OpenVSRO, e404152d5].

use bevy::prelude::*;

use packets::agent::guild_union::{
    UnionData, UnionExpelAck, UnionGuild, UnionGuildChange, UnionInviteAck, UnionLeaveAck,
    UnionLoss,
};

use super::news::{ALLIED, DISSOLVED, UNION_EXPELLED, UNION_LEFT};
use super::update::set;
use super::{refuse, GuildRoster};
use crate::plugins::error_text::Refusal;
use crate::plugins::net::news::News;

/// How many guilds a union has room for.
pub const UNION_ROOM: usize = 8;

/// What the player may ask of the union.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UnionRights {
    pub invite: bool,
    pub leave: bool,
    pub expel: bool,
}

impl GuildRoster {
    /// The guilds of the union, the player's own as its record has it: no packet of the
    /// union says what is new of that one.
    pub fn allies(&self) -> Vec<UnionGuild> {
        let guilds = self.union.iter().flat_map(|union| &union.guilds);
        guilds.map(|guild| self.up_to_date(guild)).collect()
    }

    fn up_to_date(&self, guild: &UnionGuild) -> UnionGuild {
        let own = self.data.as_ref();
        let Some(own) = own.filter(|own| own.guild_id == guild.guild_id) else {
            return guild.clone();
        };
        let mut guild = guild.clone();
        guild.level = own.level;
        guild.member_count = own.members.len() as u8;
        if let Some(master) = own.members.iter().find(|member| member.is_master()) {
            guild.master.clone_from(&master.name);
            guild.master_ref_id = master.model_id;
        }
        guild
    }

    /// The master of a guild asks others into its union as long as that is the
    /// guild's own, or into a new one. Only out of its own it throws a guild.
    pub fn union_rights(&self, name: &str) -> UnionRights {
        let master = self.member(name).is_some_and(|member| member.is_master());
        let Some(guild) = self.data.as_ref().filter(|_| master) else {
            return UnionRights::default();
        };
        let union = self.union.as_ref();
        let leads = union.is_some_and(|union| union.master_guild == guild.guild_id);
        UnionRights {
            invite: union.is_none() || leads,
            leave: union.is_some(),
            expel: leads,
        }
    }

    pub(super) fn guild_joins_the_union(&mut self, guild: &UnionGuild) -> Option<News> {
        self.union.as_mut()?.guilds.push(guild.clone());
        Some(News(ALLIED, vec![guild.name.clone()]))
    }

    pub(super) fn guild_of_the_union_changes(&mut self, change: &UnionGuildChange) {
        let guilds = self.union.iter_mut().flat_map(|union| &mut union.guilds);
        for guild in guilds.filter(|guild| guild.guild_id == change.guild_id) {
            set(&mut guild.name, &change.name);
            set(&mut guild.level, &change.level);
            set(&mut guild.master, &change.master);
            set(&mut guild.master_ref_id, &change.master_ref_id);
            set(&mut guild.member_count, &change.member_count);
        }
    }

    /// The union is over for the player when its own guild goes, and when the last
    /// other one does.
    pub(super) fn guild_leaves_the_union(&mut self, loss: &UnionLoss) -> Option<News> {
        let (gone, row) = match loss {
            UnionLoss::Left { guild_id } => (*guild_id, UNION_LEFT),
            UnionLoss::Expelled { guild_id } => (*guild_id, UNION_EXPELLED),
            UnionLoss::Dissolved => {
                self.union = None;
                return Some(News(DISSOLVED, Vec::new()));
            }
        };
        let own = self.data.as_ref().map(|own| own.guild_id);
        let guilds = &mut self.union.as_mut()?.guilds;
        let place = guilds.iter().position(|guild| guild.guild_id == gone)?;
        let name = guilds.remove(place).name;
        if own == Some(gone) || guilds.len() < 2 {
            self.union = None;
        }
        Some(News(row, vec![name]))
    }
}

/// 0x3102 comes behind the record of the guild, which has nothing of the union, and
/// when the guild joins one. The player is not told.
pub fn on_union_data(mut reader: MessageReader<UnionData>, mut roster: ResMut<GuildRoster>) {
    for union in reader.read() {
        roster.union = Some(union.clone());
    }
}

/// 0xB0FB to 0xB0FD. What a success changes comes in 0x3102 and 0x38F5.
pub fn on_union_acks(
    mut invites: MessageReader<UnionInviteAck>,
    mut leaves: MessageReader<UnionLeaveAck>,
    mut expulsions: MessageReader<UnionExpelAck>,
    mut refusals: MessageWriter<Refusal>,
) {
    for code in invites.read().filter_map(|ack| ack.error_code) {
        refuse("ask a guild into the union", code, &mut refusals);
    }
    for code in leaves.read().filter_map(|ack| ack.error_code) {
        refuse("leave the union", code, &mut refusals);
    }
    for code in expulsions.read().filter_map(|ack| ack.error_code) {
        refuse("throw a guild out of the union", code, &mut refusals);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use packets::agent::guild::{
        GuildDataBegin, GuildDataBody, GuildDataEnd, GuildUpdate, GUILD_CLASS_MASTER,
    };

    use super::super::tests::{app, member, record};
    use super::*;

    const OWN: u32 = 42;

    pub fn guild(guild_id: u32, name: &str, level: u8) -> UnionGuild {
        UnionGuild {
            guild_id,
            name: name.into(),
            level,
            master: format!("{name}Master"),
            master_ref_id: 1907,
            member_count: 12,
        }
    }

    /// The guild 42 of the master "Me" in a union that `master_guild` leads.
    fn allied(master_guild: u32) -> GuildRoster {
        let mut me = member("Me", 0);
        me.class = GUILD_CLASS_MASTER;
        let mut roster = GuildRoster::of(record(3, vec![me, member("Grunt", 0)]));
        roster.union = Some(UnionData {
            union_id: master_guild,
            crest: 0,
            master_guild,
            guilds: vec![
                guild(OWN, "Own", 2),
                guild(7, "Wolves", 2),
                guild(8, "Bears", 2),
            ],
        });
        roster
    }

    fn names(roster: &GuildRoster) -> Vec<String> {
        let guilds = roster.allies().into_iter();
        guilds.map(|guild| guild.name).collect()
    }

    #[test]
    fn the_own_guild_stands_in_the_union_as_its_record_has_it() {
        let own = &allied(7).allies()[0];
        let expected = (3, 2, "Me");
        assert_eq!((own.level, own.member_count, own.master.as_str()), expected);
    }

    #[test]
    fn the_union_follows_what_its_guilds_do() {
        let mut roster = allied(7);
        let told = roster.guild_joins_the_union(&guild(9, "Foxes", 2));
        assert_eq!(told, Some(News(ALLIED, vec!["Foxes".into()])));
        roster.guild_of_the_union_changes(&UnionGuildChange::level(8, 5));
        roster.guild_of_the_union_changes(&UnionGuildChange::master(9, "Fay".into(), 1908));
        let foxes = &roster.allies()[3];
        assert_eq!(roster.allies()[2].level, 5);
        assert_eq!((foxes.master.as_str(), foxes.master_ref_id), ("Fay", 1908));

        let told = roster.guild_leaves_the_union(&UnionLoss::Left { guild_id: 8 });
        assert_eq!(told, Some(News(UNION_LEFT, vec!["Bears".into()])));
        assert_eq!(names(&roster), ["Own", "Wolves", "Foxes"]);
    }

    /// With the own guild thrown out, with only one left, and by itself.
    #[test]
    fn a_union_ends() {
        let expel = |guild_id| UnionLoss::Expelled { guild_id };
        let mut roster = allied(7);
        let told = roster.guild_leaves_the_union(&expel(OWN));
        assert_eq!(told, Some(News(UNION_EXPELLED, vec!["Own".into()])));
        assert_eq!(roster.union, None);

        let mut roster = allied(OWN);
        roster.guild_leaves_the_union(&expel(7));
        assert!(roster.union.is_some());
        roster.guild_leaves_the_union(&expel(8));
        assert_eq!(roster.union, None);

        let mut roster = allied(7);
        let told = roster.guild_leaves_the_union(&UnionLoss::Dissolved);
        assert_eq!(told, Some(News(DISSOLVED, Vec::new())));
        assert_eq!(roster.union, None);
    }

    #[test]
    fn only_the_master_of_a_guild_asks_anything_of_the_union() {
        let rights = |invite, leave, expel| UnionRights {
            invite,
            leave,
            expel,
        };
        let mut roster = allied(OWN);
        assert_eq!(roster.union_rights("Me"), rights(true, true, true));
        assert_eq!(roster.union_rights("Grunt"), UnionRights::default());
        assert_eq!(allied(7).union_rights("Me"), rights(false, true, false));
        roster.union = None;
        assert_eq!(roster.union_rights("Me"), rights(true, false, false));
    }

    /// The record of the guild, its union and a change of that come in one frame. A
    /// second record, as after a teleport, ends the union of the first.
    #[test]
    fn a_login_brings_the_union() {
        let mut app = app();
        let from = allied(7);
        let data = from.data.unwrap();
        let record = |app: &mut App| {
            let world = app.world_mut();
            world.write_message(GuildDataBegin);
            world.write_message(GuildDataBody {
                data: data.clone().into(),
            });
            world.write_message(GuildDataEnd);
        };
        record(&mut app);
        app.world_mut().write_message(from.union.unwrap());
        app.world_mut().write_message(GuildUpdate::UnionJoined {
            guild: guild(9, "Foxes", 2),
        });
        app.update();
        let roster = app.world().resource::<GuildRoster>();
        assert_eq!(names(roster), ["Own", "Wolves", "Bears", "Foxes"]);

        record(&mut app);
        app.update();
        assert_eq!(app.world().resource::<GuildRoster>().union, None);
    }
}
