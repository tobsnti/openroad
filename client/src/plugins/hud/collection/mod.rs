//! The collection book of the talismans, the original's `CNIFCollectionWnd`
//! `[F OpenVSRO, e404152d5: CNIFCollectionWnd, CNIFCollectionItemSlot]`.
//!
//! What there is to collect stands in the tables of the client. The server tells at the entrance
//! which of it the player has (0x3013). There is no packet for one talisman more: it is in the
//! book as soon as the server has let the player use it (0xB04C).

mod book;
pub mod question;
mod story;

use std::collections::BTreeSet;

use bevy::prelude::*;
use packets::agent::prelude::ItemUseResponse;
use sro_layout::tree::{LayoutDoc, LayoutNode};

use self::question::Question;
use self::story::Story;
use crate::assets::textdata::collectionbook::{CollectionBookTable, CollectionItem};
use crate::assets::twodt::TwoDtAsset;
use crate::assets::FontAssets;
use crate::plugins::audio_events::{spawn_sound, Channel, Sound};
use crate::plugins::hud::game_window::WindowAnchor;
use crate::plugins::hud::layout::spawn_node;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::underbar::cast::{unpack_type_id, UseItemRequest};
use crate::plugins::hud::window_order::WindowOrder;
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::player::Player;
use crate::plugins::settings::options::GameOptions;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// The type ids of a talisman.
pub const TALISMAN: (u32, u32, u32, u32) = (3, 3, 12, 5);

/// What sounds when a talisman joins the book. `effectsound.txt` has no row for
/// it: the original plays the file itself [F Silkroad-Reimagined, 0caa0d1ab].
const ARRIVAL_SOUND: &str = "data://prim/snd/ui/eventcomplete1.wav";

/// Where a talisman belongs: the number of its theme, and its slot there, from 1.
type Place = (u32, u32);

/// The talismans that the player has in the book.
#[derive(Resource, Default)]
struct Collected(BTreeSet<Place>);

impl Collected {
    /// The talisman that belongs there, if the player has it.
    fn get<'a>(&self, book: &'a CollectionBookTable, place: Place) -> Option<&'a CollectionItem> {
        let mut items = book.items.iter();
        let item = items.find(|item| book.place_of(&item.code) == Some(place))?;
        self.0.contains(&place).then_some(item)
    }
}

#[derive(Resource, Default)]
pub struct CollectionWindowState {
    pub open: bool,
    /// The number of the theme that shows.
    theme: Option<u32>,
}

/// A talisman has come into this slot of the theme that shows.
#[derive(Message)]
struct Arrived(u32);

/// The talisman that an item is, and where it belongs.
fn talisman(tables: &Tables, ref_id: u32) -> Option<(Place, &CollectionItem)> {
    let row = tables.item_data.get(&(ref_id as i32))?;
    let book = tables.collection_book.table()?;
    let item = book
        .items
        .iter()
        .find(|item| item.code == *row.code_name())?;
    Some((book.place_of(&item.code)?, item))
}

/// The name of the item that a talisman is.
fn name(tables: &Tables, talisman: &CollectionItem) -> String {
    let mut rows = tables
        .item_data
        .data()
        .into_iter()
        .flat_map(|data| data.0.values());
    let row = rows.find(|row| *row.code_name() == talisman.code);
    let name = row.and_then(|row| tables.text_names.name(row.name_key()?));
    name.unwrap_or(&talisman.code).to_owned()
}

/// What the player has when it comes into the world.
fn read_record(
    fresh: Query<&CharacterInfo, (With<Player>, Added<CharacterInfo>)>,
    mut collected: ResMut<Collected>,
) {
    for info in &fresh {
        collected.0 = info
            .collection
            .iter()
            .flat_map(|entry| entry.held())
            .collect();
    }
}

/// The server has taken a talisman: the book opens at it
/// `[F OpenVSRO, e404152d5: CNetProcessIn, CNIFCollectionWnd::ShowTheme]`.
///
/// The answer names the slot of the bag, which may be empty by now, so the item is the one that
/// the player used last.
#[allow(clippy::too_many_arguments)]
fn enter_talisman(
    mut uses: MessageReader<UseItemRequest>,
    mut answers: MessageReader<ItemUseResponse>,
    mut used: Local<Option<Place>>,
    tables: Res<Tables>,
    windows: Query<&WindowAnchor, With<book::BookWindow>>,
    mut collected: ResMut<Collected>,
    mut state: ResMut<CollectionWindowState>,
    mut order: ResMut<WindowOrder>,
    mut arrived: MessageWriter<Arrived>,
) {
    for request in uses.read() {
        let place = talisman(&tables, request.ref_id).map(|(place, _)| place);
        *used = place.or(*used);
    }
    for answer in answers.read() {
        let ItemUseResponse::Success { type_id, .. } = answer else {
            continue;
        };
        if unpack_type_id(*type_id) != TALISMAN {
            continue;
        }
        if let Some((theme, slot)) = used.take() {
            collected.0.insert((theme, slot));
            (state.open, state.theme) = (true, Some(theme));
            windows.iter().for_each(|window| order.raise(*window));
            arrived.write(Arrived(slot));
        }
    }
}

fn play_arrival(
    mut arrived: MessageReader<Arrived>,
    options: Res<GameOptions>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    if arrived.read().count() > 0 {
        let sound = Sound::new(asset_server.load(ARRIVAL_SOUND), Channel::Effect);
        spawn_sound(&mut commands, &options.audio, sound);
    }
}

/// The controls of the window in a `.2dt`.
fn controls_of(path: &str, file: &TwoDtAsset) -> Vec<LayoutNode> {
    match LayoutDoc::from_2dt(path, file) {
        Ok(mut layout) => std::mem::take(&mut layout.windows[0].root[0].children),
        Err(error) => {
            error!("{path}: {error}");
            Vec::new()
        }
    }
}

/// A control on the screen: its number after those of the controls it lies in, and its text.
type Drawn = (Vec<i32>, Entity, Option<Entity>);

/// Draw the controls of a file into the `window` they belong to. The file counts from the corner
/// of the window, not from its content.
fn draw(
    commands: &mut Commands,
    asset_server: &AssetServer,
    fonts: &FontAssets,
    tables: &Tables,
    window: Entity,
    controls: Vec<LayoutNode>,
) -> Vec<Drawn> {
    let font = TextFont::from(fonts.two.clone());
    let mut drawn = Vec::new();
    let mut open = vec![(window, Vec::new(), controls)];
    while let Some((parent, around, controls)) = open.pop() {
        for node in controls {
            let (strings, s) = (&tables.ui_strings, hud_scale());
            let (control, text) =
                spawn_node(commands, asset_server, strings, &font, &node, parent, s);
            let path = [around.as_slice(), &[node.id]].concat();
            open.push((control, path.clone(), node.children));
            drawn.push((path, control, text));
        }
    }
    drawn
}

fn close_all(
    mut state: ResMut<CollectionWindowState>,
    mut question: ResMut<Question>,
    mut story: ResMut<Story>,
) {
    *state = CollectionWindowState::default();
    *question = Question::default();
    *story = Story::default();
}

pub struct CollectionPlugin;

impl Plugin for CollectionPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Collected>()
            .init_resource::<CollectionWindowState>()
            .init_resource::<Question>()
            .init_resource::<Story>()
            .add_message::<Arrived>()
            .add_systems(OnEnter(SceneState::GameWorld), book::spawn_book)
            .add_systems(OnExit(SceneState::GameWorld), close_all)
            .add_systems(
                Update,
                (
                    read_record,
                    enter_talisman,
                    play_arrival,
                    book::fill_book,
                    book::show_book,
                    book::show_theme,
                    book::light_up,
                    story::tell_story,
                    question::ask,
                )
                    .chain()
                    .run_if(in_state(SceneState::GameWorld)),
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::textdata::collectionbook::CollectionTheme;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::test_row;
    use crate::plugins::textdata::{ClientCollectionBook, ClientItemData};

    const REF_ID: u32 = 24100;

    /// A theme with the number 7. Its second slot is for the talisman [`REF_ID`].
    pub fn tables() -> Tables {
        let theme = CollectionTheme {
            index: 7,
            code: "THEME".into(),
            name_key: "SN_THEME".into(),
            desc_key: "SN_THEME_DESC".into(),
            item_count: 2,
        };
        let talisman = CollectionItem {
            code: "TALISMAN".into(),
            theme_code: "THEME".into(),
            slot: 2,
            story_key: "SN_STORY".into(),
            icon: "icon/talisman.ddj".into(),
        };
        let mut row = vec![String::from("0"); 161];
        row[2] = "TALISMAN".into();
        for (column, id) in (9..).zip([3, 3, 12, 5]) {
            row[column] = id.to_string();
        }
        let items = ItemData([(REF_ID as i32, test_row(row))].into());
        Tables {
            item_data: ClientItemData::from_data(items),
            collection_book: ClientCollectionBook::from_table(CollectionBookTable {
                themes: vec![theme],
                items: vec![talisman],
            }),
            ..default()
        }
    }

    #[test]
    fn a_talisman_is_in_the_book_once_the_server_has_taken_it() {
        let mut app = App::new();
        app.add_message::<UseItemRequest>()
            .add_message::<ItemUseResponse>()
            .add_message::<Arrived>()
            .init_resource::<Collected>()
            .init_resource::<CollectionWindowState>()
            .init_resource::<WindowOrder>()
            .insert_resource(tables())
            .add_systems(Update, enter_talisman);

        app.world_mut().write_message(UseItemRequest {
            ref_id: REF_ID,
            slot: Some(13),
            target_slot: None,
        });
        app.world_mut()
            .write_message(ItemUseResponse::Error { code: 0x1818 });
        app.update();
        assert!(app.world().resource::<Collected>().0.is_empty(), "refused");

        app.world_mut().write_message(ItemUseResponse::Success {
            slot: 13,
            remaining: 0,
            type_id: (3 << 2) | (3 << 5) | (12 << 7) | (5 << 11),
        });
        app.update();
        let collected = app.world().resource::<Collected>();
        assert_eq!(collected.0, BTreeSet::from([(7, 2)]));
        let state = app.world().resource::<CollectionWindowState>();
        assert!(state.open && state.theme == Some(7));
    }
}
