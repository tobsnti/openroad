//! The windows that a `.2dt` of the player's data draws, in the frame that all windows share. A
//! module builds its window once, when it opens, and after that writes only what changes.

use bevy::ecs::system::{IntoObserverSystem, SystemParam};
use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use sro_layout::tree::{LayoutDoc, LayoutNode};

use crate::assets::twodt::TwoDtAsset;
use crate::assets::FontAssets;
use crate::plugins::hud::game_window::spawn_game_window;
use crate::plugins::hud::layout::spawn_node;
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::hud::scroll_bar::spawn_scroll_list;
use crate::plugins::hud::window_positions::Stand;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// What such a window is drawn with. A system reads one file only.
#[derive(SystemParam)]
pub struct FileWindows<'w, 's> {
    pub commands: Commands<'w, 's>,
    pub tables: Res<'w, Tables>,
    pub asset_server: Res<'w, AssetServer>,
    fonts: Res<'w, FontAssets>,
    files: Res<'w, Assets<TwoDtAsset>>,
    file: Local<'s, Option<Handle<TwoDtAsset>>>,
    cameras: Query<'w, 's, Entity, With<Camera2d>>,
}

impl FileWindows<'_, '_> {
    /// An empty window in the middle of the screen, and the controls of `path` that go in it. They
    /// count from the corner of the window, not from its content. `None` while the file is loading,
    /// so a window that is not drawn yet is tried again.
    #[track_caller]
    pub fn open<M>(
        &mut self,
        window: impl Component,
        path: &'static str,
        content_size: (f32, f32),
        (key, english): (&str, &str),
        on_close: impl IntoObserverSystem<Activate, (), M>,
    ) -> Option<(Entity, Vec<LayoutNode>)> {
        let asset_server = &self.asset_server;
        let file = self.file.get_or_insert_with(|| asset_server.load(path));
        let layout = LayoutDoc::from_2dt(path, self.files.get(&*file)?);
        let layout = layout.inspect_err(|error| error_once!("{path}: {error}"));
        let controls = layout.ok()?.windows.swap_remove(0).root.swap_remove(0);
        let frame = spawn_game_window(
            &mut self.commands,
            asset_server,
            &self.fonts,
            self.cameras.iter().next()?,
            self.tables.ui_strings.get_or(key, english),
            content_size,
            (0.0, 0.0),
            scale(),
        );
        self.commands.entity(frame.root).insert((
            window,
            Stand::Middle,
            DespawnOnExit(SceneState::GameWorld),
        ));
        self.commands
            .entity(frame.expect_close_button())
            .observe(on_close);
        Some((frame.root, controls.children))
    }

    /// Spawn a control in another, and its words if it has some.
    pub fn spawn(&mut self, control: &LayoutNode, parent: Entity) -> (Entity, Option<Entity>) {
        let font = self.font();
        let strings = &self.tables.ui_strings;
        let server = &self.asset_server;
        spawn_node(
            &mut self.commands,
            server,
            strings,
            &font,
            control,
            parent,
            scale(),
        )
    }

    /// Spawn a `list` that scrolls at `place`, and its bar with the `Rect` `bar`. The caller fills it.
    pub fn spawn_list(
        &mut self,
        place: (f32, f32, f32, f32),
        bar: (f32, f32, f32, f32),
        step: f32,
        list: impl Component,
        window: Entity,
    ) {
        let server = &self.asset_server;
        self.commands.entity(window).with_children(|window| {
            spawn_scroll_list(window, server, place, bar, step, scale()).insert(list);
        });
    }

    /// That of the words.
    pub fn font(&self) -> TextFont {
        TextFont::from(self.fonts.nine.clone())
    }
}

/// **Ours**: for a place that is too narrow for the English words at the size of the others.
pub fn small_font(font: &TextFont) -> TextFont {
    TextFont {
        font_size: FontSize::Px(text_px(9.0, scale())),
        ..font.clone()
    }
}

/// These windows ask for it here only.
fn scale() -> f32 {
    hud_scale()
}
