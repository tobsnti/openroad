//! How the store of a trader closes that sells its bargain goods, which it does only at times.
//!
//! It closes with that sale. Who bought some buys no more for ten minutes once the talk is over,
//! and so is asked before the store closes `[F OpenVSRO, e404152d5: CGInterface]`.

use bevy::prelude::*;

use packets::agent::ingame::NoticeUpdate;

use super::model::StoreState;
use crate::net::out::NetOut;
use crate::plugins::hud::npc_dialog::model::{end_talk, NpcDialogState};
use crate::plugins::hud::yes_no::{Answered, Asker, UiText, YesNo};
use crate::plugins::net::entities::NetworkId;

/// 0x300C: the sale of the bargain goods is over [F OpenVSRO, e404152d5].
const SALE_OVER: u16 = 0x0C0A;

const QUESTION: &[UiText] = &[(
    "UIIT_MSG_SPECIALTY_TRADESHOP_WINDOW",
    "You cannot purchase bargain priced special goods for 10 minutes if you choose to close the \
     shop window.",
)];

/// The bargain goods in the open store.
#[derive(Resource, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct BargainSale {
    /// The store has some.
    is_on: bool,
    /// The player bought some in this talk.
    pub bought: bool,
    /// The player wants to close the store, and has not said yes to the wait.
    is_leaving: bool,
}

impl BargainSale {
    /// That of a store that has just opened.
    pub fn of_store(is_on: bool) -> BargainSale {
        BargainSale { is_on, ..default() }
    }

    /// Whether the store may close at once. If not, the player is asked.
    pub fn may_leave(&mut self) -> bool {
        self.is_leaving = self.bought;
        !self.bought
    }
}

pub fn forget_with_store(store: Res<StoreState>, mut sale: ResMut<BargainSale>) {
    if store.session.is_none() {
        sale.set_if_neq(BargainSale::default());
    }
}

/// The text of the notice is the business of `hud::chat`.
pub fn close_after_sale(
    mut notices: MessageReader<NoticeUpdate>,
    mut sale: ResMut<BargainSale>,
    out: NetOut,
    ids: Query<&NetworkId>,
    mut dialog: ResMut<NpcDialogState>,
) {
    let mut notices = notices.read();
    let is_over = notices.any(|notice| notice.code() == SALE_OVER);
    if is_over && sale.is_on && sale.may_leave() {
        end_talk(&out, &ids, &mut dialog);
    }
}

/// Ask the player who wants to leave after buying some, and take the question back when the store
/// closes anyway. A yes ends the talk, a no keeps the store open.
pub fn ask_before_leaving(
    mut sale: ResMut<BargainSale>,
    mut question: ResMut<YesNo>,
    mut answers: MessageReader<Answered>,
    out: NetOut,
    ids: Query<&NetworkId>,
    mut dialog: ResMut<NpcDialogState>,
) {
    if sale.is_changed() {
        if sale.is_leaving {
            question.ask(Asker::LeavingSale, QUESTION);
        } else {
            question.withdraw(Asker::LeavingSale);
        }
    }
    for answer in answers.read() {
        if answer.asker != Asker::LeavingSale {
            continue;
        }
        if answer.yes {
            end_talk(&out, &ids, &mut dialog);
        } else {
            sale.is_leaving = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::ui_widgets::Activate;
    use bytes::Bytes;

    use super::super::model::close_store_with_dialog;
    use super::super::ui::testing::store_of;
    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::hud::message_box::testing::{box_app, control, text_on};
    use crate::plugins::hud::npc_dialog::model::{DialogPage, TRADE};
    use crate::plugins::hud::yes_no::testing::{file_comes, the_box, NO, WORDS, YES};

    const TRADER: u32 = 3;

    /// Who has bought some of the goods is asked first.
    #[test]
    fn the_store_closes_with_the_sale() {
        for (bought, answer, closes) in [
            (false, None, true),
            (true, None, false),
            (true, Some(YES), true),
            (true, Some(NO), false),
        ] {
            let mut app = box_app();
            let (connection, _peer) = SilkroadConnection::loopback();
            app.world_mut().spawn((connection, AgentConnection));
            let npc = app.world_mut().spawn(NetworkId(TRADER)).id();
            let mut store = store_of(TRADER);
            store.session.as_mut().expect("the store").npc = npc;
            let mut sale = BargainSale::of_store(true);
            sale.bought = bought;
            app.insert_resource(store)
                .insert_resource(sale)
                .insert_resource(NpcDialogState::Open {
                    npc,
                    page: DialogPage::Options,
                    offers: vec![TRADE],
                })
                .add_message::<NoticeUpdate>()
                .add_systems(
                    Update,
                    (
                        close_store_with_dialog,
                        forget_with_store,
                        close_after_sale,
                        ask_before_leaving,
                    )
                        .chain(),
                );
            the_box(&mut app);
            let (code, tail) = (SALE_OVER, Bytes::new());
            app.world_mut()
                .write_message(NoticeUpdate::Raw { code, tail });
            app.update();
            if bought {
                file_comes(&mut app);
                let words = text_on(app.world_mut(), WORDS).expect("the question");
                assert!(words.starts_with("You cannot purchase bargain priced special goods"));
            }
            if let Some(answer) = answer {
                let entity = control(app.world_mut(), answer).expect("the box is drawn");
                app.world_mut().trigger(Activate { entity });
                // the answer is read in the next frame, and the store closes in the one after it
                app.update();
            }
            app.update();

            let case = format!("bought: {bought}, answer: {answer:?}");
            let world = app.world_mut();
            let asks = control(world, YES).is_some();
            assert_eq!(asks, bought && answer.is_none(), "{case}");
            let is_closed = world.resource::<StoreState>().session.is_none();
            assert_eq!(is_closed, closes, "{case}");
            let mut connections = world.query::<&SilkroadConnection>();
            let told = connections.single(world).expect("the connection").queued();
            let end_of_talk = (0x704B, vec![3, 0, 0, 0]);
            assert_eq!(
                told,
                Vec::from_iter(closes.then_some(end_of_talk)),
                "{case}"
            );
        }
    }
}
