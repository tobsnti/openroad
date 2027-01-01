//! Party-matching board state: the page the server sent, the sort the player
//! chose, and which of the four dialogs is up.
//!
//! Idea: the board is a **pure view of one server page**. `0x706C` asks for a
//! page index and `0xB06C` answers with that page's entries plus how many pages
//! exist; there is no server-side search and no server-side sort in the wire
//! family at all. So paging is a request and sorting is local, and this module
//! keeps those two apart so neither can quietly become the other.

use bevy::prelude::*;

use packets::agent::job::Job;
use packets::agent::party::{
    PartyMatchCreationResponse, PartyMatchDeleteResponse, PartyMatchEditedResponse,
    PartyMatchEntry, PartyMatchJoinAck, PartyMatchJoinNotify, PartyMatchJoinRequest,
    PartyMatchListResponse, PartySetup, PARTY_PURPOSE_HUNTING, PARTY_PURPOSE_QUEST,
    PARTY_PURPOSE_THIEF, PARTY_PURPOSE_TRADER,
};

use crate::core::keys::{KeyAction, KeyActionPressed};
use crate::net::out::NetOut;
use crate::plugins::hud::party_matching::auto::AutoQueue;
use crate::plugins::hud::system_message::model::{
    SystemMessageClass, SystemMessageLine, SystemMessageLog,
};
use crate::plugins::hud::toast::{ShowToast, ToastKind};
use crate::plugins::net::party::{
    party_error_key, report_of, resolve_error_text, PartyRoster, Text,
};
use crate::plugins::settings::keymap::KEY_PARTY_MATCH;
use crate::plugins::textdata::{ClientUiStrings, Tables};

/// Rows the board draws at once — twelve `CIFPartyMatchSlot` blocks, fixed, no
/// scrollbar behaviour behind them. Paging is the server's, via the spinner.
pub const MATCH_ROWS: usize = 12;

/// What the player reads of the board [F OpenVSRO, e404152d5: CNetProcessIn::OnPartyMatchRegistered,
/// OnPartyMatchModified, OnPartyMatchDeleted, OnPartyMatchJoinAnswer]. There a notice over the world
/// says these four. The English is ours, for where no textdata is loaded.
const REGISTERED: Text = (
    "UIIT_MSG_PARTYMATCH_RECORD_COMPLETE",
    "Your party is on the board.",
);
const CHANGED: Text = (
    "UIIT_MSG_PARTYMATCH_MODIFY_COMPLETE",
    "Your entry is changed.",
);
const DELETED: Text = (
    "UIIT_MSG_PARTYMATCH_DELETE_COMPLETE",
    "Your entry is off the board.",
);
const JOINED: Text = (
    "UIIT_MSG_PARTYMATCH_JOIN_COMPLETE_MASTER",
    "A member joined the party.",
);

/// The lines of the party class that the dialogs say before a request goes out
/// [F OpenVSRO, e404152d5: CIFPartyMatchRegister::OnRegisterButton, CIFPartyMatch::OnRegisterButton].
pub const NO_TITLE: Text = (
    "UIIT_MSG_PARTYMATCH_RECORD_ERROR_TITLE",
    "The party needs a title.",
);
pub const WRONG_LEVELS: Text = (
    "UIIT_MSG_PARTYMATCH_RECORD_ERROR_LEVEL",
    "The levels do not fit together.",
);
pub const IN_PARTY: Text = (
    "UIIT_MSG_PARTYMATCH_JOIN_ERROR_PARTY",
    "You have a party already.",
);

const REFUSED: Text = (
    "UIIT_MSG_PARTYERR_CREATE_PARTY_REFUSED",
    "Your party request was turned down.",
);
pub const NO_REPLY: Text = (
    "UIIT_MSG_PARTYMATCH_JOIN_NOREPLY",
    "The party did not answer your request.",
);

/// What an auto search says: that it asks a party, that no party took it, and that no entry of
/// the page fits [F OpenVSRO, e404152d5: CIFPartyMatchAuto::OnStartButton,
/// CNetProcessIn::OnPartyMatchJoinAnswer]. The English is ours, for where no textdata is loaded.
pub const AUTO_PROGRESS: Text = (
    "UIIT_MSG_PARTYMATCH_AUTO_PROGRESS",
    "The auto search asks a party.",
);
pub const AUTO_FAILURE: Text = ("UIIT_MSG_PARTYMATCH_AUTO_FAILURE", "No party took you in.");
pub const NO_RESULT: Text = (
    "UIIT_MSG_PARTYMATCH_PSEARCH_NORESULT",
    "No entry of this page fits.",
);

/// What a party is put up for, each at its number on the wire [F OpenVSRO, e404152d5:
/// CIFPartyMatchRegister::OnCreate]. The English is ours, for where no textdata is loaded.
pub const PURPOSES: [Text; 4] = [
    ("UIIT_CTL_PARTYMATCH_PSEARCH_OBJECTCOMBAT", "Hunting"),
    ("UIIT_STT_QUEST", "Quest"),
    (
        "UIIT_CTL_PARTYMATCH_PSEARCH_FIND_OBJECTTRADER",
        "Trade Union",
    ),
    (
        "UIIT_CTL_PARTYMATCH_PSEARCH_FIND_OBJECTTHIEF",
        "Thief Union",
    ),
];

/// The name of `purpose`. A number that has none stays a number.
pub fn purpose_name(purpose: u8, strings: &ClientUiStrings) -> String {
    match PURPOSES.get(usize::from(purpose)) {
        Some((key, english)) => strings.get_or(key, english).to_string(),
        None => purpose.to_string(),
    }
}

/// Whether somebody in this suit may put up a party for `purpose` or look for one: traders and
/// hunters only for trade, thieves only for theirs, and who wears no suit for the other two
/// [F OpenVSRO, e404152d5: CIFPartyMatchRegister::OnCreate, CIFPartyMatchAuto::OnCreate].
pub fn is_open(purpose: u8, suit: Option<Job>) -> bool {
    match suit {
        Some(Job::Trader | Job::Hunter) => purpose == PARTY_PURPOSE_TRADER,
        Some(Job::Thief) => purpose == PARTY_PURPOSE_THIEF,
        None => [PARTY_PURPOSE_HUNTING, PARTY_PURPOSE_QUEST].contains(&purpose),
    }
}

/// The highest level that an entry may ask for
/// [F OpenVSRO, e404152d5: CIFPartyMatchRegister::OnCreate].
pub const HIGHEST_LEVEL: u8 = 110;

/// The answers of a leader in 0xB06D.
const JOIN_REFUSED: u16 = 0;
const JOIN_ACCEPTED: u16 = 1;
const JOIN_UNANSWERED: u16 = 2;

/// Which column the list is ordered by. The eight header cells are `CIFButton`s
/// — they are sort buttons, and the sort they drive is ours because the wire
/// carries no ordering.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MatchSort {
    /// Server order, i.e. the page exactly as it arrived.
    #[default]
    Wire,
    Number,
    Race,
    Name,
    Title,
    Purpose,
    Members,
    Level,
}

/// The dialog currently over the board, if any. One at a time: all four are
/// modal in the original and two of them are answers to the same question.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum MatchDialog {
    #[default]
    None,
    /// "Form party" — also reused for "Change entry", which is why the entry
    /// being edited rides along.
    Register { editing: Option<u32> },
    /// "Auto match" — a *request to be placed*, not an advertisement.
    Auto,
    /// Somebody applied to our advertised party (`0x706D`).
    ReqJoin(Box<PartyMatchJoinNotify>),
    /// We applied and are waiting (`0x706D` out, `0xB06D` back).
    JoinProgress { number: u32, elapsed: f32 },
}

/// Everything the board draws.
#[derive(Resource, Debug, Default)]
pub struct PartyMatchState {
    pub open: bool,
    /// The page the server last sent.
    pub entries: Vec<PartyMatchEntry>,
    pub page_index: u8,
    pub page_count: u8,
    /// The match number of the selected row, if any.
    pub selected: Option<u32>,
    pub sort: MatchSort,
    /// Descending when the same header is clicked twice.
    pub descending: bool,
    pub dialog: MatchDialog,
    /// The form the register/auto dialogs are editing.
    pub form: MatchForm,
    /// The name of the leader of the party we are in, mirrored from
    /// `PartyRoster`. The listed entry whose `master_name` matches is ours: it
    /// pins to the top and draws in the configured tint.
    ///
    /// **Not the party number.** This keyed off `PartyRoster::party_number`
    /// against `PartyMatchEntry::number` and never once matched, because those
    /// are two different id spaces: a capture has the roster's party at number 9
    /// (0x3065) while our own listing is number 5 (0xB069/0xB06C, same minute).
    /// Nor is `PartyMatchEntry::registered_at` a leader id despite go-sro's
    /// name for it — see its doc comment. The leader's *name* is the only field
    /// the two sides share, it is unique per server, and it is the same join
    /// both map surfaces already use for party members.
    pub own_party_master: Option<String>,
    /// The number of the listing **we** advertised, taken from our own
    /// 0xB069/0xB06A success arm and given up when 0xB06B withdraws it.
    ///
    /// The second key exists because the first one cannot cover the case that
    /// matters most: the server creates **no party** for a solo registration.
    /// A capture has 0x7069 → 0xB069 with no 0x3065 anywhere after it — the
    /// first roster push arrives only when somebody joins — so until then
    /// there is no leader to name and [`Self::own_party_master`] is `None`.
    ///
    /// Neither key subsumes the other. This one covers a listing with no party
    /// behind it yet; the name covers joining somebody *else's* party, and
    /// covers a relogin that never saw an ack. A solo listing after a relogin
    /// is identifiable by neither, and simply does not tint.
    pub own_listing: Option<u32>,
    /// The auto search under way, if there is one.
    pub auto: AutoQueue,
}

/// The register dialog's four sections, and the auto dialog's three.
#[derive(Clone, Debug)]
pub struct MatchForm {
    /// The suit the player wore as the dialog opened, which says what purposes are open.
    pub suit: Option<Job>,
    pub purpose: u8,
    pub level_min: u8,
    pub level_max: u8,
    pub title: String,
    /// Auto-match only: which race to be placed with. `None` = "Open".
    pub race: Option<u8>,
    /// Auto-match only: whether the party has to share its experience, and its items.
    pub exp_shared: bool,
    pub item_shared: bool,
}

impl Default for MatchForm {
    fn default() -> Self {
        Self::new(None)
    }
}

impl MatchForm {
    /// The form as a dialog opens with it: for the first purpose open to the suit, for every
    /// level, and in the auto dialog for any race and nothing shared [F OpenVSRO, e404152d5:
    /// CIFPartyMatchRegister::OnCreate, CIFPartyMatchAuto::OnCreate]. The auto dialog of the
    /// original starts a trader on hunting, which no trader may look for; that much is ours.
    pub fn new(suit: Option<Job>) -> Self {
        let open = (0..PURPOSES.len() as u8).find(|purpose| is_open(*purpose, suit));
        Self {
            suit,
            purpose: open.unwrap_or(PARTY_PURPOSE_HUNTING),
            level_min: 1,
            level_max: HIGHEST_LEVEL,
            title: String::new(),
            race: None,
            exp_shared: false,
            item_shared: false,
        }
    }

    /// The form for a change of `entry` [F OpenVSRO, e404152d5:
    /// CIFPartyMatchRegister::SetRegistration]. A purpose that the suit does not allow any more
    /// gives way to one that it does.
    pub fn of(entry: &PartyMatchEntry, suit: Option<Job>) -> Self {
        let mut form = Self::new(suit);
        if is_open(entry.purpose, suit) {
            form.purpose = entry.purpose;
        }
        form.level_min = entry.level_min;
        form.level_max = entry.level_max;
        form.title = entry.title.clone();
        form
    }

    /// The party mode an entry has to carry to fit the auto form: the two bits of sharing that
    /// the form sets, and the bit for who may invite as the player's own party mode has it
    /// [F OpenVSRO, e404152d5: CIFPartyMatchAuto::OnStartButton].
    pub fn wanted_setup(&self, own: PartySetup) -> u8 {
        let mut setup = own.0 & PartySetup::ANYONE_CAN_INVITE;
        if self.exp_shared {
            setup |= PartySetup::EXP_SHARED;
        }
        if self.item_shared {
            setup |= PartySetup::ITEM_SHARED;
        }
        setup
    }
}

impl PartyMatchState {
    /// The page's entries in the order the board should draw them.
    ///
    /// Cloned rather than sorted in place: `entries` is the server's page and
    /// re-ordering it would make "what the server sent" unrecoverable, so a
    /// later page compare (or a re-sort back to `Wire`) could not work.
    pub fn sorted(&self) -> Vec<&PartyMatchEntry> {
        let mut rows: Vec<&PartyMatchEntry> = self.entries.iter().collect();
        match self.sort {
            MatchSort::Wire => {}
            MatchSort::Number => rows.sort_by_key(|e| e.number),
            MatchSort::Race => rows.sort_by_key(|e| e.race_type),
            MatchSort::Name => rows.sort_by(|a, b| a.master_name.cmp(&b.master_name)),
            MatchSort::Title => rows.sort_by(|a, b| a.title.cmp(&b.title)),
            MatchSort::Purpose => rows.sort_by_key(|e| e.purpose),
            MatchSort::Members => rows.sort_by_key(|e| e.member_count),
            MatchSort::Level => rows.sort_by_key(|e| e.level_min),
        }
        if self.descending && self.sort != MatchSort::Wire {
            rows.reverse();
        }
        // Our own party is pinned above the sorted rows, always — including
        // under a descending sort. It is the row the player is looking for,
        // and pinning keeps the tint and the position from disagreeing.
        if let Some(at) = rows.iter().position(|entry| self.is_own_party(entry)) {
            let entry = rows.remove(at);
            rows.insert(0, entry);
        }
        rows
    }

    /// Whether this listing is ours — either the one we advertised, or the one
    /// advertising the party we are in. See the two fields for why it takes
    /// both keys and not one.
    pub fn is_own_party(&self, entry: &PartyMatchEntry) -> bool {
        self.own_listing == Some(entry.number)
            || self.own_party_master.as_deref() == Some(entry.master_name.as_str())
    }

    /// Click a column header: the same column again flips the direction, a new
    /// one starts ascending.
    pub fn sort_by(&mut self, column: MatchSort) {
        if self.sort == column {
            self.descending = !self.descending;
        } else {
            self.sort = column;
            self.descending = false;
        }
    }

    /// Whether an auto search may start: nothing of ours is on the board, we are in no party, the
    /// page lists parties, and no search is under way
    /// [F OpenVSRO, e404152d5: CIFPartyMatch::OnAutoMatchButton].
    pub fn can_auto_match(&self, in_party: bool, level: u8) -> bool {
        self.own_listing.is_none()
            && !in_party
            && level > 0
            && !self.entries.is_empty()
            && !self.auto.is_active()
    }

    /// The selected entry, if it is still on this page.
    pub fn selected_entry(&self) -> Option<&PartyMatchEntry> {
        let number = self.selected?;
        self.entries.iter().find(|entry| entry.number == number)
    }

    /// Which *drawn row* holds the selection, given the order [`Self::sorted`]
    /// produced.
    ///
    /// Row index and entry are not interchangeable: sorting reorders them and
    /// pinning our own party moves one to the front, so the selected row is
    /// found by looking the number up in the order actually on screen. Takes
    /// the sorted slice rather than recomputing it, so the painter and this
    /// cannot disagree about what "row 3" means.
    pub fn selected_row(&self, sorted: &[&PartyMatchEntry]) -> Option<usize> {
        let number = self.selected?;
        sorted.iter().position(|entry| entry.number == number)
    }
}

/// The `KeyPartyMatch` shortcut, `E` unless the player rebound it.
pub(crate) const PARTY_MATCH_KEY: KeyAction = KeyAction {
    option: KEY_PARTY_MATCH,
};

/// The party-match shortcut toggles the board.
pub fn toggle_party_match(
    mut pressed: MessageReader<KeyActionPressed>,
    mut state: ResMut<PartyMatchState>,
) {
    for _ in pressed.read().filter(|press| press.is(PARTY_MATCH_KEY)) {
        state.open = !state.open;
    }
}

/// 0xB06C — one page of the list.
///
/// An empty page is a real answer: "nothing to list" must clear the board
/// rather than leave the previous page on screen. So does a refusal, which
/// carries no page at all.
pub fn on_match_list(
    mut reader: MessageReader<PartyMatchListResponse>,
    mut state: ResMut<PartyMatchState>,
) {
    for message in reader.read() {
        match message.page.as_ref() {
            Some(page) => {
                // De-duplicate by `number`. This is not defensive coding: a
                // capture of a real vSRO 1.188 server (`packet_dump/0xb06c.log`)
                // shows one response with `party_count = 2` listing the SAME
                // entry twice — same number, same master JID, same name. The
                // wire format allows it (`parties` is a plain sized list) and
                // the server does it, so the board would draw the row twice.
                // Keeping the first occurrence preserves the server's order.
                let mut seen = Vec::with_capacity(page.parties.len());
                state.entries = page
                    .parties
                    .iter()
                    .filter(|entry| {
                        let fresh = !seen.contains(&entry.number);
                        if fresh {
                            seen.push(entry.number);
                        }
                        fresh
                    })
                    .cloned()
                    .collect();
                state.page_index = page.page_index;
                state.page_count = page.page_count;
            }
            None => {
                state.entries.clear();
                state.page_index = 0;
                state.page_count = 0;
            }
        }
        // A selection that is no longer on the page cannot stay selected.
        if state.selected_entry().is_none() {
            state.selected = None;
        }
    }
}

/// 0x706D inbound — somebody wants to join the party we advertised.
pub fn on_join_request(
    mut reader: MessageReader<PartyMatchJoinNotify>,
    mut state: ResMut<PartyMatchState>,
) {
    for message in reader.read() {
        state.dialog = MatchDialog::ReqJoin(Box::new(message.clone()));
    }
}

/// 0xB06D — how an application ended, for who applied, and for the leader that took one in.
/// Every answer ends the wait [F OpenVSRO, e404152d5: CNetProcessIn::OnPartyMatchJoinAnswer].
/// In an auto search a yes ends it, and a no, no reply or an error asks the next entry. A player
/// who has come into a party by other means ends it too. That is ours: the original goes on to
/// the end of its list.
pub fn on_join_ack(
    mut reader: MessageReader<PartyMatchJoinAck>,
    mut state: ResMut<PartyMatchState>,
    mut log: Option<ResMut<SystemMessageLog>>,
    mut toasts: Option<MessageWriter<ShowToast>>,
    tables: Option<Res<Tables>>,
    roster: Option<Res<PartyRoster>>,
    out: NetOut,
) {
    let strings = tables.as_deref().map(|t| &t.ui_strings);
    let in_party = roster.as_deref().is_some_and(PartyRoster::is_active);
    for message in reader.read() {
        info!(
            "party match: 0xB06D result={} join_result={:?} error={:?}",
            message.result, message.join_result, message.error_code
        );
        if matches!(state.dialog, MatchDialog::JoinProgress { .. }) {
            state.dialog = MatchDialog::None;
        }
        match message.join_result {
            Some(JOIN_ACCEPTED) => notice(&mut toasts, strings, JOINED),
            Some(JOIN_REFUSED) => report_of(&mut log, strings, REFUSED, &[]),
            Some(JOIN_UNANSWERED) => report_of(&mut log, strings, NO_REPLY, &[]),
            Some(_) => {}
            None => report(&mut log, message.error_code, "join", strings.as_deref()),
        }
        if !state.auto.is_active() {
            continue;
        }
        match message.join_result {
            Some(JOIN_ACCEPTED) => state.auto.stop(),
            Some(JOIN_REFUSED | JOIN_UNANSWERED) | None if in_party => state.auto.stop(),
            Some(JOIN_REFUSED | JOIN_UNANSWERED) | None => {
                ask_next(&mut state.auto, &out, &mut log, strings, AUTO_FAILURE)
            }
            Some(_) => {}
        }
    }
}

/// Asks the next entry of an auto search and says so, or says `over` when none is left
/// [F OpenVSRO, e404152d5: SGInterfaceAutoMatchQueue::ProcessNext].
pub fn ask_next(
    auto: &mut AutoQueue,
    out: &NetOut,
    log: &mut Option<ResMut<SystemMessageLog>>,
    strings: Option<&ClientUiStrings>,
    over: Text,
) {
    match auto.next_entry() {
        Some(number) => {
            out.send(PartyMatchJoinRequest { number });
            report_of(log, strings, AUTO_PROGRESS, &[]);
        }
        None => report_of(log, strings, over, &[]),
    }
}

/// Mirror the name of our party's leader out of the roster, so the board can
/// tell which listed entry is ours.
///
/// The leader lookup is the one `party::model::roster_rows` already uses:
/// `master_join_id` names a member, and that member's name is what 0xB06C
/// advertises as `master_name`. A roster-only push carries no leader, and a
/// presence mask can omit a name, so this is honestly `None` in both cases —
/// no tint beats tinting the wrong row.
pub fn sync_own_party_master(roster: Option<Res<PartyRoster>>, mut state: ResMut<PartyMatchState>) {
    let own = roster
        .filter(|roster| roster.is_active())
        .and_then(|roster| {
            roster
                .master_join_id
                .and_then(|id| roster.member(id))
                .and_then(|leader| leader.name.clone())
        })
        .filter(|name| !name.is_empty());
    if state.own_party_master != own {
        state.own_party_master = own;
    }
}

/// Ask the board to re-read the current page. Raised when the server confirms a
/// registration or an edit, so a freshly formed party shows up without the
/// player pressing Refresh.
#[derive(Message, Default)]
pub struct ReloadMatchList;

/// 0xB069 / 0xB06A — our advertisement was accepted, or refused with a code.
pub fn on_form_acks(
    mut created: MessageReader<PartyMatchCreationResponse>,
    mut edited: MessageReader<PartyMatchEditedResponse>,
    mut state: ResMut<PartyMatchState>,
    mut log: Option<ResMut<SystemMessageLog>>,
    mut toasts: Option<MessageWriter<ShowToast>>,
    mut reload: MessageWriter<ReloadMatchList>,
    tables: Option<Res<Tables>>,
) {
    let strings = tables.as_deref().map(|t| &t.ui_strings);
    for message in created.read() {
        if message.result == 1 {
            state.dialog = MatchDialog::None;
            // The echoed record names the listing we just made. It is the only
            // way to recognise our own row before anyone joins, because the
            // server raises no party — and so no leader name — for a solo
            // registration.
            state.own_listing = message.entry.as_ref().map(|entry| entry.party_number);
            reload.write(ReloadMatchList);
            notice(&mut toasts, strings, REGISTERED);
        } else {
            report(
                &mut log,
                message.error_code,
                "registration",
                strings.as_deref(),
            );
        }
    }
    for message in edited.read() {
        if message.result == 1 {
            state.dialog = MatchDialog::None;
            state.own_listing = message.entry.as_ref().map(|entry| entry.party_number);
            reload.write(ReloadMatchList);
            notice(&mut toasts, strings, CHANGED);
        } else {
            report(&mut log, message.error_code, "change", strings.as_deref());
        }
    }
}

/// 0xB06B — the withdrawal.
pub fn on_delete_ack(
    mut reader: MessageReader<PartyMatchDeleteResponse>,
    mut state: ResMut<PartyMatchState>,
    mut log: Option<ResMut<SystemMessageLog>>,
    mut toasts: Option<MessageWriter<ShowToast>>,
    tables: Option<Res<Tables>>,
) {
    let strings = tables.as_deref().map(|t| &t.ui_strings);
    for message in reader.read() {
        if message.result == 1 {
            if let Some(number) = message.number {
                state.entries.retain(|entry| entry.number != number);
                if state.selected == Some(number) {
                    state.selected = None;
                }
                // The listing we were tracking is gone. Only give up the key
                // when the withdrawal names *our* number — the board can
                // watch somebody else's row disappear.
                if state.own_listing == Some(number) {
                    state.own_listing = None;
                }
            }
            notice(&mut toasts, strings, DELETED);
        } else {
            report(&mut log, message.error_code, "deletion", strings.as_deref());
        }
    }
}

/// Tell `text` as a notice over the world, where the original does
/// [F OpenVSRO, e404152d5: CGInterface::ShowNotificationIfNonEmpty]. The rest of the client
/// takes a toast of the warning kind for that.
pub(super) fn notice(
    toasts: &mut Option<MessageWriter<ShowToast>>,
    strings: Option<&ClientUiStrings>,
    (key, english): Text,
) {
    let text = strings.map_or(english, |strings| strings.get_or(key, english));
    match toasts {
        Some(toasts) => _ = toasts.write(ShowToast::new(ToastKind::Warning, text)),
        None => info!("party match (headless): {text}"),
    }
}

/// Whether the player is in a party that somebody else leads. Only when both ids are known:
/// a refusal that is wrong is worse than none, and the server says no as well.
pub fn member_of_other_party(roster: &PartyRoster) -> bool {
    let ids = roster.master_join_id.zip(roster.own_join_id);
    roster.is_active() && ids.is_some_and(|(master, own)| master != own)
}

/// Tell one failure as a system message of the party's class, when there is a log for it.
///
/// `SystemMessageLog` is optional for the same reason the party acks make it
/// optional: the headless netcheck harness builds no HUD, and Bevy does not
/// skip a system whose `ResMut` is missing — it panics the schedule.
fn report(
    log: &mut Option<ResMut<SystemMessageLog>>,
    code: Option<u16>,
    verb: &str,
    strings: Option<&ClientUiStrings>,
) {
    // Same rule as the party acks: the original prints the key its jump table
    // names, and nothing at all for the codes it routes to its empty branch.
    let Some(key) = code.and_then(party_error_key) else {
        warn!(
            "party match: {verb} failed with a code the original does not report (code {})",
            code.map(|c| c.to_string())
                .unwrap_or_else(|| "none".to_string())
        );
        return;
    };
    let text = resolve_error_text(key, strings);
    match log {
        Some(log) => log.push(SystemMessageLine {
            class: Some(SystemMessageClass::Party),
            text,
        }),
        None => info!("party match (headless): {text}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::net::out::queued;
    use packets::agent::party::{
        PartyData, PartyMatchForm, PartyMatchListPage, PartyMemberCore, PartyMemberMask,
        PartySetup, PARTY_PURPOSE_HUNTING,
    };

    fn entry(number: u32, name: &str, level_min: u8, members: u8) -> PartyMatchEntry {
        PartyMatchEntry {
            number,
            registered_at: 0,
            master_name: name.to_string(),
            race_type: 0,
            member_count: members,
            setup: PartySetup::EXP_SHARED,
            purpose: PARTY_PURPOSE_HUNTING,
            level_min,
            level_max: 140,
            title: format!("t{number}"),
        }
    }

    /// Traders and hunters may only trade, thieves have a purpose of their own, and who wears no
    /// suit has the other two. A form starts with the first that is open.
    #[test]
    fn the_suit_says_what_a_party_may_be_for() {
        for (suit, open) in [
            (None, vec![PARTY_PURPOSE_HUNTING, PARTY_PURPOSE_QUEST]),
            (Some(Job::Trader), vec![PARTY_PURPOSE_TRADER]),
            (Some(Job::Hunter), vec![PARTY_PURPOSE_TRADER]),
            (Some(Job::Thief), vec![PARTY_PURPOSE_THIEF]),
        ] {
            let purposes: Vec<u8> = (0..4).filter(|purpose| is_open(*purpose, suit)).collect();
            assert_eq!(purposes, open, "{suit:?}");
            assert_eq!(MatchForm::new(suit).purpose, open[0], "{suit:?}");
        }
    }

    /// A change starts with what the entry says, but for a purpose that the suit closes.
    #[test]
    fn a_change_starts_with_the_entry() {
        let entry = entry(7, "Alice", 10, 1);
        for (suit, purpose) in [
            (None, PARTY_PURPOSE_HUNTING),
            (Some(Job::Thief), PARTY_PURPOSE_THIEF),
        ] {
            let form = MatchForm::of(&entry, suit);
            assert_eq!(form.purpose, purpose);
            assert_eq!((form.level_min, form.level_max), (10, 140));
            assert_eq!(form.title, "t7");
        }
    }

    fn state_with(entries: Vec<PartyMatchEntry>) -> PartyMatchState {
        PartyMatchState {
            entries,
            ..Default::default()
        }
    }

    /// The default order is the server's, untouched — the board is a view of
    /// one page and "no sort" has to mean exactly that.
    #[test]
    fn the_default_order_is_the_wire_order() {
        let state = state_with(vec![entry(3, "C", 20, 2), entry(1, "A", 10, 4)]);
        let numbers: Vec<u32> = state.sorted().iter().map(|e| e.number).collect();
        assert_eq!(numbers, vec![3, 1]);
    }

    /// A header click sorts; the same header again flips direction; a different
    /// header starts ascending again.
    #[test]
    fn clicking_a_header_sorts_then_flips() {
        let mut state = state_with(vec![entry(3, "C", 20, 2), entry(1, "A", 10, 4)]);

        state.sort_by(MatchSort::Number);
        assert_eq!(
            state.sorted().iter().map(|e| e.number).collect::<Vec<_>>(),
            vec![1, 3]
        );

        state.sort_by(MatchSort::Number);
        assert!(state.descending);
        assert_eq!(
            state.sorted().iter().map(|e| e.number).collect::<Vec<_>>(),
            vec![3, 1]
        );

        state.sort_by(MatchSort::Name);
        assert!(!state.descending, "a new column starts ascending");
        assert_eq!(
            state
                .sorted()
                .iter()
                .map(|e| e.master_name.as_str())
                .collect::<Vec<_>>(),
            vec!["A", "C"]
        );
    }

    /// Sorting must not disturb the page itself, or "back to wire order" and
    /// any later page comparison would be impossible.
    #[test]
    fn sorting_leaves_the_server_page_untouched() {
        let mut state = state_with(vec![entry(3, "C", 20, 2), entry(1, "A", 10, 4)]);
        state.sort_by(MatchSort::Number);
        let _ = state.sorted();
        assert_eq!(state.entries[0].number, 3, "the page is still the page");

        state.sort = MatchSort::Wire;
        assert_eq!(
            state.sorted().iter().map(|e| e.number).collect::<Vec<_>>(),
            vec![3, 1]
        );
    }

    /// The board de-duplicates by number, because a real vSRO server sends a
    /// page with `party_count = 2` listing the SAME entry twice
    /// (`packet_dump/0xb06c.log`). The wire format allows it, so this is not
    /// defensive coding — it is the capture.
    #[test]
    fn a_page_listing_one_party_twice_draws_it_once() {
        let mut app = App::new();
        app.init_resource::<PartyMatchState>()
            .add_message::<PartyMatchListResponse>()
            .add_systems(Update, on_match_list);

        app.world_mut().write_message(PartyMatchListResponse {
            result: 1,
            error_code: None,
            page: Some(PartyMatchListPage {
                page_count: 1,
                page_index: 0,
                party_count: 2,
                parties: vec![entry(3, "priavte", 1, 1), entry(3, "priavte", 1, 1)],
            }),
        });
        app.update();

        let state = app.world().resource::<PartyMatchState>();
        assert_eq!(state.entries.len(), 1, "the duplicate row survived");
        assert_eq!(state.entries[0].number, 3);
    }

    /// Our own party pins to the top under EVERY sort, including descending —
    /// the tint and the position have to agree wherever the player looks.
    #[test]
    fn our_own_party_pins_to_the_top_under_every_sort() {
        let mut state = state_with(vec![
            entry(1, "Alice", 10, 2),
            entry(2, "Bob", 20, 3),
            entry(3, "Carol", 30, 4),
        ]);
        state.own_party_master = Some("Carol".into());

        for sort in [
            MatchSort::Wire,
            MatchSort::Number,
            MatchSort::Name,
            MatchSort::Level,
            MatchSort::Members,
        ] {
            for descending in [false, true] {
                state.sort = sort;
                state.descending = descending;
                let rows = state.sorted();
                assert_eq!(
                    rows[0].number, 3,
                    "own party lost the top under {sort:?} descending={descending}"
                );
                assert_eq!(rows.len(), 3, "pinning must not drop or duplicate a row");
            }
        }
        assert!(state.is_own_party(&entry(3, "Carol", 30, 4)));
        assert!(!state.is_own_party(&entry(1, "Alice", 10, 2)));
    }

    /// Being in no party at all pins nothing.
    #[test]
    fn no_own_party_leaves_the_order_alone() {
        let state = state_with(vec![entry(1, "Alice", 10, 2), entry(2, "Bob", 20, 3)]);
        assert_eq!(state.own_party_master, None);
        assert_eq!(
            state.sorted().iter().map(|e| e.number).collect::<Vec<_>>(),
            vec![1, 2]
        );
    }

    /// The selected row is found by number in the order actually drawn, not by
    /// the index the entry had on the wire — sorting reorders the rows and
    /// pinning moves one to the front, so those two disagree in general.
    #[test]
    fn the_selection_follows_the_row_it_is_drawn_in() {
        let mut state = state_with(vec![
            entry(1, "Alice", 10, 2),
            entry(2, "Bob", 20, 3),
            entry(3, "Carol", 30, 4),
        ]);

        // wire order: Carol is row 2
        state.selected = Some(3);
        assert_eq!(state.selected_row(&state.sorted()), Some(2));

        // reversed: Carol is row 0
        state.sort = MatchSort::Number;
        state.descending = true;
        assert_eq!(state.selected_row(&state.sorted()), Some(0));

        // pinned to the top as our own party, under that same descending sort
        state.own_party_master = Some("Alice".into());
        state.selected = Some(1);
        assert_eq!(state.selected_row(&state.sorted()), Some(0));
        // ...and Carol has been pushed down by the pin
        state.selected = Some(3);
        assert_eq!(state.selected_row(&state.sorted()), Some(1));

        // nothing selected, and a selection that left the page
        state.selected = None;
        assert_eq!(state.selected_row(&state.sorted()), None);
        state.selected = Some(99);
        assert_eq!(state.selected_row(&state.sorted()), None);
    }

    /// The regression guard for the defect itself: the roster's `party_number`
    /// and a listing's `number` are **different id spaces**, so a row whose
    /// number happens to equal our party's must not be taken for ours. A
    /// capture has the roster at party 9 while our own listing is number 5.
    #[test]
    fn a_matching_number_is_not_what_makes_a_row_ours() {
        let mut state = state_with(vec![entry(9, "Stranger", 10, 2), entry(5, "Ahri", 20, 3)]);
        // in a party led by "Ahri", whose party_number (0x3065) is 9
        state.own_party_master = Some("Ahri".into());

        assert!(!state.is_own_party(&entry(9, "Stranger", 10, 2)));
        assert!(state.is_own_party(&entry(5, "Ahri", 20, 3)));
        assert_eq!(state.sorted()[0].number, 5);
    }

    /// The defect the name key could not reach: the server raises **no party**
    /// for a solo registration, so there is no leader to name and nothing to
    /// match on until somebody joins. The ack's own number is what identifies
    /// the listing in the meantime.
    #[test]
    fn our_listing_is_ours_before_anyone_has_joined() {
        let mut app = App::new();
        app.init_resource::<PartyMatchState>()
            .add_message::<PartyMatchCreationResponse>()
            .add_message::<PartyMatchEditedResponse>()
            .add_message::<PartyMatchDeleteResponse>()
            .add_message::<ReloadMatchList>()
            .add_systems(Update, (on_form_acks, on_delete_ack));
        app.world_mut()
            .resource_mut::<PartyMatchState>()
            .entries
            .push(entry(6, "priavte", 1, 1));

        app.world_mut().write_message(PartyMatchCreationResponse {
            result: 1,
            entry: Some(PartyMatchForm {
                party_number: 6,
                unknown: 0,
                setup: PartySetup::EXP_SHARED,
                purpose: PARTY_PURPOSE_HUNTING,
                level_min: 1,
                level_max: 140,
                title: String::new(),
            }),
            error_code: None,
        });
        app.update();

        let state = app.world().resource::<PartyMatchState>();
        assert_eq!(state.own_listing, Some(6));
        assert_eq!(
            state.own_party_master, None,
            "there is no party, so no leader — the point of the second key"
        );
        assert!(state.is_own_party(&entry(6, "priavte", 1, 1)));
        assert!(!state.is_own_party(&entry(7, "somebody", 1, 1)));

        // withdrawing it gives the key up again...
        app.world_mut().write_message(PartyMatchDeleteResponse {
            result: 1,
            number: Some(6),
            error_code: None,
        });
        app.update();
        assert_eq!(app.world().resource::<PartyMatchState>().own_listing, None);
    }

    /// ...but somebody else's withdrawal does not. The board watches every
    /// row disappear, only one of them is ours.
    #[test]
    fn another_listing_going_away_leaves_our_key_alone() {
        let mut app = App::new();
        app.init_resource::<PartyMatchState>()
            .add_message::<PartyMatchDeleteResponse>()
            .add_systems(Update, on_delete_ack);
        app.world_mut()
            .resource_mut::<PartyMatchState>()
            .own_listing = Some(6);

        app.world_mut().write_message(PartyMatchDeleteResponse {
            result: 1,
            number: Some(7),
            error_code: None,
        });
        app.update();
        assert_eq!(
            app.world().resource::<PartyMatchState>().own_listing,
            Some(6)
        );
    }

    /// The leader's name comes off the roster the same way the roster page
    /// finds the crown, and stays `None` when the server has not named one —
    /// no tint beats tinting somebody else's row.
    #[test]
    fn the_own_party_master_is_the_rosters_leader() {
        let mut app = App::new();
        app.init_resource::<PartyMatchState>()
            .init_resource::<PartyRoster>()
            .add_systems(Update, sync_own_party_master);

        let leader = |id: u32, name: &str| PartyMemberCore {
            presence: PartyMemberMask::MEMBER_ID | PartyMemberMask::NAME,
            member_id: Some(id),
            name: Some(name.to_string()),
            ..Default::default()
        };

        // no party -> nothing
        app.update();
        assert_eq!(
            app.world().resource::<PartyMatchState>().own_party_master,
            None
        );

        // a party whose leader the server named
        app.world_mut()
            .resource_mut::<PartyRoster>()
            .apply_data(&PartyData {
                presence: 0x03,
                party_number: 9,
                master_join_id: Some(4),
                setup: Some(0),
                member_count: Some(2),
                members: vec![leader(4, "priavte"), leader(1, "Ahri")],
            });
        app.update();
        assert_eq!(
            app.world().resource::<PartyMatchState>().own_party_master,
            Some("priavte".to_string())
        );

        // a leader the roster cannot name resolves to nothing at all
        app.world_mut()
            .resource_mut::<PartyRoster>()
            .apply_data(&PartyData {
                presence: 0x03,
                party_number: 9,
                master_join_id: Some(99),
                setup: Some(0),
                member_count: Some(1),
                members: vec![leader(1, "Ahri")],
            });
        app.update();
        assert_eq!(
            app.world().resource::<PartyMatchState>().own_party_master,
            None
        );
    }

    /// Every answer ends the wait and leaves any other dialog alone. The leader's yes is a notice,
    /// everything else a line.
    #[test]
    fn every_answer_ends_the_wait() {
        let form = || MatchDialog::Register { editing: None };
        let wait = || MatchDialog::JoinProgress {
            number: 3,
            elapsed: 1.0,
        };
        let refused = (2, None, Some(0x2C1C));
        let answers = [
            ((1, Some(JOIN_REFUSED), None), 1),
            ((1, Some(JOIN_ACCEPTED), None), 0),
            ((1, Some(JOIN_UNANSWERED), None), 1),
            (refused, 1),
        ];
        for ((result, join_result, error_code), lines) in answers {
            for (dialog, after) in [(wait(), MatchDialog::None), (form(), form())] {
                let mut app = App::new();
                app.init_resource::<PartyMatchState>()
                    .init_resource::<SystemMessageLog>()
                    .add_message::<PartyMatchJoinAck>()
                    .add_message::<ShowToast>()
                    .add_systems(Update, on_join_ack);
                app.world_mut().resource_mut::<PartyMatchState>().dialog = dialog;
                app.world_mut().write_message(PartyMatchJoinAck {
                    result,
                    join_result,
                    error_code,
                });
                app.update();
                assert_eq!(app.world().resource::<PartyMatchState>().dialog, after);
                assert_eq!(app.world().resource::<SystemMessageLog>().len(), lines);
            }
        }
    }

    /// What went well is a notice over the world, a refusal is a line of the party's class and no
    /// notice, and the leader's yes is told as well.
    #[test]
    fn the_board_tells_what_came_of_a_request() {
        let mut app = App::new();
        app.init_resource::<PartyMatchState>()
            .init_resource::<SystemMessageLog>()
            .add_message::<PartyMatchCreationResponse>()
            .add_message::<PartyMatchEditedResponse>()
            .add_message::<PartyMatchDeleteResponse>()
            .add_message::<PartyMatchJoinAck>()
            .add_message::<ReloadMatchList>()
            .add_message::<ShowToast>()
            .add_systems(Update, (on_form_acks, on_delete_ack, on_join_ack));
        let notices = |app: &mut App| {
            let mut toasts = app.world_mut().resource_mut::<Messages<ShowToast>>();
            toasts.drain().count()
        };
        let world = app.world_mut();
        world.write_message(PartyMatchCreationResponse {
            result: 1,
            entry: None,
            error_code: None,
        });
        world.write_message(PartyMatchJoinAck {
            result: 1,
            join_result: Some(JOIN_ACCEPTED),
            error_code: None,
        });
        app.update();
        assert_eq!(notices(&mut app), 2);
        assert!(app.world().resource::<SystemMessageLog>().is_empty());

        app.world_mut().write_message(PartyMatchCreationResponse {
            result: 2,
            entry: None,
            error_code: Some(0x2C1B),
        });
        app.update();
        assert_eq!(notices(&mut app), 0);
        assert_eq!(app.world().resource::<SystemMessageLog>().len(), 1);
    }

    /// A board whose auto search has asked the first of `numbers`; the rest wait.
    fn with_search(numbers: &[u32]) -> App {
        let mut app = App::new();
        app.init_resource::<PartyMatchState>()
            .init_resource::<SystemMessageLog>()
            .init_resource::<PartyRoster>()
            .add_message::<PartyMatchJoinAck>()
            .add_message::<ShowToast>()
            .add_systems(Update, on_join_ack);
        let (connection, _peer) = SilkroadConnection::loopback();
        app.world_mut().spawn((connection, AgentConnection));
        let mut state = app.world_mut().resource_mut::<PartyMatchState>();
        state.auto = AutoQueue::new(numbers.to_vec());
        state.auto.next_entry();
        app
    }

    /// What the client sends when the server answers the request, in frames.
    fn answered(app: &mut App, result: u8, join_result: Option<u16>) -> Vec<(u16, Vec<u8>)> {
        let error_code = join_result.is_none().then_some(0x2C1C);
        app.world_mut().write_message(PartyMatchJoinAck {
            result,
            join_result,
            error_code,
        });
        app.update();
        queued::<AgentConnection>(app.world_mut())
    }

    fn last_line(app: &App) -> Option<String> {
        let log = app.world().resource::<SystemMessageLog>();
        log.iter().last().map(|line| line.text.clone())
    }

    /// A no, no reply and an error each ask the next entry of the search.
    #[test]
    fn every_answer_but_a_yes_asks_the_next_entry() {
        for (result, join_result) in [
            (1, Some(JOIN_REFUSED)),
            (1, Some(JOIN_UNANSWERED)),
            (2, None),
        ] {
            let mut app = with_search(&[7, 8]);
            let sent = answered(&mut app, result, join_result);
            assert_eq!(sent, [(0x706D, vec![8, 0, 0, 0])]);
            assert!(app.world().resource::<PartyMatchState>().auto.is_active());
            assert_eq!(last_line(&app).as_deref(), Some(AUTO_PROGRESS.1));
        }
    }

    /// A yes ends the search with entries still waiting.
    #[test]
    fn a_yes_ends_the_search() {
        let mut app = with_search(&[7, 8]);
        assert!(answered(&mut app, 1, Some(JOIN_ACCEPTED)).is_empty());
        assert!(!app.world().resource::<PartyMatchState>().auto.is_active());

        assert!(answered(&mut app, 1, Some(JOIN_REFUSED)).is_empty());
    }

    /// After the last no the search is over, and the player is told that no party took them in.
    #[test]
    fn the_last_no_says_that_no_party_took_the_player_in() {
        let mut app = with_search(&[7]);
        assert!(answered(&mut app, 1, Some(JOIN_REFUSED)).is_empty());
        assert!(!app.world().resource::<PartyMatchState>().auto.is_active());
        assert_eq!(last_line(&app).as_deref(), Some(AUTO_FAILURE.1));
    }

    /// A player who has come into a party meanwhile is not asked for again.
    #[test]
    fn a_party_joined_meanwhile_ends_the_search() {
        let mut app = with_search(&[7, 8]);
        let mut roster = app.world_mut().resource_mut::<PartyRoster>();
        roster.members.push(PartyMemberCore::default());
        assert!(answered(&mut app, 1, Some(JOIN_REFUSED)).is_empty());
        assert!(!app.world().resource::<PartyMatchState>().auto.is_active());
    }

    /// The search starts only for a player who has no entry of their own, is in no party, has a
    /// level, and sees parties on the page.
    #[test]
    fn the_auto_search_starts_only_where_the_original_lets_it() {
        let mut state = state_with(vec![entry(1, "A", 10, 4)]);
        assert!(state.can_auto_match(false, 50));
        assert!(!state.can_auto_match(true, 50), "in a party");
        assert!(!state.can_auto_match(false, 0), "no level");

        state.own_listing = Some(1);
        assert!(!state.can_auto_match(false, 50), "an entry of their own");
        state.own_listing = None;

        state.auto = AutoQueue::new(vec![1]);
        state.auto.next_entry();
        assert!(!state.can_auto_match(false, 50), "a search under way");
        state.auto.stop();

        state.entries.clear();
        assert!(!state.can_auto_match(false, 50), "nothing on the page");
    }

    /// The sharing comes from the form, the bit for who may invite from the player's own mode.
    #[test]
    fn the_wanted_mode_takes_the_sharing_from_the_form() {
        let own = PartySetup(PartySetup::EXP_SHARED | PartySetup::ANYONE_CAN_INVITE);
        let mut form = MatchForm::default();
        assert_eq!(form.wanted_setup(own), PartySetup::ANYONE_CAN_INVITE);

        form.item_shared = true;
        assert_eq!(
            form.wanted_setup(own),
            PartySetup::ITEM_SHARED | PartySetup::ANYONE_CAN_INVITE
        );

        form.exp_shared = true;
        assert_eq!(
            form.wanted_setup(PartySetup::default()),
            PartySetup::EXP_SHARED | PartySetup::ITEM_SHARED
        );
    }

    /// Nobody refuses the entry of a leader, or of a player whose party we cannot read.
    #[test]
    fn only_a_known_other_leader_refuses_the_entry() {
        let party = |master, own| PartyRoster {
            master_join_id: master,
            own_join_id: own,
            members: vec![PartyMemberCore::default()],
            ..Default::default()
        };
        assert!(member_of_other_party(&party(Some(1), Some(2))));
        assert!(!member_of_other_party(&party(Some(2), Some(2))));
        assert!(!member_of_other_party(&party(None, Some(2))));
        assert!(!member_of_other_party(&party(Some(1), None)));
        assert!(!member_of_other_party(&PartyRoster::default()));
    }

    /// An empty answer clears the board. Leaving the previous page up would
    /// show parties the server just said are not there.
    #[test]
    fn an_empty_page_clears_the_board() {
        let mut app = App::new();
        app.init_resource::<PartyMatchState>()
            .add_message::<PartyMatchListResponse>()
            .add_systems(Update, on_match_list);

        app.world_mut().resource_mut::<PartyMatchState>().entries = vec![entry(1, "A", 10, 4)];
        app.world_mut().write_message(PartyMatchListResponse {
            result: 1,
            error_code: None,
            page: Some(PartyMatchListPage {
                page_count: 0,
                page_index: 0,
                party_count: 0,
                parties: vec![],
            }),
        });
        app.update();

        let state = app.world().resource::<PartyMatchState>();
        assert!(state.entries.is_empty());
        assert_eq!(state.page_count, 0);
    }

    /// A populated page replaces the board and keeps the server's paging.
    #[test]
    fn a_populated_page_replaces_the_board() {
        let mut app = App::new();
        app.init_resource::<PartyMatchState>()
            .add_message::<PartyMatchListResponse>()
            .add_systems(Update, on_match_list);

        app.world_mut().write_message(PartyMatchListResponse {
            result: 1,
            error_code: None,
            page: Some(PartyMatchListPage {
                page_count: 3,
                page_index: 1,
                party_count: 2,
                parties: vec![entry(7, "G", 30, 1), entry(8, "H", 40, 2)],
            }),
        });
        app.update();

        let state = app.world().resource::<PartyMatchState>();
        assert_eq!(state.entries.len(), 2);
        assert_eq!((state.page_index, state.page_count), (1, 3));
    }

    /// A selection that the new page no longer contains is dropped, so the six
    /// actions cannot fire at a party that is not on screen.
    #[test]
    fn a_selection_that_left_the_page_is_cleared() {
        let mut app = App::new();
        app.init_resource::<PartyMatchState>()
            .add_message::<PartyMatchListResponse>()
            .add_systems(Update, on_match_list);
        app.world_mut().resource_mut::<PartyMatchState>().selected = Some(42);

        app.world_mut().write_message(PartyMatchListResponse {
            result: 1,
            error_code: None,
            page: Some(PartyMatchListPage {
                page_count: 1,
                page_index: 0,
                party_count: 1,
                parties: vec![entry(7, "G", 30, 1)],
            }),
        });
        app.update();

        assert_eq!(app.world().resource::<PartyMatchState>().selected, None);
    }

    /// A withdrawn entry leaves the board; a refused withdrawal does not.
    #[test]
    fn the_delete_ack_removes_only_on_success() {
        let mut app = App::new();
        app.init_resource::<PartyMatchState>()
            .add_message::<PartyMatchDeleteResponse>()
            .add_systems(Update, on_delete_ack);
        app.world_mut().resource_mut::<PartyMatchState>().entries =
            vec![entry(7, "G", 30, 1), entry(8, "H", 40, 2)];

        app.world_mut().write_message(PartyMatchDeleteResponse {
            result: 2,
            number: None,
            error_code: Some(11292),
        });
        app.update();
        assert_eq!(app.world().resource::<PartyMatchState>().entries.len(), 2);

        app.world_mut().write_message(PartyMatchDeleteResponse {
            result: 1,
            number: Some(7),
            error_code: None,
        });
        app.update();
        let state = app.world().resource::<PartyMatchState>();
        assert_eq!(state.entries.len(), 1);
        assert_eq!(state.entries[0].number, 8);
    }
}
