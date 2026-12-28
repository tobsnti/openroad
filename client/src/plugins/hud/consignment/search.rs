//! The page with the goods of all players, the original's `CNIFOpenMarketSearchWnd` `[F OpenVSRO,
//! e404152d5: CNIFOpenMarketSearchWnd::OnBindControls, ::OnSearchClicked, ::OnPageChanged]`.

use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::Activate;

use super::boxes::Question;
use super::model::Consignment;
use super::ui::{button, enable, shown_if, ConsignmentWindow, Rest};
use crate::plugins::hud::chat::input::prefill_whisper_input;
use crate::plugins::hud::chat::model::ChatState;
use crate::plugins::hud::chat::ui::ChatInputBox;
use crate::plugins::hud::combo_box::ComboBox;
use crate::plugins::hud::file_window::small_font;
use crate::plugins::hud::market_search::{spawn_field, Field, Picked, SEARCH_REST};
use crate::plugins::hud::page_strip::{PageStrip, TurnTo};
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::textdata::Tables;

/// The field for a name. The original has it, but never shows it.
pub const NAME_FIELD: [i32; 3] = [191, 5, 70];
/// The numbers of the fields for the kind of item, its part and its grade.
const FIELDS: [i32; 3] = [80, 81, 82];

#[derive(Component)]
pub struct FoundPages;

/// The buttons for a chosen good.
#[derive(Component)]
pub struct ForChosen;

#[derive(Component)]
pub struct AboutSeller;

#[derive(Component)]
pub struct SellerName;

/// Tell the control at `path`, which counts from the window inward, what it does.
pub fn bind(
    commands: &mut Commands,
    asset_server: &AssetServer,
    font: &TextFont,
    path: &[i32],
    control: Entity,
    text: Option<Entity>,
) {
    let mut entity = commands.entity(control);
    match *path {
        [191, 17] => {
            entity.insert((ForChosen, button())).observe(on_whisper);
        }
        [191, 18] => {
            entity.insert((ForChosen, button())).observe(on_buy);
        }
        [191, 60] => {
            entity
                .insert((FoundPages, PageStrip::default()))
                .observe(on_turn);
        }
        [191, 5, 50] => {
            entity.insert(button()).observe(on_search);
        }
        [191, 5, 23] => {
            entity.insert((AboutSeller, Visibility::Hidden));
        }
        [191, 5, 24] => {
            entity.insert((AboutSeller, Visibility::Hidden));
            if let Some(text) = text {
                commands.entity(text).insert(SellerName);
            }
        }
        [191, 5, number] => {
            if let Some(place) = FIELDS.iter().position(|&field| field == number) {
                let font = small_font(font);
                spawn_field::<ConsignmentWindow>(commands, asset_server, font, control, place);
            }
        }
        _ => {}
    }
}

fn on_search(
    activate: On<Activate>,
    fields: Query<(&Field<ConsignmentWindow>, &ComboBox)>,
    tables: Res<Tables>,
    mut state: ResMut<Consignment>,
    mut log: ResMut<SystemMessageLog>,
    mut commands: Commands,
) {
    if let Some((kind, grade)) = Picked::of(fields.iter()).wanted(&tables) {
        state.search.look_for(kind, grade);
        state.chosen = None;
        let rest = Rest::seconds(SEARCH_REST);
        commands.entity(activate.entity).insert(rest);
    } else {
        log.tell(tables.ui_strings.get_or(
            "UIIT_STT_OPEN_MARKET_FIND_ERROR",
            "Invalid search criteria.  Cannot search items.",
        ));
    }
}

fn on_turn(turn: On<TurnTo>, mut state: ResMut<Consignment>) {
    state.search.page = turn.page;
    state.chosen = None;
}

fn on_whisper(
    _: On<Activate>,
    state: Res<Consignment>,
    mut focus: ResMut<InputFocus>,
    mut chat: ResMut<ChatState>,
    mut input: Query<(Entity, &mut EditableText), With<ChatInputBox>>,
) {
    if let Some(good) = state.found_good() {
        prefill_whisper_input(&good.seller, &mut focus, &mut chat, &mut input);
    }
}

fn on_buy(_: On<Activate>, state: Res<Consignment>, mut question: ResMut<Question>) {
    if let Some(good) = state.found_good() {
        *question = Question::Buy(good.clone());
    }
}

/// The pages of what was found, and what there is to do with a chosen good.
pub fn show_search(
    state: Res<Consignment>,
    windows: Query<(), Added<ConsignmentWindow>>,
    mut strips: Query<&mut PageStrip, With<FoundPages>>,
    buttons: Query<Entity, With<ForChosen>>,
    mut about_seller: Query<&mut Visibility, With<AboutSeller>>,
    mut names: Query<&mut Text, With<SellerName>>,
    mut commands: Commands,
) {
    if !state.is_changed() && windows.is_empty() {
        return;
    }
    let (pages, page) = (state.search.pages, state.search.page);
    for mut strip in &mut strips {
        strip.set_if_neq(PageStrip { pages, page });
    }
    let good = state.found_good();
    for button in &buttons {
        enable(&mut commands, button, good.is_some());
    }
    for mut visibility in &mut about_seller {
        visibility.set_if_neq(shown_if(good.is_some()));
    }
    for mut name in &mut names {
        name.0 = good.map(|good| good.seller.clone()).unwrap_or_default();
    }
}
