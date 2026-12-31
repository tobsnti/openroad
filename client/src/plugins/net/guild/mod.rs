//! Client-side guild record: the 0x34B3 / 0x3101 / 0x34B4 chunked push folded
//! into one resource.
//!
//! Idea: `packets::agent::guild` parses the wire, but a single 0x3101 body is
//! not a record — the original accumulates every chunk between the two markers
//! and only then decodes ([`GuildData::parse`]). This module is the one place
//! that does the accumulation, exactly like `net::party` does for 0x3065.
//!
//! What changes between two pushes comes in 0x38F5 ([`update`]), and [`news`] has
//! what the player reads of it all.

pub mod crest;
pub mod election;
pub mod level;
mod news;
pub mod nickname;
pub mod posts;
pub mod union;
mod update;
pub mod war;
pub mod war_mark;

use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use bevy::prelude::*;

use packets::agent::guild::{
    EntityGuild, EntityGuildRemove, GuildCreateRequest, GuildCreatedData, GuildData,
    GuildDataBegin, GuildDataBody, GuildDataEnd, GuildDisbandAck, GuildDisbandRequest,
    GuildDonateAck, GuildDonateRequest, GuildInviteAck, GuildJoinAck, GuildKickAck,
    GuildKickRequest, GuildLeaveAck, GuildLeaveRequest, GuildMember, GuildNoticeEditAck,
    GuildNoticeEditRequest, GuildPermissionChange, GuildPermissionUpdateAck,
    GuildPermissionUpdateRequest, GuildPermissions, GuildPromoteAck, GuildPromoteRequest,
};
use packets::agent::guild_leadership::{
    GuildElectionParticipateRequest, GuildElectionStartRequest, GuildElectionVoteRequest,
    GuildGpHistoryRequest, GuildMasterTransferAck, GuildMasterTransferRequest,
    GuildNicknameRequest,
};
use packets::agent::guild_mercenary::GuildMercenaryAbilityRequest;
use packets::agent::guild_union::{
    UnionData, UnionExpelRequest, UnionInviteRequest, UnionLeaveRequest,
};
use packets::agent::guild_war::{
    GuildWarEndRequest, GuildWarPrizeRequest, GuildWarRewardRequest, GuildWarStartRequest,
    SiegeAuthorityUpdateRequest,
};
use packets::agent::ingame::GuildInviteRequest;
use packets::agent::spawn_reader::GuildTag;

use self::crest::{worn, CrestPictures, Crests};
use self::election::Election;
use self::news::{ELECTION_RUNS, FOUNDED, GIVEN, HANDED_OVER, NOT_YET};
pub use self::update::on_guild_update;
use self::war::War;
use self::war_mark::GuildAtWar;
use crate::core::chat::{Case, ChatAppExt, ChatCommand, ChatCommandUsed};
use crate::net::out::NetOut;
use crate::plugins::error_text::{Refusal, GUILD_QUESTION_EXPIRED};
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::net::entities::{NetworkEntities, PlayersInSight, NO_SUCH_PLAYER_FALLBACK};
use crate::plugins::net::news::{News, NewsTeller};
use crate::scenes::SceneState;

/// The number of the guild whose [`GuildTag`] a player in sight has.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuildNumber(pub u32);

/// The local player's guild, as the server last pushed it.
#[derive(Resource, Default, Debug)]
pub struct GuildRoster {
    /// The assembled record; `None` while the player is guildless (no push).
    pub data: Option<GuildData>,
    /// The union that guild is in.
    pub union: Option<UnionData>,
    /// Its wars, by their numbers.
    pub wars: BTreeMap<u32, War>,
    /// When the war is over that was given up last, on the clock of the app.
    pub closes: Option<Duration>,
    /// The election of a new master that runs.
    pub election: Option<Election>,
    /// Who joined and was not in the game since.
    newcomer: Option<u32>,
    /// Of whose login the player was told. Who logs off is struck out.
    greeted: HashSet<u32>,
}

impl GuildRoster {
    fn of(data: GuildData) -> Self {
        Self {
            data: Some(data),
            ..Self::default()
        }
    }

    pub fn level(&self) -> Option<u8> {
        self.data.as_ref().map(|d| d.level)
    }

    /// Whether the player's guild has this name.
    pub fn is_own(&self, guild: &str) -> bool {
        let own = self.data.as_ref();
        own.is_some_and(|own| own.name == guild)
    }

    /// The member of this name.
    ///
    /// Name-matched because the record carries no "this is you" marker: the
    /// roster's `member_id` is a guild-internal id, not the character id the
    /// client knows itself by. Matching is case-sensitive — SRO names are
    /// unique and the server echoes the same spelling in CHARACTER_DATA.
    pub fn member(&self, name: &str) -> Option<&GuildMember> {
        let members = &self.data.as_ref()?.members;
        members.iter().find(|member| member.name == name)
    }

    /// Everybody in the guild, the player too, in the order of their numbers
    /// [F OpenVSRO, e404152d5].
    pub fn members(&self) -> Vec<&GuildMember> {
        let guild = self.data.iter();
        let mut members: Vec<_> = guild.flat_map(|guild| &guild.members).collect();
        members.sort_by_key(|member| member.member_id);
        members
    }

    /// The permission bits the server gave this member.
    pub fn permissions_for(&self, name: &str) -> Option<GuildPermissions> {
        self.member(name).map(GuildMember::permissions)
    }

    /// What stands over the head of the member of this name.
    pub fn tag(&self, name: &str) -> Option<GuildTag> {
        let nickname = self.member(name)?.nickname.clone();
        Some(GuildTag {
            name: self.data.as_ref()?.name.clone(),
            granted_nick: nickname,
        })
    }
}

/// The 0x3101 chunks between a 0x34B3 begin and its 0x34B4 end.
#[derive(Resource, Default)]
pub struct GuildDataBuffer(pub Vec<u8>);

/// 0x34B3 — a new record starts; drop whatever a previous, truncated transfer
/// left behind.
pub fn on_guild_begin(
    mut reader: MessageReader<GuildDataBegin>,
    mut buffer: ResMut<GuildDataBuffer>,
) {
    for _ in reader.read() {
        buffer.0.clear();
    }
}

/// 0x3101 — accumulate; the record can span several packets.
pub fn on_guild_chunk(
    mut reader: MessageReader<GuildDataBody>,
    mut buffer: ResMut<GuildDataBuffer>,
) {
    for msg in reader.read() {
        buffer.0.extend_from_slice(&msg.data);
    }
}

/// 0x34B4 — the record is complete: decode it. Who enters the world while the guild elects
/// a master is told so.
pub fn on_guild_end(
    mut reader: MessageReader<GuildDataEnd>,
    mut buffer: ResMut<GuildDataBuffer>,
    mut roster: ResMut<GuildRoster>,
    time: Res<Time>,
    mut news: NewsTeller,
) {
    for _ in reader.read() {
        let raw = std::mem::take(&mut buffer.0);
        if raw.is_empty() {
            warn!("guild: 0x34B4 end with no 0x3101 chunks — roster stays empty");
            continue;
        }
        match GuildData::parse(raw.clone().into()) {
            Ok(data) => {
                info!(
                    "guild: record for '{}' (level {}, {} members)",
                    data.name,
                    data.level,
                    data.members.len()
                );
                let election = data.elections.first();
                let election = election.map(|election| Election::of(election, time.elapsed()));
                if election.is_some() {
                    news.tell(News(ELECTION_RUNS, Vec::new()));
                }
                *roster = GuildRoster {
                    election,
                    ..GuildRoster::of(data)
                };
            }
            Err(e) => warn!(
                "guild: record parse failed ({e:?}) — {} bytes: {} — capture for decode",
                raw.len(),
                packets::hexdump(&raw, 64)
            ),
        }
    }
}

/// 0xB0F0 — a guild the player just founded carries the same record inline,
/// so there is no push to wait for. Who left a guild a short time ago is told
/// how long to wait.
pub fn on_guild_created(
    mut reader: MessageReader<GuildCreatedData>,
    mut roster: ResMut<GuildRoster>,
    mut refusals: MessageWriter<Refusal>,
    mut news: NewsTeller,
) {
    for msg in reader.read() {
        if let Some(data) = &msg.data {
            news.tell(News(FOUNDED, vec![data.name.clone()]));
            *roster = GuildRoster::of(data.clone());
        } else if let Some(seconds) = msg.penalty_time {
            let minutes = seconds / 60;
            let wait = [minutes / 1440, minutes / 60 % 24, minutes % 60];
            let wait = wait.map(|number| number.to_string());
            news.tell(News(NOT_YET, wait.to_vec()));
        } else if let Some(code) = msg.error_code {
            refuse("found a guild", code, &mut refusals);
        }
    }
}

/// A refusal goes to the player by its code; the log keeps one that has no text.
fn refuse(what: &str, code: u16, refusals: &mut MessageWriter<Refusal>) {
    warn!("guild: could not {what} (error {code:#06x})");
    refusals.write(Refusal::Guild(code));
}

// --- Commands (C->S) --------------------------------------------------------
//
// Idea: the same seam `net::party` uses — the UI states an *intent* and this
// module turns it into a packet, so a button never touches the connection and
// the mapping stays testable without one.

/// A guild command the UI wants sent. `npc` is the unique id of the NPC for
/// guilds the player has selected.
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub enum GuildAction {
    /// 0x70F0.
    Found { npc: u32, name: String },
    /// 0x70F1 — the master's alone.
    Disband { npc: u32 },
    /// 0x70F2 — everybody else's.
    Leave { npc: u32 },
    /// 0x70F3 — invite the selected player's spawn id into the guild.
    Invite(u32),
    /// 0x70F4 — expel a member, addressed **by name**: the only membership op
    /// in the family that is not id-addressed.
    Kick(String),
    /// 0x7104 — the new rights of members, by their numbers: the master's alone.
    Grant(BTreeMap<u32, u32>),
    /// 0x70F9 — rewrite the guild notice. Both halves are named on the wire,
    /// so this is the one guild command with no unknown field: `title` is the
    /// strip, `message` is the pane behind it.
    EditNotice { title: String, message: String },
    /// 0x70FA — buy the guild's next level: the master's alone.
    Promote { npc: u32 },
    /// 0x7258 — give the guild this many of the player's own skill points.
    Donate(u32),
    /// 0x70FB — ask the master of another guild, by its spawn id, into the union.
    Ally(u32),
    /// 0x70FC — take the player's guild out of its union.
    LeaveUnion,
    /// 0x70FD — throw the guild of this number out of the union.
    ExpelGuild(u32),
    /// 0x7110 — ask the master of another guild for a war.
    DeclareWar(GuildWarStartRequest),
    /// 0x7112 — give the war of this number up.
    EndWar(u32),
    /// 0x7114 — ask what the wars that were won have brought in.
    AskPrize { npc: u32 },
    /// 0x7113 — fetch it, which is this much gold: the master's alone.
    FetchPrize { npc: u32, gold: u32 },
    /// 0x7256 — give the member of this number a nickname: the master's alone.
    Nickname { member_id: u32, nickname: String },
    /// 0x70FF — give the member of this number the post of this one in the war for a fortress, or
    /// with 0 take away what it has: the master's alone.
    Appoint { member_id: u32, post: u8 },
    /// 0x7501 — ask what the guild's points went for.
    AskHistory { npc: u32 },
    /// 0x7259 — give all mercenaries this ability, or for 0 take away what they have: the master's
    /// alone.
    Strengthen { npc: u32, ability: u8 },
    /// 0x7103 — make the member of this number the master: the master's alone.
    HandOver { npc: u32, member_id: u32 },
    /// 0x7105 — have the guild elect a new master.
    StartElection { npc: u32 },
    /// 0x7106 — ask who can be elected in the election of this number.
    AskCandidates(u32),
    /// 0x7107 — vote for the one at this place of their list.
    Vote {
        npc: u32,
        election_id: u32,
        choice: u8,
    },
}

impl GuildAction {
    /// The NPC of an action that the server takes at one only.
    pub fn npc(&self) -> Option<u32> {
        match self {
            GuildAction::Found { npc, .. }
            | GuildAction::Disband { npc }
            | GuildAction::Leave { npc }
            | GuildAction::Promote { npc }
            | GuildAction::AskPrize { npc }
            | GuildAction::FetchPrize { npc, .. }
            | GuildAction::AskHistory { npc }
            | GuildAction::Strengthen { npc, .. }
            | GuildAction::HandOver { npc, .. }
            | GuildAction::StartElection { npc }
            | GuildAction::Vote { npc, .. } => Some(*npc),
            _ => None,
        }
    }
}

/// The chat commands that ask a player in sight into the guild, verbatim from
/// textuisystem L684 `_GUILD_INVITE1`, L685 `_GUILD_INVITE2` and L692
/// `_GUILD_INVITE`.
pub(crate) const GUILD_COMMAND: ChatCommand = ChatCommand {
    words: &["/join", "/guild", "/g"],
    case: Case::Exact,
};

/// A guild invite typed in the chat, to the player of that name in sight.
pub(crate) fn guild_by_chat(
    mut used: MessageReader<ChatCommandUsed>,
    players: PlayersInSight,
    mut log: Option<ResMut<SystemMessageLog>>,
    mut actions: MessageWriter<GuildAction>,
) {
    for used in used.read().filter(|used| GUILD_COMMAND.owns(used)) {
        let name = used.rest();
        if name.is_empty() {
            continue;
        }
        match (players.named(&name), log.as_mut()) {
            (Some((_, id)), _) => {
                actions.write(GuildAction::Invite(id));
            }
            (None, Some(log)) => log.tell(NO_SUCH_PLAYER_FALLBACK),
            // This plugin runs without a HUD too, and then nobody is told.
            (None, None) => {}
        }
    }
}

/// Turn [`GuildAction`]s into wire packets.
pub fn send_guild_actions(mut reader: MessageReader<GuildAction>, out: NetOut) {
    for action in reader.read() {
        info!("guild: sending {action:?}");
        send_guild_action(&out, action);
    }
}

/// The intent-to-opcode mapping, split out so it is testable on its own — the
/// same shape `party::send_party_action` has.
fn send_guild_action(out: &NetOut, action: &GuildAction) {
    match action {
        GuildAction::Found { npc, name } => out.send(GuildCreateRequest {
            npc_unique_id: *npc,
            name: name.clone(),
        }),
        GuildAction::Disband { npc } => out.send(GuildDisbandRequest {
            npc_unique_id: *npc,
        }),
        GuildAction::Leave { npc } => out.send(GuildLeaveRequest {
            npc_unique_id: *npc,
        }),
        GuildAction::Invite(unique_id) => out.send(GuildInviteRequest {
            unique_id: *unique_id,
        }),
        GuildAction::Kick(member_name) => out.send(GuildKickRequest {
            member_name: member_name.clone(),
        }),
        GuildAction::Grant(rights) => {
            let changes = rights.iter().map(|(id, rights)| GuildPermissionChange {
                member_id: *id,
                permissions: *rights,
            });
            out.send(GuildPermissionUpdateRequest {
                changes: changes.collect(),
            })
        }
        GuildAction::EditNotice { title, message } => out.send(GuildNoticeEditRequest {
            title: title.clone(),
            message: message.clone(),
        }),
        GuildAction::Promote { npc } => out.send(GuildPromoteRequest {
            npc_unique_id: *npc,
        }),
        GuildAction::Donate(amount) => out.send(GuildDonateRequest { amount: *amount }),
        GuildAction::Ally(unique_id) => out.send(UnionInviteRequest {
            target_unique_id: *unique_id,
        }),
        GuildAction::LeaveUnion => out.send(UnionLeaveRequest),
        GuildAction::ExpelGuild(guild_id) => out.send(UnionExpelRequest {
            guild_id: *guild_id,
        }),
        GuildAction::DeclareWar(declaration) => out.send(declaration.clone()),
        GuildAction::EndWar(war_id) => out.send(GuildWarEndRequest { war_id: *war_id }),
        GuildAction::AskPrize { npc } => out.send(GuildWarRewardRequest {
            npc_unique_id: *npc,
        }),
        GuildAction::FetchPrize { npc, .. } => out.send(GuildWarPrizeRequest {
            npc_unique_id: *npc,
        }),
        GuildAction::Nickname {
            member_id,
            nickname,
        } => out.send(GuildNicknameRequest {
            member_id: *member_id,
            nickname: nickname.clone(),
        }),
        GuildAction::Appoint { member_id, post } => out.send(SiegeAuthorityUpdateRequest {
            char_id: *member_id,
            authority: *post,
        }),
        GuildAction::AskHistory { npc } => out.send(GuildGpHistoryRequest {
            npc_unique_id: *npc,
        }),
        GuildAction::Strengthen { npc, ability } => out.send(GuildMercenaryAbilityRequest {
            npc_unique_id: *npc,
            ability: *ability,
        }),
        GuildAction::HandOver { npc, member_id } => out.send(GuildMasterTransferRequest {
            npc_unique_id: *npc,
            member_id: *member_id,
        }),
        GuildAction::StartElection { npc } => out.send(GuildElectionStartRequest {
            npc_unique_id: *npc,
        }),
        GuildAction::AskCandidates(election_id) => out.send(GuildElectionParticipateRequest {
            election_id: *election_id,
        }),
        GuildAction::Vote {
            npc,
            election_id,
            choice,
        } => out.send(GuildElectionVoteRequest {
            npc_unique_id: *npc,
            election_id: *election_id,
            choice: *choice,
        }),
    };
}

/// 0xB0F1 to 0xB0F4 — the answers to the commands above. Only a refusal is
/// news: what a success changes comes in 0x38F5 and 0x3100
/// `[F OpenVSRO, e404152d5]`.
pub fn on_guild_command_acks(
    mut disbands: MessageReader<GuildDisbandAck>,
    mut leaves: MessageReader<GuildLeaveAck>,
    mut invites: MessageReader<GuildInviteAck>,
    mut kicks: MessageReader<GuildKickAck>,
    mut refusals: MessageWriter<Refusal>,
) {
    for code in disbands.read().filter_map(|ack| ack.error_code) {
        refuse("disband", code, &mut refusals);
    }
    for code in leaves.read().filter_map(|ack| ack.error_code) {
        refuse("leave", code, &mut refusals);
    }
    for code in invites.read().filter_map(|ack| ack.error_code) {
        refuse("invite", code, &mut refusals);
    }
    for code in kicks.read().filter_map(|ack| ack.error_code) {
        refuse("expel", code, &mut refusals);
    }
}

/// 0xB0F8 — nothing came of the question into a guild. One that ran out only
/// closes (`hud::petition`). The original also reads the record of the guild
/// here, though who joins gets it in 0x3101 `[F OpenVSRO, e404152d5]`.
pub fn on_guild_join_ack(
    mut reader: MessageReader<GuildJoinAck>,
    mut roster: ResMut<GuildRoster>,
    mut refusals: MessageWriter<Refusal>,
) {
    for ack in reader.read() {
        if let Some(data) = &ack.data {
            *roster = GuildRoster::of(data.clone());
        }
        let refused = ack.error_code;
        if let Some(code) = refused.filter(|code| *code != GUILD_QUESTION_EXPIRED) {
            refuse("join", code, &mut refusals);
        }
    }
}

/// 0xB0F9, 0xB103 and 0xB104 — the answers to what the master does. That a
/// notice is new comes in 0x38F5, for the master too, and is told there.
pub fn on_guild_master_acks(
    mut notices: MessageReader<GuildNoticeEditAck>,
    mut transfers: MessageReader<GuildMasterTransferAck>,
    mut rights: MessageReader<GuildPermissionUpdateAck>,
    mut refusals: MessageWriter<Refusal>,
    mut news: NewsTeller,
) {
    for code in notices.read().filter_map(|ack| ack.error_code) {
        refuse("change the notice", code, &mut refusals);
    }
    for ack in transfers.read() {
        if ack.is_success() {
            news.tell(News(HANDED_OVER, Vec::new()));
        }
        if let Some(code) = ack.error_code {
            refuse("hand over", code, &mut refusals);
        }
    }
    for code in rights.read().filter_map(|ack| ack.error_code) {
        refuse("set rights", code, &mut refusals);
    }
}

/// 0xB0FA and 0xB258 — the answers to a bought level and to given points. What the
/// guild has after them comes in 0x38F5.
pub fn on_guild_level_acks(
    mut levels: MessageReader<GuildPromoteAck>,
    mut gifts: MessageReader<GuildDonateAck>,
    mut refusals: MessageWriter<Refusal>,
    mut news: NewsTeller,
) {
    for code in levels.read().filter_map(|ack| ack.error_code) {
        refuse("buy the next level", code, &mut refusals);
    }
    for ack in gifts.read() {
        if let Some(points) = ack.donated_gp {
            news.tell(News(GIVEN, vec![points.to_string()]));
        }
        if let Some(code) = ack.error_code {
            refuse("give points", code, &mut refusals);
        }
    }
}

/// 0x30FF and 0x3100 — what stands over the head of a player in sight. The own
/// character's comes from the [`GuildRoster`].
pub fn on_entity_guild(
    mut left: MessageReader<EntityGuildRemove>,
    mut joined: MessageReader<EntityGuild>,
    entities: Res<NetworkEntities>,
    mut commands: Commands,
) {
    for player in left.read() {
        if let Some(entity) = entities.get(player.entity_id) {
            let mut entity = commands.entity(entity);
            entity.try_remove::<(GuildTag, GuildNumber, Crests, GuildAtWar)>();
        }
    }
    for player in joined.read() {
        if let Some(entity) = entities.get(player.entity_id) {
            let tag = GuildTag {
                name: player.name.clone(),
                granted_nick: player.nickname.clone(),
            };
            let crests = Crests {
                guild: worn(player.guild_id, player.crest),
                union: worn(player.union_id, player.union_crest),
            };
            let number = GuildNumber(player.guild_id);
            let mut entity = commands.entity(entity);
            entity.try_insert((tag, number, crests));
            war_mark::set(&mut entity, player.guild_id, player.at_peace);
        }
    }
}

/// The guild record consumer. Registered next to [`crate::plugins::net::party`]
/// because it is wire-state, not a window.
pub struct GuildPlugin;

impl Plugin for GuildPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GuildRoster>()
            .init_resource::<GuildDataBuffer>()
            .init_resource::<CrestPictures>()
            // The next character has another guild or none, and maybe another server.
            .add_systems(OnExit(SceneState::GameWorld), |mut commands: Commands| {
                commands.insert_resource(GuildRoster::default());
                commands.insert_resource(CrestPictures::default());
            })
            .add_systems(
                Update,
                (
                    // chained for the same reason the storage push is
                    // (`hud::storage::mod`): begin/chunk/end land in ONE frame
                    // and an unordered tuple lets `end` decode an empty buffer.
                    // What changes comes after the record it changes.
                    (
                        on_guild_begin,
                        on_guild_chunk,
                        on_guild_end,
                        on_guild_created,
                        on_guild_join_ack,
                        union::on_union_data,
                        war::on_guild_wars,
                        // it names the new master before 0x38F5 changes the members
                        election::on_election_updates,
                        election::on_election_acks,
                        update::on_guild_update,
                        update::on_mercenary_abilities,
                        // The headless harness (`netcheck`) keeps no pictures.
                        crest::on_crest_updates.run_if(resource_exists::<Assets<Image>>),
                    )
                        .chain(),
                    war::count_down,
                    war::on_war_acks,
                    nickname::on_nicknames,
                    nickname::on_nickname_ack,
                    (posts::on_posts, posts::on_post_ack),
                    (guild_by_chat, send_guild_actions).chain(),
                    on_guild_command_acks,
                    on_guild_master_acks,
                    on_guild_level_acks,
                    union::on_union_acks,
                    (on_entity_guild, war_mark::on_state).chain(),
                    war_mark::show.run_if(in_state(SceneState::GameWorld)),
                ),
            )
            .add_message::<GuildAction>()
            .add_chat_command(GUILD_COMMAND)
            // The window's alone otherwise, and this plugin runs without one too.
            .add_message::<Refusal>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::out::sent_by;
    use bytes::Bytes;
    use packets::agent::guild::{GuildUpdate, GUILD_CLASS_MEMBER};
    use packets::agent::guild_crest::CrestUpdate;
    use packets::agent::guild_leadership::{
        GuildElectionRoster, GuildElectionStartAck, GuildElectionUpdate, GuildElectionVoteAck,
        GuildNicknameAck, GuildNicknameUpdate,
    };
    use packets::agent::guild_mercenary::GuildMercenaryAbilityAck;
    use packets::agent::guild_union::{UnionExpelAck, UnionInviteAck, UnionLeaveAck};
    use packets::agent::guild_war::{
        GuildRelationUpdate, GuildWarEndAck, GuildWarInfo, GuildWarPrizeAck, GuildWarRewardAck,
        GuildWarStartAck, SiegeAuthorityUpdate, SiegeAuthorityUpdateAck,
    };

    use crate::plugins::net::entities::NetworkId;

    pub(super) fn member(name: &str, permissions: u32) -> GuildMember {
        GuildMember {
            member_id: 7,
            name: name.to_string(),
            class: GUILD_CLASS_MEMBER,
            level: 40,
            guild_points: 0,
            permissions,
            contribution: 0,
            war_kills: 0,
            war_deaths: 0,
            nickname: String::new(),
            model_id: 1907,
            fortress_position: 0,
            is_offline: false,
        }
    }

    pub(super) fn record(level: u8, members: Vec<GuildMember>) -> GuildData {
        GuildData {
            guild_id: 42,
            name: "Wanderers".into(),
            level,
            guild_points: 0,
            notice: String::new(),
            message: String::new(),
            crest: 0,
            mercenary_attr: 0,
            member_count: members.len() as u8,
            members,
            elections: vec![],
        }
    }

    pub(super) fn app() -> App {
        let mut app = App::new();
        app.add_plugins(GuildPlugin)
            .init_resource::<Time>()
            .init_resource::<Assets<Image>>()
            .init_resource::<NetworkEntities>();
        app.add_message::<GuildDataBegin>()
            .add_message::<GuildDataBody>()
            .add_message::<GuildDataEnd>()
            .add_message::<GuildCreatedData>()
            // the ack consumer's inputs: in the real app these come from the
            // `packets!` registration, which a bare test App does not run
            .add_message::<GuildDisbandAck>()
            .add_message::<GuildLeaveAck>()
            .add_message::<GuildInviteAck>()
            .add_message::<GuildKickAck>()
            .add_message::<GuildJoinAck>()
            .add_message::<GuildNoticeEditAck>()
            .add_message::<GuildMasterTransferAck>()
            .add_message::<GuildPermissionUpdateAck>()
            .add_message::<GuildPromoteAck>()
            .add_message::<GuildDonateAck>()
            .add_message::<GuildUpdate>()
            .add_message::<GuildMercenaryAbilityAck>()
            .add_message::<UnionData>()
            .add_message::<UnionInviteAck>()
            .add_message::<UnionLeaveAck>()
            .add_message::<UnionExpelAck>()
            .add_message::<GuildWarInfo>()
            .add_message::<GuildWarStartAck>()
            .add_message::<GuildWarEndAck>()
            .add_message::<GuildWarPrizeAck>()
            .add_message::<GuildWarRewardAck>()
            .add_message::<GuildNicknameUpdate>()
            .add_message::<GuildNicknameAck>()
            .add_message::<SiegeAuthorityUpdate>()
            .add_message::<SiegeAuthorityUpdateAck>()
            .add_message::<GuildElectionUpdate>()
            .add_message::<GuildElectionStartAck>()
            .add_message::<GuildElectionRoster>()
            .add_message::<GuildElectionVoteAck>()
            .add_message::<CrestUpdate>()
            .add_message::<EntityGuild>()
            .add_message::<EntityGuildRemove>()
            .add_message::<GuildRelationUpdate>();
        app
    }

    #[test]
    fn a_player_in_sight_joins_and_leaves_a_guild() {
        let mut app = app();
        let player = app.world_mut().spawn(NetworkId(7)).id();
        app.world_mut().write_message(EntityGuild {
            entity_id: 7,
            guild_id: 42,
            name: "Wanderers".into(),
            nickname: "Smith".into(),
            crest: 0,
            union_id: 0,
            union_crest: 0,
            fortress_position: 0,
            at_peace: 0,
        });
        app.update();
        let tag = app.world().get::<GuildTag>(player);
        let shown = tag.map(|tag| (tag.name.as_str(), tag.granted_nick.as_str()));
        assert_eq!(shown, Some(("Wanderers", "Smith")));
        let number = |app: &App| app.world().get::<GuildNumber>(player).map(|guild| guild.0);
        assert_eq!(number(&app), Some(42));
        assert!(app.world().entity(player).contains::<GuildAtWar>());

        app.world_mut()
            .write_message(EntityGuildRemove { entity_id: 7 });
        app.update();
        assert_eq!(app.world().get::<GuildTag>(player), None);
        assert_eq!(number(&app), None);
        assert!(!app.world().entity(player).contains::<GuildAtWar>());
    }

    /// The intent-to-opcode mapping, pinned by the encoded bytes rather than by
    /// the type name: invite is the 4-byte id form, expel is the name form, and
    /// what is done at an NPC starts with the NPC's id.
    #[test]
    fn the_commands_encode_as_their_sourced_bodies() {
        let sent =
            |action: GuildAction| sent_by(move |out: NetOut| send_guild_action(&out, &action));
        assert_eq!(
            sent(GuildAction::Found {
                npc: 7,
                name: "Dawn".into(),
            }),
            [(0x70F0, b"\x07\0\0\0\x04\0Dawn".to_vec())]
        );
        assert_eq!(
            sent(GuildAction::Disband { npc: 7 }),
            [(0x70F1, vec![7, 0, 0, 0])]
        );
        assert_eq!(
            sent(GuildAction::Leave { npc: 7 }),
            [(0x70F2, vec![7, 0, 0, 0])]
        );
        assert_eq!(
            sent(GuildAction::Invite(0x2A)),
            [(0x70F3, vec![0x2A, 0x00, 0x00, 0x00])]
        );
        assert_eq!(
            sent(GuildAction::Kick("Grunt".into())),
            [(0x70F4, b"\x05\x00Grunt".to_vec())]
        );
        // 0x70F9 is the one with two named halves, and their order is the
        // whole risk: swapped, every other client in the guild reads the body
        // as the strip.
        assert_eq!(
            sent(GuildAction::EditNotice {
                title: "Raid".into(),
                message: "8pm".into(),
            }),
            [(0x70F9, b"\x04\x00Raid\x03\x008pm".to_vec())]
        );
        assert_eq!(
            sent(GuildAction::Grant([(2, 8)].into())),
            [(0x7104, vec![1, 2, 0, 0, 0, 8, 0, 0, 0])]
        );
        assert_eq!(
            sent(GuildAction::Promote { npc: 7 }),
            [(0x70FA, vec![7, 0, 0, 0])]
        );
        assert_eq!(
            sent(GuildAction::Donate(300)),
            [(0x7258, vec![0x2C, 0x01, 0, 0])]
        );
        assert_eq!(
            sent(GuildAction::HandOver {
                npc: 7,
                member_id: 2
            }),
            [(0x7103, vec![7, 0, 0, 0, 2, 0, 0, 0])]
        );
        assert_eq!(
            sent(GuildAction::Appoint {
                member_id: 2,
                post: 32
            }),
            [(0x70FF, vec![2, 0, 0, 0, 32])]
        );
        assert_eq!(
            sent(GuildAction::StartElection { npc: 7 }),
            [(0x7105, vec![7, 0, 0, 0])]
        );
        assert_eq!(
            sent(GuildAction::AskCandidates(42)),
            [(0x7106, vec![42, 0, 0, 0])]
        );
        assert_eq!(
            sent(GuildAction::Vote {
                npc: 7,
                election_id: 42,
                choice: 3,
            }),
            [(0x7107, vec![7, 0, 0, 0, 42, 0, 0, 0, 3])]
        );
        assert_eq!(
            sent(GuildAction::Strengthen { npc: 7, ability: 4 }),
            [(0x7259, vec![7, 0, 0, 0, 4])]
        );
    }

    /// Without a connection the queue must drain rather than hold an invite
    /// that would fire into a later, unrelated session.
    #[test]
    fn actions_are_dropped_when_there_is_no_connection() {
        let mut app = app();
        app.add_message::<GuildAction>()
            .add_systems(Update, send_guild_actions);
        app.world_mut().write_message(GuildAction::Invite(7));
        app.update();
        app.update();
        // nothing to assert beyond "it did not panic without a connection" —
        // the point is the drain path, which a queued message would survive.
        assert!(app
            .world()
            .resource::<Messages<GuildAction>>()
            .iter_current_update_messages()
            .next()
            .is_none());
    }

    /// The record only exists concatenated: a two-packet split must decode to
    /// the same roster a single packet would. This is the defect
    /// `net-storage-0x3047-0x3049.md:162-165` records for the personal family
    /// — an unordered/unbuffered consumer decodes "0 bytes" instead.
    #[test]
    fn a_guild_record_split_across_two_chunks_decodes_as_one() {
        let wire: Bytes = record(
            2,
            vec![
                member("Master", GuildPermissions::MASTER),
                member("Grunt", GuildPermissions::JOIN | GuildPermissions::STORAGE),
            ],
        )
        .into();
        let (head, tail) = wire.split_at(wire.len() / 2);

        let mut app = app();
        app.world_mut().write_message(GuildDataBegin);
        app.world_mut().write_message(GuildDataBody {
            data: Bytes::copy_from_slice(head),
        });
        app.world_mut().write_message(GuildDataBody {
            data: Bytes::copy_from_slice(tail),
        });
        app.world_mut().write_message(GuildDataEnd);
        app.update();

        let roster = app.world().resource::<GuildRoster>();
        assert_eq!(roster.level(), Some(2));
        assert_eq!(
            roster.permissions_for("Grunt").map(|p| p.can_use_storage()),
            Some(true)
        );
        // the master sentinel is every bit set, not just the named ones
        assert_eq!(
            roster
                .permissions_for("Master")
                .map(|p| p.can_use_storage()),
            Some(true)
        );
        // a name that is not in the roster is not "no permissions", it is
        // "not a member" — the storage gate distinguishes the two
        assert!(roster.permissions_for("Stranger").is_none());
    }

    /// A member without the `Storage` bit reads as refused rather than as an
    /// absent roster — the two produce different messages at the gate.
    #[test]
    fn a_member_without_the_storage_bit_is_refused_not_unknown() {
        let wire: Bytes = record(3, vec![member("Rookie", GuildPermissions::JOIN)]).into();
        let mut app = app();
        app.world_mut().write_message(GuildDataBegin);
        app.world_mut().write_message(GuildDataBody { data: wire });
        app.world_mut().write_message(GuildDataEnd);
        app.update();

        let perms = app
            .world()
            .resource::<GuildRoster>()
            .permissions_for("Rookie")
            .expect("member is in the roster");
        assert!(!perms.can_use_storage());
    }
}
