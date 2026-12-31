//! A line to a party, a guild or an academy that the player is not in. Nobody would hear it, so it
//! does not go out, and a system message says why [F OpenVSRO, e404152d5]. A line to the union tells
//! them which guild it comes from.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use packets::agent::chat::chat_type;

use super::input::Outgoing;
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::net::academy::AcademyRoster;
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::net::party::PartyRoster;
use crate::plugins::textdata::ClientUiStrings;

/// Whom a line of the player can reach.
#[derive(SystemParam)]
pub struct Listeners<'w> {
    party: Res<'w, PartyRoster>,
    guild: Res<'w, GuildRoster>,
    academy: Res<'w, AcademyRoster>,
}

impl Listeners<'_> {
    /// Whether anybody can hear a line in this channel. If not, the player is told.
    pub fn hear(&self, channel: u8, ui: &ClientUiStrings, log: &mut SystemMessageLog) -> bool {
        let (is_in, (key, english)) = match channel {
            chat_type::PARTY => (
                self.party.is_active(),
                (
                    "UIIT_MSG_PARTYERR_CANT_FIND_PARTY",
                    "Cannot find the corresponding party.",
                ),
            ),
            chat_type::GUILD => (
                self.guild.data.is_some(),
                (
                    "UIIT_MSG_GUILD_NON_EXISTING",
                    "Cannot carry this function out because you do not belong to the guild.",
                ),
            ),
            chat_type::ACADEMY => (
                self.academy.0.is_some(),
                (
                    "UIIT_MSG_TC_ERROR_NOT_POSITION",
                    "You do not belong to an Academy.",
                ),
            ),
            _ => return true,
        };
        if !is_in {
            log.tell(ui.get_plain_or(key, english));
        }
        is_in
    }

    /// Puts the guild of the player before a line to the union. The server knows nothing of it, and
    /// all read `Meng(Union-Wanderers): hi` [F OpenVSRO, e404152d5:
    /// `CIFChatViewer::OnKeyDownSubmitChat`].
    pub fn sign(&self, line: &mut Outgoing) {
        let (Some(guild), Some(_)) = (&self.guild.data, &self.guild.union) else {
            return;
        };
        if line.chat_type == chat_type::UNION {
            line.message = format!("-{}): {}", guild.name, line.message);
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::input::ButtonState;
    use bevy::input_focus::{FocusCause, InputFocus};
    use bevy::text::EditableText;
    use packets::agent::guild_union::UnionData;
    use packets::agent::party::PartyMemberCore;

    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::hud::chat::ui::ChatInputBox;
    use crate::plugins::hud::community::guild::test::record;
    use crate::plugins::hud::window_smoke::{hud_app, key, reached};
    use crate::plugins::net::academy::tests::academy;

    /// Types `line` into the input of the chat window. A test brings that along,
    /// as the window is built from the player's data.
    fn say(app: &mut App, line: &str) {
        let world = app.world_mut();
        let mut inputs = world.query_filtered::<Entity, With<ChatInputBox>>();
        let there = inputs.iter(world).next();
        let input = there.unwrap_or_else(|| world.spawn(ChatInputBox).id());
        world.entity_mut(input).insert(EditableText::new(line));
        let mut focus = world.resource_mut::<InputFocus>();
        focus.set(input, FocusCause::Navigated);
        for state in [ButtonState::Pressed, ButtonState::Released] {
            key(app, KeyCode::Enter, state);
        }
    }

    #[test]
    fn a_line_to_the_union_starts_with_the_guild() {
        let mut app = hud_app();
        let (connection, mut server) = SilkroadConnection::loopback();
        let world = app.world_mut();
        world.spawn((connection, AgentConnection));
        let mut roster = world.resource_mut::<GuildRoster>();
        roster.data = Some(record());
        roster.union = Some(UnionData {
            union_id: 3,
            crest: 0,
            master_guild: 7,
            guilds: Vec::new(),
        });
        for (line, text) in [("%hi", "-Roadmen): hi"), ("@hi", "hi")] {
            say(&mut app, line);
            let sent = reached(&mut server, 0x7025);
            assert_eq!(sent.len(), 1, "{line}");
            // the channel, the running index and the length
            assert_eq!(sent[0][4..], *text.as_bytes());
        }
    }

    /// Through the whole HUD.
    #[test]
    fn a_line_goes_out_where_somebody_hears_it() {
        let mut app = hud_app();
        let (connection, mut server) = SilkroadConnection::loopback();
        app.world_mut().spawn((connection, AgentConnection));
        let mut goes_out = |app: &mut App, line: &str| {
            say(app, line);
            !reached(&mut server, 0x7025).is_empty()
        };
        for line in ["#Hello", "@Hello", "&Hello"] {
            assert!(!goes_out(&mut app, line), "{line}");
        }
        let log = app.world().resource::<SystemMessageLog>();
        let told: Vec<_> = log.iter().map(|line| line.text.as_str()).collect();
        let why = [
            "Cannot find the corresponding party.",
            "Cannot carry this function out because you do not belong to the guild.",
            "You do not belong to an Academy.",
        ];
        assert!(told.ends_with(&why), "{told:?}");

        let world = app.world_mut();
        world.resource_mut::<PartyRoster>().members = vec![PartyMemberCore::default()];
        world.resource_mut::<GuildRoster>().data = Some(record());
        world.resource_mut::<AcademyRoster>().0 = Some(academy(Vec::new()));
        for line in ["Hello", "#Hello", "@Hello", "&Hello", "%Hello"] {
            assert!(goes_out(&mut app, line), "{line}");
        }
    }
}
