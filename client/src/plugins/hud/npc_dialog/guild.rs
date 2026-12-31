//! What the player can do about a guild at an NPC that offers [`GUILD`](super::model::GUILD).
//!
//! The NPC's menu has lines for it, by the player's place in the guild. What changes the guild is
//! asked about before the request goes out: the next level in a box of its own
//! ([`super::guild_level`]), the others in that of `hud::petition`. A founding asks for the name
//! first ([`super::guild_name`]), then whether it is right, then for the gold. For the storage the
//! player talks to the NPC, which opens it (`hud::guild_storage`) [F OpenVSRO, e404152d5].
//!
//! Another master is chosen in the boxes of `hud::community::new_master`, and what the mercenaries
//! are good at on a page of the NPC's window ([`super::mercenaries`]).

use bevy::prelude::*;
use packets::agent::siege_request::SiegeAsk;

use super::guild_level::open_level_box;
use super::guild_name::open_name_box;
use super::mercenaries;
use super::model::{NpcDialogState, GUILD};
use crate::net::out::NetOut;
use crate::plugins::cursor::interactions::npcs::request_talk;
use crate::plugins::error_text::{Refusal, GUILD_HIGHEST_LEVEL};
use crate::plugins::hud::community::new_master::MasterBox;
use crate::plugins::hud::modal_dialog::BoxBuilder;
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::net::academy::AcademyAction;
use crate::plugins::net::entities::NetworkId;
use crate::plugins::net::guild::level::GuildLevel;
use crate::plugins::net::guild::{GuildAction, GuildRoster};
use crate::plugins::textdata::ClientUiStrings;

/// On the root of a box that the player opened at the NPC of this unique id.
#[derive(Component)]
pub struct AtNpc(pub u32);

/// A line of the menu for guilds, and the message that the player picked it.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuildLine {
    Found,
    Promote,
    Disband,
    HandOver,
    Leave,
    Prize,
    Elect,
    Vote,
    Storage,
    Mercenaries,
    /// Gives the mercenaries this ability, or for 0 takes away what they have.
    Strengthen(u8),
    History,
}

impl GuildLine {
    /// The lines for the player of this name, from the top. Nothing of the original that is known
    /// puts the one for the mercenaries into the menu, so where it stands is a guess [U].
    pub fn of(roster: &GuildRoster, name: &str) -> &'static [Self] {
        let Some(member) = roster.member(name) else {
            return &[GuildLine::Found];
        };
        match (member.is_master(), roster.election.is_some()) {
            (true, false) => &[
                GuildLine::Promote,
                GuildLine::Disband,
                GuildLine::HandOver,
                GuildLine::Prize,
                GuildLine::Elect,
                GuildLine::Storage,
                GuildLine::Mercenaries,
                GuildLine::History,
            ],
            (true, true) => &[
                GuildLine::Promote,
                GuildLine::Disband,
                GuildLine::HandOver,
                GuildLine::Prize,
                GuildLine::Vote,
                GuildLine::Storage,
                GuildLine::Mercenaries,
                GuildLine::History,
            ],
            (false, false) => &[
                GuildLine::Leave,
                GuildLine::Elect,
                GuildLine::Storage,
                GuildLine::History,
            ],
            (false, true) => &[
                GuildLine::Leave,
                GuildLine::Vote,
                GuildLine::Storage,
                GuildLine::History,
            ],
        }
    }

    /// The key of its text, and what to show without one.
    pub fn label(self) -> (&'static str, &'static str) {
        match self {
            GuildLine::Found => ("UIIT_CTL_GUILD_CREATE", "Create a new guild"),
            GuildLine::Promote => ("UIIT_MSG_GUILD_LEVEL_UP", "Promote the guild."),
            GuildLine::Disband => ("UIIT_CTL_GUILD_BREAK", "Disband the guild"),
            GuildLine::HandOver => ("UIIT_CTL_MASTERLEAVE", "Transfer leadership"),
            GuildLine::Elect => ("UIIT_CTL_MASTERRELEASE", "Vote for a leader"),
            GuildLine::Vote => (
                "UIIT_CTL_MRELEASE_VOTE",
                "Participating in selection of leader",
            ),
            GuildLine::Leave => ("UIIT_CTL_GUILD_SECESSION", "Leave guild."),
            GuildLine::Prize => ("UIIT_CTL_GUILD_COMPENSATION", "War reward gold received"),
            GuildLine::Storage => (
                "UIIT_CTL_GUILD_WAREHOUSE",
                "Use guild storage. (level 2 or above)",
            ),
            GuildLine::Mercenaries => (
                "UIIT_CTL_GUILD_SOLDIER",
                "Grant additional ability to mercenary. (level 4 or higher)",
            ),
            GuildLine::Strengthen(ability) => mercenaries::label(ability),
            GuildLine::History => ("UIIT_STT_GUILD_GP_HISTORY", "GP Usage History"),
        }
    }

    /// Whether the guild is of the level for it. The line is red if not, and who clicks it is told
    /// why [F OpenVSRO, e404152d5: `CIF_NPCTalk::AddMenuOption`].
    pub fn is_open_to(self, roster: &GuildRoster) -> bool {
        let first = match self {
            GuildLine::Storage => FIRST_STORAGE_LEVEL,
            GuildLine::Mercenaries => mercenaries::FIRST_LEVEL,
            _ => return true,
        };
        roster.level().is_some_and(|level| level >= first)
    }
}

/// A picked line asks for the name of the guild, whether to do it, or the server for what the NPC
/// has: the storage, the gold of the wars and what the points went for. The highest level has no
/// next to ask about, so the player gets the server's refusal at once (**ours**).
#[allow(clippy::too_many_arguments)]
pub fn on_guild_line(
    mut lines: MessageReader<GuildLine>,
    dialog: Res<NpcDialogState>,
    ids: Query<&NetworkId>,
    roster: Res<GuildRoster>,
    boxes: BoxBuilder,
    mut master_box: ResMut<MasterBox>,
    mut pending: ResMut<PendingPetition>,
    mut actions: MessageWriter<GuildAction>,
    mut refusals: MessageWriter<Refusal>,
    out: NetOut,
    mut commands: Commands,
) {
    for line in lines.read() {
        let Some(id) = dialog.npc().and_then(|npc| ids.get(npc).ok()) else {
            continue;
        };
        let npc = id.0;
        match line {
            GuildLine::Found => open_name_box(npc, &boxes, &mut commands),
            GuildLine::Promote => {
                let Some(guild) = &roster.data else {
                    continue;
                };
                match GuildLevel::of(guild.level).and_then(|level| level.next.as_ref()) {
                    Some(price) => open_level_box(npc, guild, price, &boxes, &mut commands),
                    None => {
                        refusals.write(Refusal::Guild(GUILD_HIGHEST_LEVEL));
                    }
                }
            }
            GuildLine::Disband => pending.0 = Some(Question::Guild(GuildAction::Disband { npc })),
            GuildLine::HandOver => *master_box = MasterBox::HandOver,
            GuildLine::Leave => pending.0 = Some(Question::Guild(GuildAction::Leave { npc })),
            GuildLine::Elect => {
                pending.0 = Some(Question::Guild(GuildAction::StartElection { npc }));
            }
            GuildLine::Vote => {
                let number = roster
                    .election
                    .as_ref()
                    .map(|election| election.election_id);
                actions.write_batch(number.map(GuildAction::AskCandidates));
            }
            GuildLine::Prize => {
                actions.write(GuildAction::AskPrize { npc });
            }
            GuildLine::Storage => {
                request_talk(&out, npc, GUILD);
            }
            GuildLine::History => {
                actions.write(GuildAction::AskHistory { npc });
            }
            // `mercenaries::on_mercenary_line` has them.
            GuildLine::Mercenaries | GuildLine::Strengthen(_) => {}
        }
    }
}

/// The server takes these requests only from who has the NPC selected, so what is still asked
/// goes with the NPC's menu.
pub fn close_guild_questions(
    dialog: Res<NpcDialogState>,
    boxes: Query<Entity, With<AtNpc>>,
    mut pending: ResMut<PendingPetition>,
    mut commands: Commands,
) {
    if dialog.npc().is_some() {
        return;
    }
    for root in &boxes {
        commands.entity(root).despawn();
    }
    let asks = match &pending.0 {
        Some(Question::GuildName { .. }) => true,
        Some(Question::Guild(action)) => action.npc().is_some(),
        Some(Question::Job { .. }) => true,
        // A barricade or a guard is asked about where it stands, without a menu.
        Some(Question::Fortress { request, .. }) => !matches!(
            request.ask,
            SiegeAsk::RemoveBarricade { .. } | SiegeAsk::RemoveGuard { .. }
        ),
        Some(Question::Academy(AcademyAction::Found { .. })) => true,
        _ => false,
    };
    if asks {
        pending.0 = None;
    }
}

/// Whether the name is right, as the box asks it.
pub fn name_question(name: &str, ui: &ClientUiStrings) -> Vec<String> {
    let row = ui.get_or(
        "UIIT_MSG_GUILD_QUESTION_NAME_CONFIRM",
        "Will you name your guild as [%s]?",
    );
    vec![format_template(row, &[name])]
}

/// The first level whose guilds have a storage [F OpenVSRO, 3fd41c714].
const FIRST_STORAGE_LEVEL: u8 = 2;

/// **Ours**: the original does not say that the storage goes with its guild. The player reads it
/// whatever lies there, since the client knows that only of a storage it opened.
const STORAGE_LOST: &str = "What is still in the guild storage will be lost.";

/// **Ours**: the original only speaks of a proposal, but nobody has to agree to it.
const WAR_LOST: &str = "Your guild then loses the war and the gold laid down.";

/// What the box asks before the action goes out, line by line; nothing for one it does not ask
/// about.
pub fn question(action: &GuildAction, roster: &GuildRoster, ui: &ClientUiStrings) -> Vec<String> {
    let row = |key, fallback| ui.get_or(key, fallback).to_string();
    match action {
        GuildAction::Found { name, .. } => {
            let price = ui.get_or(
                "UIIT_MSG_GUILD_QUESTION_CREATE",
                "If you pay 0.5 million gold, [%s]guild will be created",
            );
            let ask = row(
                "UIIT_MSG_GUILD_QUESTION_CREATE_CONFIRM",
                "Will you pay the required gold and create a new guild?",
            );
            vec![format_template(price, &[name]), ask]
        }
        GuildAction::Disband { .. } => {
            let guild = roster.data.as_ref();
            let stores = guild.is_some_and(|guild| guild.level >= FIRST_STORAGE_LEVEL);
            let ask = row(
                "UIIT_MSG_GUILD_BREAK_CONFIRM",
                "Will you disband the guild?",
            );
            if stores {
                vec![STORAGE_LOST.to_string(), ask]
            } else {
                vec![ask]
            }
        }
        GuildAction::Kick(name) => {
            let ask = ui.get_or(
                "UIIT_MSG_GUILD_QUESTION_EXPULSION_ANYONE",
                "Will you ban [%s]from the guild?",
            );
            vec![format_template(ask, &[name])]
        }
        GuildAction::Leave { .. } => vec![row(
            "UIIT_MSG_GUILD_SECESSION_CONFIRM",
            "Sure about leaving guild?",
        )],
        GuildAction::LeaveUnion => vec![row(
            "UIIT_MSG_GUILD_QUESTION_ALLY_EXIT",
            "Will you leave the guild alliance?",
        )],
        GuildAction::ExpelGuild(guild_id) => {
            let ask = ui.get_or(
                "UIIT_MSG_QUESTION_GUILD_RESPECT_ALLY_EXPEL",
                "Will you ban [%s]guild from the guild alliance?",
            );
            let guilds = roster.allies().into_iter();
            guilds
                .filter(|guild| guild.guild_id == *guild_id)
                .map(|guild| format_template(ask, &[guild.name.as_str()]))
                .collect()
        }
        GuildAction::EndWar(war_id) => {
            let Some(war) = roster.wars.get(war_id) else {
                return Vec::new();
            };
            let end = ui.get_or(
                "UIIT_MSG_GUILDWAR_SANCTION_ENDWAR_01",
                "Propose [%s]guild to end the war.",
            );
            let ask = row(
                "UIIT_MSG_GUILDWAR_SANCTION_ENDWAR_02",
                "Do you propose to end the war?",
            );
            let end = format_template(end, &[war.enemy.as_str()]);
            vec![end, WAR_LOST.to_string(), ask]
        }
        GuildAction::FetchPrize { gold, .. } => {
            let gold = gold.to_string();
            let prize = ui.get_or(
                "UIIT_CTL_GUILDWAR_COMPENSATION_01",
                "War refundable rewards is [%d].",
            );
            let ask = row(
                "UIIT_CTL_GUILDWAR_COMPENSATION_02",
                "Would you like to receive rewards?",
            );
            vec![format_template(prize, &[gold.as_str()]), ask]
        }
        GuildAction::Nickname {
            member_id,
            nickname,
        } => {
            let ask = ui.get_or(
                "UIIT_MSG_GUILD_QUESTION_NAME_GRANT",
                "Will you address [%s]as [%s]?",
            );
            let members = roster.members().into_iter();
            members
                .filter(|member| member.member_id == *member_id)
                .map(|member| format_template(ask, &[&member.name, nickname]))
                .collect()
        }
        GuildAction::HandOver { member_id, .. } => {
            let ask = row(
                "UIIT_MSG_MLEAVE_CONFIRM",
                "Transfer leadership to the guild member",
            );
            let mut members = roster.members().into_iter();
            let member = members.find(|member| member.member_id == *member_id);
            let lines = member.map(|member| vec![format!("[{}]", member.name), ask]);
            lines.unwrap_or_default()
        }
        GuildAction::StartElection { .. } => vec![row(
            "UIIT_MSG_MRELEASE_CONFIRM",
            "For 10 minutes, you will participate in the vote to elect the leader. Will you proceed?",
        )],
        GuildAction::Invite(_)
        | GuildAction::Ally(_)
        | GuildAction::Grant(_)
        | GuildAction::EditNotice { .. }
        | GuildAction::Promote { .. }
        | GuildAction::Donate(_)
        | GuildAction::DeclareWar(_)
        | GuildAction::AskPrize { .. }
        | GuildAction::AskHistory { .. }
        | GuildAction::Strengthen { .. }
        | GuildAction::AskCandidates(_)
        | GuildAction::Vote { .. }
        | GuildAction::Appoint { .. } => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::guild::GuildData;

    use super::*;
    use crate::plugins::hud::community::guild::test::record;

    #[test]
    fn the_lines_go_by_the_place_in_the_guild() {
        let mut roster = GuildRoster::default();
        assert_eq!(GuildLine::of(&roster, "Master"), [GuildLine::Found]);
        roster.data = Some(record());
        let of_master = [
            GuildLine::Promote,
            GuildLine::Disband,
            GuildLine::HandOver,
            GuildLine::Prize,
            GuildLine::Elect,
            GuildLine::Storage,
            GuildLine::Mercenaries,
            GuildLine::History,
        ];
        assert_eq!(GuildLine::of(&roster, "Master"), of_master);
        let of_member = [
            GuildLine::Leave,
            GuildLine::Elect,
            GuildLine::Storage,
            GuildLine::History,
        ];
        assert_eq!(GuildLine::of(&roster, "Grunt"), of_member);
    }

    /// The master reads what goes with the guild, once it is of a level that has a storage.
    #[test]
    fn a_guild_with_a_storage_loses_it() {
        let ask = "Will you disband the guild?";
        for (level, lines) in [(1, vec![ask]), (2, vec![STORAGE_LOST, ask])] {
            let mut roster = GuildRoster::default();
            roster.data = Some(GuildData { level, ..record() });
            let disband = GuildAction::Disband { npc: 7 };
            let asked = question(&disband, &roster, &ClientUiStrings::default());
            assert_eq!(asked, lines, "level {level}");
        }
    }
}
