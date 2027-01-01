//! Client-side party roster: 0x3065's full list plus 0x3864's deltas, folded
//! into one resource.
//!
//! Idea: the whole party wire family is already parsed in
//! `packets::agent::party`, but nothing client-side kept it, so every consumer
//! (the world-map markers, the minimap signs, the party window) would have to
//! fold the full-roster packet and its five delta types itself. This module is
//! the single place that does it, and it keeps the wire shapes verbatim: a
//! member is stored as the wire's own [`PartyMemberCore`], and `hp_mp` stays the
//! raw byte the server sent ([`PartyHpMp`] packs both bars into nibbles).
//! Turning that byte into percentages is the view's job — the roster gauges are
//! a crop, not a stretch, so quantisation belongs where it is drawn, not here.
//!
//! # Records are partial, so the fold MERGES
//!
//! Every party record on the wire begins with a presence bitmask and carries
//! only the fields whose bit is set (see `packets::agent::party`'s module note).
//! A full roster push names everything; a 0x3864 delta typically names one
//! field. So a stored member is the **accumulation** of every record seen for
//! that id, not the last one: overwriting the record with a two-byte hp/mp delta
//! would blank the member's name, level, guild and position. `presence` is
//! OR-ed as it goes, so it always says what we actually know about a member.
//!
//! The leader is now modelled — `PartyData`'s header bit 0 carries
//! `master_join_id`, which the original compares against the local player's own
//! JID. That used to be an UNKNOWN here because the header was nine opaque
//! bytes; the binary resolved it.
//!
//! The second half of the file is the outbound side: the four verbs the player
//! can actually trigger (invite / create / leave / kick) and the two acks that
//! answer them. See the section comment there for why one message covers both
//! invite opcodes.

use bevy::prelude::*;

use packets::agent::ingame::PartyInviteRequest;
use packets::agent::party::{
    PartyCreateResponse, PartyCreationRequest, PartyData, PartyInviteResponse, PartyJoinResponse,
    PartyKickRequest, PartyLeave, PartyMemberCore, PartySetup, PartyUpdate,
};

use crate::core::chat::{Case, ChatAppExt, ChatCommand, ChatCommandUsed};
use crate::net::out::NetOut;
use crate::plugins::hud::system_message::model::{
    format_template, SystemMessageClass, SystemMessageLine, SystemMessageLog,
};
use crate::plugins::net::entities::{
    DisplayName, NetworkEntities, PlayersInSight, NO_SUCH_PLAYER_FALLBACK,
};
use crate::plugins::player::Player;
use crate::plugins::textdata::{ClientUiStrings, Tables};

/// A row of the player's `textuisystem.txt`: its key, and the English for where
/// no textdata is loaded.
pub(crate) type Text = (&'static str, &'static str);

const BROKEN: Text = ("UIIT_MSG_PARTY_BROKEN", "The party is dismissed.");
const JOINED: Text = ("UIIT_MSG_PARTY_JOIN", "[%s] joined the party.");
const DISCONNECTED: Text = ("UIIT_MSG_PARTY_LOGOUT", "[%s] has been disconnected.");
const LEFT: Text = ("UIIT_MSG_PARTY_SECEDE", "[%s] is out of the party.");
const EXPELLED: Text = ("UIIT_MSG_PARTY_BOOTED", "The party has banned [%s].");
const NEW_LEADER: Text = (
    "UIIT_MSG_PARTY_HOST_ROLE_DELEGATED",
    "[%s] leads the party now.",
);
/// The player asked the one of this name in [F OpenVSRO, e404152d5:
/// CInterfaceNetSender::SendPartyInviteRequest].
const ASKED: Text = (
    "UIIT_STT_PARTY_PROPOSAL_PENDING",
    "You asked [%s] to join the party.",
);

/// The party the local player is in. Empty when there is no party.
#[derive(Resource, Default, Debug)]
pub struct PartyRoster {
    /// The server's id for this party. 0 when there is none.
    pub party_number: u32,
    /// The leader's JID, when the server has told us — `PartyData`'s header bit
    /// 0 carries it, and a roster-only push does not.
    pub master_join_id: Option<u32>,
    /// `SRParty.Setup` bitfield (EXP/item sharing, invite permission). Drives
    /// the party window's mode readout and the 4-vs-8 capacity.
    pub setup: PartySetup,
    /// Every member the server listed, in wire order. The local player is one
    /// of them — 0x3065 sends the full party, not "the others".
    pub members: Vec<PartyMemberCore>,
    /// Our own JID, as the join ack (`0xB067`) reports it. `None` until we have
    /// joined a party once this session; the roster then uses it to tell "I
    /// left" from "somebody else left", which `0x3864` type 3 does not say.
    pub own_join_id: Option<u32>,
}

impl PartyRoster {
    /// Whether the local player is in a party at all.
    pub fn is_active(&self) -> bool {
        !self.members.is_empty()
    }

    /// How many members this party can hold — a *derived* property of the
    /// EXP-share bit, not a separate wire field.
    pub fn capacity(&self) -> u8 {
        self.setup.capacity()
    }

    /// Whether `member_id` leads this party. `false` when the leader is
    /// unknown, which is the honest answer: no crown is better than a wrong one.
    pub fn is_leader(&self, member_id: u32) -> bool {
        self.master_join_id == Some(member_id)
    }

    /// Whether *we* lead this party. `false` while either id is unknown, for
    /// the same reason: a wrong crown sends verbs the server will refuse.
    pub fn is_local_master(&self) -> bool {
        self.own_join_id.is_some() && self.master_join_id == self.own_join_id
    }

    /// Learn our own JID from a full roster, by name — the fallback for the
    /// case the join ack cannot cover: `0x3065` is also pushed unrequested, so
    /// logging in on a character that is *already* in a party delivers the
    /// roster and no ack at all. Without this an ack-only client keeps
    /// `own_join_id == None` for the whole session, and both the departure
    /// check and the kick guard below go quiet after a relog.
    ///
    /// A name is unique per server here, so this is an exact match, not a
    /// guess — and it never overwrites an id the ack already gave us.
    fn learn_own_join_id(&mut self, local_name: &str) {
        if self.own_join_id.is_some() || local_name.is_empty() {
            return;
        }
        self.own_join_id = self
            .members
            .iter()
            .find(|m| m.name.as_deref() == Some(local_name))
            .and_then(|m| m.member_id);
    }

    /// Whether a character of this name is in the party.
    pub fn has(&self, name: &str) -> bool {
        let mut members = self.members.iter();
        members.any(|member| member.name.as_deref() == Some(name))
    }

    pub fn member(&self, member_id: u32) -> Option<&PartyMemberCore> {
        self.members.iter().find(|m| m.member_id == Some(member_id))
    }

    fn member_mut(&mut self, member_id: u32) -> Option<&mut PartyMemberCore> {
        self.members
            .iter_mut()
            .find(|m| m.member_id == Some(member_id))
    }

    /// Clear everything — the party is gone. `own_join_id` survives: it names
    /// the player in this world session, not in this party.
    fn dismiss(&mut self) {
        self.members.clear();
        self.setup = PartySetup::default();
        self.master_join_id = None;
        self.party_number = 0;
    }

    /// 0x3065 — the authoritative push. Each of its two halves is independently
    /// present: the header bit 0 names the party's attributes, bit 1 names the
    /// roster. A roster-only push must not be read as "sharing was turned off",
    /// and an info-only push must not empty the party.
    pub fn apply_data(&mut self, data: &PartyData) {
        self.party_number = data.party_number;
        if data.has_party_info() {
            self.setup = data.setup();
            self.master_join_id = data.master_join_id;
        }
        if data.has_roster() {
            self.members = data.members.clone();
        }
    }

    /// 0x3864 — delta. An unrecognised update type is a no-op by design: the
    /// packet model decodes it to "no payload" instead of failing, and the
    /// roster must not invent state for it.
    pub fn apply_update(&mut self, update: &PartyUpdate) {
        match update.update_type {
            // 1 — party dismissed.
            1 => self.dismiss(),
            // 2 — member joined. A re-join of a known id merges onto the record
            // we already have rather than replacing it, for the same reason
            // type 6 does: the record is only as complete as its mask.
            2 => {
                if let Some(joined) = update.joined.as_ref() {
                    self.upsert(joined);
                }
            }
            // 3 — member left or was kicked. When the id is *ours*, the party
            // is over for us: the server sends the same type 3 either way, so
            // dropping ourselves from the roster would leave `is_active()`
            // true, and `send_party_actions` reads exactly that to choose
            // `0x7060` create over `0x7062` invite. The next invitation would
            // go out as the wrong packet.
            3 => {
                if let Some(member_id) = update.member_id {
                    if self.own_join_id == Some(member_id) {
                        self.dismiss();
                    } else {
                        self.members.retain(|m| m.member_id != Some(member_id));
                    }
                }
            }
            // 6 — some member fields changed. The id is in the envelope, not in
            // the record (whose own 0x10 bit is usually clear here).
            6 => {
                if let (Some(member_id), Some(delta)) =
                    (update.member_id, update.member_update.as_ref())
                {
                    if let Some(member) = self.member_mut(member_id) {
                        merge_member(member, delta);
                    }
                }
            }
            // 9 — the leader went, and another member leads.
            9 => self.master_join_id = update.leader_id,
            _ => {}
        }
    }

    /// What the player reads of `update`, before it is applied, and whose name
    /// stands in it [F OpenVSRO, e404152d5: CNetProcessIn::OnPartyUpdate].
    fn news<'a>(&'a self, update: &'a PartyUpdate) -> Option<(Text, &'a str)> {
        let name = |id: Option<u32>| self.member(id?)?.name.as_deref();
        let gone = name(update.member_id);
        Some(match (update.update_type, update.removal_code) {
            (1, _) => (BROKEN, ""),
            (2, _) => (JOINED, update.joined.as_ref()?.name.as_deref()?),
            (3, Some(1)) => (DISCONNECTED, gone?),
            (3, Some(2)) => (LEFT, gone?),
            (3, Some(4)) => (EXPELLED, gone?),
            (9, _) => (NEW_LEADER, name(update.leader_id)?),
            _ => return None,
        })
    }

    /// Merge a record onto the member it names, or append it as a new one.
    fn upsert(&mut self, record: &PartyMemberCore) {
        match record.member_id.and_then(|id| self.member_mut(id)) {
            Some(slot) => merge_member(slot, record),
            None => self.members.push(record.clone()),
        }
    }
}

/// Fold one presence-masked record onto a stored member.
///
/// Only fields the record's mask actually named are copied — a `None` here
/// means "this record did not mention it", never "it became empty". The
/// position is the one group that moves together, because one mask bit gates
/// the region, the coordinates and the trailing word, and the region's high bit
/// decides which of the two coordinate flavours arrived.
fn merge_member(member: &mut PartyMemberCore, delta: &PartyMemberCore) {
    member.presence |= delta.presence;
    if delta.member_id.is_some() {
        member.member_id = delta.member_id;
    }
    if delta.name.is_some() {
        member.name = delta.name.clone();
        member.model_id = delta.model_id;
    }
    if delta.level.is_some() {
        member.level = delta.level;
    }
    if delta.hp_mp.is_some() {
        member.hp_mp = delta.hp_mp;
    }
    if delta.region.is_some() {
        member.region = delta.region;
        member.position_dungeon = delta.position_dungeon.clone();
        member.position_world = delta.position_world.clone();
        member.position_tail = delta.position_tail;
    }
    if delta.guild_name.is_some() {
        member.guild_name = delta.guild_name.clone();
    }
    if delta.flag.is_some() {
        member.flag = delta.flag;
    }
    if delta.mastery_primary.is_some() {
        member.mastery_primary = delta.mastery_primary;
        member.mastery_secondary = delta.mastery_secondary;
    }
}

pub fn on_party_data(
    mut reader: MessageReader<PartyData>,
    mut roster: ResMut<PartyRoster>,
    // A query, not a resource: the headless harness has no player entity, and
    // an empty query is simply empty — a missing resource would panic the
    // schedule instead.
    local: Query<&DisplayName, With<Player>>,
) {
    for data in reader.read() {
        roster.apply_data(data);
        if let Ok(name) = local.single() {
            roster.learn_own_join_id(&name.0);
        }
    }
}

pub fn on_party_update(
    mut reader: MessageReader<PartyUpdate>,
    mut roster: ResMut<PartyRoster>,
    mut log: Option<ResMut<SystemMessageLog>>,
    tables: Option<Res<Tables>>,
) {
    let strings = tables.as_deref().map(|t| &t.ui_strings);
    for update in reader.read() {
        if let Some((text, name)) = roster.news(update) {
            report_of(&mut log, strings, text, &[name]);
        }
        roster.apply_update(update);
    }
}

// --------------------------------------------------------------------------
// Outbound: the four party verbs
// --------------------------------------------------------------------------
//
// Idea: everything above folds what the server pushes; nothing sent one. The
// original has *two* different "invite" opcodes and picking between them is the
// only decision this half makes: `0x7060` forms a party around the target and
// raises petition type 2 (`PartyCreation`) on them, `0x7062` adds the target to
// a party that already exists and raises type 3 (`PartyInvitation`)
// (`docs/re/systems/gameinvite-0x3080-assembly.md` §3 opcode table,
// `docs/re/notes/party-guild.md:40-41`). One message type therefore carries the
// player's intent ("ask this person into my party") and the sender resolves it
// against the roster, so no caller has to know the split.

/// A party verb the local player triggered. Written by the UI (the target
/// menu today, the party window next), consumed by [`send_party_actions`].
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartyAction {
    /// Ask the player with this **spawn id** into the party. Becomes 0x7060 or
    /// 0x7062 depending on whether we are already in one.
    Invite(u32),
    /// Leave the party — 0x7061, empty body.
    Leave,
    /// Expel the member with this **join id** — 0x7063.
    Kick(u32),
}

/// The `SRParty.Setup` flags a freshly created party is opened with.
///
/// Deliberately the empty set rather than a guessed sharing policy. The
/// original picks these in `ifsetpartymode.txt` (two radio groups plus the
/// "can invite without master status" checkbox,
/// `docs/re/ui/hud-party-window.md` §3g/§3h) *before* the create request goes
/// out, and that dialog does not exist here yet (#32). Sending flags the player
/// never chose would invent a policy — and a visible one, since `EXP_SHARED`
/// alone changes the party's capacity from 4 to 8. This resource is the seam
/// the dialog writes to when it lands.
#[derive(Resource, Debug, Default, Clone, Copy)]
pub struct PartyCreateSetup(pub PartySetup);

/// The party's chat commands, verbatim from textuisystem: L666 `_PARTY_INVITE`
/// and L683 `_PARTY_INVITE2` ask a player in sight, L667 `_PARTY_EXPEL` names a
/// member, L671 `_PARTY_EXIT` takes nothing.
pub(crate) const PARTY_COMMAND: ChatCommand = ChatCommand {
    words: &[
        "/InviteToParty",
        "/party",
        "/BanishFromParty",
        "/LeaveTheParty",
    ],
    case: Case::Exact,
};

/// What the player reads when no member has the name. Our wording, as
/// [`NO_SUCH_PLAYER_FALLBACK`].
const NO_SUCH_MEMBER_FALLBACK: &str = "No party member by that name.";

/// The party verbs typed in the chat. A name that resolves to nobody is told,
/// not sent as id 0; a missing one is nothing to send.
pub(crate) fn party_by_chat(
    mut used: MessageReader<ChatCommandUsed>,
    players: PlayersInSight,
    roster: Res<PartyRoster>,
    mut log: Option<ResMut<SystemMessageLog>>,
    mut actions: MessageWriter<PartyAction>,
) {
    for used in used.read().filter(|used| PARTY_COMMAND.owns(used)) {
        let name = used.rest();
        let action = if used.is("/LeaveTheParty") {
            Some(PartyAction::Leave)
        } else if name.is_empty() {
            continue;
        } else if used.is("/BanishFromParty") {
            // Both halves are presence-masked, so a member the server has not
            // named — or not given an id — cannot be kicked by name.
            let member = roster
                .members
                .iter()
                .find(|member| member.name.as_deref() == Some(name.as_str()));
            member
                .and_then(|member| member.member_id)
                .map(PartyAction::Kick)
        } else {
            players.named(&name).map(|(_, id)| PartyAction::Invite(id))
        };
        let nobody = if used.is("/BanishFromParty") {
            NO_SUCH_MEMBER_FALLBACK
        } else {
            NO_SUCH_PLAYER_FALLBACK
        };
        match (action, log.as_mut()) {
            (Some(action), _) => {
                actions.write(action);
            }
            (None, Some(log)) => log.tell(nobody),
            // Without a HUD there is nobody to tell (see `report_ack`).
            (None, None) => {}
        }
    }
}

/// Turn [`PartyAction`]s into wire packets.
pub fn send_party_actions(
    mut reader: MessageReader<PartyAction>,
    roster: Res<PartyRoster>,
    setup: Res<PartyCreateSetup>,
    out: NetOut,
    (entities, names): (Res<NetworkEntities>, Query<&DisplayName>),
    mut log: Option<ResMut<SystemMessageLog>>,
    tables: Option<Res<Tables>>,
) {
    let strings = tables.as_deref().map(|t| &t.ui_strings);
    let in_party = roster.is_active();
    for action in reader.read() {
        // The original gates its own kick button on "am I the master", read
        // from the flag its 0x3065 handler sets when the wire's master JID
        // equals ours — so a non-master never puts 0x7063 on the wire at all.
        // We refuse the same way, and only log: what the original shows on
        // refusal is unknown, and inventing a dialog would be worse than
        // silence.
        if let PartyAction::Kick(member_id) = action {
            if !roster.is_local_master() {
                warn!(
                    "party: refusing to kick {member_id} — not the master (master={:?}, us={:?})",
                    roster.master_join_id, roster.own_join_id
                );
                continue;
            }
        }
        if let PartyAction::Invite(unique_id) = action {
            let player = entities.get(*unique_id);
            if let Some(name) = player.and_then(|player| names.get(player).ok()) {
                report_of(&mut log, strings, ASKED, &[name.0.as_str()]);
            }
        }
        info!("party: sending {action:?} (in_party={in_party})");
        send_party_action(&out, *action, in_party, setup.0);
    }
}

/// The verb-to-opcode rule, split out so the 0x7060/0x7062 fork is testable
/// on its own — it is the only decision on this path.
fn send_party_action(out: &NetOut, action: PartyAction, in_party: bool, setup: PartySetup) {
    match action {
        // Already in a party -> 0x7062 adds to it; otherwise 0x7060 forms one
        // around the target (and `setup` is only read on that branch).
        PartyAction::Invite(unique_id) if in_party => out.send(PartyInviteRequest { unique_id }),
        PartyAction::Invite(unique_id) => out.send(PartyCreationRequest {
            unique_id,
            setup: setup.0,
        }),
        PartyAction::Leave => out.send(PartyLeave),
        PartyAction::Kick(join_id) => out.send(PartyKickRequest { join_id }),
    };
}

/// The code → text-key table the original client itself uses.
///
/// IDEA. The original does not hold these sentences; it holds **keys** and
/// looks them up in the player's own `textuisystem.txt` at display time. So do
/// we: the player then reads the game's own wording in the game's own
/// language, and we ship no copy of their data.
///
/// The table is transcribed from the two jump tables in the party arm of the
/// client's message dispatcher — a **short** space (2..5) handled by one table
/// and a **long** space (11271..11305) by another, with 11270 compared
/// separately. That split is why the most frequent captured error, code 4, is
/// not a party error at all but the generic `UIIT_STT_ERR_COMMON_TOO_FAR`
/// ("The object is too far."): it lives in the short space.
///
/// Codes the original routes to its empty branch return `None` here and must
/// print **nothing** — showing a line where the original is silent is as wrong
/// as showing the wrong line. Codes 0 and 1 fall through the same way.
pub fn party_error_key(code: u16) -> Option<&'static str> {
    Some(match code {
        // short space, one table
        2 => "UIIT_MSG_PARTYERR_UNKNOWN_ERROR",
        3 => "UIIT_MSG_PARTYERR_INVALID_TARGET",
        4 => "UIIT_STT_ERR_COMMON_TOO_FAR",
        5 => "UIIT_MSG_PARTYERR_UNKNOWN_OPERATION",
        // compared on its own, ahead of the long table
        11270 => "UIIT_MSG_PARTYMATCH_ERROR_BUSY",
        // long space, second table
        11271 => "UIIT_MSG_PARTYERR_OUT_OF_LEVEL",
        11272 => "UIIT_MSG_PARTYERR_ALREADY_FULL",
        11274 => "UIIT_MSG_PARTYERR_TOO_LOW_CREATOR_LEVEL",
        11276 => "UIIT_MSG_PARTYERR_CREATE_PARTY_REFUSED",
        11277 | 11292 => "UIIT_MSG_PARTYERR_CANT_FIND_PARTY",
        11278 => "UIIT_MSG_PARTYERR_CANT_FIND_CREATER",
        11279 => "UIIT_MSG_PARTYERR_INVALID_USER",
        11280 => "UIIT_MSG_PARTYERR_TIMEOUT",
        11281 => "UIIT_MSG_PARTYERR_CREATER_LEFT_PARTY",
        11282 => "UIIT_MSG_PARTYERR_EXISTING_MEMBER",
        11283 => "UIIT_MSG_PARTYERR_MEMBER_FULL_EXP_SHARED_PARTY",
        11284 => "UIIT_MSG_PARTYERR_MEMBER_FULL_NONEEXP_SHARED_PARTY",
        11287 => "UIIT_MSG_PARTYERR_JOIN_PARTY_REFUSED",
        11288 => "UIIT_MSG_PARTYERR_MEMBER_OF_ANOTHER_PARTY",
        11291 => "UIIT_MSG_PARTYMATCH_RECORD_ERROR_AGAIN",
        11293 => "UIIT_MSG_PARTYMATCH_RECORD_ERROR_PARTYLEADER",
        11294 => "UIIT_MSG_PARTYMATCH_JOIN_ERROR_LEVEL",
        11295 | 11300 => "UIIT_MSG_PARTYMATCH_JOIN_ERROR_DUPLE",
        11299 => "UIIT_MSG_PARTY_USER_MISSMATCH",
        11301 => "UIIT_MSG_PARTYMATCH_RECORD_ERROR_INVITE",
        11302 => "UIIT_MSG_JOBITEM_WEAR_ERR_PARTYMATCH",
        11304 => "UIIT_MGS_ARENA_ERR_CANT_PARTY_WITH_OPPONENT_IN_BATTLE_ARENA",
        11305 => "UIIT_MGS_ARENA_ERR_FREGIST_PARTY_IN_BATTLE_ARENA",
        // 0, 1, 11273, 11275, 11285, 11286, 11289, 11290, 11296..11298, 11303
        // and anything outside both spaces: the original's empty branch.
        _ => return None,
    })
}

/// Our wording, used only where the player's own data has none. Four of the
/// `PARTYERR` cells ship untranslated in the corpus (their text is `*`), and a
/// star is not a message — so these four get a sentence of ours, which ADR-0009
/// allows as long as the deviation is stated. Every other key resolves from the
/// player's `textuisystem.txt`.
fn party_error_fallback(key: &str) -> &'static str {
    match key {
        "UIIT_MSG_PARTYERR_EXISTING_MEMBER" => "That player is already in the party.",
        "UIIT_MSG_PARTYERR_IM_BUSY" => "You are busy.",
        "UIIT_MSG_PARTYERR_NOT_ENOUGH_MEMBER_NUM" => "The party does not have enough members.",
        "UIIT_MSG_PARTYERR_IM_NOT_PARTY_MEMBER" => "You are not in that party.",
        _ => "",
    }
}

/// One line of feedback for an ack, or `None` when it succeeded.
///
/// `0xB060` and `0xB062` share this shape: `result == 1` is success (0xB062
/// carries nothing at all on success, so silence is correct — the party itself
/// arrives as the separate 0x3065/0x3864 push), `result == 2` carries the code.
fn ack_feedback(
    verb: &str,
    result: u8,
    error_code: Option<u16>,
    strings: Option<&ClientUiStrings>,
) -> Option<String> {
    if result == 1 {
        return None;
    }
    let Some(key) = error_code.and_then(party_error_key) else {
        // The original routes these to its empty branch and says nothing. We
        // stay as quiet *to the player* and keep the code in the log, so a
        // silent server answer is still findable from our side.
        warn!(
            "party: {verb} failed with a code the original does not report (code {}, result {result})",
            error_code
                .map(|c| c.to_string())
                .unwrap_or_else(|| "none".to_string())
        );
        return None;
    };
    Some(resolve_error_text(key, strings))
}

/// A key against the player's own `textuisystem.txt`, with our sentence only
/// where their corpus has none. `*` is what an untranslated cell holds, and a
/// star is not a message.
pub(crate) fn resolve_error_text(key: &str, strings: Option<&ClientUiStrings>) -> String {
    let from_data = strings.map(|s| s.get_or(key, "")).unwrap_or("").trim();
    if !from_data.is_empty() && from_data != "*" {
        return from_data.to_string();
    }
    match party_error_fallback(key) {
        "" => key.to_string(),
        text => text.to_string(),
    }
}

/// Tell `text` as a system message of the party's class, when there is a log for
/// it.
///
/// `SystemMessageLog` is a **HUD** resource and this is the **net** layer. The
/// headless netcheck harness builds the networking core with no HUD at all, and
/// Bevy 0.19 does not skip a system whose `ResMut` is missing — it fails
/// parameter validation and panics the schedule, which killed the harness
/// outright. So the dependency is optional by construction: without a HUD the
/// text still reaches the log, it just has no window to print in.
fn report(log: &mut Option<ResMut<SystemMessageLog>>, text: String) {
    match log {
        Some(log) => log.push(SystemMessageLine {
            class: Some(SystemMessageClass::Party),
            text,
        }),
        None => info!("party (headless): {text}"),
    }
}

/// The same for a text with names in it, in the order its `%s` stand.
pub(crate) fn report_of(
    log: &mut Option<ResMut<SystemMessageLog>>,
    strings: Option<&ClientUiStrings>,
    (key, english): Text,
    names: &[&str],
) {
    let template = strings.map_or(english, |strings| strings.get_or(key, english));
    report(log, format_template(template, names));
}

/// 0xB060 — ack for our own 0x7060. Success also carries a `u32` whose meaning
/// is [U] (`docs/re/net/inbound/party.md:538`), so it is logged, not modelled.
pub fn on_party_create_response(
    mut reader: MessageReader<PartyCreateResponse>,
    mut log: Option<ResMut<SystemMessageLog>>,
    // The wording lives in the player's own textdata, which is a HUD-side
    // resource — optional here for the same reason the message log is.
    tables: Option<Res<Tables>>,
) {
    let strings = tables.as_deref().map(|t| &t.ui_strings);
    for msg in reader.read() {
        info!(
            "party: 0xB060 create ack result={} value={:?} error={:?}",
            msg.result, msg.leader_join_id, msg.error_code
        );
        if let Some(text) = ack_feedback("creation", msg.result, msg.error_code, strings.as_deref())
        {
            report(&mut log, text);
        }
    }
}

/// 0xB067 — ack for our own 0x3080 "accept". Success carries our own JID, and
/// that is the whole point of reading it: every later `0x3864` delta names
/// members by JID, so without this the roster cannot tell our own departure
/// from somebody else's.
pub fn on_party_join_response(
    mut reader: MessageReader<PartyJoinResponse>,
    mut roster: ResMut<PartyRoster>,
    mut log: Option<ResMut<SystemMessageLog>>,
    tables: Option<Res<Tables>>,
) {
    let strings = tables.as_deref().map(|t| &t.ui_strings);
    for msg in reader.read() {
        info!(
            "party: 0xB067 join ack result={} own_join_id={:?} error={:?}",
            msg.result, msg.own_join_id, msg.error_code
        );
        if let Some(own) = msg.own_join_id {
            roster.own_join_id = Some(own);
        }
        if let Some(text) = ack_feedback("joining", msg.result, msg.error_code, strings.as_deref())
        {
            report(&mut log, text);
        }
    }
}

/// 0xB062 — ack for our own 0x7062.
pub fn on_party_invite_response(
    mut reader: MessageReader<PartyInviteResponse>,
    mut log: Option<ResMut<SystemMessageLog>>,
    tables: Option<Res<Tables>>,
) {
    let strings = tables.as_deref().map(|t| &t.ui_strings);
    for msg in reader.read() {
        info!(
            "party: 0xB062 invite ack result={} error={:?}",
            msg.result, msg.error_code
        );
        if let Some(text) =
            ack_feedback("invitation", msg.result, msg.error_code, strings.as_deref())
        {
            report(&mut log, text);
        }
    }
}

/// Owns [`PartyRoster`]; part of the networking core so the roster exists
/// wherever party packets can arrive.
pub struct PartyPlugin;

impl Plugin for PartyPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PartyRoster>()
            .init_resource::<PartyCreateSetup>()
            .add_message::<PartyAction>()
            .add_chat_command(PARTY_COMMAND)
            .add_systems(
                Update,
                (
                    on_party_data,
                    on_party_update,
                    on_party_create_response,
                    on_party_join_response,
                    on_party_invite_response,
                    party_by_chat,
                    send_party_actions,
                )
                    .chain(),
            );
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::net::out::sent_by;
    use packets::agent::party::{PartyHpMp, PartyMemberMask, PartyPositionWorld};

    /// A member record with every field present — what a full roster push sends.
    pub(crate) fn core(member_id: u32, name: &str, region: u16) -> PartyMemberCore {
        PartyMemberCore {
            presence: PartyMemberMask::ALL,
            member_id: Some(member_id),
            name: Some(name.to_string()),
            model_id: Some(1907),
            level: Some(20),
            // 0x5B = HP nibble 11 -> 100 %, MP nibble 5 -> 50 %.
            hp_mp: Some(0x5B),
            region: Some(region),
            position_dungeon: None,
            position_world: Some(PartyPositionWorld {
                x: 100,
                y: 0,
                z: 200,
            }),
            position_tail: Some(0),
            guild_name: Some(String::new()),
            flag: Some(0),
            mastery_primary: Some(0),
            mastery_secondary: Some(0),
        }
    }

    /// A record naming exactly one field, the shape a 0x3864 delta really has.
    fn delta(mask: u8, apply: impl FnOnce(&mut PartyMemberCore)) -> PartyMemberCore {
        let mut record = PartyMemberCore {
            presence: mask,
            ..Default::default()
        };
        apply(&mut record);
        record
    }

    /// An 0x3864 of this type that says no more.
    fn update(update_type: u8) -> PartyUpdate {
        PartyUpdate {
            update_type,
            dismiss_reason: None,
            joined: None,
            member_id: None,
            removal_code: None,
            member_update: None,
            leader_id: None,
        }
    }

    pub(crate) fn party_data(members: Vec<PartyMemberCore>) -> PartyData {
        PartyData {
            presence: 0x03,
            party_number: 1,
            master_join_id: members.first().and_then(|m| m.member_id),
            setup: Some(PartySetup::EXP_SHARED),
            member_count: Some(members.len() as u8),
            members,
        }
    }

    #[test]
    fn full_roster_replaces_state() {
        let mut roster = PartyRoster::default();
        roster.apply_data(&party_data(vec![
            core(1, "Alice", 25000),
            core(2, "Bob", 25000),
        ]));
        assert_eq!(roster.members.len(), 2);
        assert!(roster.setup.is_exp_shared());
        assert_eq!(roster.capacity(), 8);
        // The first member is the leader in this fixture, and the crown follows
        // the wire field rather than wire order.
        assert!(roster.is_leader(1));
        assert!(!roster.is_leader(2));
        // A second 0x3065 carrying the roster bit is authoritative, not additive.
        roster.apply_data(&party_data(vec![core(3, "Carol", 25000)]));
        assert_eq!(roster.members.len(), 1);
        assert_eq!(roster.members[0].member_id, Some(3));
    }

    /// A push that carries only the party's attributes must not empty the
    /// party, and one that carries only the roster must not reset the sharing
    /// flags. Under the old fixed 9-byte header both halves were always assumed
    /// present.
    #[test]
    fn each_half_of_the_roster_push_is_independent() {
        let mut roster = PartyRoster::default();
        roster.apply_data(&party_data(vec![core(1, "Alice", 25000)]));

        // roster only — sharing and leader survive
        roster.apply_data(&PartyData {
            presence: 0x02,
            party_number: 1,
            master_join_id: None,
            setup: None,
            member_count: Some(2),
            members: vec![core(1, "Alice", 25000), core(2, "Bob", 25000)],
        });
        assert!(roster.setup.is_exp_shared());
        assert_eq!(roster.master_join_id, Some(1));
        assert_eq!(roster.members.len(), 2);

        // info only — the members survive
        roster.apply_data(&PartyData {
            presence: 0x01,
            party_number: 1,
            master_join_id: Some(2),
            setup: Some(PartySetup::ITEM_SHARED),
            member_count: None,
            members: Vec::new(),
        });
        assert_eq!(roster.members.len(), 2);
        assert!(roster.is_leader(2));
        assert_eq!(roster.capacity(), 4, "EXP sharing was switched off");
    }

    /// The hole the join ack cannot close: `0x3065` is pushed unrequested, so
    /// logging in on a character that is already in a party brings the roster
    /// and no ack at all. The name match is exact — names are unique per
    /// server — and it must never overwrite what an ack already told us.
    #[test]
    fn our_own_jid_is_learned_from_the_roster_when_no_ack_arrives() {
        let mut roster = PartyRoster::default();
        roster.apply_data(&party_data(vec![
            core(4, "Me", 25000),
            core(2, "Bob", 25000),
        ]));
        assert_eq!(roster.own_join_id, None, "no ack, no id yet");

        roster.learn_own_join_id("Me");
        assert_eq!(roster.own_join_id, Some(4));

        // An ack-given id wins over any later roster push.
        let mut roster = PartyRoster::default();
        roster.own_join_id = Some(7);
        roster.apply_data(&party_data(vec![core(4, "Me", 25000)]));
        roster.learn_own_join_id("Me");
        assert_eq!(roster.own_join_id, Some(7), "the ack is the better source");

        // A name that is not in the roster leaves us without an id rather than
        // guessing the first member.
        let mut roster = PartyRoster::default();
        roster.apply_data(&party_data(vec![core(4, "Me", 25000)]));
        roster.learn_own_join_id("Somebody else");
        assert_eq!(roster.own_join_id, None);
    }

    /// Being master is the conjunction of two known ids. Either one missing
    /// means `false`, because a wrong crown puts verbs on the wire that the
    /// server refuses.
    #[test]
    fn mastership_needs_both_ids_to_be_known() {
        let mut roster = PartyRoster::default();
        assert!(!roster.is_local_master(), "nothing known");

        roster.own_join_id = Some(4);
        assert!(!roster.is_local_master(), "no master known");

        roster.master_join_id = Some(2);
        assert!(!roster.is_local_master(), "the master is somebody else");

        roster.master_join_id = Some(4);
        assert!(roster.is_local_master());
    }

    /// The defect this slice is about: the server sends the *same* type 3 for
    /// "you left" as for "somebody else left". Without knowing our own JID the
    /// roster kept itself alive, `is_active()` stayed true, and the next
    /// invitation would have gone out as `0x7062` instead of `0x7060`.
    #[test]
    fn leaving_the_party_myself_clears_the_roster() {
        let mut roster = PartyRoster::default();
        roster.own_join_id = Some(4);
        roster.apply_data(&party_data(vec![
            core(4, "Me", 25000),
            core(2, "Bob", 25000),
        ]));
        assert!(roster.is_active());

        // Somebody else leaving only prunes that member.
        roster.apply_update(&PartyUpdate {
            removal_code: Some(0x02),
            member_id: Some(2),
            ..update(3)
        });
        assert!(roster.is_active(), "the party outlives another member");
        assert_eq!(roster.members.len(), 1);

        // Our own id in the same update type ends the party.
        roster.apply_update(&PartyUpdate {
            removal_code: Some(0x02),
            member_id: Some(4),
            ..update(3)
        });
        assert!(
            !roster.is_active(),
            "we left — there is no party left to be in"
        );
        assert_eq!(roster.party_number, 0);
        assert_eq!(roster.master_join_id, None);
        assert_eq!(
            roster.own_join_id,
            Some(4),
            "our JID belongs to the session, not to the party"
        );
    }

    /// Counter-test: with no JID known, type 3 for any id must stay the old,
    /// cautious behaviour — prune the member, keep the party.
    #[test]
    fn without_our_own_jid_a_departure_only_prunes() {
        let mut roster = PartyRoster::default();
        roster.apply_data(&party_data(vec![
            core(4, "Me", 25000),
            core(2, "Bob", 25000),
        ]));
        roster.apply_update(&PartyUpdate {
            removal_code: Some(0x02),
            member_id: Some(4),
            ..update(3)
        });
        assert!(roster.is_active());
        assert_eq!(roster.members.len(), 1);
    }

    #[test]
    fn hp_mp_stays_the_raw_wire_byte() {
        let mut roster = PartyRoster::default();
        roster.apply_data(&party_data(vec![core(1, "Alice", 25000)]));
        assert_eq!(roster.members[0].hp_mp, Some(0x5B));
        assert_eq!(roster.members[0].hp_mp().unwrap().hp_percent(), 100);
        assert_eq!(roster.members[0].hp_mp().unwrap().mp_percent(), 50);
        assert_eq!(Some(PartyHpMp(0x5B)), roster.members[0].hp_mp());
    }

    #[test]
    fn deltas_join_leave_dismiss_and_update() {
        let mut roster = PartyRoster::default();
        roster.apply_data(&party_data(vec![core(1, "Alice", 25000)]));

        // type 2 — joined.
        roster.apply_update(&PartyUpdate {
            joined: Some(core(2, "Bob", 25000)),
            ..update(2)
        });
        assert_eq!(roster.members.len(), 2);

        // type 6 — a level-only delta.
        roster.apply_update(&PartyUpdate {
            member_id: Some(2),
            member_update: Some(delta(PartyMemberMask::LEVEL, |r| r.level = Some(42))),
            ..update(6)
        });
        assert_eq!(roster.member(2).unwrap().level, Some(42));

        // type 3 — left/kicked.
        roster.apply_update(&PartyUpdate {
            removal_code: Some(0x02),
            member_id: Some(2),
            ..update(3)
        });
        assert!(roster.member(2).is_none());

        // An unknown update type must not touch the roster.
        roster.apply_update(&update(7));
        assert_eq!(roster.members.len(), 1);

        // type 1 — dismissed.
        roster.apply_update(&PartyUpdate {
            dismiss_reason: Some(11),
            ..update(1)
        });
        assert!(roster.members.is_empty());
        assert!(!roster.is_active());
        assert_eq!(roster.master_join_id, None);
    }

    /// The leader goes, and the server names the next one. Without that nobody
    /// has the crown, and the new leader expels nobody.
    #[test]
    fn the_next_leader_is_known() {
        let mut roster = PartyRoster {
            own_join_id: Some(2),
            ..Default::default()
        };
        let members = [(1, "Alice"), (2, "Bob"), (3, "Carol")];
        let members = members.map(|(id, name)| core(id, name, 25000));
        roster.apply_data(&party_data(members.to_vec()));
        assert!(!roster.is_local_master());

        roster.apply_update(&PartyUpdate {
            member_id: Some(1),
            removal_code: Some(2),
            ..update(3)
        });
        roster.apply_update(&PartyUpdate {
            leader_id: Some(2),
            ..update(9)
        });
        assert!(roster.is_local_master());
        assert!(roster.is_leader(2));
    }

    /// Who comes, who goes and who leads is told by name, and who goes while the
    /// roster still has it. Other changes of a member are no news.
    #[test]
    fn the_player_reads_who_comes_and_goes() {
        let mut app = App::new();
        let mut roster = PartyRoster::default();
        roster.apply_data(&party_data(vec![core(1, "Alice", 0), core(2, "Bob", 0)]));
        app.insert_resource(roster)
            .init_resource::<SystemMessageLog>()
            .add_message::<PartyUpdate>()
            .add_systems(Update, on_party_update);
        for update in [
            PartyUpdate {
                joined: Some(core(3, "Carol", 0)),
                ..update(2)
            },
            PartyUpdate {
                member_id: Some(2),
                member_update: Some(delta(PartyMemberMask::LEVEL, |r| r.level = Some(42))),
                ..update(6)
            },
            PartyUpdate {
                member_id: Some(1),
                removal_code: Some(1),
                ..update(3)
            },
            PartyUpdate {
                leader_id: Some(2),
                ..update(9)
            },
        ] {
            app.world_mut().write_message(update);
        }
        app.update();

        let log = app.world().resource::<SystemMessageLog>();
        let named = log.iter().map(|line| line.text.split(' ').next().unwrap());
        assert_eq!(named.collect::<Vec<_>>(), ["[Carol]", "[Alice]", "[Bob]"]);
    }

    /// The regression the presence-mask rewrite exists to prevent: a delta names
    /// one field, so folding it must not blank the rest of the member. Replacing
    /// the stored record — which is what the old code did for type 2, and what
    /// the obvious implementation of type 6 would do — would drop the name, the
    /// guild and the position on every hp/mp tick.
    #[test]
    fn a_partial_delta_merges_instead_of_replacing() {
        let mut roster = PartyRoster::default();
        roster.apply_data(&party_data(vec![core(1, "Alice", 25000)]));

        roster.apply_update(&PartyUpdate {
            member_id: Some(1),
            member_update: Some(delta(PartyMemberMask::HP_MP, |r| r.hp_mp = Some(0x12))),
            ..update(6)
        });

        let member = roster.member(1).unwrap();
        assert_eq!(member.hp_mp, Some(0x12), "the delta applied");
        assert_eq!(member.name.as_deref(), Some("Alice"), "the name survived");
        assert_eq!(member.level, Some(20), "the level survived");
        assert!(member.position_world.is_some(), "the position survived");
        assert_eq!(member.model_id, Some(1907), "the model survived");
    }

    /// The position group moves together: one mask bit gates the region, the
    /// coordinates and the trailing word, and a member who walked into a dungeon
    /// must not keep a stale overworld position beside the new dungeon one.
    #[test]
    fn a_position_delta_swaps_the_coordinate_flavour() {
        let mut roster = PartyRoster::default();
        roster.apply_data(&party_data(vec![core(1, "Alice", 25000)]));
        assert!(roster.member(1).unwrap().position_world.is_some());

        roster.apply_update(&PartyUpdate {
            member_id: Some(1),
            member_update: Some(delta(PartyMemberMask::POSITION, |r| {
                r.region = Some(0x8001);
                r.position_dungeon =
                    Some(packets::agent::party::PartyPositionDungeon { x: 1, y: 2, z: 3 });
            })),
            ..update(6)
        });

        let member = roster.member(1).unwrap();
        assert_eq!(member.region, Some(0x8001));
        assert!(member.position_dungeon.is_some());
        assert!(
            member.position_world.is_none(),
            "the overworld position must not linger"
        );
    }

    /// The file's one real decision: the same player-facing verb is two
    /// different opcodes, picked by whether a party already exists. Getting
    /// this backwards is silently wrong on the wire (the server answers the
    /// other ack and the invitee sees the other petition type).
    #[test]
    fn invite_picks_create_or_invite_by_roster_state() {
        let invite = PartyAction::Invite(0x0001_60AA);
        // no party yet -> 0x7060 with the setup byte appended
        assert_eq!(
            sent(invite, false, 0),
            [(0x7060, vec![0xAA, 0x60, 0x01, 0x00, 0x00])]
        );
        // in a party -> 0x7062, a bare uid and no setup byte
        assert_eq!(
            sent(invite, true, 0),
            [(0x7062, vec![0xAA, 0x60, 0x01, 0x00])]
        );
        // the setup byte only exists on the create branch
        let shared = PartySetup::EXP_SHARED | PartySetup::ITEM_SHARED;
        assert_eq!(
            sent(invite, false, shared),
            [(0x7060, vec![0xAA, 0x60, 0x01, 0x00, 0x03])]
        );
    }

    #[test]
    fn leave_is_empty_and_kick_carries_the_join_id() {
        assert_eq!(sent(PartyAction::Leave, true, 0), [(0x7061, vec![])]);
        assert_eq!(
            sent(PartyAction::Kick(0x0201), true, 0),
            [(0x7063, vec![0x01, 0x02, 0x00, 0x00])]
        );
    }

    fn sent(action: PartyAction, in_party: bool, setup: u8) -> Vec<(u16, Vec<u8>)> {
        sent_by(move |out: NetOut| send_party_action(&out, action, in_party, PartySetup(setup)))
    }

    /// A successful ack says nothing (the party arrives as its own push). A
    /// failure says what the player's own data says — and, where the original
    /// routes a code to its empty branch, says nothing at all.
    #[test]
    fn acks_speak_the_players_own_wording_and_stay_quiet_where_the_original_does() {
        let strings = ClientUiStrings::from_rows(&[
            (
                "UIIT_MSG_PARTYERR_MEMBER_OF_ANOTHER_PARTY",
                "Er ist schon in einer Gruppe.",
            ),
            (
                "UIIT_STT_ERR_COMMON_TOO_FAR",
                "Das Ziel ist zu weit entfernt.",
            ),
            ("UIIT_MSG_PARTYERR_EXISTING_MEMBER", "*"),
        ]);

        assert_eq!(ack_feedback("invitation", 1, None, Some(&strings)), None);

        // The table's key, resolved in the player's language — not ours.
        assert_eq!(
            ack_feedback("invitation", 2, Some(11288), Some(&strings)).as_deref(),
            Some("Er ist schon in einer Gruppe.")
        );
        // The most frequent captured code is not a party string at all.
        assert_eq!(
            ack_feedback("invitation", 2, Some(4), Some(&strings)).as_deref(),
            Some("Das Ziel ist zu weit entfernt.")
        );
        // An untranslated cell holds `*`; a star is not a message, so our
        // stated fallback stands in.
        assert_eq!(
            ack_feedback("invitation", 2, Some(11282), Some(&strings)).as_deref(),
            Some("That player is already in the party.")
        );
        // Codes the original's empty branch swallows: no line, by design.
        assert_eq!(
            ack_feedback("creation", 2, Some(9999), Some(&strings)),
            None
        );
        assert_eq!(ack_feedback("creation", 2, Some(0), Some(&strings)), None);
        assert_eq!(ack_feedback("creation", 2, None, Some(&strings)), None);
        // Without the HUD table at all, the key itself is still better than
        // silence for a code the original *does* report.
        assert_eq!(
            ack_feedback("invitation", 2, Some(11287), None).as_deref(),
            Some("UIIT_MSG_PARTYERR_JOIN_PARTY_REFUSED")
        );
    }

    /// The regression the headless netcheck harness caught: these two systems
    /// live in the **net** layer but reported through `SystemMessageLog`, a **HUD**
    /// resource. The harness builds networking with no HUD, and Bevy 0.19 does
    /// not skip a system whose `ResMut` is missing — it fails parameter
    /// validation and panics the schedule, so the harness died before login.
    ///
    /// This builds exactly that shape: the ack systems, no HUD resource, a real
    /// ack delivered. It must survive the update.
    #[test]
    fn the_ack_systems_run_without_a_hud() {
        let mut app = App::new();
        app.init_resource::<PartyRoster>()
            .add_message::<PartyCreateResponse>()
            .add_message::<PartyJoinResponse>()
            .add_message::<PartyInviteResponse>()
            .add_systems(
                Update,
                (
                    on_party_create_response,
                    on_party_join_response,
                    on_party_invite_response,
                ),
            );
        assert!(
            !app.world().contains_resource::<SystemMessageLog>(),
            "this test is only meaningful without the HUD resource"
        );

        // a failure arm, so the reporting path is actually taken
        app.world_mut().write_message(PartyCreateResponse {
            result: 2,
            leader_join_id: None,
            error_code: Some(11288),
        });
        app.world_mut().write_message(PartyInviteResponse {
            result: 2,
            error_code: Some(11276),
        });
        app.world_mut().write_message(PartyJoinResponse {
            result: 2,
            own_join_id: None,
            error_code: Some(11280),
        });
        app.update();
    }

    /// ...and with a HUD present the same acks really do reach the message log,
    /// so making the dependency optional did not quietly drop the feedback.
    #[test]
    fn the_ack_systems_still_write_to_the_message_log_when_there_is_one() {
        let mut app = App::new();
        app.init_resource::<SystemMessageLog>()
            .add_message::<PartyInviteResponse>()
            .add_systems(Update, on_party_invite_response);
        app.world_mut().write_message(PartyInviteResponse {
            result: 2,
            error_code: Some(11288),
        });
        app.update();
        let log = app.world().resource::<SystemMessageLog>();
        assert_eq!(log.iter().count(), 1);

        // and a success stays silent — the party arrives as its own push
        app.world_mut().write_message(PartyInviteResponse {
            result: 1,
            error_code: None,
        });
        app.update();
        assert_eq!(app.world().resource::<SystemMessageLog>().iter().count(), 1);
    }

    /// The seven (verb, code) pairs the captures actually hold, pinned against
    /// the keys the original's jump tables name for them. A later edit that
    /// re-maps one of these is changing measured behaviour, not wording.
    #[test]
    fn every_captured_error_code_resolves_to_the_originals_key() {
        for (code, key) in [
            (4u16, "UIIT_STT_ERR_COMMON_TOO_FAR"),
            (11280, "UIIT_MSG_PARTYERR_TIMEOUT"),
            (11282, "UIIT_MSG_PARTYERR_EXISTING_MEMBER"),
            (11288, "UIIT_MSG_PARTYERR_MEMBER_OF_ANOTHER_PARTY"),
            (11295, "UIIT_MSG_PARTYMATCH_JOIN_ERROR_DUPLE"),
        ] {
            assert_eq!(party_error_key(code), Some(key), "code {code}");
        }
        // The empty-branch codes, and the two that fall through below the
        // short table's base.
        for code in [0, 1, 11273, 11285, 11290, 11296, 11303, 9999] {
            assert_eq!(party_error_key(code), None, "code {code} must stay silent");
        }
    }
}
