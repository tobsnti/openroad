//! The nicknames the master gives the members. One stands behind the name of the guild over the
//! head of who has it [F OpenVSRO, e404152d5].

use bevy::prelude::*;

use packets::agent::guild_leadership::{GuildNicknameAck, GuildNicknameUpdate};
use packets::agent::spawn_reader::GuildTag;

use super::news::NICKNAMED;
use super::{refuse, GuildRoster};
use crate::plugins::error_text::Refusal;
use crate::plugins::net::entities::DisplayName;
use crate::plugins::net::news::{News, NewsTeller};

/// 0x3256, of a member of the player's guild or of somebody in sight.
pub fn on_nicknames(
    mut reader: MessageReader<GuildNicknameUpdate>,
    mut roster: ResMut<GuildRoster>,
    mut in_sight: Query<(&DisplayName, &mut GuildTag)>,
) {
    for told in reader.read() {
        let members = roster.data.iter_mut().flat_map(|guild| &mut guild.members);
        for member in members.filter(|member| member.name == told.member) {
            member.nickname.clone_from(&told.nickname);
        }
        for (name, mut tag) in &mut in_sight {
            if name.0 == told.member {
                tag.granted_nick.clone_from(&told.nickname);
            }
        }
    }
}

/// 0xB256. The nickname itself comes in 0x3256, for the master too.
pub fn on_nickname_ack(
    mut reader: MessageReader<GuildNicknameAck>,
    roster: Res<GuildRoster>,
    mut refusals: MessageWriter<Refusal>,
    mut news: NewsTeller,
) {
    for ack in reader.read() {
        if let Some(given) = &ack.given {
            let mut members = roster.data.iter().flat_map(|guild| &guild.members);
            let member = members.find(|member| member.member_id == given.member_id);
            let name = member.map_or("", |member| member.name.as_str());
            let named = vec![name.to_owned(), given.nickname.clone()];
            news.tell(News(NICKNAMED, named));
        }
        if let Some(code) = ack.error_code {
            refuse("give a nickname", code, &mut refusals);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, member, record};
    use super::*;

    #[test]
    fn a_nickname_reaches_the_record_and_the_head() {
        let mut app = app();
        let roster = GuildRoster::of(record(4, vec![member("Smith", 0), member("Grunt", 0)]));
        *app.world_mut().resource_mut::<GuildRoster>() = roster;
        let tag = GuildTag {
            name: "Wanderers".into(),
            granted_nick: String::new(),
        };
        let mut player = |name: &str| {
            let name = DisplayName(name.into());
            app.world_mut().spawn((name, tag.clone())).id()
        };
        let (smith, grunt) = (player("Smith"), player("Grunt"));
        app.world_mut().write_message(GuildNicknameUpdate {
            guild_id: 42,
            member: "Smith".into(),
            nickname: "Forge".into(),
        });
        app.update();
        for (who, name, nickname) in [(smith, "Smith", "Forge"), (grunt, "Grunt", "")] {
            let tag = app.world().get::<GuildTag>(who).unwrap();
            assert_eq!(tag.granted_nick, nickname);
            let roster = app.world().resource::<GuildRoster>();
            assert_eq!(roster.member(name).unwrap().nickname, nickname);
        }
    }
}
