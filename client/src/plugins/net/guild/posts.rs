//! The posts that the members of a guild have in the war for a fortress. The master has one, and
//! gives and takes the others [F OpenVSRO, e404152d5].

use bevy::prelude::*;

use packets::agent::guild::GuildMember;
use packets::agent::guild_war::{SiegeAuthorityUpdate, SiegeAuthorityUpdateAck};

use super::news::{POST_GIVEN, POST_TAKEN};
use super::{refuse, GuildRoster};
use crate::plugins::error_text::Refusal;
use crate::plugins::net::news::{News, NewsTeller};

/// A post that the master can give.
pub struct Post {
    /// Its number in [`GuildMember::fortress_position`].
    pub number: u8,
    /// The key of its name in the text table, and the English name.
    pub name: (&'static str, &'static str),
    /// What it is for, in the same way.
    pub about: (&'static str, &'static str),
    /// How many members of a guild can have it.
    pub places: usize,
    /// Only a guild that holds a fortress has this post.
    pub of_fortress: bool,
}

/// In the order of the window in which the master gives them.
pub const POSTS: [Post; 5] = [
    Post {
        number: 2,
        name: (
            "UIIT_STT_FORT_GUILD_SUBCOMMANDER",
            "Deputy commander at fortress war",
        ),
        about: (
            "UIIT_MSG_TP_FORT_GUILD_SUBCOMMANDER",
            "The position assists the commander (guild chief) during fortress war.",
        ),
        places: 4,
        of_fortress: false,
    },
    Post {
        number: 4,
        name: (
            "UIIT_STT_FORT_GUILD_BATTLEMANAGER",
            "Fortress war administrator",
        ),
        about: (
            "UIIT_MSG_TP_FORT_GUILD_BATTLEMANAGER",
            "You are allowed to appoint the position only when occupying a fortress.",
        ),
        places: 1,
        of_fortress: true,
    },
    Post {
        number: 8,
        name: (
            "UIIT_STT_FORT_GUILD_PRODUCTMANAGER",
            "Production administrator",
        ),
        about: (
            "UIIT_MSG_TP_FORT_GUILD_PRODUCTMANAGER",
            "You are allowed to appoint the position only when occupying a fortress.",
        ),
        places: 1,
        of_fortress: true,
    },
    Post {
        number: 16,
        name: (
            "UIIT_STT_FORT_GUILD_TRAINERMANAGER",
            "Training administrator",
        ),
        about: (
            "UIIT_MSG_TP_FORT_GUILD_TRAINERMANAGER",
            "You are allowed to appoint the position only when occupying a fortress.",
        ),
        places: 1,
        of_fortress: true,
    },
    Post {
        number: 32,
        name: ("UIIT_STT_FORT_GUILD_ENGINEER", "Military engineer"),
        about: (
            "UIIT_MSG_TP_FORT_GUILD_ENGINEER",
            "This position is capable of using the siege weapons during Fortress War.",
        ),
        places: 10,
        of_fortress: false,
    },
];

/// The master's post, which nobody can give.
const COMMANDER: u8 = 1;

/// The key and the English name of the post that the member has, `None` for one without.
pub fn post_name(member: &GuildMember) -> Option<(&'static str, &'static str)> {
    let number = member.fortress_position;
    if number == COMMANDER {
        return Some(("UIIT_STT_FORT_GUILD_COMMANDER", "Commander at fortress war"));
    }
    let post = POSTS.iter().find(|post| post.number == number)?;
    Some(post.name)
}

/// 0x3103, of a member of the player's guild or of somebody else in sight.
pub fn on_posts(mut reader: MessageReader<SiegeAuthorityUpdate>, mut roster: ResMut<GuildRoster>) {
    for told in reader.read() {
        let members = roster.data.iter_mut().flat_map(|guild| &mut guild.members);
        for member in members.filter(|member| member.name == told.name) {
            member.fortress_position = told.authority;
        }
    }
}

/// 0xB0FF, the answer to the master. The member has its new post from here on, as in the original:
/// no server has to tell the guild of it too.
pub fn on_post_ack(
    mut reader: MessageReader<SiegeAuthorityUpdateAck>,
    mut roster: ResMut<GuildRoster>,
    mut refusals: MessageWriter<Refusal>,
    mut news: NewsTeller,
) {
    for ack in reader.read() {
        if let Some(code) = ack.error_code {
            refuse("give a post", code, &mut refusals);
        }
        let Some(given) = &ack.post else {
            continue;
        };
        let mut members = roster.data.iter_mut().flat_map(|guild| &mut guild.members);
        let Some(member) = members.find(|member| member.member_id == given.char_id) else {
            continue;
        };
        member.fortress_position = given.authority;
        let name = member.name.clone();
        let told = match post_name(member) {
            Some((key, english)) => {
                let post = news.text(key, english).to_owned();
                News(POST_GIVEN, vec![post, name])
            }
            None => News(POST_TAKEN, vec![name]),
        };
        news.tell(told);
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::guild_war::SiegePost;

    use super::super::tests::{app, member, record};
    use super::*;
    use crate::plugins::hud::system_message::alarm::Alarm;

    fn guild_of_smith() -> App {
        let mut app = app();
        app.add_message::<Alarm>();
        let guild = GuildRoster::of(record(4, vec![member("Smith", 0)]));
        *app.world_mut().resource_mut::<GuildRoster>() = guild;
        app
    }

    fn post_of_smith(app: &App) -> u8 {
        let guild = app.world().resource::<GuildRoster>();
        guild.member("Smith").unwrap().fortress_position
    }

    #[test]
    fn who_sees_a_member_hears_of_its_post() {
        let mut app = guild_of_smith();
        for (name, authority, expected) in [("Smith", 2, 2), ("Stranger", 32, 2), ("Smith", 0, 0)] {
            app.world_mut().write_message(SiegeAuthorityUpdate {
                guild_id: 42,
                name: name.into(),
                authority,
            });
            app.update();
            assert_eq!(post_of_smith(&app), expected, "{name} {authority}");
        }
    }

    #[test]
    fn the_master_reads_what_became_of_the_post() {
        let mut app = guild_of_smith();
        for (authority, expected) in [
            (32, "[Military engineer] position is provided to [Smith]."),
            (0, "Position of [Smith] is removed."),
        ] {
            let given = SiegePost {
                guild_id: 42,
                char_id: 7,
                authority,
            };
            let answer = SiegeAuthorityUpdateAck::of(Ok(given));
            app.world_mut().write_message(answer);
            app.update();
            assert_eq!(post_of_smith(&app), authority);
            let mut alarms = app.world_mut().resource_mut::<Messages<Alarm>>();
            let told: Vec<String> = alarms.drain().map(|alarm| alarm.text).collect();
            assert_eq!(told, [expected]);
        }
    }
}
