//! The question before something is bought in the stall network, the original's
//! `CNIFStallNetworkMsgBox` `[F OpenVSRO, e404152d5: CNIFStallNetworkMsgBox::ShowBuyEntry,
//! CNIFStallNetwork::SendBuyRequest]`.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use packets::agent::stall_network::{NetworkGood, StallNetworkBuyRequest};

use super::model::StallNetwork;
use crate::assets::twodt::TwoDtAsset;
use crate::net::out::NetOut;
use crate::plugins::hud::consignment::ui::{button, icon, name};
use crate::plugins::hud::gold_amount::format_thousands;
use crate::plugins::hud::message_box::{Form, MessageBoxes};
use crate::scenes::SceneState;

// The numbers of the controls in the file.
const NAME: i32 = 20;
const PIECES: i32 = 21;
const PRICE: i32 = 22;
const PICTURE: i32 = 27;
const FORM: Form = Form {
    file: "media://res_ui/nifstallnetworkmsgbox.2dt",
    confirm: 4,
    cancel: 7,
    others: &[NAME, PIECES, PRICE, PICTURE],
    left_out: &[3],
};

/// What the player is about to buy.
#[derive(Resource, Default)]
pub struct Asked(pub Option<NetworkGood>);

#[derive(Component)]
pub struct PurchaseBox;

/// Ask, once the file has come. The question goes with the window.
pub fn ask(
    state: Res<StallNetwork>,
    asset_server: Res<AssetServer>,
    files: Res<Assets<TwoDtAsset>>,
    open: Query<Entity, With<PurchaseBox>>,
    mut file: Local<Option<Handle<TwoDtAsset>>>,
    mut asked: ResMut<Asked>,
    mut boxes: MessageBoxes,
) {
    if !state.open && asked.0.is_some() {
        asked.0 = None;
    }
    if asked.is_changed() {
        for entity in &open {
            boxes.commands.entity(entity).despawn();
        }
    } else if !open.is_empty() {
        return;
    }
    let Some(good) = &asked.0 else {
        return;
    };
    let file = file.get_or_insert_with(|| asset_server.load(FORM.file));
    let Some(window) = files.get(&*file).and_then(|file| FORM.read(file)) else {
        return;
    };
    let root = (
        PurchaseBox,
        Name::from("Stall Network Purchase"),
        DespawnOnExit(SceneState::GameWorld),
    );
    let size = (window.rect.w as f32, window.rect.h as f32);
    let title = ("UIIT_STT_CONFIRM_BOX", "Confirmation window");
    let Some(question) = boxes.open(root, size, title) else {
        return;
    };
    let drawn = boxes.draw_window(&question, &window);
    let [confirm, cancel] = [FORM.confirm, FORM.cancel].map(|id| drawn.by_id[&id]);
    let commands = &mut boxes.commands;
    commands
        .entity(confirm)
        .insert(button())
        .observe(on_confirm);
    commands
        .entity(cancel)
        .insert(button())
        .observe(|_: On<Activate>, mut asked: ResMut<Asked>| asked.0 = None);
    boxes.answers(&question, confirm, cancel);

    let ref_id = good.item.ref_id;
    boxes.write(&drawn, NAME, name(&boxes.tables, ref_id));
    boxes.write(&drawn, PIECES, good.pieces.to_string());
    boxes.write(&drawn, PRICE, format_thousands(good.price));
    if let Some(icon) = icon(&boxes.tables, ref_id) {
        boxes.picture(drawn.by_id[&PICTURE], icon);
    }
}

/// 0x7463.
fn on_confirm(
    _: On<Activate>,
    out: NetOut,
    mut asked: ResMut<Asked>,
    mut state: ResMut<StallNetwork>,
) {
    let Some(good) = asked.0.take() else {
        return;
    };
    let request = StallNetworkBuyRequest {
        stall: good.stall,
        slot: good.item.slot,
        price: good.price,
        pieces: good.pieces,
        level: good.level,
        item_id: good.item_id,
    };
    if out.send(request) {
        state.expect(good);
    }
}
