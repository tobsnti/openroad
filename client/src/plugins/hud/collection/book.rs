//! The book itself. Its frame is there from the start, and what stands in it comes with the file.
//! After that only words, pictures and what shows are written.

use bevy::prelude::*;
use bevy::text::LineHeight;
use bevy::ui_widgets::Activate;
use sro_layout::tree::{Art, IRect, LayoutNode};
use sro_ui::tooltip::{Tooltip, TooltipSource};

use super::story::Story;
use super::{controls_of, draw, name, Arrived, Collected, CollectionWindowState, Place};
use crate::assets::textdata::collectionbook::CollectionTheme;
use crate::assets::twodt::TwoDtAsset;
use crate::assets::FontAssets;
use crate::plugins::hud::consignment::ui::{button, shown_if};
use crate::plugins::hud::game_window::spawn_game_window;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::window_positions::Stand;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

const LAYOUT: &str = "media://res_ui/nifcollectionwnd.2dt";
/// What the frame of the window leaves of the 683 x 395 in the file.
const CONTENT_SIZE: (f32, f32) = (659.0, 343.0);

// The numbers of the controls in the file.
const CLOSE: i32 = 992;
const THEMES: i32 = 1087;
/// The tables have four themes of eight talismans, so nothing here scrolls.
const THEME_ROWS: [i32; 7] = [991, 1088, 1090, 1092, 1094, 1096, 1098];
const THEME_NAME: i32 = 1082;
const ABOUT: i32 = 1103;
const DESCRIPTION: i32 = 53;
const TALISMANS: i32 = 1112;
const SLOTS: [i32; 8] = [52, 57, 61, 65, 69, 73, 77, 81];
const BACK: i32 = 1002;
const GLOW: i32 = 1003;
/// The bar of the chosen theme. It is not in the file, and lies over the usual one.
const LIT_BAR: i32 = -1;
const LIT_BAR_ART: &str = "interface\\ifcommon\\com_bar01select_left.ddj";

/// The longest description takes six lines of the 75 that its box is high.
const DESCRIPTION_LINE: f32 = 12.5;

/// The back of the card goes up in a glow: 13 pictures beside each other, each for so long
/// `[F OpenVSRO, e404152d5: CNIFCollectionItemSlot]`. In the file only the first slot has them.
const GLOW_ART: &str = "interface\\ifcommon\\com_collection_effect.ddj";
const GLOW_PICTURES: usize = 13;
const GLOW_SIZE: Vec2 = Vec2::new(128.0, 168.0);
const GLOW_STEP: f32 = 0.1;

/// The window, with the file of its layout until that is drawn.
#[derive(Component)]
pub(super) struct BookWindow(Option<Handle<TwoDtAsset>>);

/// The row of a theme, with its number.
#[derive(Component)]
struct ThemeRow(u32);

#[derive(Component)]
pub(super) struct LitBar(u32);

#[derive(Component)]
pub(super) struct Description;

/// The back of a card. The card of a talisman that the player has lies on it.
#[derive(Component)]
pub(super) struct Slot(u32);

#[derive(Component)]
pub(super) struct Card(Place);

/// Over a slot, and for how long its talisman has been lighting up.
#[derive(Component)]
pub(super) struct Glow {
    slot: u32,
    since: Option<f32>,
}

pub(super) fn spawn_book(
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    tables: Res<Tables>,
    cameras: Query<Entity, With<Camera2d>>,
    mut commands: Commands,
) {
    let Some(camera) = cameras.iter().next() else {
        return;
    };
    let strings = &tables.ui_strings;
    let window = spawn_game_window(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        strings.get_or("UIIT_PAG_COLLECTION_WINDOW", "Collection book"),
        CONTENT_SIZE,
        (0.0, 0.0),
        hud_scale(),
    );
    commands.entity(window.root).insert((
        BookWindow(Some(asset_server.load(LAYOUT))),
        Stand::Middle,
        DespawnOnExit(SceneState::GameWorld),
    ));
    commands
        .entity(window.expect_close_button())
        .observe(on_close);
}

pub(super) fn fill_book(
    asset_server: Res<AssetServer>,
    files: Res<Assets<TwoDtAsset>>,
    fonts: Res<FontAssets>,
    tables: Res<Tables>,
    mut windows: Query<(Entity, &mut BookWindow)>,
    mut commands: Commands,
) {
    for (window, mut file) in &mut windows {
        let Some(layout) = file.0.as_ref().and_then(|file| files.get(file)) else {
            continue;
        };
        let mut controls = controls_of(LAYOUT, layout);
        file.0 = None;
        complete(&mut controls);
        for (path, control, text) in draw(
            &mut commands,
            &asset_server,
            &fonts,
            &tables,
            window,
            controls,
        ) {
            bind(&mut commands, &tables, &path, control, text);
        }
    }
}

/// What the file leaves to the code.
fn complete(controls: &mut [LayoutNode]) {
    for control in controls {
        if THEME_ROWS.contains(&control.id) {
            let lit = LayoutNode {
                id: LIT_BAR,
                art: Art::Image(LIT_BAR_ART.to_owned()),
                rect: IRect {
                    x: 0,
                    y: 0,
                    ..control.rect
                },
                children: Vec::new(),
                ..control.clone()
            };
            control.children.insert(0, lit);
        }
        match control.id {
            GLOW => (control.art, control.uv) = (Art::Image(GLOW_ART.to_owned()), None),
            DESCRIPTION => control.valign = 0,
            _ => {}
        }
        complete(&mut control.children);
    }
}

/// Tell the control at `path`, which counts from the window inward, what it does.
fn bind(
    commands: &mut Commands,
    tables: &Tables,
    path: &[i32],
    control: Entity,
    text: Option<Entity>,
) {
    match (path, text) {
        (&[CLOSE], _) => {
            let mut close = commands.entity(control);
            close.insert(button()).observe(on_close);
        }
        (&[THEMES, row], _) => {
            if let Some(theme) = theme_in(tables, row) {
                let mut row = commands.entity(control);
                row.insert((ThemeRow(theme.index), button()));
                row.observe(on_theme);
            }
        }
        (&[THEMES, row, LIT_BAR], _) => {
            let mut bar = commands.entity(control);
            bar.insert(Visibility::Hidden);
            if let Some(theme) = theme_in(tables, row) {
                bar.insert(LitBar(theme.index));
            }
        }
        (&[THEMES, row, THEME_NAME], Some(text)) => {
            let theme = theme_in(tables, row);
            if let Some(name) = theme.and_then(|theme| tables.text_names.name(&theme.name_key)) {
                commands.entity(text).insert(Text::new(name));
            }
        }
        (&[ABOUT, DESCRIPTION], Some(text)) => {
            let line = LineHeight::Px(DESCRIPTION_LINE * hud_scale());
            let mut text = commands.entity(text);
            text.insert((Description, TextLayout::default(), line));
        }
        (&[TALISMANS, slot, BACK], _) => {
            if let Some(slot) = number_of(slot) {
                commands.entity(control).insert(Slot(slot));
            }
        }
        (&[TALISMANS, slot, GLOW], _) => {
            if let Some(slot) = number_of(slot) {
                let glow = Glow { slot, since: None };
                commands.entity(control).insert((glow, Visibility::Hidden));
            }
        }
        _ => {}
    }
}

fn theme_in(tables: &Tables, row: i32) -> Option<&CollectionTheme> {
    let row = THEME_ROWS.iter().position(|at| *at == row)?;
    tables.collection_book.table()?.themes.get(row)
}

/// The number of a slot within its theme, from 1.
fn number_of(slot: i32) -> Option<u32> {
    (1..)
        .zip(SLOTS)
        .find(|(_, at)| *at == slot)
        .map(|(number, _)| number)
}

fn on_close(_: On<Activate>, mut state: ResMut<CollectionWindowState>) {
    state.open = false;
}

fn on_theme(
    activate: On<Activate>,
    rows: Query<&ThemeRow>,
    mut state: ResMut<CollectionWindowState>,
) {
    if let Ok(ThemeRow(theme)) = rows.get(activate.entity) {
        state.theme = Some(*theme);
    }
}

fn on_card(activate: On<Activate>, cards: Query<&Card>, mut story: ResMut<Story>) {
    if let Ok(Card(place)) = cards.get(activate.entity) {
        *story = Story(Some(*place));
    }
}

pub(super) fn show_book(
    state: Res<CollectionWindowState>,
    mut windows: Query<&mut Node, With<BookWindow>>,
) {
    let display = if state.open {
        Display::Flex
    } else {
        Display::None
    };
    for mut window in &mut windows {
        if window.display != display {
            window.display = display;
        }
    }
}

/// The chosen theme, and on its slots the cards of the talismans that the player has.
#[allow(clippy::too_many_arguments)]
pub(super) fn show_theme(
    state: Res<CollectionWindowState>,
    collected: Res<Collected>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    fresh: Query<(), Added<Slot>>,
    mut bars: Query<(&LitBar, &mut Visibility)>,
    mut descriptions: Query<&mut Text, With<Description>>,
    slots: Query<(Entity, &Slot)>,
    cards: Query<Entity, With<Card>>,
    mut commands: Commands,
) {
    if !state.is_changed() && !collected.is_changed() && fresh.is_empty() {
        return;
    }
    for (bar, mut visibility) in &mut bars {
        visibility.set_if_neq(shown_if(state.theme == Some(bar.0)));
    }
    for card in &cards {
        commands.entity(card).despawn();
    }
    let book = tables.collection_book.table();
    let mut themes = book.into_iter().flat_map(|book| &book.themes);
    let theme = themes.find(|theme| state.theme == Some(theme.index));
    let words = theme.and_then(|theme| tables.text_names.name(&theme.desc_key));
    for mut description in &mut descriptions {
        description.0 = words.unwrap_or_default().to_owned();
    }
    let (Some(book), Some(theme)) = (book, theme) else {
        return;
    };
    for (slot, Slot(number)) in &slots {
        let place = (theme.index, *number);
        let Some(talisman) = collected.get(book, place) else {
            continue;
        };
        let picture = ImageNode {
            image: asset_server.load(format!("media://{}", talisman.icon)),
            image_mode: NodeImageMode::Stretch,
            ..default()
        };
        let whole = Node {
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            ..default()
        };
        let name = TooltipSource(Tooltip::plain(name(&tables, talisman)));
        let card = (Card(place), button(), whole, picture, name, ChildOf(slot));
        commands.spawn(card).observe(on_card);
    }
}

/// The slots of the talismans that have just come light up, each once.
pub(super) fn light_up(
    time: Res<Time>,
    mut arrived: MessageReader<Arrived>,
    mut glows: Query<(&mut Glow, &mut ImageNode, &mut Visibility)>,
) {
    let arrived: Vec<u32> = arrived.read().map(|Arrived(slot)| *slot).collect();
    for (mut glow, mut image, mut visibility) in &mut glows {
        let since = match glow.since {
            _ if arrived.contains(&glow.slot) => 0.0,
            Some(since) => since + time.delta_secs(),
            None => continue,
        };
        image.rect = glow_picture(since);
        glow.since = image.rect.map(|_| since);
        visibility.set_if_neq(shown_if(image.rect.is_some()));
    }
}

/// The part of [`GLOW_ART`] that shows so many seconds after the talisman has come.
fn glow_picture(since: f32) -> Option<Rect> {
    let number = (since / GLOW_STEP) as usize;
    let corner = Vec2::new(number as f32 * GLOW_SIZE.x, 0.0);
    (number < GLOW_PICTURES).then(|| Rect::from_corners(corner, corner + GLOW_SIZE))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::hud::collection::tests::tables;
    use crate::plugins::hud::window_smoke::layout_app;

    #[test]
    fn a_slot_has_a_card_once_the_player_has_its_talisman() {
        let (mut app, _) = layout_app(UVec2::new(1600, 900));
        app.insert_resource(tables())
            .insert_resource(Collected([(7, 2)].into()))
            .init_resource::<CollectionWindowState>()
            .add_systems(Update, show_theme);
        let slots = [1, 2].map(|slot| app.world_mut().spawn(Slot(slot)).id());
        let mut have_cards = |theme| {
            let mut state = app.world_mut().resource_mut::<CollectionWindowState>();
            state.theme = theme;
            app.update();
            slots.map(|slot| app.world().get::<Children>(slot).is_some())
        };
        assert_eq!(have_cards(None), [false, false]);
        assert_eq!(have_cards(Some(7)), [false, true]);
        assert_eq!(have_cards(Some(8)), [false, false], "another theme");
    }

    #[test]
    fn the_glow_goes_through_its_pictures_once() {
        let picture = |number: f32| {
            let left = number * 128.0;
            Some(Rect::new(left, 0.0, left + 128.0, 168.0))
        };
        assert_eq!(glow_picture(0.0), picture(0.0));
        assert_eq!(glow_picture(1.25), picture(12.0));
        assert_eq!(glow_picture(1.35), None);
    }
}
