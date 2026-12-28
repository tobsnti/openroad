//! What the book tells about a talisman, `CNIFCollectionItemStory`
//! `[F OpenVSRO, e404152d5: CNIFCollectionItemSlot]`.

use bevy::prelude::*;
use bevy::text::LineHeight;
use bevy::ui_widgets::Activate;

use super::{controls_of, draw, name, Collected, Place};
use crate::assets::twodt::TwoDtAsset;
use crate::assets::FontAssets;
use crate::plugins::hud::consignment::ui::button;
use crate::plugins::hud::game_window::spawn_game_window;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::window_positions::Stand;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

const LAYOUT: &str = "media://res_ui/nifcollectionitemstory.2dt";
/// What the frame of the window leaves of the 454 x 568 in the file.
const CONTENT_SIZE: (f32, f32) = (430.0, 516.0);

// The numbers of the controls in the file.
const CLOSE: i32 = 6;
const WORDS: i32 = 14;
const NAME: i32 = 27;
const PICTURE: i32 = 28;

/// The talisman whose story is open.
#[derive(Resource, Default)]
pub(super) struct Story(pub Option<Place>);

#[derive(Component)]
pub(super) struct StoryWindow;

/// The window is there as long as a story is open.
#[allow(clippy::too_many_arguments)]
pub(super) fn tell_story(
    story: Res<Story>,
    collected: Res<Collected>,
    asset_server: Res<AssetServer>,
    files: Res<Assets<TwoDtAsset>>,
    fonts: Res<FontAssets>,
    tables: Res<Tables>,
    windows: Query<Entity, With<StoryWindow>>,
    cameras: Query<Entity, With<Camera2d>>,
    mut file: Local<Option<Handle<TwoDtAsset>>>,
    mut commands: Commands,
) {
    if story.is_changed() {
        for window in &windows {
            commands.entity(window).despawn();
        }
    } else if !windows.is_empty() {
        return;
    }
    let (Some(place), Some(book), Some(camera)) = (
        story.0,
        tables.collection_book.table(),
        cameras.iter().next(),
    ) else {
        return;
    };
    let file = file.get_or_insert_with(|| asset_server.load(LAYOUT));
    let (Some(talisman), Some(layout)) = (collected.get(book, place), files.get(&*file)) else {
        return;
    };

    let strings = &tables.ui_strings;
    let window = spawn_game_window(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        strings.get_or(
            "UIIT_PAG_COLLECTION_SCENARIO_BOOK",
            "Collection book for scenario",
        ),
        CONTENT_SIZE,
        (0.0, 0.0),
        hud_scale(),
    );
    commands.entity(window.root).insert((
        StoryWindow,
        Stand::Middle,
        DespawnOnExit(SceneState::GameWorld),
    ));
    commands
        .entity(window.expect_close_button())
        .observe(on_close);

    let mut controls = controls_of(LAYOUT, layout);
    for words in controls.iter_mut().filter(|control| control.id == WORDS) {
        words.valign = 0;
    }
    for (path, control, text) in draw(
        &mut commands,
        &asset_server,
        &fonts,
        &tables,
        window.root,
        controls,
    ) {
        match (path.as_slice(), text) {
            (&[CLOSE], _) => {
                let mut close = commands.entity(control);
                close.insert(button()).observe(on_close);
            }
            (&[NAME], Some(text)) => {
                let name = Text::new(name(&tables, talisman));
                commands.entity(text).insert(name);
            }
            (&[PICTURE], _) => {
                commands.entity(control).insert(ImageNode {
                    image: asset_server.load(format!("media://{}", talisman.icon)),
                    image_mode: NodeImageMode::Stretch,
                    ..default()
                });
            }
            (&[WORDS], Some(text)) => {
                let words = tables.text_names.name(&talisman.story_key);
                commands.entity(text).insert((
                    Text::new(words.unwrap_or_default()),
                    TextLayout::default(),
                    LineHeight::default(),
                ));
            }
            _ => {}
        }
    }
}

fn on_close(_: On<Activate>, mut story: ResMut<Story>) {
    *story = Story::default();
}
