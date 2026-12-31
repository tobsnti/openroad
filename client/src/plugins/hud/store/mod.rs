pub mod closing;
pub mod for_good;
pub mod goods;
pub mod model;
pub mod quick;
pub mod sell_all;
pub mod stable;
pub mod ui;
pub mod view;
pub mod windows;

use bevy::prelude::*;

use super::npc_dialog::model::on_talk_response;
use crate::core::hands::HandsAppExt;

/// Self-registration for the NPC store + repair window (#558). The HUD registry holds one line per
/// window, so two windows landing in the same lap no longer collide on it.
pub struct StorePlugin;

impl Plugin for StorePlugin {
    fn build(&self, app: &mut App) {
        use crate::scenes::SceneState;

        app.init_resource::<model::StoreState>()
            .init_resource::<model::PendingStoreOp>()
            .init_resource::<model::RepairMode>()
            .init_resource::<model::RepairConfirm>()
            .init_resource::<model::StoreHover>()
            .init_resource::<ui::QuantityModal>()
            .init_resource::<ui::ModalAmount>()
            .init_resource::<ui::StoreCarry>()
            .init_resource::<for_good::SaleForGood>()
            .init_resource::<goods::GoodsPrices>()
            .init_resource::<goods::DealPrompt>()
            .init_resource::<goods::Trading>()
            .init_resource::<closing::BargainSale>()
            .init_resource::<sell_all::SaleOfAll>()
            .add_message::<quick::QuickTrade>()
            .hold_hands_while(|state: Res<model::StoreState>| state.session.is_some())
            .add_observer(sell_all::wire_button)
            .add_systems(OnExit(SceneState::GameWorld), ui::cleanup_store)
            .add_systems(PostUpdate, ui::despawn_closing_store)
            .add_systems(
                Update,
                view::refresh_shown
                    .before(ui::sync_store_window)
                    .run_if(super::hud_scenes),
            )
            .add_systems(
                Update,
                (
                    model::open_store,
                    model::close_store_with_dialog,
                    model::on_store_response,
                    model::on_repair_response,
                    model::on_buyback_refused,
                    model::clear_repair_mode_with_store,
                    ui::sync_store_window,
                    ui::track_store_hover,
                    ui::sell_drop_on_store,
                    quick::trade_at_once,
                    for_good::ask_first,
                    ui::update_store_ghost,
                    ui::finish_store_carry,
                    ui::sync_quantity_modal,
                    ui::sync_modal_amount,
                    ui::clear_modal_with_talk,
                    ui::end_carry_with_store,
                    ui::sync_repair_confirm,
                )
                    .run_if(super::hud_scenes),
            )
            .add_systems(
                Update,
                (
                    goods::on_goods_prices.after(on_talk_response),
                    goods::open_transport_bag,
                    goods::buy_drop_on_bag.before(ui::finish_store_carry),
                    goods::sell_drop_on_store,
                    goods::end_deal_with_store.after(model::close_store_with_dialog),
                    goods::on_goods_traded,
                    goods::draw_deal,
                    goods::repaint_deal,
                    goods::draw_progress,
                )
                    .chain()
                    .run_if(super::hud_scenes),
            )
            .add_systems(
                Update,
                (
                    closing::forget_with_store,
                    closing::close_after_sale,
                    closing::ask_before_leaving,
                    sell_all::enable_button,
                    sell_all::draw_question,
                )
                    .run_if(super::hud_scenes),
            );
    }
}
