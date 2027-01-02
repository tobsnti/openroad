//! NPC dialog session state.
//!
//! Idea: the dialog opens the moment the talk request goes out
//! (`TalkStarted`, `cursor::interactions::npcs`) — everything the window
//! shows is client-side data, and gating on the 0xB046 ack proved fragile in
//! captures (the reference server answers `02 0500` when too far and
//! `02 0b1c` when it thinks a session is already open, while a stale session
//! it never closed would otherwise lock the dialog shut). Only the storage of a
//! guild, the consigned goods and the store of a trader wait for the ack. Deselecting the NPC (Esc,
//! clicking another target) or walking away ends the session with a 0x704B close.
//! The options for the store and the storages only emit messages like
//! [`OpenStore`] — their windows consume them, keeping the dialog decoupled from
//! what the options open.
//!
//! What an NPC has to talk about only the server knows: whether there is
//! something, it says when the NPC is selected (0xB045), and each thing the NPC
//! says comes with the answers to it (0x30D4). The server ends such a talk too.

use bevy::prelude::*;

use packets::agent::prelude::{
    CloseTalkRequest, CloseTalkResponse, SelectEntityResponse, TalkResponse,
};
use packets::agent::quest::TalkMenu;

use crate::net::out::NetOut;
use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
use crate::plugins::cursor::interactions::npcs::{TalkStarted, TALK_REACH};
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::npc_dialog::arena::{ArenaManager, ArenaRound};
use crate::plugins::hud::npc_dialog::cave::CaveState;
use crate::plugins::hud::npc_dialog::flag_war::FlagWarHost;
use crate::plugins::hud::npc_dialog::taxes::NpcTax;
use crate::plugins::hud::npc_dialog::winch::WinchGate;
use crate::plugins::hud::shrine_war::told_ahead;
use crate::plugins::net::entities::{CharacterRef, Gate, NetworkId};
use crate::plugins::net::job::OwnTrade;
use crate::plugins::player::{Player, PlayerMoveOrder};
use crate::plugins::textdata::Tables;

/// The option of an NPC that has something to talk about
/// [F OpenVSRO, e404152d5].
pub const TALK: u8 = 2;
/// The option of the smiths and the traders of armor, who repair [F OpenVSRO, e404152d5].
pub const REPAIR: u8 = 0x04;
/// The option of a stable, which buys transports [F OpenVSRO, e404152d5].
pub const STABLE: u8 = 0x0B;
/// The option of an NPC for guilds [F OpenVSRO, e404152d5].
pub const GUILD: u8 = 0x0F;
/// The option of a trader for the goods of other towns [F OpenVSRO, e404152d5].
pub const TRADE: u8 = 0x0C;
/// The option of a trader who buys robbed goods too [F OpenVSRO, e404152d5].
pub const ROBBED_GOODS: u8 = 0x0D;
/// The option of the official of a fortress, who takes the applications for its war
/// [F OpenVSRO, e404152d5].
pub const FORTRESS_OFFICIAL: u8 = 0x18;
pub const FORTRESS_MANAGER: u8 = 0x17;
/// The options of the war aide, the smith and the trainer of a fortress
/// [F OpenVSRO, e404152d5].
pub const FORTRESS_AIDE: u8 = 0x19;
pub const FORTRESS_SMITH: u8 = 0x1A;
pub const FORTRESS_TRAINER: u8 = 0x1B;
/// The option of a smith who gives costumes magic options [F OpenVSRO, e404152d5].
pub const MAGIC_OPTION: u8 = 0x20;
/// The option of an NPC that sells the goods of the players [F OpenVSRO, e404152d5].
pub const CONSIGNMENT: u8 = 0x23;
/// The option of the teleporter in the cave of a fortress [F OpenVSRO, e404152d5].
pub const CAVE_EXIT: u8 = 0x28;
/// The options of the two NPCs in a part of the Forgotten World: the one that calls a party in, and
/// the teleporter [F OpenVSRO, e404152d5].
pub const PARTY_CALL: u8 = 0x27;
pub const WORLD_EXIT: u8 = 0x29;

/// Which page of the dialog is showing.
#[derive(Clone, Debug, PartialEq)]
pub enum DialogPage {
    /// Greeting + option list.
    Options,
    /// Greeting + the places the teleporter leads to.
    Teleport,
    /// What the NPC says, which waits for an answer.
    Menu(TalkMenu),
    /// How much gold a job guild owes the player.
    Reward(u32),
    /// What the mercenaries of the player's guild are good at.
    Mercenaries,
    /// Who can be hired to work in a fortress, and who does, a bit each.
    Staff(u8),
    /// The cave of the fortress, to open it and to go in.
    Cave(CaveState),
    /// The blessings that the fortress sells.
    Blessings,
    /// The rules of a round of the Battle Arena, and to register for it.
    Arena(ArenaRound),
}

#[derive(Resource, Default, Clone, Debug, PartialEq)]
pub enum NpcDialogState {
    #[default]
    Closed,
    Open {
        npc: Entity,
        page: DialogPage,
        /// What the NPC offers this character: [`TALK`], [`GUILD`] and others.
        offers: Vec<u8>,
    },
}

impl NpcDialogState {
    pub fn npc(&self) -> Option<Entity> {
        match self {
            NpcDialogState::Closed => None,
            NpcDialogState::Open { npc, .. } => Some(*npc),
        }
    }

    /// Whether the NPC has said something and waits for what the player says to it.
    pub fn waits_for_an_answer(&self) -> bool {
        let NpcDialogState::Open { page, .. } = self else {
            return false;
        };
        matches!(page, DialogPage::Menu(_))
    }

    /// What the NPC offers, while the lines for it are showing.
    pub fn listed_offers(&self) -> &[u8] {
        match self {
            NpcDialogState::Open {
                page: DialogPage::Options | DialogPage::Mercenaries,
                offers,
                ..
            } => offers,
            _ => &[],
        }
    }
}

/// "Open this NPC's store window" — consumed by `hud::store`.
#[derive(Message, Debug, PartialEq)]
pub struct OpenStore {
    pub npc: Entity,
    /// Of a trader, whether it sells its bargain goods now, which it does only at times.
    pub bargains: Option<bool>,
}

/// "Open this NPC's storage window" — consumed by `hud::storage`.
#[derive(Message)]
pub struct OpenStorage {
    pub npc: Entity,
}

/// The NPC for guilds agreed to open the storage of the player's guild: consumed by
/// `hud::guild_storage`.
#[derive(Message, Debug, PartialEq)]
pub struct OpenGuildStorage {
    pub npc: Entity,
}

/// The NPC agreed to a talk about the goods it sells for the players: consumed by
/// `hud::consignment`.
#[derive(Message, Debug, PartialEq)]
pub struct OpenConsignment {
    pub npc: Entity,
}

/// The smith agreed to give costumes magic options: consumed by `hud::alchemy::grant`.
#[derive(Message, Debug, PartialEq)]
pub struct OpenGrant {
    pub npc: Entity,
}

/// The talk request went out — open the dialog immediately (its content is
/// all client-side data; the server ack is informational).
pub fn on_talk_started(
    mut started: MessageReader<TalkStarted>,
    mut state: ResMut<NpcDialogState>,
    mut tax: ResMut<NpcTax>,
    (mut arena, mut flag_war): (ResMut<ArenaManager>, ResMut<FlagWarHost>),
) {
    for msg in started.read() {
        tax.set_if_neq(NpcTax(None));
        arena.set_if_neq(ArenaManager(None));
        flag_war.set_if_neq(FlagWarHost(None));
        *state = NpcDialogState::Open {
            npc: msg.npc,
            page: DialogPage::Options,
            offers: Vec::new(),
        };
    }
}

/// 0xB045: the NPC of the dialog says what it offers this character.
pub fn on_select_answer(
    mut answers: MessageReader<SelectEntityResponse>,
    npcs: Query<(&NetworkId, Option<&CharacterRef>, Has<Gate>)>,
    tables: Res<Tables>,
    mut state: ResMut<NpcDialogState>,
    mut trade: ResMut<OwnTrade>,
    (mut gate, mut tax): (ResMut<WinchGate>, ResMut<NpcTax>),
    (mut arena, mut flag_war): (ResMut<ArenaManager>, ResMut<FlagWarHost>),
) {
    for answer in answers.read() {
        let mut open = state.clone();
        if let NpcDialogState::Open { npc, offers, .. } = &mut open {
            let known = npcs.get(*npc).ok();
            let known = known.filter(|(id, ..)| id.0 == answer.unique_id);
            if let Some((_, model, is_gate)) = known {
                *offers = match model.filter(|_| is_gate) {
                    Some(building) => {
                        let building = tables.teleport.owner_codename(building.0 as i32);
                        answer.gate_services(told_ahead(building)).to_vec()
                    }
                    None => answer.talk_options().to_vec(),
                };
                trade.safe_trades = answer.safe_trades();
                gate.0 = answer.gate_state();
                arena.0 = answer.arena();
                flag_war.set_if_neq(FlagWarHost(answer.flag_war()));
                let fortress = model.and_then(|model| tables.taxed_by(model.0 as i32));
                let percent = answer.npc_tax_percent();
                let percent = percent.or_else(|| answer.gate_tax_percent());
                let said = fortress.map(|fortress| fortress.id).zip(percent);
                tax.set_if_neq(NpcTax(said));
            }
        }
        state.set_if_neq(open);
    }
}

/// 0x30D4: the NPC says something and waits for an answer.
pub fn on_talk_menu(mut menus: MessageReader<TalkMenu>, mut state: ResMut<NpcDialogState>) {
    for menu in menus.read() {
        if let NpcDialogState::Open { page, .. } = &mut *state {
            *page = DialogPage::Menu(menu.clone());
        }
    }
}

/// 0xB046: whether the NPC agrees. The vSRO server answers `01 01` (the echoed option),
/// `02 0500` (too far away) or `02 0b1c` (a talk is already open server-side)
/// [V capture, peer vSRO]. Only the storage of the guild, the consigned goods, the magic
/// options of costumes and the store of a trader wait for it. A trader says with it whether its
/// bargain goods are on sale [F OpenVSRO, e404152d5].
pub fn on_talk_response(
    mut acks: MessageReader<TalkResponse>,
    state: Res<NpcDialogState>,
    mut guild_storage: MessageWriter<OpenGuildStorage>,
    mut consignment: MessageWriter<OpenConsignment>,
    mut grant: MessageWriter<OpenGrant>,
    mut store: MessageWriter<OpenStore>,
    mut refusals: MessageWriter<Refusal>,
) {
    for ack in acks.read() {
        match ack {
            TalkResponse::Success { talk_id, extra } => {
                debug!("npc talk: 0xB046 success (option {talk_id:#04x}, extra {extra:?})");
                match (state.npc(), *talk_id) {
                    (Some(npc), GUILD) => {
                        guild_storage.write(OpenGuildStorage { npc });
                    }
                    (Some(npc), CONSIGNMENT) => {
                        consignment.write(OpenConsignment { npc });
                    }
                    (Some(npc), MAGIC_OPTION) => {
                        grant.write(OpenGrant { npc });
                    }
                    (Some(npc), TRADE) => {
                        let bargains = Some(*extra == Some(1));
                        store.write(OpenStore { npc, bargains });
                    }
                    _ => {}
                }
            }
            TalkResponse::Failure(code) => {
                debug!("npc talk: 0xB046 rejection (code {code:#06x})");
                refusals.write(Refusal::Interaction(*code));
            }
            TalkResponse::Other(result) => {
                warn!("npc talk: 0xB046 with result {result:#04x}, which the original reads as nothing more");
            }
        }
    }
}

/// 0xB04B: `01`, or `02` and a u16 code, as the original reads it
/// [V original handler]. While the NPC waits for an answer it is the server that
/// ends the talk. Any other one is the answer to a close of ours, and may come
/// after the next talk has begun.
pub fn on_close_talk_response(
    mut acks: MessageReader<CloseTalkResponse>,
    mut state: ResMut<NpcDialogState>,
) {
    for ack in acks.read() {
        let waits = matches!(
            *state,
            NpcDialogState::Open {
                page: DialogPage::Menu(_),
                ..
            }
        );
        if waits {
            *state = NpcDialogState::Closed;
        }
        match ack {
            CloseTalkResponse::Success => debug!("npc talk: 0xB04B close acknowledged"),
            CloseTalkResponse::Failure(code) => {
                debug!("npc talk: 0xB04B close refused (code {code:#06x})");
            }
            CloseTalkResponse::Unknown { result, .. } => {
                warn!("npc talk: 0xB04B with result {result:#04x}, which the original reads as nothing more");
            }
        }
    }
}

/// The player ends the talk, and with it what the dialog opened.
pub fn end_talk(out: &NetOut, ids: &Query<&NetworkId>, state: &mut NpcDialogState) {
    if let Some(id) = state.npc().and_then(|npc| ids.get(npc).ok()) {
        out.send(CloseTalkRequest { unique_id: id.0 });
    }
    *state = NpcDialogState::Closed;
}

/// End the session when the NPC is deselected (Esc, another target) or
/// despawns.
pub fn close_on_deselect(
    selected: Res<SelectedEntity>,
    out: NetOut,
    ids: Query<&NetworkId>,
    mut state: ResMut<NpcDialogState>,
) {
    let Some(npc) = state.npc() else {
        return;
    };
    if selected.0 != Some(npc) || !ids.contains(npc) {
        end_talk(&out, &ids, &mut state);
    }
}

/// A walk of the player's own ends the session [F OpenVSRO, e404152d5:
/// CGInterface], and so does being out of the server's reach.
pub fn close_on_walk_away(
    mut walks: MessageReader<PlayerMoveOrder>,
    players: Query<&Transform, With<Player>>,
    npcs: Query<(&Transform, &NetworkId), Without<Player>>,
    out: NetOut,
    mut state: ResMut<NpcDialogState>,
) {
    let walks = walks.read().count() > 0;
    let NpcDialogState::Open { npc, .. } = *state else {
        return;
    };
    let (Ok(player), Ok((npc_tf, id))) = (players.single(), npcs.get(npc)) else {
        return;
    };
    let distance = player.translation.xz().distance(npc_tf.translation.xz());
    // The order that a talk has just begun with was the way to it.
    if distance > TALK_REACH || (walks && !state.is_changed()) {
        debug!("npc talk: walked away, closing dialog");
        out.send(CloseTalkRequest { unique_id: id.0 });
        *state = NpcDialogState::Closed;
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::plugins::error_text::refusals_told;
    use crate::plugins::hud::siege::test::{jangan, NPC};
    use bytes::Bytes;
    use packets::agent::entity_spawn::Pass;
    use packets::agent::flagwar::FlagWarOffer;

    /// An app in which the dialog of an NPC with the unique id 7 has opened.
    fn app() -> App {
        let mut app = App::new();
        let read = (
            on_talk_started,
            on_select_answer,
            on_close_talk_response,
            on_talk_menu,
        );
        app.init_resource::<NpcDialogState>()
            .init_resource::<OwnTrade>()
            .init_resource::<WinchGate>()
            .init_resource::<NpcTax>()
            .init_resource::<ArenaManager>()
            .init_resource::<FlagWarHost>()
            .init_resource::<Tables>()
            .add_message::<TalkStarted>()
            .add_message::<SelectEntityResponse>()
            .add_message::<CloseTalkResponse>()
            .add_message::<TalkMenu>()
            .add_systems(Update, read.chain());
        let npc = app.world_mut().spawn(NetworkId(7)).id();
        app.world_mut().write_message(TalkStarted { npc });
        app.update();
        app
    }

    /// It went on from up to 300 away and ended from 80, so behind a lantern it closed as it opened.
    #[test]
    fn a_talk_ends_with_a_walk_or_out_of_reach() {
        for (distance, walks, goes_on) in [
            (TALK_REACH - 1.0, false, true),
            (TALK_REACH + 1.0, false, false),
            (10.0, true, false),
        ] {
            let mut app = app();
            app.add_message::<PlayerMoveOrder>()
                .add_systems(Update, close_on_walk_away);
            let npc = app.world().resource::<NpcDialogState>().npc();
            let mut npc = app.world_mut().entity_mut(npc.expect("the dialog is open"));
            npc.insert(Transform::from_xyz(distance, 0.0, 0.0));
            app.world_mut().spawn((Player, Transform::default()));
            app.update();
            if walks {
                app.world_mut().write_message(PlayerMoveOrder(Vec3::X));
                app.update();
            }
            let state = app.world().resource::<NpcDialogState>();
            assert_eq!(state.npc().is_some(), goes_on, "{distance} {walks}");
        }
    }

    #[test]
    fn an_npc_talks_only_if_it_offers_to() {
        let mut app = app();
        for (unique_id, options, offers) in [
            (8, &[0, 1, 2][..], false),
            (7, &[0, 2, 1, 2], true),
            (7, &[0, 1, 1], false),
        ] {
            app.world_mut().write_message(SelectEntityResponse {
                result: 1,
                unique_id,
                tail: Bytes::from_static(options),
            });
            app.update();
            let state = app.world().resource::<NpcDialogState>();
            let NpcDialogState::Open { offers: read, .. } = state else {
                panic!("the dialog closed");
            };
            assert_eq!(read.contains(&TALK), offers, "{unique_id}: {options:?}");
        }
    }

    /// Witness: the answer of a vSRO server to a click on the gate of Jangan.
    #[test]
    fn a_gate_offers_its_services() {
        let mut app = app();
        let npc = app.world().resource::<NpcDialogState>().npc();
        let gate = Gate {
            pass: Pass::EVERYBODY,
            opened_with: 0,
        };
        let parts = (CharacterRef(1), gate);
        app.world_mut().entity_mut(npc.unwrap()).insert(parts);
        app.world_mut().write_message(SelectEntityResponse {
            result: 1,
            unique_id: 7,
            tail: Bytes::from_static(&[2, 7, 8, 0, 0]),
        });
        app.update();
        let state = app.world().resource::<NpcDialogState>();
        assert_eq!(state.listed_offers(), [7, 8]);
    }

    /// The byte behind the options. The next NPC has nothing of it before it says so itself.
    #[test]
    fn an_npc_says_what_it_has_of_capture_the_flag() {
        let mut app = app();
        let host = |app: &App| app.world().resource::<FlagWarHost>().0;
        app.world_mut().write_message(SelectEntityResponse {
            result: 1,
            unique_id: 7,
            tail: Bytes::from_static(&[0, 1, 1, 1, 4, 0]),
        });
        app.update();
        assert_eq!(host(&app), Some(FlagWarOffer::Register));

        let npc = app.world_mut().spawn(NetworkId(8)).id();
        app.world_mut().write_message(TalkStarted { npc });
        app.update();
        assert_eq!(host(&app), None);
    }

    /// Only an NPC with a fortress in its row says a tax.
    #[test]
    fn an_npc_says_the_tax_of_its_fortress() {
        let mut app = app();
        app.insert_resource(jangan());
        let npc = app.world().resource::<NpcDialogState>().npc();
        let npc = npc.expect("a dialog");
        for (model, tax) in [(NPC, Some((1, -20))), (NPC + 1, None)] {
            app.world_mut().entity_mut(npc).insert(CharacterRef(model));
            app.world_mut().write_message(SelectEntityResponse {
                result: 1,
                unique_id: 7,
                tail: Bytes::from_static(&[0, 1, 1, 0, 0xEC, 0xFF]),
            });
            app.update();
            assert_eq!(app.world().resource::<NpcTax>().0, tax, "{model}");
        }
    }

    /// Asking for the talk closes the one before, so the answer to that close
    /// comes just before the menu.
    #[test]
    fn the_server_ends_a_talk_that_waits_for_an_answer() {
        let mut app = app();
        app.world_mut().write_message(CloseTalkResponse::Success);
        app.world_mut().write_message(TalkMenu::Confirm {
            text: "SN_TALK".to_owned(),
        });
        app.update();
        let open = app.world().resource::<NpcDialogState>().npc();
        assert!(open.is_some());

        app.world_mut().write_message(CloseTalkResponse::Success);
        app.update();
        let state = app.world().resource::<NpcDialogState>();
        assert_eq!(*state, NpcDialogState::Closed);
    }

    /// Four of its options wait for that. A trader says with it whether its bargain goods are on
    /// sale. An NPC that does not agree says why.
    #[test]
    fn what_the_npc_keeps_opens_once_it_agrees() {
        let mut app = app();
        app.add_message::<TalkResponse>()
            .add_message::<OpenGuildStorage>()
            .add_message::<OpenConsignment>()
            .add_message::<OpenGrant>()
            .add_message::<OpenStore>()
            .add_message::<Refusal>()
            .add_systems(Update, on_talk_response);
        let npc = app.world().resource::<NpcDialogState>().npc().unwrap();
        for (talk_id, extra) in [
            (TALK, None),
            (GUILD, None),
            (CONSIGNMENT, None),
            (MAGIC_OPTION, None),
            (TRADE, Some(0)),
            (TRADE, Some(1)),
        ] {
            app.world_mut()
                .write_message(TalkResponse::Success { talk_id, extra });
        }
        let too_far = TalkResponse::Failure(0x1C07);
        app.world_mut().write_message(too_far);
        app.update();
        let mut asked = app.world_mut().resource_mut::<Messages<OpenGuildStorage>>();
        assert_eq!(
            asked.drain().collect::<Vec<_>>(),
            [OpenGuildStorage { npc }]
        );
        let mut asked = app.world_mut().resource_mut::<Messages<OpenConsignment>>();
        assert_eq!(asked.drain().collect::<Vec<_>>(), [OpenConsignment { npc }]);
        let mut asked = app.world_mut().resource_mut::<Messages<OpenGrant>>();
        assert_eq!(asked.drain().collect::<Vec<_>>(), [OpenGrant { npc }]);
        let mut asked = app.world_mut().resource_mut::<Messages<OpenStore>>();
        let stores = [Some(false), Some(true)].map(|bargains| OpenStore { npc, bargains });
        assert_eq!(asked.drain().collect::<Vec<_>>(), stores);
        assert_eq!(refusals_told(&mut app), [Refusal::Interaction(0x1C07)]);
    }
}
