//! The bargain goods of a trader, which it sells only at times.
//!
//! Its store closes with the sale. Who bought some buys no more for ten minutes once the talk is
//! over, and so is asked before it closes the store `[F OpenVSRO, e404152d5: CGInterface]`.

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
    let is_over = |notice: &NoticeUpdate| {
        matches!(
            notice,
            NoticeUpdate::Raw {
                code: SALE_OVER,
                ..
            }
        )
    };
    if notices.read().filter(|notice| is_over(notice)).count() > 0 && sale.is_on && sale.may_leave()
    {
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
    let Some([yes, no]) = ask(&mut boxes, root, WIDTH, words) else {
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
