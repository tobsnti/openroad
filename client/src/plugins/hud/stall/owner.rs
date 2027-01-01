//! Owner half of the player stall (#781): open a titled stall, switch it
//! between selling and modifying, and close it again.
//!
//! Idea, and it is the same one the buyer half runs on (`net.rs`): the server
//! owns the stall. Nothing here mutates [`StallState`] optimistically —
//! `0x70B1` create, `0x70BA` update and `0x70B2` destroy each leave the window
//! exactly as it was until the matching ack (`0xB0B1` / `0xB0BA` / `0xB0B2`)
//! says otherwise. The one thing we hold locally is the title we *asked* for,
//! parked in [`RequestedStallTitle`] until the create ack accepts it, because
//! `0xB0B1` does not echo it back.
//!
//! **Entry point: the `/Stall` chat command.** `docs/re/systems/stall.md` §3
//! "Open (seller)" gives create as `0x70B1{title}` and nothing else, and the
//! original's own vocabulary already has the command
//! (`UIIT_STT_CHAT_COMMAND_STREETSTORE` = `/Stall`, textuisystem L669), which
//! `chat/input.rs` listed as unsupported purely because no request path
//! existed. It exists now, so the command is wired rather than answered with
//! `UIIT_CHATERR_INVALID_COMMAND` — that is the rule that file states for
//! itself.
//!
//! What the owner asks for elsewhere is answered here too: the stock (`stock.rs`),
//! the title and the greeting (`wording.rs`).

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use packets::agent::stall::{
    EntityStallDestroy, EntityStallTitleUpdate, StallCreateRequest, StallCreateResponse,
    StallDestroyResponse, StallUpdateAck, StallUpdateRequest, StallUpdateResponse,
};
use packets::agent::stall_network::stall_network_entry;

use crate::core::chat::{Case, ChatCommand, ChatCommandUsed};
use crate::core::hands::Hands;
use crate::net::out::NetOut;
use crate::plugins::capes::OutfitChange;
use crate::plugins::error_text::Refusal;
use crate::plugins::foes::WornSuit;
use crate::plugins::hud::alchemy::model::AlchemyState;
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::stall::model::{StallRow, StallState, StallTradingState};
use crate::plugins::hud::stall::net::{report_refusal, rows_to_slots};
use crate::plugins::hud::stall::network_question::{put_on_sale, NetworkQuestion};
use crate::plugins::hud::stall::ui::STALL_SLOTS;
use crate::plugins::hud::stall::wording::{StallText, StallWording};
use crate::plugins::hud::toast::{ShowToast, ToastKind};
use crate::plugins::net::entities::NetworkId;
use crate::plugins::player::Player;
use crate::plugins::player_place::PlayerPlace;
use crate::plugins::textdata::{item_name, Tables};

/// The stall is to open, from the menu or from `/Stall [title]`.
#[derive(Message, Debug, Clone, PartialEq)]
pub struct OpenStallCommand {
    /// Without one the player is asked for it first.
    pub title: Option<String>,
}

/// `UIIT_STT_CHAT_COMMAND_STREETSTORE`, textuisystem L669: `/Stall [title]`.
pub(crate) const STALL_COMMAND: ChatCommand = ChatCommand {
    words: &["/Stall"],
    case: Case::Exact,
};

/// `/Stall` typed in the chat opens the stall as the menu does.
pub(crate) fn stall_by_chat(
    mut used: MessageReader<ChatCommandUsed>,
    mut openings: MessageWriter<OpenStallCommand>,
) {
    for used in used.read().filter(|used| STALL_COMMAND.owns(used)) {
        let title = used.rest();
        let title = (!title.is_empty()).then_some(title);
        openings.write(OpenStallCommand { title });
    }
}

/// The title we asked for, held until `0xB0B1` accepts it. `0xB0B1` is
/// `{result}` (+ an error tail) and echoes no title, so without this the
/// window would open nameless — and applying it before the ack would show a
/// title the server may have refused.
#[derive(Resource, Debug, Default, Clone, PartialEq)]
pub struct RequestedStallTitle(pub Option<String>);

/// `UIIT_STT_STALL_DEFAULT_OWNERMSG`, the note visitors read when the owner has
/// not written one; `%s` is the owner's name.
const DEFAULT_NOTE_KEY: &str = "UIIT_STT_STALL_DEFAULT_OWNERMSG";
const DEFAULT_NOTE_FALLBACK: &str = "Welcome to [%s]'s stall.";

/// Fill the single `%s` of a vanilla default, title or note, with the owner's
/// name.
pub fn default_stall_title(template: &str, owner_name: &str) -> String {
    template.replacen("%s", owner_name, 1)
}

/// The codes of what the client knows keeps the player from a stall, in the order in which the
/// original asks for them before it asks for a title [F OpenVSRO, e404152d5: `CGInterface`]:
/// the suit of a job, the box of alchemy, the change of what it wears.
const IN_A_SUIT: u16 = 0x3C3B;
const ALCHEMY_OPEN: u16 = 0x5416;
const CHANGING: u16 = 0x1834;

/// What the client knows that keeps the player from a stall, which it asks before it asks for
/// a title; the server refuses the first alone.
#[derive(SystemParam)]
pub struct MayOpen<'w, 's> {
    player: Query<'w, 's, (Has<WornSuit>, Has<OutfitChange>), With<Player>>,
    alchemy: Res<'w, AlchemyState>,
    hands: Option<Res<'w, Hands>>,
    refusals: MessageWriter<'w, Refusal>,
}

impl MayOpen<'_, '_> {
    /// Whether the player may be asked for a title; if it may not, it is told why. Only of its
    /// busy hands the original says nothing.
    fn ask(&mut self) -> bool {
        let (suit, changes) = self.player.single().unwrap_or_default();
        let refused = if suit {
            Refusal::Stall(IN_A_SUIT)
        } else if self.alchemy.open {
            Refusal::Stall(ALCHEMY_OPEN)
        } else if changes {
            Refusal::ItemOperation(CHANGING)
        } else {
            return self.hands.as_deref().is_none_or(Hands::are_free);
        };
        self.refusals.write(refused);
        false
    }
}

/// `0x70B1` — open a stall under this title. Without one, ask for it first; the
/// answer comes back here (`wording.rs`).
pub fn on_open_stall_command(
    mut reader: MessageReader<OpenStallCommand>,
    out: NetOut,
    state: Res<StallState>,
    mut requested: ResMut<RequestedStallTitle>,
    mut wording: ResMut<StallWording>,
    mut toasts: MessageWriter<ShowToast>,
    mut may: MayOpen,
) {
    for command in reader.read() {
        if state.owner {
            warn!("stall: /Stall while a stall is already open — ignored");
            toasts.write(ShowToast::new(ToastKind::Warning, "Stall: already open"));
            continue;
        }
        if !may.ask() {
            continue;
        }
        let Some(title) = command.title.clone() else {
            wording.0 = Some(StallText::Opening);
            continue;
        };
        info!("stall: opening a stall titled {title:?} (0x70B1)");
        requested.0 = Some(title.clone());
        out.send(StallCreateRequest { title });
    }
}

/// `0xB0B1` — the create ack. The window becomes ours only here. The note goes
/// out right behind it, as the original's client sends it with the first title
/// [F OpenVSRO, 3fd41c714]; the greeting shows with its `0xB0BA`.
#[allow(clippy::too_many_arguments)]
pub fn on_stall_create_response(
    mut reader: MessageReader<StallCreateResponse>,
    out: NetOut,
    vitals: Res<PlayerVitals>,
    tables: Res<Tables>,
    own: Query<&NetworkId, With<Player>>,
    mut state: ResMut<StallState>,
    mut requested: ResMut<RequestedStallTitle>,
    mut refusals: MessageWriter<Refusal>,
    mut toasts: MessageWriter<ShowToast>,
) {
    for response in reader.read() {
        if response.result != 1 {
            match response.error_code {
                Some(code) => report_refusal("create", code, &mut refusals),
                None => {
                    let text = "Stall: could not open the stall";
                    warn!("stall: create refused — {text}");
                    toasts.write(ShowToast::new(ToastKind::Warning, text));
                }
            }
            requested.0 = None;
            continue;
        }
        let title = requested.0.take().unwrap_or_default();
        info!("stall: our stall is open, titled {title:?} (0xB0B1)");
        state.open = true;
        state.unique_id = own.iter().next().map(|id| id.0);
        state.owner = true;
        // A fresh stall starts in the owner's edit state: the original follows
        // create with the note packet and the type-5 "go on sale" only later
        // (`docs/re/systems/stall.md` §3 "Open (seller)").
        state.trading = StallTradingState::Modifying;
        state.title = title;
        state.slots = vec![None; STALL_SLOTS];
        let ui_strings = &tables.ui_strings;
        let template = ui_strings.get_or(DEFAULT_NOTE_KEY, DEFAULT_NOTE_FALLBACK);
        let note = default_stall_title(template, &vitals.name);
        out.send(StallUpdateRequest::Note { note });
    }
}

/// `0xB0B2` — the destroy ack. The window closes here, never on the click.
pub fn on_stall_destroy_response(
    mut reader: MessageReader<StallDestroyResponse>,
    mut state: ResMut<StallState>,
    mut refusals: MessageWriter<Refusal>,
    mut toasts: MessageWriter<ShowToast>,
) {
    for response in reader.read() {
        if response.result == 1 {
            info!("stall: our stall is closed (0xB0B2)");
            *state = StallState::default();
            continue;
        }
        match response.error_code {
            Some(code) => report_refusal("destroy", code, &mut refusals),
            None => {
                let text = "Stall: could not close the stall";
                warn!("stall: destroy refused — {text}");
                toasts.write(ShowToast::new(ToastKind::Warning, text));
            }
        }
    }
}

/// What an edit does to the window, apart from the system so the branching is
/// testable headless. `rows` is the caller's already-decoded row list (the
/// decode needs an item resolver, which a pure function must not carry).
pub fn apply_update_ack(
    state: &mut StallState,
    ack: &StallUpdateAck,
    rows: Option<Vec<Option<StallRow>>>,
) {
    match ack {
        StallUpdateAck::ItemUpdate {
            stall_slot,
            quantity,
            price,
            ..
        } => {
            // The ack re-states the row's own numbers; a slot the window does
            // not know about is a capacity fact refuted, not a row to invent.
            if let Some(Some(row)) = state.slots.get_mut(*stall_slot as usize) {
                row.quantity = *quantity;
                row.price = *price;
            } else {
                warn!("stall: 0xB0BA ItemUpdate for slot {stall_slot}, which holds no row");
            }
        }
        // Both re-send the WHOLE list, so it replaces the grid
        // (`docs/re/systems/stall.md` §3).
        StallUpdateAck::ItemAdded { .. } | StallUpdateAck::ItemRemoved { .. } => {
            if let Some(rows) = rows {
                state.slots = rows;
            } else {
                warn!("stall: 0xB0BA add/remove rows did not decode — grid left unchanged");
            }
        }
        StallUpdateAck::State {
            is_open,
            stall_network_result,
        } => {
            state.trading = if *is_open == 1 {
                StallTradingState::Open
            } else {
                StallTradingState::Modifying
            };
            state.in_network =
                *is_open == 1 && *stall_network_result == stall_network_entry::JOINED;
        }
        StallUpdateAck::Note { note } => state.greeting = note.clone(),
        // Type 7 carries no payload: the new title arrives on 0x30BB instead.
        StallUpdateAck::Title => {}
        StallUpdateAck::FleaMarketMode { mode } => {
            debug!("stall: flea-market mode {mode} (0xB0BA type 4)");
        }
        StallUpdateAck::Unknown { update_type, .. } => {
            warn!(
                "stall: 0xB0BA update type {update_type} is described by neither source — ignored"
            );
        }
    }
}

/// `0xB0BA` — an owner edit was applied (or refused).
pub fn on_stall_update_response(
    mut reader: MessageReader<StallUpdateResponse>,
    tables: Res<Tables>,
    mut state: ResMut<StallState>,
    mut refusals: MessageWriter<Refusal>,
) {
    let item_data = &tables.item_data;
    let names = &tables.text_names;
    for response in reader.read() {
        match response {
            StallUpdateResponse::Success(ack) => {
                if let StallUpdateAck::State {
                    stall_network_result: code @ stall_network_entry::NOT_IN_A_TOWN,
                    ..
                } = ack
                {
                    refusals.write(Refusal::Stall(*code));
                }
                let rows = response
                    .rows(item_data)
                    .map(|rows| rows_to_slots(&rows, |ref_id| item_name(item_data, names, ref_id)));
                apply_update_ack(&mut state, ack, rows);
            }
            StallUpdateResponse::Failure {
                error_code: Some(code),
                ..
            } => report_refusal("edit", *code, &mut refusals),
            StallUpdateResponse::Failure { result, .. } => {
                warn!("stall: edit refused with result {result} and no code (0xB0BA)");
            }
        }
    }
}

/// `0x30BB` — a stall was renamed: the one in the window, or another one in the
/// world, whose nameplate is `net/stall.rs`'s.
pub fn on_entity_stall_title_update(
    mut reader: MessageReader<EntityStallTitleUpdate>,
    mut state: ResMut<StallState>,
) {
    for update in reader.read() {
        if !shows(&state, update.unique_id) {
            continue;
        }
        info!("stall: it was renamed to {:?} (0x30BB)", update.title);
        state.title = update.title.clone();
    }
}

/// `0x30B9` — a stall vanished, and the window goes with it if it shows that
/// one. It is all a visitor hears of the end, and an owner hears it ahead of its
/// `0xB0B2`, or without one when it dies or is moved [F OpenVSRO, 3fd41c714].
pub fn on_entity_stall_destroy(
    mut reader: MessageReader<EntityStallDestroy>,
    mut state: ResMut<StallState>,
) {
    for destroy in reader.read() {
        if !shows(&state, destroy.unique_id) {
            continue;
        }
        info!("stall: it was closed (0x30B9)");
        *state = StallState::default();
    }
}

/// Whether the window shows the stall of the character `unique_id`.
fn shows(state: &StallState, unique_id: u32) -> bool {
    state.open && state.unique_id == Some(unique_id)
}

/// The `GDR_BTN_TRADINGSTATE` button: it is the owner's on-sale switch, and it
/// only exists for the owner — a visitor's click must not send a type-5 for
/// somebody else's stall. In a town the owner is asked about the stall network
/// before the sale starts.
pub fn on_trading_state_button(
    _: On<Activate>,
    out: NetOut,
    state: Res<StallState>,
    place: PlayerPlace,
    mut question: ResMut<NetworkQuestion>,
) {
    if !state.owner {
        return;
    }
    // The button asks for the state we are NOT in; the window flips only on
    // the 0xB0BA type-5 ack.
    match state.trading {
        StallTradingState::Modifying if place.in_a_town() => question.0 = true,
        StallTradingState::Modifying => put_on_sale(&out, stall_network_entry::NONE),
        StallTradingState::Open => {
            info!("stall: asking to go off sale (0x70BA type 5)");
            let network = match state.in_network {
                true => stall_network_entry::LEAVE,
                false => stall_network_entry::NONE,
            };
            out.send(StallUpdateRequest::State {
                is_open: 0,
                network,
            });
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::error_text::refusals_told;
    use crate::plugins::hud::stall::model::test_row;
    use bytes::Bytes;
    use packets::agent::job::Job;

    fn owned_stall() -> StallState {
        StallState {
            open: true,
            owner: true,
            title: "[Foo]'s stall.".into(),
            ..default()
        }
    }

    /// The vanilla default title is a template with one `%s`, not a sentence
    /// we compose: `[%s]'s stall.` with the owner's name in it.
    #[test]
    fn the_default_stall_title_fills_the_templates_single_placeholder() {
        assert_eq!(
            default_stall_title("[%s]'s stall.", "Foo"),
            "[Foo]'s stall."
        );
        // a template without the placeholder is used as-is, never appended to
        assert_eq!(default_stall_title("My stall", "Foo"), "My stall");
    }

    /// What the client knows keeps the player from a stall is told before it is asked for a
    /// title, the first of what the original asks for: a job suit, the box of alchemy, a change of
    /// what it wears.
    #[test]
    fn a_stall_that_cannot_open_is_refused_before_it_asks_for_a_title() {
        let cases = [
            (false, false, false, None),
            (true, true, true, Some(Refusal::Stall(0x3C3B))),
            (false, true, true, Some(Refusal::Stall(0x5416))),
            (false, false, true, Some(Refusal::ItemOperation(0x1834))),
        ];
        for (suit, alchemy, changing, told) in cases {
            let (connection, _peer) = SilkroadConnection::loopback();
            let mut app = App::new();
            app.init_resource::<StallState>()
                .init_resource::<RequestedStallTitle>()
                .init_resource::<StallWording>()
                .init_resource::<AlchemyState>()
                .add_message::<OpenStallCommand>()
                .add_message::<Refusal>()
                .add_message::<ShowToast>()
                .add_systems(Update, on_open_stall_command);
            app.world_mut().resource_mut::<AlchemyState>().open = alchemy;
            let agent = app.world_mut().spawn((connection, AgentConnection)).id();
            let mut player = app.world_mut().spawn(Player);
            if suit {
                player.insert(WornSuit(Job::Trader));
            }
            if changing {
                player.insert(OutfitChange::new(5, None));
            }
            let title = Some("Shop".to_owned());
            app.world_mut().write_message(OpenStallCommand { title });

            app.update();

            let connection = app.world().get::<SilkroadConnection>(agent).unwrap();
            let opens = told.is_none().then(|| (0x70B1, b"\x04\0Shop".to_vec()));
            assert_eq!(connection.queued(), Vec::from_iter(opens), "{told:?}");
            assert_eq!(refusals_told(&mut app), Vec::from_iter(told), "{told:?}");
        }
    }

    /// The stall is ours with the ack, under the title we asked for, and its
    /// visitors are greeted with the default note.
    #[test]
    fn a_new_stall_sends_the_default_note() {
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut app = App::new();
        app.init_resource::<StallState>()
            .init_resource::<Tables>()
            .insert_resource(RequestedStallTitle(Some("Shop".into())))
            .insert_resource(PlayerVitals {
                name: "Foo".into(),
                ..default()
            })
            .add_message::<StallCreateResponse>()
            .add_message::<Refusal>()
            .add_message::<ShowToast>()
            .add_systems(Update, on_stall_create_response);
        app.world_mut().spawn((Player, NetworkId(77)));
        let agent = app.world_mut().spawn((connection, AgentConnection)).id();
        app.world_mut().write_message(StallCreateResponse {
            result: 1,
            error_code: None,
        });

        app.update();

        let state = app.world().resource::<StallState>();
        assert!(state.open && state.owner);
        assert_eq!((state.unique_id, &*state.title), (Some(77), "Shop"));
        let connection = app.world().get::<SilkroadConnection>(agent).unwrap();
        let note = b"\x06\x19\x00Welcome to [Foo]'s stall.".to_vec();
        assert_eq!(connection.queued(), [(0x70BA, note)]);
    }

    /// Type 5 is the on-sale switch, and the window follows the SERVER's
    /// value — flipping locally on the click is what would desync a stall the
    /// server refused to open.
    #[test]
    fn the_type_five_ack_is_what_flips_the_trading_state() {
        let mut state = owned_stall();
        assert_eq!(state.trading, StallTradingState::Open);

        for (is_open, network, trading, in_network) in [
            (0, 0, StallTradingState::Modifying, false),
            (1, 0, StallTradingState::Open, false),
            (1, 1, StallTradingState::Open, true),
            (0, 0, StallTradingState::Modifying, false),
        ] {
            let ack = StallUpdateAck::State {
                is_open,
                stall_network_result: network,
            };
            apply_update_ack(&mut state, &ack, None);
            assert_eq!((state.trading, state.in_network), (trading, in_network));
        }
    }

    /// The server alone knows for certain where the town ends.
    #[test]
    fn a_stall_the_network_does_not_take_is_on_sale_and_told_why() {
        let mut app = App::new();
        app.insert_resource(owned_stall())
            .init_resource::<crate::plugins::textdata::Tables>()
            .add_message::<StallUpdateResponse>()
            .add_message::<Refusal>()
            .add_systems(Update, on_stall_update_response);
        let ack = StallUpdateResponse::try_from(Bytes::from_static(&[1, 5, 1, 0x4A, 0x3C]));
        app.world_mut()
            .write_message(ack.expect("an answer decodes"));

        app.update();

        assert_eq!(refusals_told(&mut app), [Refusal::Stall(0x3C4A)]);
        let state = app.world().resource::<StallState>();
        assert_eq!(state.trading, StallTradingState::Open);
        assert!(!state.in_network);
    }

    /// A refused edit is its code and nothing else on the wire: it is told by
    /// that code and leaves the window alone. Runs the real system on the
    /// frame's bytes.
    #[test]
    fn a_refused_edit_is_told_by_its_code_and_changes_nothing() {
        let refused = StallUpdateResponse::try_from(Bytes::from_static(&[2, 0x2B, 0x3C]));
        let mut app = App::new();
        app.insert_resource(owned_stall())
            .init_resource::<crate::plugins::textdata::Tables>()
            .add_message::<StallUpdateResponse>()
            .add_message::<Refusal>()
            .add_systems(Update, on_stall_update_response);
        app.world_mut()
            .write_message(refused.expect("a refusal decodes"));

        app.update();

        assert_eq!(refusals_told(&mut app), [Refusal::Stall(0x3C2B)]);
        assert_eq!(*app.world().resource::<StallState>(), owned_stall());
    }

    /// Add/remove re-send the whole listing, so the ack REPLACES the grid
    /// rather than merging into it — a merge would keep the row the owner
    /// just removed.
    #[test]
    fn an_item_list_ack_replaces_the_whole_grid() {
        let mut state = owned_stall();
        state.slots[0] = Some(test_row("old", 1, 10));
        let mut replacement = vec![None; STALL_SLOTS];
        replacement[4] = Some(test_row("new", 3, 99));
        let ack = StallUpdateAck::ItemAdded {
            error_code: 0,
            raw_rows: Default::default(),
        };
        apply_update_ack(&mut state, &ack, Some(replacement));
        assert!(state.slots[0].is_none(), "the old row is gone, not merged");
        assert_eq!(state.slots[4].as_ref().map(|r| r.price), Some(99));
    }

    /// Type 1 re-prices a row in place; a type 1 for an empty slot must not
    /// conjure a row out of quantity and price alone (it carries no item).
    #[test]
    fn an_item_update_ack_reprices_a_row_and_never_invents_one() {
        let mut state = owned_stall();
        state.slots[2] = Some(test_row("sword", 1, 10));
        let ack = StallUpdateAck::ItemUpdate {
            stall_slot: 2,
            quantity: 5,
            price: 4200,
            error_code: 0,
        };
        apply_update_ack(&mut state, &ack, None);
        assert_eq!(state.slots[2].as_ref().map(|r| r.price), Some(4200));
        assert_eq!(state.slots[2].as_ref().map(|r| r.quantity), Some(5));
        assert_eq!(
            state.slots[2].as_ref().map(|r| r.name.clone()),
            Some("sword".into()),
            "the ack carries no item, so the name must survive it"
        );

        let ack = StallUpdateAck::ItemUpdate {
            stall_slot: 7,
            quantity: 1,
            price: 1,
            error_code: 0,
        };
        apply_update_ack(&mut state, &ack, None);
        assert!(state.slots[7].is_none());
    }

    /// A visitor hears of the end of a stall from 0x30B9 alone, so its window
    /// closes with it. A stall closing elsewhere closes no window.
    #[test]
    fn the_window_closes_with_the_stall_it_shows() {
        let visited = StallState {
            open: true,
            unique_id: Some(77),
            ..default()
        };
        let mut app = App::new();
        app.insert_resource(visited)
            .add_message::<EntityStallDestroy>()
            .add_systems(Update, on_entity_stall_destroy);
        for (unique_id, open) in [(78, true), (77, false)] {
            app.world_mut().write_message(EntityStallDestroy {
                unique_id,
                error_code: 0x3C17,
            });
            app.update();
            assert_eq!(app.world().resource::<StallState>().open, open);
        }
    }
}
