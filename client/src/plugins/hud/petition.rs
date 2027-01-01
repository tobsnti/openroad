//! The shared invite/petition popup (0x3080) — the invitee's side.
//!
//! Idea: the original raises **one** confirm box for party, exchange, guild,
//! academy and resurrection invites, keyed by a leading `type` byte, and the
//! answer travels back on the same opcode carrying *neither* an id nor a type
//! — the server correlates it by session.
//! That protocol shape makes a **single**
//! pending slot an invariant rather than a simplification: two boxes on screen
//! could not be answered independently, because the wire has no way to say
//! which one. Hence one [`PendingPetition`] resource, and never two dialogs.
//!
//! What ships here are the **party arms** (`type` 2 `PartyCreation` and 3
//! `PartyInvitation`, the two the assembly doc sequences first),
//! the **exchange arm** (`type` 1), whose continuation
//! now exists: accepting it makes the server
//! send 0x3085 and `hud::exchange` takes over from there (#99/#36), the
//! **resurrection arm** (`type` 4, and 8 for one in the form of a beast), the
//! **guild arm** (`type` 5), the **union arm** (`type` 6), the **instance arm**
//! (`type` 7, into the world that the quest of a party has for itself) and the
//! **academy arm** (`type` 9). All answer yes with
//! `01 01`, and no with `01 00`, both `[V]`, but for the party arms, the
//! guild arm, the union arm and the academy arm, which decline with a code of
//! their own.
//!
//! The resurrection arm hosted itself as soon as its *text* was found, which
//! is also the correction of an earlier reading here ("resurrection belongs to
//! the death flow"): the player's `textuisystem.txt` carries two separate
//! families, and only one of them is the death flow.
//! `UIIT_MSG_MSGBOX_ASK_SELF_REBIRTH_1..4` (L2096-L2099, how to come back) is
//! the dialog you get for your *own* death, while
//! `UIIT_MSG_MSGBOX_ASK_SKL_RESURRECTION_0..2` (L2100-L2102) is a message box
//! asking whether to accept somebody's resurrection — three lines, no `%s`,
//! named for the box this file builds (`MSGBOX_ASK`). That is this petition.
//!
//! A type that has no arm is logged and told to the player as a system message
//! without a box: sending an unverified decline would be the guess this file is
//! built to avoid.
//!
//! Two questions about friends share the slot and the box: whether to become
//! one (0x7302) and whether to part with one (0x7304). The first carries its own
//! number, so the wire would let it stand beside a petition, and the original
//! has a box of its own for it; one question at a time is ours, so whichever comes
//! second waits ([`WaitingQuestions`]). Whether to delete a letter (0x730A) and
//! whether to give a quest up (0x70D9) is asked here too, as in the original
//! [F OpenVSRO, e404152d5], and what the player wants of an NPC for guilds
//! (`hud::npc_dialog::guild`) and of an academy (`hud::academy::questions`).
//!
//! **Chrome and geometry** come from the user's own PK2, not from this file's
//! judgement: `resinfo/ifmessagebox.txt` `Section = MsgBoxSimple` authors Yes
//! at `72,99,76,24` and No at `152,99,76,24` (both `com_button.ddj`, native
//! 76x24) with the message textbox at `0,52,240,14`, in a box of
//! [`QUESTION_BOX`].
//!
//! **One stated deviation.** The authored message box is `0,52,240,14`, i.e.
//! x = 0 with width 240 inside a 308-wide plate; its `HAlign=1` centres the
//! text, which would land it 34px left of the plate's centre. The authored x is
//! a host-relative artifact (a `CIFTextBox` whose content the original feeds in
//! code), so the **width 240 is kept and centred**, and the box grows downward
//! for the lines that do not fit. The y, the height per line and the buttons'
//! y and size are verbatim; the pair of buttons is centred like the text.
//!
//! An invitation into a party has a box of its own, with what the party shares on two plates
//! ([`INVITE_BOX`]).

use std::mem::discriminant;

use bevy::ecs::system::SystemParam;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::LineHeight;
use bevy::ui::UiTargetCamera;
use bevy::ui_widgets::{Activate, Button};

use packets::agent::exchange::ExchangeCanceled;
use packets::agent::friend::{
    FriendAddResponse, FriendAnswerRequest, FriendQuestion, FriendRemoveRequest, FRIEND_ACCEPTED,
    FRIEND_EXPIRED, FRIEND_REFUSED,
};
use packets::agent::guild::GuildJoinAck;
use packets::agent::ingame::{
    InvitePetition, InviteResponse, PARTY_CREATION_REFUSED, PARTY_JOIN_REFUSED, PETITION_ACADEMY,
    PETITION_EXCHANGE, PETITION_GUILD, PETITION_GUILD_WAR, PETITION_INSTANCE,
    PETITION_PARTY_CREATION, PETITION_PARTY_INVITATION, PETITION_REBIRTH, PETITION_RESURRECTION,
    PETITION_UNION,
};
use packets::agent::letter::LetterDeleteRequest;
use packets::agent::party::PartySetup;
use packets::agent::pet::PetRenameRequest;
use packets::agent::quest::QuestAbandonRequest;
use packets::agent::siege_request::SiegeRequest;
use packets::agent::spawn_reader::GuildTag;
use sro_ui::fit::FitText;

use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::FontAssets;
use crate::features::devil_spirit::{Awaken, AWAKEN_ASK};
use crate::net::out::NetOut;
use crate::plugins::error_text::{GUILD_JOIN_REFUSED, GUILD_QUESTION_EXPIRED};
use crate::plugins::hud::academy::questions as academy;
use crate::plugins::hud::chat::blocked::BlockOrder;
use crate::plugins::hud::community::guild_scroll::GuildScroll;
use crate::plugins::hud::community::mailbox::PickedLetter;
use crate::plugins::hud::focus::{HudDialog, HudWindow};
use crate::plugins::hud::game_window::{box_ground, text_line};
use crate::plugins::hud::layer;
use crate::plugins::hud::modal_dialog::{
    modal_interior, modal_plate_node, modal_scrim_node, plate_node, spawn_modal_frame, QUESTION_BOX,
};
use crate::plugins::hud::npc_dialog::guild::{name_question, question};
use crate::plugins::hud::npc_dialog::model::{end_talk, NpcDialogState};
use crate::plugins::hud::party_matching::dialogs::sharing_labels;
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::hud::system_message::model::{format_template, SystemMessageLog};
use crate::plugins::hud::unavailable::Unavailable;
use crate::plugins::net::academy::AcademyAction;
use crate::plugins::net::entities::{DisplayName, NetworkEntities, NetworkId};
use crate::plugins::net::guild::{GuildAction, GuildRoster};
use crate::plugins::net::job::JobAction;
use crate::plugins::options_game::toggle_on;
use crate::plugins::settings::options::GameOptions;
use crate::plugins::textdata::{plain_text, ClientUiStrings, Tables};

const ART: &str = "media://interface/";

/// `GDR_SIMPLE_TEXTBOX_MESSAGE` `0,52,240,14` — see the module's deviation note.
const MESSAGE_Y: f32 = 52.0;
const MESSAGE_W: f32 = 240.0;
const MESSAGE_LINE_H: f32 = 14.0;
/// How many lines stand above the buttons before the box has to grow.
const LINES_THAT_FIT: usize = 3;
/// `GDR_SIMPLE_BTN_OK` `72,99,76,24` / `GDR_SIMPLE_BTN_CANCEL` `152,99,76,24`.
const YES_RECT: (f32, f32, f32, f32) = (72.0, 99.0, 76.0, 24.0);
const NO_RECT: (f32, f32, f32, f32) = (152.0, 99.0, 76.0, 24.0);
/// How much wider the box is that asks whether to found a guild
/// [F OpenVSRO, e404152d5].
const FOUNDING_WIDER: f32 = 132.0;
/// And the one that asks a guild into a union.
const UNION_WIDER: f32 = 162.0;
/// And the one that asks whether to give a war up. **Ours**, for the longest of its lines.
const END_WAR_WIDER: f32 = 100.0;
/// And the one about a job. **Ours**: the original's is as wide as its text.
const JOB_WIDER: f32 = 100.0;
/// And the ones about an academy. **Ours**, for the longest of their lines.
const ACADEMY_WIDER: f32 = 120.0;
/// And the one about giving a quest up. **Ours**: the original's is as wide as its text.
const ABANDON_WIDER: f32 = 200.0;
/// And the one about the war for a fortress. **Ours**, for the longest of its lines.
const FORTRESS_WIDER: f32 = 150.0;
/// And the one into an instance. **Ours**, as [`ABANDON_WIDER`].
const INSTANCE_WIDER: f32 = 80.0;
/// The box of what somebody else asks goes by itself after this many seconds, and the
/// question ends without an answer [F OpenVSRO, e404152d5].
const RUNS_OUT_SECS: f32 = 30.0;
/// The one into an instance goes sooner [F OpenVSRO, e404152d5].
const INSTANCE_RUNS_OUT_SECS: f32 = 10.0;

/// Where the title stands [F OpenVSRO, e404152d5].
const TITLE_TOP: f32 = 11.0;
const CONFIRMATION: (&str, &str) = ("UIIT_STT_CONFIRM_BOX", "Confirmation window");
const AGREEMENT: (&str, &str) = ("UIIT_STT_AGREEMENT_BOX", "Agreement window");
const INTO_A_UNION: (&str, &str) = ("UIIT_STT_GUILD_RESPECT_ALLY_JOIN", "Apply ");

/// The captions of the two buttons.
type Captions = [(&'static str, &'static str); 2];
const YES_OR_NO: Captions = [("UIIT_CTL_YES", "Yes"), ("UIIT_CTL_NO", "No")];
const ACCEPT_OR_REFUSE: Captions = [("UIIT_STT_ACCEPT", "Accept"), ("UIIT_STT_REFUSE", "Refuse")];
/// L2074, who invites, and L2075, the question.
const PARTY_WHO: (&str, &str) = ("UIIT_STT_PARTY_SOMEUSER", "[%s] invites you to a party.");
/// The exchange arm's single line, L1713 `UIIT_MSG_DEAL_ASK`. Unlike the party
/// strings it carries **no `%s`** — the original names nobody in this box, and
/// the whole exchange family has no invitee-side key that does (the `%s` twin
/// `UIIT_MSG_DEAL_ASKING` L1714 is the *inviter's* pending line). So this arm
/// is one line, not two, and no name is invented into it.
const DEAL_ASK: (&str, &str) = ("UIIT_MSG_DEAL_ASK", "You got an offer to trade. Take it?");
const PARTY_ASK: (&str, &str) = ("UIIT_STT_PARTY_PROPOSAL_ASK", "Accept party invitation?");
/// It names nobody [F OpenVSRO, e404152d5].
const INSTANCE_ASK: (&str, &str) = (
    "UIIT_MSG_QUEST_ENTER_INSTANCE",
    "This quest takes you to another place. Go there?",
);
/// The resurrection arm's body, L2100-L2102. The key family names the box this
/// file builds (`MSGBOX_ASK`) and the numeric suffix is the line order, which
/// is what makes this arm three lines; none of the three carries a `%s`, so it
/// names nobody — the same reason the exchange arm does not.
const RESURRECTION_LINES: [(&str, &str); 3] = [
    (
        "UIIT_MSG_MSGBOX_ASK_SKL_RESURRECTION_0",
        "Warm light surrounds you.",
    ),
    (
        "UIIT_MSG_MSGBOX_ASK_SKL_RESURRECTION_1",
        "Your soul comes back to you.",
    ),
    (
        "UIIT_MSG_MSGBOX_ASK_SKL_RESURRECTION_2",
        "Come back to life and go on?",
    ),
];
/// The same of who is raised in the form of a beast, one row with marks of its own.
const REBIRTH_ASK: (&str, &str) = (
    "UIIT_MSG_MSGBOX_ASK_REBIRTH_MUTATION",
    "Someone wants to bring you back as a beast.<br><br>A beast has weak basic attacks,<br>a much higher defense<br>and far less HP and MP.<br><br>Come back to life and go on?",
);
/// The question into a guild: who asks, and into which [F OpenVSRO, e404152d5].
const GUILD_WHO: (&str, &str) = (
    "UIIT_MSG_GUILD_JOIN_REQUEST",
    "[%s] wants to join your guild.",
);
const GUILD_ASK: (&str, &str) = ("UIIT_MSG_GUILD_QUESTION_JOIN", "Join the guild [%s]?");
/// The question into a union, by the guild of who asks [F OpenVSRO, e404152d5].
const UNION_ASK: (&str, &str) = (
    "UIIT_MSG_QUESTION_GUILD_RESPECT_ALLY_JOIN",
    "The master of the guild [%s] offers you an alliance. Take it?",
);
/// The question to become a friend, L2709/L2710. The original puts the asker's
/// name in front of the first row, in these quotes `[F OpenVSRO, e404152d5]`.
const FRIEND_WHO: (&str, &str) = ("UIIT_MSG_FRIEND_REQUEST_01", "wants to be your friend.");
const FRIEND_ASK: (&str, &str) = ("UIIT_MSG_FRIEND_REQUEST_02", "Will you accept it?");
/// L2705.
const UNFRIEND_ASK: (&str, &str) = (
    "UIIT_MSG_FRIEND_IDDELET",
    "Take [%s] off your friends list?",
);
const UNBLOCK_ASK: (&str, &str) = ("UIIT_STT_BLOCKMAN_DELETE_WND", "Stop blocking [%s]?");
/// L2749.
const DELETE_LETTER_ASK: (&str, &str) = ("UIIT_MSG_LETTER_LETTERDELETE", "Throw this note away?");
/// What the original asks before a pet gets its name [F OpenVSRO, e404152d5].
const NAME_PET_LINES: [(&str, &str); 2] = [
    ("UIIT_MSG_COSPET_CHOOSE_NAME", "Confirm pet's name?"),
    (
        "UIIT_MSG_COSPET_NOTREVISION_NAME",
        "This pet's name can't change again.",
    ),
];
/// What the original asks before a quest is given up, one that can be taken again and
/// one that cannot [F OpenVSRO, e404152d5].
const ABANDON_ASK: (&str, &str) = (
    "UIIT_MSG_QUEST_GIVEUP_WINDOW_2",
    "You can take this quest again later. Give it up?",
);
const ABANDON_FOR_GOOD_ASK: (&str, &str) = (
    "UIIT_MSG_QUEST_GIVEUP_WINDOW_1",
    "You can't take this quest again later. Give it up anyway?",
);
/// The box of an invitation into a party [F OpenVSRO, e404152d5]: its size, where its two lines
/// stand, the two plates with what the party shares, the line under them and the buttons. The
/// original's lines are as wide as its box and 16 pixels right of its middle; **ours** are in it.
const INVITE_BOX: (f32, f32) = (300.0, 176.0);
const INVITE_LINES_Y: [f32; 2] = [48.0, 64.0];
const INVITE_LINE_H: f32 = 12.0;
const INVITE_PLATES_X: [f32; 2] = [44.0, 156.0];
const INVITE_PLATES_Y: f32 = 93.0;
/// The size of its picture, and what its text leaves free at the left, top, right and bottom.
const INVITE_PLATE: (f32, f32) = (100.0, 24.0);
const INVITE_PLATE_PADDING: [f32; 4] = [3.0, 7.0, 3.0, 6.0];
const INVITE_ANYONE_Y: f32 = 121.0;
const INVITE_BUTTONS_Y: f32 = 139.0;
const PARTY_ANYONE: (&str, &str) = ("UIIT_STT_PARTY_JOIN_ANYONE", "Every member may invite.");
/// Shown in place of the inviter's name when their spawn id is not on screen.
/// **Ours**: the original always has the entity (it renders the inviter), and
/// no `UIIT_*` key covers "some player we cannot see".
const UNKNOWN_INVITER: &str = "Someone";

/// What the box asks.
#[derive(Debug, Clone)]
pub enum Question {
    /// 0x3080: somebody invites the player.
    Invite(InvitePetition),
    /// 0x7302: somebody wants to become a friend.
    Friend(FriendQuestion),
    /// The player's own wish to part with a friend, before 0x7304 goes out.
    Unfriend { char_id: u32, name: String },
    /// The player's own wish to take a name off a block list.
    Unblock(BlockOrder),
    /// The player's own wish about a fortress, before the request goes out, and what the box says
    /// of it.
    Fortress {
        request: SiegeRequest,
        lines: Vec<String>,
    },
    /// The player's own wish to delete the picked letter, before 0x730A goes out.
    DeleteLetter,
    /// The player's own wish to give a pet its name, before 0x7117 goes out.
    NamePet { unique_id: u32, name: String },
    /// Whether the name for a new guild is right; a yes asks for the founding.
    GuildName { npc: u32, name: String },
    /// The player's own wish about a guild, before it goes out.
    Guild(GuildAction),
    /// The player's own wish to use a scroll for its guild, before 0x704C goes out, and what the
    /// box asks.
    GuildScroll {
        scroll: GuildScroll,
        ask: (&'static str, &'static str),
    },
    /// The player's own wish to awaken a devil's spirit, before 0x704C goes out.
    Awaken(Awaken),
    /// The player's own wish about its job, before it goes out, and what the box says of it.
    Job {
        action: JobAction,
        lines: Vec<String>,
    },
    /// The player's own wish about an academy, before it goes out.
    Academy(AcademyAction),
    /// The player's own wish to give a quest up, before 0x70D9 goes out, and whether it
    /// cannot be taken again.
    AbandonQuest { quest: u32, for_good: bool },
}

impl Question {
    /// How much wider than the others its box is.
    fn wider(&self) -> f32 {
        match self {
            Question::Guild(GuildAction::Found { .. }) => FOUNDING_WIDER,
            Question::Guild(GuildAction::EndWar(_)) => END_WAR_WIDER,
            Question::Job { .. } => JOB_WIDER,
            Question::Fortress { .. } => FORTRESS_WIDER,
            Question::Academy(_) => ACADEMY_WIDER,
            Question::AbandonQuest { .. } => ABANDON_WIDER,
            Question::Invite(petition) => match petition.petition {
                PETITION_UNION => UNION_WIDER,
                PETITION_INSTANCE => INSTANCE_WIDER,
                PETITION_ACADEMY => ACADEMY_WIDER,
                _ => 0.0,
            },
            _ => 0.0,
        }
    }

    /// The title of its box and the captions of its buttons [F OpenVSRO, e404152d5].
    fn head(&self) -> ((&'static str, &'static str), Captions) {
        match self {
            Question::Friend(_) => (AGREEMENT, ACCEPT_OR_REFUSE),
            Question::Guild(GuildAction::Disband { .. }) => (AGREEMENT, YES_OR_NO),
            Question::Invite(petition) => match petition.petition {
                PETITION_PARTY_CREATION | PETITION_PARTY_INVITATION => {
                    (CONFIRMATION, ACCEPT_OR_REFUSE)
                }
                PETITION_RESURRECTION | PETITION_REBIRTH | PETITION_GUILD => (AGREEMENT, YES_OR_NO),
                PETITION_UNION => (INTO_A_UNION, YES_OR_NO),
                _ => (CONFIRMATION, YES_OR_NO),
            },
            _ => (CONFIRMATION, YES_OR_NO),
        }
    }

    /// How the party is set up that it invites into.
    fn party_setup(&self) -> Option<PartySetup> {
        match self {
            Question::Invite(petition) => match petition.petition {
                PETITION_PARTY_CREATION | PETITION_PARTY_INVITATION => {
                    petition.setup.map(PartySetup)
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// Whether another player asks, rather than the player itself.
    pub fn is_a_call(&self) -> bool {
        matches!(self, Question::Invite(_) | Question::Friend(_))
    }

    /// After how many seconds its box goes by itself. The one about a trade waits for 0x3088.
    fn runs_out(&self) -> Option<f32> {
        match self {
            Question::Friend(_) => Some(RUNS_OUT_SECS),
            Question::Invite(petition) => match petition.petition {
                PETITION_EXCHANGE => None,
                PETITION_INSTANCE => Some(INSTANCE_RUNS_OUT_SECS),
                _ => Some(RUNS_OUT_SECS),
            },
            _ => None,
        }
    }
}

/// The one open question. See the module doc for why exactly one.
#[derive(Resource, Default, Debug)]
pub struct PendingPetition(pub Option<Question>);

/// What somebody else asked while a question of another kind was open, and how long each may
/// still wait.
#[derive(Resource, Default, Debug)]
pub struct WaitingQuestions(Vec<(Question, Timer)>);

/// The open question and those behind it.
#[derive(SystemParam)]
pub struct Questions<'w> {
    open: ResMut<'w, PendingPetition>,
    waiting: ResMut<'w, WaitingQuestions>,
}

impl Questions<'_> {
    /// Somebody else asks. It takes the place of an older question of its kind, which the server
    /// has dropped, and waits behind one of another kind.
    fn ask(&mut self, question: Question) {
        let same = |other: &Question| discriminant(other) == discriminant(&question);
        self.waiting.0.retain(|(other, _)| !same(other));
        if self.open.0.as_ref().is_some_and(|open| !same(open)) {
            let left = question.runs_out().unwrap_or(RUNS_OUT_SECS);
            let left = Timer::from_seconds(left, TimerMode::Once);
            self.waiting.0.push((question, left));
        } else {
            self.open.0 = Some(question);
        }
    }

    /// The questions that are `gone` at the server go here too, without an answer.
    fn drop_where(&mut self, gone: impl Fn(&Question) -> bool) {
        self.waiting.0.retain(|(question, _)| !gone(question));
        if self.open.0.as_ref().is_some_and(gone) {
            self.open.0 = None;
        }
    }
}

#[derive(Component)]
pub struct PetitionDialog;

/// A box that goes by itself.
#[derive(Component)]
pub struct RunsOut(Timer);

/// Which button a row is.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum PetitionAnswer {
    Accept,
    Decline,
}

/// The arms this file can answer correctly today (all `[V]` encodings).
fn opens_a_box(petition: u8) -> bool {
    matches!(
        petition,
        PETITION_PARTY_CREATION
            | PETITION_PARTY_INVITATION
            | PETITION_EXCHANGE
            | PETITION_RESURRECTION
            | PETITION_REBIRTH
            | PETITION_GUILD
            | PETITION_UNION
            | PETITION_INSTANCE
            | PETITION_ACADEMY
    )
}

/// The `SROptionSet` `Setting` id that governs an arm, or `None` when no
/// switch covers it. Read out of the original's 0x3080 handler: it checks
/// 2002 `PartyInvitationCheckbox` for petition types 2 and 3 and 2003
/// `ExchangeRequestCheckbox` for type 1, and no other arm; 2004
/// `PersonalMsgCheckbox` has no reader there at all.
pub fn refusal_option(petition: u8) -> Option<u16> {
    match petition {
        PETITION_PARTY_CREATION | PETITION_PARTY_INVITATION => 2002,
        PETITION_EXCHANGE => 2003,
        _ => return None,
    }
    .into()
}

/// The answer to send without asking the player, or `None` to host the box.
///
/// The original's behaviour is a **refusal**, not a suppression: with the box
/// unchecked it builds and sends a C->S `0x3080` decline before any dialog
/// code runs, so the asker gets an immediate no instead of a server timeout.
/// The check sits directly behind the type dispatch, ahead of every state
/// test — it applies unconditionally, at reception.
pub fn auto_refusal(petition: u8, options: &GameOptions) -> Option<InviteResponse> {
    let id = refusal_option(petition)?;
    if toggle_on(options, id) {
        return None;
    }
    Some(petition_response(petition, false))
}

/// What the player is told when a request was refused on their behalf.
/// **Ours** (ADR 0009): the original refuses silently, which makes a switch a
/// player set weeks ago indistinguishable from nobody ever asking. One system
/// line keeps the refusal visible; no `UIIT_*` key covers it.
fn auto_refused_notice(petition: u8) -> &'static str {
    match petition {
        PETITION_EXCHANGE => {
            "An exchange request was declined automatically (Exchange Request is off)."
        }
        _ => "A party invitation was declined automatically (Party Invitation is off).",
    }
}

/// 0x3080 S->C: refuse it by setting, take it, or name the arm we cannot host.
///
/// A second petition **replaces** the first. Overlap behaviour is unknown, but
/// the answer correlates by session, so the box must
/// describe whatever the server currently considers pending — and the newest
/// arrival is the only candidate for that. Never two boxes: behind a question of
/// another kind it waits.
///
/// Who asks into a guild or a union has to be in sight with its guild: without the
/// name of that the original opens no box either [F OpenVSRO, e404152d5]. A war is
/// asked about in a box of its own (`hud::community::war_box`).
#[allow(clippy::too_many_arguments)]
pub fn on_petition(
    mut reader: MessageReader<InvitePetition>,
    mut questions: Questions,
    mut log: ResMut<SystemMessageLog>,
    entities: Res<NetworkEntities>,
    guilds: Query<(), With<GuildTag>>,
    options: Res<GameOptions>,
    out: NetOut,
    mut unavailable: MessageWriter<Unavailable>,
    ids: Query<&NetworkId>,
    mut dialog: ResMut<NpcDialogState>,
) {
    let petitions = reader.read();
    for petition in petitions.filter(|petition| petition.petition != PETITION_GUILD_WAR) {
        info!(
            "petition: 0x3080 type={} uid={} setup={:?}",
            petition.petition, petition.unique_id, petition.setup
        );
        // Before anything else, as the original orders it: the switch is
        // checked at reception, so no box opens and no pending slot is taken.
        if let Some(response) = auto_refusal(petition.petition, &options) {
            info!(
                "petition: refusing type {} by setting ({:?})",
                petition.petition, response
            );
            out.send(response);
            log.tell(auto_refused_notice(petition.petition));
            continue;
        }
        if !opens_a_box(petition.petition) {
            // **Ours**: an invite that no box answers is visible instead of silent.
            unavailable.write(Unavailable("Invitation".into()));
            continue;
        }
        let asker = entities.get(petition.unique_id);
        let names_the_guild = matches!(petition.petition, PETITION_GUILD | PETITION_UNION);
        if names_the_guild && !asker.is_some_and(|asker| guilds.contains(asker)) {
            warn!("petition: who asks into a guild or a union shows no guild");
            continue;
        }
        // The talk with an NPC ends for it [F OpenVSRO, e404152d5].
        if petition.petition == PETITION_INSTANCE && dialog.npc().is_some() {
            end_talk(&out, &ids, &mut dialog);
        }
        questions.ask(Question::Invite(petition.clone()));
    }
}

/// 0x7302 S->C: somebody wants to become a friend.
pub fn on_friend_question(mut reader: MessageReader<FriendQuestion>, mut questions: Questions) {
    for question in reader.read() {
        questions.ask(Question::Friend(question.clone()));
    }
}

/// A question that waits comes up once no other is open.
pub fn next_question(time: Res<Time>, mut questions: Questions) {
    let Questions { open, waiting } = &mut questions;
    if waiting.0.is_empty() {
        return;
    }
    waiting
        .0
        .retain_mut(|(_, left)| !left.tick(time.delta()).is_finished());
    if open.0.is_none() && !waiting.0.is_empty() {
        open.0 = Some(waiting.0.remove(0).0);
    }
}

/// The lines of the rows of `textuisystem.txt` that a question consists of.
fn rows(rows: &[(&str, &str)], ui: &ClientUiStrings) -> Vec<String> {
    let text = |(key, fallback): &(&str, &str)| plain_text(ui.get_or(key, fallback));
    let text = rows.iter().map(text).collect::<Vec<_>>().join("\n");
    text.lines().map(str::to_string).collect()
}

/// Who invites into a party, and the question.
fn party_body(inviter: &str, ui: &ClientUiStrings) -> Vec<String> {
    vec![
        format_template(ui.get_or(PARTY_WHO.0, PARTY_WHO.1), &[inviter]),
        ui.get_or(PARTY_ASK.0, PARTY_ASK.1).to_string(),
    ]
}

/// What the party of an invitation shares, on two dark plates, and under them whether each of its
/// members may invite.
fn spawn_party_setup(
    plate: &mut ChildSpawnerCommands,
    setup: PartySetup,
    ui: &ClientUiStrings,
    fonts: &FontAssets,
    asset_server: &AssetServer,
) {
    let s = hud_scale();
    for (x, (key, english)) in INVITE_PLATES_X.into_iter().zip(sharing_labels(setup.0)) {
        let (w, h) = INVITE_PLATE;
        let [left, top, right, bottom] = INVITE_PLATE_PADDING.map(|side| px(side * s));
        let ground = Node {
            padding: UiRect::new(left, right, top, bottom),
            justify_content: JustifyContent::Center,
            ..plate_node((x, INVITE_PLATES_Y, w, h))
        };
        let art = ImageNode {
            image: asset_server.load(format!("{ART}messagebox/msgbox_blackbox.ddj")),
            image_mode: NodeImageMode::Stretch,
            ..default()
        };
        let font = TextFont {
            font: fonts.two.clone().into(),
            font_size: FontSize::Px(text_px(font_index_px(0), s)),
            ..default()
        };
        let text = (
            Text::new(ui.get_or(key, english).to_string()),
            TextColor(Color::WHITE),
            font,
            LineHeight::Px(INVITE_LINE_H * s),
            TextLayout::no_wrap(),
            FitText::default(),
            Pickable::IGNORE,
        );
        plate.spawn((ground, art, Pickable::IGNORE, children![text]));
    }
    if setup.anyone_can_invite() {
        let line = (0.0, INVITE_ANYONE_Y, INVITE_BOX.0, INVITE_LINE_H);
        plate.spawn((
            Text::new(ui.get_or(PARTY_ANYONE.0, PARTY_ANYONE.1).to_string()),
            TextColor(Color::WHITE),
            text_line(fonts, 0, Justify::Center, line),
        ));
    }
}

fn guild_body(asker: &str, guild: &str, ui: &ClientUiStrings) -> Vec<String> {
    vec![
        format_template(ui.get_or(GUILD_WHO.0, GUILD_WHO.1), &[asker]),
        format_template(ui.get_or(GUILD_ASK.0, GUILD_ASK.1), &[guild]),
    ]
}

/// Who wants to become a friend, and the question.
fn friend_body(asker: &str, ui: &ClientUiStrings) -> Vec<String> {
    vec![
        format!("'{asker}' {}", ui.get_or(FRIEND_WHO.0, FRIEND_WHO.1)),
        ui.get_or(FRIEND_ASK.0, FRIEND_ASK.1).to_string(),
    ]
}

/// Spawn/despawn the box to match [`PendingPetition`].
#[allow(clippy::too_many_arguments)]
pub fn sync_petition_dialog(
    pending: Res<PendingPetition>,
    tables: Res<Tables>,
    fonts: Res<FontAssets>,
    asset_server: Res<AssetServer>,
    entities: Res<NetworkEntities>,
    names: Query<(&DisplayName, Option<&GuildTag>)>,
    roster: Res<GuildRoster>,
    cameras: Query<Entity, With<Camera2d>>,
    open: Query<Entity, With<PetitionDialog>>,
    mut commands: Commands,
) {
    let ui_strings = &tables.ui_strings;
    if !pending.is_changed() {
        return;
    }
    for entity in open.iter() {
        commands.entity(entity).despawn();
    }
    let Some(asked) = pending.0.as_ref() else {
        return;
    };
    let Some(camera) = cameras.iter().next() else {
        return;
    };

    let lines = match asked {
        Question::Invite(petition) => match petition.petition {
            PETITION_EXCHANGE => vec![ui_strings.get_or(DEAL_ASK.0, DEAL_ASK.1).to_string()],
            PETITION_RESURRECTION => rows(&RESURRECTION_LINES, &ui_strings),
            PETITION_REBIRTH => rows(&[REBIRTH_ASK], ui_strings),
            PETITION_INSTANCE => rows(&[INSTANCE_ASK], ui_strings),
            PETITION_ACADEMY => {
                let leader = petition.academy_text.as_deref();
                academy::invitation(leader.unwrap_or(UNKNOWN_INVITER), ui_strings)
            }
            _ => {
                // The inviter is named by spawn id; the original resolves the
                // same way (entity lookup on uniqueID). A stranger off-screen
                // is possible, so the lookup degrades to a neutral word instead
                // of printing a number.
                let entity = entities.get(petition.unique_id);
                let shown = entity.and_then(|entity| names.get(entity).ok());
                let inviter = shown.map_or(UNKNOWN_INVITER, |(name, _)| name.0.as_str());
                match shown {
                    Some((_, Some(guild))) if petition.petition == PETITION_GUILD => {
                        guild_body(inviter, &guild.name, ui_strings)
                    }
                    Some((_, Some(guild))) if petition.petition == PETITION_UNION => {
                        let ask = ui_strings.get_or(UNION_ASK.0, UNION_ASK.1);
                        vec![format_template(ask, &[guild.name.as_str()])]
                    }
                    _ => party_body(inviter, ui_strings),
                }
            }
        },
        Question::Friend(question) => friend_body(&question.name, &ui_strings),
        Question::Unfriend { name, .. } => vec![format_template(
            ui_strings.get_or(UNFRIEND_ASK.0, UNFRIEND_ASK.1),
            &[name.as_str()],
        )],
        Question::Unblock(order) => vec![format_template(
            ui_strings.get_or(UNBLOCK_ASK.0, UNBLOCK_ASK.1),
            &[order.name.as_str()],
        )],
        Question::DeleteLetter => vec![ui_strings
            .get_or(DELETE_LETTER_ASK.0, DELETE_LETTER_ASK.1)
            .to_string()],
        Question::NamePet { .. } => rows(&NAME_PET_LINES, ui_strings),
        Question::GuildName { name, .. } => name_question(name, ui_strings),
        Question::Guild(action) => question(action, &roster, ui_strings),
        Question::GuildScroll { ask, .. } => rows(&[*ask], ui_strings),
        Question::Awaken(_) => rows(&[AWAKEN_ASK], ui_strings),
        Question::Job { lines, .. } => lines.clone(),
        Question::Fortress { lines, .. } => lines.clone(),
        Question::Academy(action) => academy::question(action, ui_strings),
        Question::AbandonQuest { for_good, .. } => {
            let ask = match for_good {
                true => ABANDON_FOR_GOOD_ASK,
                false => ABANDON_ASK,
            };
            rows(&[ask], ui_strings)
        }
    };
    let (title, [yes, no]) = asked.head();
    let party = asked.party_setup();
    let wider = asked.wider();
    // As the original's, which grows to its text as well [F OpenVSRO, e404152d5].
    let taller = MESSAGE_LINE_H * lines.len().saturating_sub(LINES_THAT_FIT) as f32;
    let (width, height, buttons_y) = match party {
        Some(_) => (INVITE_BOX.0, INVITE_BOX.1, INVITE_BUTTONS_Y),
        None => (
            QUESTION_BOX.0 + wider,
            QUESTION_BOX.1 + taller,
            YES_RECT.1 + taller,
        ),
    };
    let pair_middle = (YES_RECT.0 + NO_RECT.0 + NO_RECT.2) / 2.0;

    let s = hud_scale();
    let text_font = TextFont {
        font: fonts.nine.clone().into(),
        font_size: FontSize::Px(text_px(font_index_px(0), s)),
        ..default()
    };
    // Captured out of the button loop so the root can point Enter and Escape at
    // them.
    let mut confirm_button = None;
    let mut close_button = None;
    let root = commands
        .spawn((
            PetitionDialog,
            Name::from("Invite Petition"),
            UiTargetCamera(camera),
            layer::QUESTION,
            modal_scrim_node(),
        ))
        .with_children(|scrim| {
            scrim
                .spawn((modal_plate_node(width, height, s),))
                .with_children(|plate| {
                    spawn_modal_frame(plate, &asset_server, width, height, s);
                    let ground = modal_interior(width, height);
                    plate.spawn(box_ground(&asset_server, ground, s));

                    if let Some(setup) = party {
                        spawn_party_setup(plate, setup, ui_strings, &fonts, &asset_server);
                    }
                    for (index, line) in lines.iter().enumerate() {
                        let rect = match party.and(INVITE_LINES_Y.get(index)) {
                            Some(&y) => (0.0, y, width, INVITE_LINE_H),
                            None => message_rect(index, wider),
                        };
                        plate.spawn((
                            Text::new(line.clone()),
                            TextColor(Color::WHITE),
                            text_line(&fonts, 0, Justify::Center, rect),
                        ));
                    }

                    let line = (0.0, TITLE_TOP, width, MESSAGE_LINE_H);
                    plate.spawn((
                        Text::new(ui_strings.get_or(title.0, title.1).to_string()),
                        TextColor(Color::WHITE),
                        text_line(&fonts, 0, Justify::Center, line),
                    ));

                    for (rect, label, answer) in [
                        (YES_RECT, yes, PetitionAnswer::Accept),
                        (NO_RECT, no, PetitionAnswer::Decline),
                    ] {
                        let is_accept = matches!(answer, PetitionAnswer::Accept);
                        let (x, _, w, h) = rect;
                        let mut button = plate.spawn((
                            Button,
                            Hovered::default(),
                            answer,
                            plate_node((x + width / 2.0 - pair_middle, buttons_y, w, h)),
                            ImageNode {
                                image: asset_server.load(format!("{ART}ifcommon/com_button.ddj")),
                                image_mode: NodeImageMode::Stretch,
                                ..default()
                            },
                        ));
                        button.observe(on_petition_answer);
                        if is_accept {
                            confirm_button = Some(button.id());
                        } else {
                            close_button = Some(button.id());
                        }
                        button.with_children(|button| {
                            button.spawn((
                                Text::new(ui_strings.get_or(label.0, label.1).to_string()),
                                text_font.clone(),
                                TextColor(Color::WHITE),
                                TextLayout::justify(Justify::Center),
                                Node {
                                    width: Val::Percent(100.0),
                                    align_self: AlignSelf::Center,
                                    ..default()
                                },
                                Pickable::IGNORE,
                            ));
                        });
                    }
                });
        })
        .id();
    if let Some((confirm_button, close_button)) = confirm_button.zip(close_button) {
        commands
            .entity(root)
            .insert((HudDialog { confirm_button }, HudWindow { close_button }));
    }
    if let Some(left) = asked.runs_out() {
        let timer = Timer::from_seconds(left, TimerMode::Once);
        commands.entity(root).insert(RunsOut(timer));
    }
}

/// Line `index`'s rect: the authored 240-wide box, centred on the plate, one
/// [`MESSAGE_LINE_H`] step per line (see the module's deviation note). It is
/// as much `wider` as the plate.
fn message_rect(index: usize, wider: f32) -> (f32, f32, f32, f32) {
    (
        (QUESTION_BOX.0 - MESSAGE_W) / 2.0,
        MESSAGE_Y + MESSAGE_LINE_H * index as f32,
        MESSAGE_W + wider,
        MESSAGE_LINE_H,
    )
}

/// Yes/No: answer and close. An invite is answered on its own opcode.
///
/// Its decline encoding is arm-dependent — a party arm declines with `02` and
/// its own error code, not the generic `01 00` — which is the only
/// reason the pending petition's `kind` is remembered at all: the response
/// itself carries neither id nor type.
fn on_petition_answer(
    activate: On<Activate>,
    answers: Query<&PetitionAnswer>,
    out: NetOut,
    mut pending: ResMut<PendingPetition>,
    mut picked: ResMut<PickedLetter>,
    (mut guild, mut scrolls): (MessageWriter<GuildAction>, MessageWriter<GuildScroll>),
    (mut jobs, mut blocks): (MessageWriter<JobAction>, MessageWriter<BlockOrder>),
    mut spirits: MessageWriter<Awaken>,
    mut academy: MessageWriter<AcademyAction>,
) {
    let Ok(answer) = answers.get(activate.entity) else {
        return;
    };
    let Some(question) = pending.0.take() else {
        return;
    };
    let yes = *answer == PetitionAnswer::Accept;
    match question {
        Question::Invite(petition) => {
            let response = petition_response(petition.petition, yes);
            info!(
                "petition: answering type {} with {:?}",
                petition.petition, response
            );
            out.send(response);
        }
        Question::Friend(question) => {
            out.send(friend_answer(&question, yes));
        }
        Question::Unfriend { char_id, .. } => {
            if yes {
                out.send(FriendRemoveRequest { char_id });
            }
        }
        Question::Unblock(order) => {
            if yes {
                blocks.write(order);
            }
        }
        Question::DeleteLetter => {
            if yes {
                if let Some(index) = picked.0.take() {
                    out.send(LetterDeleteRequest { index });
                }
            }
        }
        Question::NamePet { unique_id, name } => {
            if yes {
                out.send(PetRenameRequest { unique_id, name });
            }
        }
        Question::GuildName { npc, name } => {
            if yes {
                pending.0 = Some(Question::Guild(GuildAction::Found { npc, name }));
            }
        }
        Question::Guild(action) => {
            if yes {
                guild.write(action);
            }
        }
        Question::GuildScroll { scroll, .. } => {
            if yes {
                scrolls.write(scroll);
            }
        }
        Question::Awaken(spirit) => {
            if yes {
                spirits.write(spirit);
            }
        }
        Question::Job { action, .. } => {
            if yes {
                jobs.write(action);
            }
        }
        Question::Fortress { request, .. } => {
            if yes {
                out.send(request);
            }
        }
        Question::Academy(action) => {
            if yes {
                academy.write(action);
            }
        }
        Question::AbandonQuest { quest, .. } => {
            if yes {
                out.send(QuestAbandonRequest { quest });
            }
        }
    }
}

/// 0x3303 repeats the two numbers of its question.
fn friend_answer(question: &FriendQuestion, yes: bool) -> FriendAnswerRequest {
    FriendAnswerRequest {
        question: question.question,
        asker: question.asker,
        answer: if yes { FRIEND_ACCEPTED } else { FRIEND_REFUSED },
    }
}

/// Accept is `01 01` for every arm; decline branches on the arm, and each
/// party arm, the guild arm, the union arm and the academy arm
/// [F OpenVSRO, e404152d5] has its own code.
pub fn petition_response(petition: u8, accept: bool) -> InviteResponse {
    match (accept, petition) {
        (true, _) => InviteResponse::ACCEPT,
        (false, PETITION_PARTY_CREATION) => InviteResponse::decline_party(PARTY_CREATION_REFUSED),
        (false, PETITION_PARTY_INVITATION) => InviteResponse::decline_party(PARTY_JOIN_REFUSED),
        (false, PETITION_GUILD) => InviteResponse::Refusal {
            result: 2,
            code: GUILD_JOIN_REFUSED,
        },
        // It gives no reason.
        (false, PETITION_UNION | PETITION_ACADEMY) => {
            InviteResponse::Refusal { result: 2, code: 0 }
        }
        (false, _) => InviteResponse::DECLINE,
    }
}

/// 0x3088 calls a trade off for both parties, also one still waiting in the
/// target's box — captured when the inviter logged off and when nobody
/// answered `[V capture, peer vSRO]`. The original's handler appears to close
/// its message boxes on it `[S]`; an answer from a box left open would go to a
/// petition the server already dropped.
pub fn close_exchange_petition(
    mut cancels: MessageReader<ExchangeCanceled>,
    mut questions: Questions,
) {
    if cancels.read().count() > 0 {
        questions
            .drop_where(|q| matches!(q, Question::Invite(p) if p.petition == PETITION_EXCHANGE));
    }
}

/// 0xB0F8 says that the question into a guild ran out: its box goes without a
/// word [F OpenVSRO, e404152d5].
pub fn close_guild_petition(mut acks: MessageReader<GuildJoinAck>, mut questions: Questions) {
    let mut codes = acks.read().map(|ack| ack.error_code);
    if codes.any(|code| code == Some(GUILD_QUESTION_EXPIRED)) {
        questions.drop_where(|q| matches!(q, Question::Invite(p) if p.petition == PETITION_GUILD));
    }
}

/// The question of a box that goes by itself ran out.
pub fn close_run_out(
    time: Res<Time>,
    mut boxes: Query<&mut RunsOut>,
    mut pending: ResMut<PendingPetition>,
) {
    for mut left in &mut boxes {
        if left.0.tick(time.delta()).just_finished() {
            pending.0 = None;
        }
    }
}

/// 0xB302 also ends a question that this player let run out, and then names
/// this player: the server has dropped it, so its box goes.
pub fn close_friend_question(
    mut responses: MessageReader<FriendAddResponse>,
    vitals: Res<PlayerVitals>,
    mut questions: Questions,
) {
    for response in responses.read() {
        if response.answer == Some(FRIEND_EXPIRED) && response.asked.as_ref() == Some(&vitals.name)
        {
            questions.drop_where(|question| matches!(question, Question::Friend(_)));
        }
    }
}

/// Leaving the world drops any open petition: the answer correlates by
/// session, so a box that outlived its session could only answer the wrong one.
pub fn cleanup_petitions(
    mut commands: Commands,
    open: Query<Entity, With<PetitionDialog>>,
    mut questions: Questions,
) {
    for entity in open.iter() {
        commands.entity(entity).despawn();
    }
    questions.drop_where(|_| true);
}

/// Self-registration for the shared petition popup (#558).
pub struct PetitionPlugin;

impl Plugin for PetitionPlugin {
    fn build(&self, app: &mut App) {
        use crate::scenes::SceneState;

        app.init_resource::<PendingPetition>()
            .init_resource::<WaitingQuestions>()
            .add_systems(OnExit(SceneState::GameWorld), cleanup_petitions)
            .add_systems(
                Update,
                (
                    on_petition,
                    close_exchange_petition,
                    close_guild_petition,
                    close_run_out,
                    close_friend_question,
                    on_friend_question,
                    next_question,
                    sync_petition_dialog,
                )
                    .chain()
                    .run_if(in_state(SceneState::GameWorld)),
            );
    }
}

#[cfg(test)]
mod test {
    use super::*;
    // Only the plate-size test inverts the interior; importing it at module
    // scope would be an unused import in a non-test build, which `make
    // warnings` rejects.
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::hud::chat::blocked::BlockList;
    use crate::plugins::hud::modal_dialog::{MODAL_BOTTOM, MODAL_SIDE, MODAL_TOP};
    use crate::plugins::hud::npc_dialog::model::DialogPage;
    use packets::agent::chat::WhisperBlockAction;
    use packets::agent::friend::FRIEND_DECLINED;
    use packets::Packet;
    use std::time::Duration;

    fn petition(kind: u8, setup: Option<u8>) -> InvitePetition {
        InvitePetition {
            setup,
            ..InvitePetition::new(kind, 0x1234)
        }
    }

    /// Both button rects are verbatim from `MsgBoxSimple`, sit inside the
    /// interior, and are the art's native 76x24 (not a rescale).
    #[test]
    fn the_buttons_are_the_authored_rects_inside_the_interior() {
        assert_eq!(YES_RECT, (72.0, 99.0, 76.0, 24.0));
        assert_eq!(NO_RECT, (152.0, 99.0, 76.0, 24.0));
        for (x, y, w, h) in [YES_RECT, NO_RECT] {
            assert!(x >= MODAL_SIDE && x + w <= QUESTION_BOX.0 - MODAL_SIDE);
            assert!(y >= MODAL_TOP && y + h <= QUESTION_BOX.1 - MODAL_BOTTOM);
        }
        // and they do not overlap: 72 + 76 == 148 < 152
        assert!(YES_RECT.0 + YES_RECT.2 <= NO_RECT.0);
    }

    /// The stated deviation: the authored width survives, the authored x does
    /// not (it would sit 34px off-centre), and the lines stack above the
    /// buttons rather than into them.
    #[test]
    fn the_message_box_keeps_its_width_and_is_centred() {
        let (x, y, w, h) = message_rect(0, 0.0);
        assert_eq!((w, h), (MESSAGE_W, MESSAGE_LINE_H));
        assert_eq!(y, MESSAGE_Y);
        assert_eq!(x + w / 2.0, QUESTION_BOX.0 / 2.0);
        assert_ne!(x, 0.0);
        // three lines still clear the buttons
        let (_, last_y, _, last_h) = message_rect(2, 0.0);
        assert!(last_y + last_h <= YES_RECT.1);
    }

    /// Decline is arm-dependent on the wire — the trap this file exists to
    /// avoid. Accept is `01 01` everywhere.
    #[test]
    fn decline_encodes_per_arm_and_accept_does_not() {
        let bytes = |response: InviteResponse| {
            let (opcode, body) = Packet::from(response).into_serialize();
            (opcode, body.to_vec())
        };
        assert_eq!(
            bytes(petition_response(PETITION_PARTY_INVITATION, false)),
            (0x3080, vec![0x02, 0x17, 0x2C])
        );
        assert_eq!(
            bytes(petition_response(PETITION_PARTY_CREATION, false)),
            (0x3080, vec![0x02, 0x0C, 0x2C])
        );
        assert_eq!(
            bytes(petition_response(PETITION_EXCHANGE, false)),
            (0x3080, vec![0x01, 0x00])
        );
        assert_eq!(
            bytes(petition_response(PETITION_RESURRECTION, false)),
            (0x3080, vec![0x01, 0x00]),
            "the resurrection arm declines with the family default, not party's"
        );
        assert_eq!(
            bytes(petition_response(PETITION_GUILD, false)),
            (0x3080, vec![0x02, 0x16, 0x4C])
        );
        for arm in [PETITION_UNION, PETITION_ACADEMY] {
            assert_eq!(
                bytes(petition_response(arm, false)),
                (0x3080, vec![0x02, 0x00, 0x00])
            );
        }
        for arm in [
            PETITION_PARTY_CREATION,
            PETITION_PARTY_INVITATION,
            PETITION_EXCHANGE,
            PETITION_RESURRECTION,
            PETITION_GUILD,
        ] {
            assert_eq!(
                bytes(petition_response(arm, true)),
                (0x3080, vec![0x01, 0x01])
            );
        }
    }

    /// A switch that is off must make an incoming request *demonstrably*
    /// different, not merely be readable somewhere. The positive control is in
    /// the same test — with the switch on, the identical petition takes the
    /// pending slot.
    #[test]
    fn a_refused_arm_never_becomes_a_pending_petition() {
        fn run(kind: u8, toggles: &[(u16, bool)]) -> (Option<Question>, usize) {
            let mut app = App::new();
            let mut options = GameOptions::default();
            for (id, on) in toggles {
                options.gameplay.toggles.insert(*id, *on);
            }
            app.insert_resource(options)
                .init_resource::<NetworkEntities>()
                .init_resource::<PendingPetition>()
                .init_resource::<WaitingQuestions>()
                .init_resource::<NpcDialogState>()
                .init_resource::<SystemMessageLog>()
                .add_message::<InvitePetition>()
                .add_message::<Unavailable>()
                .add_systems(Update, on_petition);
            app.world_mut().write_message(petition(kind, Some(0)));
            app.update();
            let world = app.world();
            (
                world.resource::<PendingPetition>().0.clone(),
                world.resource::<SystemMessageLog>().iter().count(),
            )
        }

        for (kind, id) in [
            (PETITION_PARTY_CREATION, 2002u16),
            (PETITION_PARTY_INVITATION, 2002),
            (PETITION_EXCHANGE, 2003),
        ] {
            let (pending, lines) = run(kind, &[(id, false)]);
            assert!(
                pending.is_none(),
                "arm {kind} opened a box although option {id} is off"
            );
            assert_eq!(lines, 1, "arm {kind} refused without telling the player");

            // positive control: the same petition with the switch on
            let (pending, lines) = run(kind, &[(id, true)]);
            assert!(
                matches!(&pending, Some(Question::Invite(p)) if p.petition == kind),
                "arm {kind} must still open a box when option {id} is on"
            );
            assert_eq!(lines, 0);
        }
    }

    /// What actually goes on the wire when a switch refuses — the "send" half
    /// of the chain, using the same decline bytes the manual buttons send.
    #[test]
    fn a_refusal_sends_the_arms_own_decline_bytes() {
        let off = |id: u16| {
            let mut o = GameOptions::default();
            o.gameplay.toggles.insert(id, false);
            o
        };
        let bytes = |response: InviteResponse| Packet::from(response).into_serialize().1.to_vec();

        assert_eq!(
            auto_refusal(PETITION_PARTY_CREATION, &off(2002)).map(bytes),
            Some(vec![0x02, 0x0C, 0x2C])
        );
        assert_eq!(
            auto_refusal(PETITION_PARTY_INVITATION, &off(2002)).map(bytes),
            Some(vec![0x02, 0x17, 0x2C])
        );
        assert_eq!(
            auto_refusal(PETITION_EXCHANGE, &off(2003)).map(bytes),
            Some(vec![0x01, 0x00])
        );
        // An arm the original does not guard is never refused by setting, no
        // matter what the map says.
        let mut everything_off = GameOptions::default();
        for id in 2001..=2028u16 {
            everything_off.gameplay.toggles.insert(id, false);
        }
        for arm in [
            PETITION_RESURRECTION,
            PETITION_REBIRTH,
            PETITION_GUILD,
            PETITION_UNION,
            PETITION_ACADEMY,
        ] {
            assert!(auto_refusal(arm, &everything_off).is_none(), "arm {arm}");
        }
        // ...and a switch that is ON never refuses.
        assert!(auto_refusal(PETITION_EXCHANGE, &GameOptions::default()).is_none());
    }

    /// A fresh install answers nobody on its own: 2002 and 2003 ship as `1`
    /// (`settings::options::SHIPPED_TOGGLES`), so no arm puts a C->S
    /// 0x3080 on the wire before the player has touched a switch. Pinned
    /// because the auto-refusal is the one path here that sends without a
    /// click, and a flipped shipped default would make it silent traffic.
    #[test]
    fn default_options_refuse_nothing_at_all() {
        let defaults = GameOptions::default();
        for arm in [
            PETITION_EXCHANGE,
            PETITION_PARTY_CREATION,
            PETITION_PARTY_INVITATION,
            PETITION_RESURRECTION,
            PETITION_GUILD,
            PETITION_UNION,
            PETITION_ACADEMY,
        ] {
            assert!(
                auto_refusal(arm, &defaults).is_none(),
                "arm {arm} answers on its own with shipped defaults"
            );
        }
    }

    /// Any other arm is told to the player, not silently dropped and not answered
    /// with an unverified encoding.
    #[test]
    fn the_hosted_arms_open_a_box_and_the_rest_do_not() {
        assert!(opens_a_box(PETITION_PARTY_CREATION));
        assert!(opens_a_box(PETITION_PARTY_INVITATION));
        assert!(
            opens_a_box(PETITION_EXCHANGE),
            "exchange has a continuation now (0x3085 -> hud::exchange)"
        );
        assert!(
            opens_a_box(PETITION_RESURRECTION),
            "resurrection has both its text (L2100-L2102) and a [V] encoding"
        );
        assert!(opens_a_box(PETITION_GUILD));
        assert!(opens_a_box(PETITION_UNION));
        assert!(opens_a_box(PETITION_INSTANCE));
        assert!(opens_a_box(PETITION_ACADEMY));
        assert!(!opens_a_box(0x7F), "a type we do not know opens no box");
    }

    /// The exchange arm is deliberately ONE line and names nobody: its string
    /// `UIIT_MSG_DEAL_ASK` (L1713) carries no `%s`, and the only `%s` twin in
    /// the family is the *inviter's* `UIIT_MSG_DEAL_ASKING` (L1714). Writing
    /// the inviter's name into this box would be invented copy.
    #[test]
    fn the_exchange_arm_is_one_sourced_line_naming_nobody() {
        assert!(!DEAL_ASK.1.contains("%s"));
        assert_eq!(DEAL_ASK.0, "UIIT_MSG_DEAL_ASK");
        // and the arm carries no setup byte on the wire (0x3080)
        assert!(petition(PETITION_EXCHANGE, None).setup.is_none());
    }

    /// The resurrection body is the player's own three rows, read by key.
    /// Pinned through [`ClientUiStrings::from_rows`] so the assertion is about
    /// the *keys* this file asks for, not about the fallback strings compiled
    /// into it — a typo'd key would silently ship the fallback otherwise.
    #[test]
    fn the_resurrection_arm_is_the_originals_three_lines() {
        let ui = ClientUiStrings::from_rows(&[
            ("UIIT_MSG_MSGBOX_ASK_SKL_RESURRECTION_0", "line zero"),
            ("UIIT_MSG_MSGBOX_ASK_SKL_RESURRECTION_1", "line one"),
            ("UIIT_MSG_MSGBOX_ASK_SKL_RESURRECTION_2", "line two"),
            ("UIIT_MSG_MSGBOX_ASK_SELF_REBIRTH_2", "the death flow's own"),
        ]);
        assert_eq!(
            rows(&RESURRECTION_LINES, &ui),
            vec![
                "line zero".to_string(),
                "line one".to_string(),
                "line two".to_string()
            ]
        );
        // the box does not grow for them, and the arm names nobody:
        // none of the three rows carries a %s (unlike the party arm's first).
        assert_eq!(RESURRECTION_LINES.len(), LINES_THAT_FIT);
        for (_, fallback) in RESURRECTION_LINES {
            assert!(!fallback.contains("%s"), "{fallback:?}");
        }
    }

    /// Minimal app that can really spawn the box: the asset pair plus a camera,
    /// which is all [`sync_petition_dialog`] needs beyond its resources.
    /// `TaskPoolPlugin` before `AssetPlugin` is load-bearing (#665) — the
    /// plate art is loaded by path.
    fn petition_app() -> App {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>()
        .init_resource::<PendingPetition>()
        .init_resource::<WaitingQuestions>()
        .init_resource::<NpcDialogState>()
        .init_resource::<Time>()
        .init_resource::<PickedLetter>()
        .init_resource::<SystemMessageLog>()
        .init_resource::<crate::plugins::textdata::Tables>()
        .init_resource::<NetworkEntities>()
        .init_resource::<GuildRoster>()
        .insert_resource(PlayerVitals {
            name: "Me".into(),
            ..default()
        })
        // `on_petition` consults the gameplay toggles to decide whether an
        // arm is auto-refused; shipped defaults refuse nothing.
        .init_resource::<GameOptions>()
        .insert_resource(FontAssets {
            one: Handle::default(),
            two: Handle::default(),
            three: Handle::default(),
            nine: Handle::default(),
        })
        .add_message::<InvitePetition>()
        .add_message::<ExchangeCanceled>()
        .add_message::<FriendQuestion>()
        .add_message::<FriendAddResponse>()
        .add_message::<GuildJoinAck>()
        .add_message::<Unavailable>()
        .add_message::<GuildAction>()
        .add_message::<GuildScroll>()
        .add_message::<Awaken>()
        .add_message::<JobAction>()
        .add_message::<BlockOrder>()
        .add_message::<AcademyAction>()
        .add_systems(
            Update,
            (
                on_petition,
                close_exchange_petition,
                close_guild_petition,
                close_run_out,
                close_friend_question,
                on_friend_question,
                next_question,
                sync_petition_dialog,
            )
                .chain(),
        );
        app.world_mut().spawn(Camera2d);
        app
    }

    fn open_dialogs(app: &mut App) -> usize {
        let world = app.world_mut();
        let mut query = world.query::<&PetitionDialog>();
        query.iter(world).count()
    }

    /// Presses a button of the box, through the event the mouse sends.
    fn press(app: &mut App, button: PetitionAnswer) {
        let mut buttons = app.world_mut().query::<(Entity, &PetitionAnswer)>();
        let entity = buttons
            .iter(app.world())
            .find(|(_, answer)| **answer == button)
            .map(|(entity, _)| entity)
            .expect("the box has both buttons");
        app.world_mut().trigger(Activate { entity });
        app.update();
    }

    /// LUECKEN P1, the whole path: a resurrection petition used to reach the
    /// player as a sentence this repo wrote and nothing else. Now it opens the
    /// one shared box, carrying the original's rows, and clicking Yes answers
    /// and closes it. The click is the real `Activate` the mouse sends, so the
    /// observer that takes the pending petition is the one under test.
    #[test]
    fn a_resurrection_petition_opens_the_box_and_answering_closes_it() {
        let mut app = petition_app();

        app.world_mut()
            .write_message(petition(PETITION_RESURRECTION, None));
        app.update();

        assert_eq!(open_dialogs(&mut app), 1, "no box opened");
        assert_eq!(
            app.world().resource::<SystemMessageLog>().iter().count(),
            0,
            "a hosted arm must not also be narrated as a system message"
        );
        let world = app.world_mut();
        let mut texts = world.query::<&Text>();
        let lines: Vec<String> = texts.iter(world).map(|text| text.0.clone()).collect();
        for (_, row) in RESURRECTION_LINES {
            assert!(
                lines.contains(&row.to_string()),
                "missing {row:?} in {lines:?}"
            );
        }

        press(&mut app, PetitionAnswer::Accept);

        assert!(
            app.world().resource::<PendingPetition>().0.is_none(),
            "the answer must clear the pending petition"
        );
        assert_eq!(open_dialogs(&mut app), 0, "the box stayed open after Yes");
    }

    /// The question to who is raised in the form of a beast is one row of seven lines, two of
    /// them empty. The box grows, so that its buttons stand below the last.
    #[test]
    fn the_box_grows_with_its_lines() {
        let mut app = petition_app();
        app.world_mut()
            .write_message(petition(PETITION_REBIRTH, None));
        app.update();

        let px = |value| match value {
            Val::Px(px) => px,
            other => panic!("{other:?} is not in pixels"),
        };
        let world = app.world_mut();
        let mut texts = world.query::<(&Text, &Node)>();
        let last = texts
            .iter(world)
            .find(|(text, _)| text.0 == "Come back to life and go on?");
        let (_, last) = last.expect("the last line of the row");
        let ends = px(last.top) + px(last.height);
        let mut buttons = world.query_filtered::<&Node, With<PetitionAnswer>>();
        let tops: Vec<f32> = buttons.iter(world).map(|node| px(node.top)).collect();
        assert_eq!(tops.len(), 2);
        assert!(tops.iter().all(|top| *top >= ends), "{tops:?} {ends}");

        press(&mut app, PetitionAnswer::Accept);
        assert_eq!(open_dialogs(&mut app), 0, "the box stayed open after Yes");
    }

    /// Only a Yes deletes the picked letter, and none is picked afterwards: the
    /// letters behind it move up.
    #[test]
    fn a_yes_deletes_the_picked_letter() {
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut app = petition_app();
        let agent = app.world_mut().spawn((connection, AgentConnection)).id();
        app.insert_resource(PickedLetter(Some(3)));

        for (button, sent, picked) in [
            (PetitionAnswer::Decline, vec![], Some(3)),
            (PetitionAnswer::Accept, vec![(0x730A_u16, vec![3_u8])], None),
            (PetitionAnswer::Accept, vec![], None),
        ] {
            app.insert_resource(PendingPetition(Some(Question::DeleteLetter)));
            app.update();
            press(&mut app, button);
            let connection = app.world().get::<SilkroadConnection>(agent).unwrap();
            assert_eq!(connection.queued(), sent);
            assert_eq!(app.world().resource::<PickedLetter>().0, picked);
        }
    }

    /// Only a Yes gives the pet its name and the quest up.
    #[test]
    fn a_yes_names_the_pet_and_gives_the_quest_up() {
        let name = Question::NamePet {
            unique_id: 11,
            name: "Rolf".into(),
        };
        let named = [&[11, 0, 0, 0, 4, 0][..], b"Rolf"].concat();
        let abandon = Question::AbandonQuest {
            quest: 57,
            for_good: false,
        };
        for (question, sent) in [
            (name, (0x7117_u16, named)),
            (abandon, (0x70D9, vec![57, 0, 0, 0])),
        ] {
            let (connection, _peer) = SilkroadConnection::loopback();
            let mut app = petition_app();
            let agent = app.world_mut().spawn((connection, AgentConnection)).id();
            for (button, sent) in [
                (PetitionAnswer::Decline, vec![]),
                (PetitionAnswer::Accept, vec![sent]),
            ] {
                app.insert_resource(PendingPetition(Some(question.clone())));
                app.update();
                press(&mut app, button);
                let connection = app.world().get::<SilkroadConnection>(agent).unwrap();
                assert_eq!(connection.queued(), sent);
            }
        }
    }

    /// Only a Yes sends the request of a fortress.
    ///
    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. The NPC, the kind 7, the
    /// fortress and the side, as `siege_request.rs` reads them.
    #[test]
    fn a_yes_sends_the_request_of_a_fortress() {
        use packets::agent::siege_request::SiegeAsk;

        let (connection, _peer) = SilkroadConnection::loopback();
        let mut app = petition_app();
        let agent = app.world_mut().spawn((connection, AgentConnection)).id();
        let ask = SiegeAsk::Apply {
            fortress_id: 3,
            side: 1,
        };
        let request = SiegeRequest { target: 7, ask };
        let lines = vec!["Apply?".to_owned()];
        let question = Question::Fortress { request, lines };
        let sent = (0x705E_u16, vec![7, 0, 0, 0, 7, 3, 0, 0, 0, 1]);
        for (button, sent) in [
            (PetitionAnswer::Decline, vec![]),
            (PetitionAnswer::Accept, vec![sent]),
        ] {
            app.insert_resource(PendingPetition(Some(question.clone())));
            app.update();
            press(&mut app, button);
            let connection = app.world().get::<SilkroadConnection>(agent).unwrap();
            assert_eq!(connection.queued(), sent);
        }
    }

    /// A guild is founded after two yeses, one for the name and one for the gold.
    #[test]
    fn a_guild_is_founded_after_two_yeses() {
        let mut app = petition_app();
        let named = Question::GuildName {
            npc: 7,
            name: "Dawn".into(),
        };
        app.insert_resource(PendingPetition(Some(named)));
        app.update();
        press(&mut app, PetitionAnswer::Accept);
        let sent = |app: &mut App| -> Vec<GuildAction> {
            let mut messages = app.world_mut().resource_mut::<Messages<GuildAction>>();
            messages.drain().collect()
        };
        assert_eq!(sent(&mut app), []);
        press(&mut app, PetitionAnswer::Accept);
        let found = GuildAction::Found {
            npc: 7,
            name: "Dawn".into(),
        };
        assert_eq!(sent(&mut app), [found]);
        assert_eq!(open_dialogs(&mut app), 0);
    }

    #[test]
    fn a_name_comes_off_a_block_list_after_a_yes() {
        let mut app = petition_app();
        let order = BlockOrder {
            list: BlockList::Chat,
            action: WhisperBlockAction::Unblock,
            name: "Devi".into(),
        };
        for (answer, sent) in [
            (PetitionAnswer::Decline, vec![]),
            (PetitionAnswer::Accept, vec![order.clone()]),
        ] {
            app.insert_resource(PendingPetition(Some(Question::Unblock(order.clone()))));
            app.update();
            press(&mut app, answer);
            let mut messages = app.world_mut().resource_mut::<Messages<BlockOrder>>();
            assert_eq!(messages.drain().collect::<Vec<_>>(), sent);
        }
    }

    #[test]
    fn a_job_is_left_after_a_yes() {
        let mut app = petition_app();
        let leave = JobAction::Leave { npc: 7 };
        for (answer, sent) in [
            (PetitionAnswer::Decline, vec![]),
            (PetitionAnswer::Accept, vec![leave.clone()]),
        ] {
            app.insert_resource(PendingPetition(Some(Question::Job {
                action: leave.clone(),
                lines: vec!["Leave job league?".into()],
            })));
            app.update();
            assert_eq!(open_dialogs(&mut app), 1);
            press(&mut app, answer);
            let mut messages = app.world_mut().resource_mut::<Messages<JobAction>>();
            assert_eq!(messages.drain().collect::<Vec<_>>(), sent);
            assert_eq!(open_dialogs(&mut app), 0);
        }
    }

    #[test]
    fn a_question_into_a_guild_names_it_and_closes_when_it_ran_out() {
        assert_eq!(
            guild_body("Ann", "Dawn", &ClientUiStrings::default()),
            ["[Ann] wants to join your guild.", "Join the guild [Dawn]?"]
        );

        let mut app = petition_app();
        let ann = (NetworkId(0x1234), DisplayName("Ann".into()));
        let ann = app.world_mut().spawn(ann).id();
        app.world_mut()
            .write_message(petition(PETITION_GUILD, None));
        app.update();
        assert_eq!(open_dialogs(&mut app), 0, "a question into no guild");

        app.world_mut().entity_mut(ann).insert(GuildTag {
            name: "Dawn".into(),
            granted_nick: String::new(),
        });
        app.world_mut()
            .write_message(petition(PETITION_GUILD, None));
        app.update();
        assert_eq!(open_dialogs(&mut app), 1, "no box opened");

        app.world_mut().write_message(GuildJoinAck {
            result: 2,
            data: None,
            error_code: Some(GUILD_QUESTION_EXPIRED),
        });
        app.update();
        assert_eq!(open_dialogs(&mut app), 0, "the box outlived its question");
    }

    /// A trade called off while its petition still waits takes the box with
    /// it; a party petition is not the trade's to close.
    #[test]
    fn a_called_off_trade_closes_its_waiting_petition() {
        let mut app = petition_app();
        app.world_mut()
            .write_message(petition(PETITION_EXCHANGE, None));
        app.update();
        assert_eq!(open_dialogs(&mut app), 1, "no box opened");

        app.world_mut()
            .write_message(ExchangeCanceled { code: Some(0x1826) });
        app.update();
        assert!(app.world().resource::<PendingPetition>().0.is_none());
        assert_eq!(open_dialogs(&mut app), 0, "the box outlived the trade");

        app.world_mut()
            .write_message(petition(PETITION_PARTY_INVITATION, Some(0)));
        app.update();
        app.world_mut()
            .write_message(ExchangeCanceled { code: Some(0x1826) });
        app.update();
        assert_eq!(
            open_dialogs(&mut app),
            1,
            "a trade's cancel closed a party box"
        );
    }

    /// The box of a question that this player let run out goes, and it stays
    /// when a question ends that this player asked somebody else.
    #[test]
    fn a_friends_question_closes_when_it_ran_out() {
        let ran_out = |asked: &str| FriendAddResponse {
            result: 2,
            code: FRIEND_DECLINED,
            answer: Some(FRIEND_EXPIRED),
            asked: Some(asked.into()),
        };
        let mut app = petition_app();
        app.world_mut().write_message(ann_asks());
        app.update();
        assert_eq!(open_dialogs(&mut app), 1, "no box opened");

        app.world_mut().write_message(ran_out("Bex"));
        app.update();
        assert_eq!(open_dialogs(&mut app), 1, "another's question closed it");

        app.world_mut().write_message(ran_out("Me"));
        app.update();
        assert_eq!(open_dialogs(&mut app), 0, "the box outlived its question");
    }

    /// Nobody's question takes the place of one of another kind: it comes up behind it, unless
    /// it ran out before.
    #[test]
    fn a_question_waits_behind_one_of_another_kind() {
        let asked = |app: &App| match &app.world().resource::<PendingPetition>().0 {
            Some(Question::Friend(_)) => "friend",
            Some(Question::Invite(_)) => "invitation",
            Some(_) => "own",
            None => "none",
        };
        let mut app = petition_app();
        app.world_mut().resource_mut::<PendingPetition>().0 = Some(Question::DeleteLetter);
        app.world_mut().write_message(ann_asks());
        app.update();
        assert_eq!(asked(&app), "own");
        press(&mut app, PetitionAnswer::Decline);
        assert_eq!(asked(&app), "friend");

        app.world_mut()
            .write_message(petition(PETITION_EXCHANGE, None));
        app.update();
        assert_eq!(asked(&app), "friend");
        press(&mut app, PetitionAnswer::Accept);
        assert_eq!(asked(&app), "invitation");

        app.world_mut().write_message(ann_asks());
        app.update();
        let mut time = app.world_mut().resource_mut::<Time>();
        time.advance_by(Duration::from_secs_f32(RUNS_OUT_SECS));
        app.update();
        press(&mut app, PetitionAnswer::Accept);
        assert_eq!(asked(&app), "none");
    }

    /// The boxes of what somebody else asks go by themselves, but not that of a trade.
    #[test]
    fn an_unanswered_question_runs_out() {
        for (kind, seconds, left) in [
            (PETITION_RESURRECTION, 30.0, 0),
            (PETITION_EXCHANGE, 30.0, 1),
            (PETITION_INSTANCE, 9.0, 1),
            (PETITION_INSTANCE, 10.0, 0),
        ] {
            let mut app = petition_app();
            app.world_mut().write_message(petition(kind, None));
            app.update();
            let mut time = app.world_mut().resource_mut::<Time>();
            time.advance_by(Duration::from_secs_f32(seconds));
            app.update();
            assert_eq!(open_dialogs(&mut app), left, "{kind} after {seconds}");
        }
    }

    /// [F OpenVSRO, e404152d5].
    #[test]
    fn a_question_into_an_instance_ends_the_talk_with_an_npc() {
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut app = petition_app();
        let world = app.world_mut();
        let agent = world.spawn((connection, AgentConnection)).id();
        let npc = world.spawn(NetworkId(7)).id();
        world.insert_resource(NpcDialogState::Open {
            npc,
            page: DialogPage::Options,
            offers: Vec::new(),
        });
        world.write_message(petition(PETITION_INSTANCE, None));
        app.update();

        assert_eq!(open_dialogs(&mut app), 1);
        let world = app.world();
        assert_eq!(*world.resource::<NpcDialogState>(), NpcDialogState::Closed);
        let connection = world.get::<SilkroadConnection>(agent).unwrap();
        assert_eq!(connection.queued(), [(0x704B_u16, vec![7, 0, 0, 0])]);
    }

    /// The answer carries the numbers of its question, not those of who answers.
    #[test]
    fn a_friends_question_and_its_answer() {
        assert_eq!(
            friend_body("Ann", &ClientUiStrings::default()),
            ["'Ann' wants to be your friend.", "Will you accept it?"]
        );
        for (yes, answer) in [(true, 1), (false, 0)] {
            let sent = FriendAnswerRequest {
                question: 7,
                asker: 40,
                answer,
            };
            assert_eq!(friend_answer(&ann_asks(), yes), sent);
        }
    }

    fn ann_asks() -> FriendQuestion {
        FriendQuestion {
            question: 7,
            asker: 40,
            name: "Ann".into(),
        }
    }

    /// What the party shares decides whether it holds four or eight, so the box tells it, and it
    /// has the size and the buttons of the original's.
    #[test]
    fn an_invitation_into_a_party_tells_what_the_party_shares() {
        let all = PartySetup::EXP_SHARED | PartySetup::ITEM_SHARED | PartySetup::ANYONE_CAN_INVITE;
        let [shared, own] = [all, 0].map(sharing_labels);
        for (setup, shares, anyone) in [(all, shared, true), (0, own, false)] {
            let mut app = petition_app();
            app.world_mut()
                .write_message(petition(PETITION_PARTY_INVITATION, Some(setup)));
            app.update();
            let world = app.world_mut();
            let mut texts = world.query::<&Text>();
            let said: Vec<String> = texts.iter(world).map(|text| text.0.clone()).collect();
            let says = |line: &str| said.iter().any(|text| text == line);
            assert!(says("[Someone] invites you to a party."), "{said:?}");
            assert!(says(PARTY_ASK.1), "{said:?}");
            assert!(shares.iter().all(|(_, line)| says(line)), "{said:?}");
            assert_eq!(says(PARTY_ANYONE.1), anyone, "{said:?}");
            let mut buttons = world.query_filtered::<&Node, With<PetitionAnswer>>();
            let at: Vec<_> = buttons
                .iter(world)
                .map(|node| (node.left, node.top))
                .collect();
            for x in [72.0, 152.0] {
                let place = plate_node((x, INVITE_BUTTONS_Y, 76.0, 24.0));
                assert!(at.contains(&(place.left, place.top)), "{at:?}");
            }
        }
    }
}
