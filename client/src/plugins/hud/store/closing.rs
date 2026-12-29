//! How the store of a trader closes that sells its bargain goods, which it does only at times.
//!
//! It closes with that sale. Who bought some buys no more for ten minutes once the talk is over,
//! and so is asked before the store closes `[F OpenVSRO, e404152d5: CGInterface]`.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use packets::agent::ingame::NoticeUpdate;

use super::for_good::ask;
use super::model::StoreState;
use crate::net::out::NetOut;
use crate::plugins::hud::message_box::MessageBoxes;
use crate::plugins::hud::npc_dialog::model::{end_talk, NpcDialogState};
use crate::plugins::net::entities::NetworkId;
use crate::scenes::SceneState;

/// 0x300C: the sale of the bargain goods is over [F OpenVSRO, e404152d5].
const SALE_OVER: u16 = 0x0C0A;

/// Wide enough for the question on two lines, as the original widens the box.
const WIDTH: i32 = 440;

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

#[derive(Component)]
pub struct LeavingBox;

pub fn draw_question(
    sale: Res<BargainSale>,
    drawn: Query<Entity, With<LeavingBox>>,
    mut boxes: MessageBoxes,
) {
    if !sale.is_leaving {
        for old in &drawn {
            boxes.commands.entity(old).despawn();
        }
        return;
    }
    if !drawn.is_empty() {
        return;
    }
    let gone_with = DespawnOnExit(SceneState::GameWorld);
    let root = (LeavingBox, gone_with, Name::from("Leaving Sale"));
    let words = (
        "UIIT_MSG_SPECIALTY_TRADESHOP_WINDOW",
        "You cannot purchase bargain priced special goods for 10 minutes if you choose to close \
         the shop window.",
    );
    let Some([yes, no]) = ask(&mut boxes, root, WIDTH, &[words]) else {
        return;
    };
    boxes.commands.entity(yes).observe(on_yes);
    boxes.commands.entity(no).observe(on_no);
}

fn on_yes(
    _: On<Activate>,
    out: NetOut,
    ids: Query<&NetworkId>,
    mut dialog: ResMut<NpcDialogState>,
) {
    end_talk(&out, &ids, &mut dialog);
}

fn on_no(_: On<Activate>, mut sale: ResMut<BargainSale>) {
    sale.is_leaving = false;
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;

    use super::super::for_good::{NO, SECTION, SHOWN, WORDS, YES};
    use super::super::model::close_store_with_dialog;
    use super::super::ui::testing::store_of;
    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::hud::message_box::testing::{box_app, control, file_comes, text_on};
    use crate::plugins::hud::npc_dialog::model::{DialogPage, TRADE};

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
                        draw_question,
                    )
                        .chain(),
                );
            let (code, tail) = (SALE_OVER, Bytes::new());
            app.world_mut()
                .write_message(NoticeUpdate::Raw { code, tail });
            app.update();
            if bought {
                file_comes(&mut app, SECTION, SHOWN);
                let words = text_on(app.world_mut(), WORDS).expect("the question");
                assert!(words.starts_with("You cannot purchase bargain priced special goods"));
            }
            if let Some(answer) = answer {
                let entity = control(app.world_mut(), answer).expect("the box is drawn");
                app.world_mut().trigger(Activate { entity });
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
