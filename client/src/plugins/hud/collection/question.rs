//! Whether a talisman is to go into the book, `CNIFCollectionMsgBox`
//! `[F OpenVSRO, e404152d5: CNIFCollectionMsgBox]`.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use super::talisman;
use crate::assets::twodt::TwoDtAsset;
use crate::plugins::hud::consignment::ui::button;
use crate::plugins::hud::message_box::{window_of, MessageBoxes};
use crate::plugins::hud::underbar::cast::UseItemRequest;
use crate::plugins::textdata::item_name;
use crate::scenes::SceneState;

const LAYOUT: &str = "media://res_ui/nifcollectionmsgbox.2dt";

// The numbers of the controls in the file, which has the words of the question too.
const PICTURE: i32 = 9;
const GROUND: i32 = 266;
const YES: i32 = 268;
const NO: i32 = 269;
const NAME: i32 = 270;

/// A talisman in the bag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Talisman {
    pub slot: u8,
    pub ref_id: u32,
}

/// The talisman that the player is asked about.
#[derive(Resource, Default)]
pub struct Question(pub Option<Talisman>);

#[derive(Component)]
pub(super) struct QuestionBox;

/// Ask the question, once its file has come.
pub(super) fn ask(
    question: Res<Question>,
    asset_server: Res<AssetServer>,
    files: Res<Assets<TwoDtAsset>>,
    open: Query<Entity, With<QuestionBox>>,
    mut file: Local<Option<Handle<TwoDtAsset>>>,
    mut boxes: MessageBoxes,
) {
    if question.is_changed() {
        for entity in &open {
            boxes.commands.entity(entity).despawn();
        }
    } else if !open.is_empty() {
        return;
    }
    let Some(Talisman { ref_id, .. }) = question.0 else {
        return;
    };
    let file = file.get_or_insert_with(|| asset_server.load(LAYOUT));
    let needed = [PICTURE, YES, NO, NAME];
    let window = files.get(&*file);
    let Some(window) = window.and_then(|file| window_of(LAYOUT, file, &[GROUND], &needed)) else {
        return;
    };
    let root = (
        QuestionBox,
        Name::from("Collection Question"),
        DespawnOnExit(SceneState::GameWorld),
    );
    let size = (window.rect.w as f32, window.rect.h as f32);
    let title = ("UIIT_STT_CONFIRM_BOX", "Confirmation window");
    let Some(asked) = boxes.open(root, size, title) else {
        return;
    };
    let drawn = boxes.draw_window(&asked, &window);
    let [yes, no] = [YES, NO].map(|id| drawn.by_id[&id]);
    boxes.commands.entity(yes).insert(button()).observe(on_yes);
    boxes.commands.entity(no).insert(button()).observe(on_no);
    boxes.answers(&asked, yes, no);

    let name = item_name(&boxes.tables.item_data, &boxes.tables.text_names, ref_id);
    boxes.write(&drawn, NAME, name);
    let picture = talisman(&boxes.tables, ref_id);
    if let Some(picture) = picture.map(|(_, talisman)| format!("media://{}", talisman.icon)) {
        boxes.picture(drawn.by_id[&PICTURE], picture);
    }
}

fn on_yes(
    _: On<Activate>,
    mut question: ResMut<Question>,
    mut uses: MessageWriter<UseItemRequest>,
) {
    if let Some(Talisman { slot, ref_id }) = question.0.take() {
        uses.write(UseItemRequest {
            ref_id,
            slot: Some(slot),
            target_slot: None,
        });
    }
}

fn on_no(_: On<Activate>, mut question: ResMut<Question>) {
    question.0 = None;
}
