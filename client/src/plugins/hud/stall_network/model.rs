//! What a search in the stall network has found, what the player wants of it, and the packets for
//! that.

use std::collections::VecDeque;

use bevy::prelude::*;
use packets::agent::stall_network::{
    stall_network_search, NetworkGood, StallNetworkBuyResponse, StallNetworkLeaveRequest,
    StallNetworkSearchRequest, StallNetworkSearchResponse,
};

use super::ui::Column;
use crate::core::hands::Hands;
use crate::net::out::NetOut;
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::market_search::{Inquiry, Search, Step};
use crate::plugins::hud::stall::net::take_home;
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::Player;
use crate::plugins::player_place::PlayerPlace;
use crate::plugins::textdata::Tables;

/// The network can only be used in a town.
const NOT_IN_A_TOWN: u16 = 0x3C49;

/// The player wants the window, or is done with it.
#[derive(Message)]
pub struct ToggleStallNetwork;

#[derive(Resource, Default)]
pub struct StallNetwork {
    pub open: bool,
    pub search: Search<NetworkGood>,
    /// The column that orders the page, and whether it falls.
    pub order: Option<(Column, bool)>,
    /// The number of the good in the chosen row.
    pub chosen: Option<u64>,
    /// The server keeps for the player what it has found, until it hears that the window closed.
    searched: bool,
    /// What the player has asked to buy. The answers do not name it.
    pending: VecDeque<NetworkGood>,
}

impl StallNetwork {
    pub fn chosen_good(&self) -> Option<&NetworkGood> {
        let mut goods = self.search.shown().iter();
        goods.find(|good| Some(good.item_id) == self.chosen)
    }

    pub fn look_for(&mut self, kind: u32, grade: u8) {
        self.search.look_for(kind, grade);
        (self.chosen, self.order) = (None, None);
    }

    pub fn turn_to(&mut self, page: u8) {
        self.search.page = page;
        (self.chosen, self.order) = (None, None);
    }

    /// The server has been asked to sell this.
    pub fn expect(&mut self, good: NetworkGood) {
        self.pending.push_back(good);
    }
}

/// `[F OpenVSRO, e404152d5: CGInterface::ToggleStallNetworkWnd]`
pub fn toggle(
    mut toggles: MessageReader<ToggleStallNetwork>,
    hands: Option<Res<Hands>>,
    place: PlayerPlace,
    mut state: ResMut<StallNetwork>,
    mut refusals: MessageWriter<Refusal>,
) {
    for _ in toggles.read() {
        if state.open {
            state.open = false;
        } else if !hands.as_deref().is_none_or(Hands::are_free) {
            continue;
        } else if place.in_a_town() {
            state.open = true;
        } else {
            refusals.write(Refusal::Stall(NOT_IN_A_TOWN));
        }
    }
}

/// 0xB461.
pub fn on_found(
    mut answers: MessageReader<StallNetworkSearchResponse>,
    tables: Res<Tables>,
    mut state: ResMut<StallNetwork>,
    mut refusals: MessageWriter<Refusal>,
    mut log: ResMut<SystemMessageLog>,
) {
    for answer in answers.read() {
        match answer {
            StallNetworkSearchResponse::Found { pages, .. } => {
                let goods = answer.goods(&tables.item_data).unwrap_or_else(|| {
                    warn!("stall network: 0xB461 does not read");
                    Vec::new()
                });
                state.search.answered(Some(*pages), goods);
                state.search.tell_if_empty(&mut log, &tables.ui_strings);
            }
            StallNetworkSearchResponse::Refused { code } => {
                refusals.write(Refusal::Stall(*code));
                state.search.answered(None, Vec::new());
                if *code == NOT_IN_A_TOWN {
                    state.open = false;
                }
            }
        }
    }
}

/// 0xB463. The answer has no item, so what the search said of it goes into the bag, also when the
/// window has closed since.
pub fn on_bought(
    mut answers: MessageReader<StallNetworkBuyResponse>,
    mut bags: Query<&mut Inventory, With<Player>>,
    mut state: ResMut<StallNetwork>,
    mut refusals: MessageWriter<Refusal>,
) {
    for answer in answers.read() {
        let Some(good) = state.pending.pop_front() else {
            warn!("stall network: 0xB463 answers nothing that was asked");
            continue;
        };
        if let StallNetworkBuyResponse::Refused { code } = answer {
            refusals.write(Refusal::Stall(*code));
            continue;
        }
        state.search.retain(|of| of.item_id != good.item_id);
        for mut bag in &mut bags {
            if !take_home(&mut bag, &good.item) {
                warn!("stall network: no free slot for what was bought, relog to see it");
            }
        }
    }
}

/// 0x7462, once the window has closed after a search.
pub fn leave(out: NetOut, mut state: ResMut<StallNetwork>) {
    if !state.open && state.searched {
        out.send(StallNetworkLeaveRequest);
        state.search.clear();
        (state.chosen, state.order, state.searched) = (None, None, false);
    }
}

/// 0x7461, whenever the page that shows is not there yet.
pub fn ask_for_goods(out: NetOut, mut state: ResMut<StallNetwork>) {
    let next = state.bypass_change_detection().search.next_inquiry();
    if let Some(next) = next {
        state.searched = true;
        out.send(search_request(next));
    }
}

fn search_request(next: Inquiry) -> StallNetworkSearchRequest {
    StallNetworkSearchRequest {
        step: match next.step {
            Step::First => stall_network_search::FIRST,
            Step::Again => stall_network_search::AGAIN,
            Step::Page => stall_network_search::PAGE,
        },
        page: next.page,
        kind: next.kind,
        grade: next.grade,
    }
}

#[cfg(test)]
pub(super) mod tests {
    use packets::agent::character_data::{InventoryItem, ItemTypeData};

    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};

    pub(crate) fn good(item_id: u64, price: u64) -> NetworkGood {
        NetworkGood {
            item: InventoryItem {
                slot: 3,
                rent: default(),
                ref_id: 4,
                data: ItemTypeData::Expendable {
                    stack_count: 5,
                    assimilation_prob: None,
                    mag_params: vec![],
                },
            },
            stall: 77,
            seller: "Seller".to_owned(),
            pieces: 5,
            level: 1,
            price,
            item_id,
        }
    }

    fn app() -> App {
        let mut app = App::new();
        app.init_resource::<StallNetwork>()
            .add_message::<StallNetworkBuyResponse>()
            .add_message::<Refusal>()
            .add_systems(Update, (on_bought, leave, ask_for_goods).chain());
        app
    }

    #[test]
    fn what_was_bought_goes_into_the_bag_after_the_window_closed() {
        let mut app = app();
        let bag = Inventory {
            slots: vec![None; 45],
            ..default()
        };
        let bag = app.world_mut().spawn((Player, bag)).id();
        let mut state = app.world_mut().resource_mut::<StallNetwork>();
        state.expect(good(1, 300));
        state.expect(good(2, 300));
        let refused = StallNetworkBuyResponse::Refused { code: 0x3C52 };
        app.world_mut().write_message(refused);
        app.world_mut()
            .write_message(StallNetworkBuyResponse::Bought);
        app.update();

        let bag = app.world().get::<Inventory>(bag).expect("a bag");
        assert!(bag.get(13).is_some_and(|item| item.ref_id == 4));
        assert!(bag.get(14).is_none());
        assert_eq!(app.world().resource::<Messages<Refusal>>().len(), 1);
    }

    #[test]
    fn the_server_hears_once_that_the_window_closed_after_a_search() {
        let mut app = app();
        let (connection, _peer) = SilkroadConnection::loopback();
        app.world_mut().spawn((connection, AgentConnection));
        let mut opcodes = |open, search: bool| {
            let mut state = app.world_mut().resource_mut::<StallNetwork>();
            state.open = open;
            if search {
                state.look_for(33, 7);
            }
            app.update();
            let mut servers = app.world_mut().query::<&SilkroadConnection>();
            let sent = servers.single(app.world()).expect("one server").queued();
            sent.iter().map(|(opcode, _)| *opcode).collect::<Vec<_>>()
        };
        let nothing = [0; 0];
        assert_eq!(opcodes(true, false), nothing);
        assert_eq!(opcodes(false, false), nothing, "there was no search");
        assert_eq!(opcodes(true, true), [0x7461]);
        assert_eq!(opcodes(false, false), [0x7462]);
        assert_eq!(opcodes(false, false), nothing);
    }

    /// `[F OpenVSRO, e404152d5: CNIFStallNetwork::SendSearch]`
    #[test]
    fn a_question_for_another_page_names_the_kind_and_the_grade_again() {
        let mut state = StallNetwork::default();
        state.look_for(33, 7);
        let first = search_request(state.search.next_inquiry().expect("a question"));
        assert_eq!((first.step, first.page), (1, 0));
        state.search.answered(Some(2), vec![good(1, 300)]);
        state.turn_to(1);
        let next = search_request(state.search.next_inquiry().expect("a question"));
        assert_eq!((next.step, next.page, next.kind, next.grade), (3, 1, 33, 7));
    }
}
