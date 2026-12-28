//! What the windows of the mall are drawn with: the user's own `resinfo`, words and pictures.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use crate::assets::resinfo::interface_text::{Element, InterfaceTextAsset, Value};
use crate::assets::FontAssets;
use crate::plugins::hud::community::page::{spawn_tree, text_font};
use crate::plugins::hud::layout::{HudLayouts, LayoutEntities};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::textdata::Tables;

#[derive(SystemParam)]
pub struct Drawing<'w> {
    pub asset_server: Res<'w, AssetServer>,
    pub fonts: Res<'w, FontAssets>,
    pub tables: Res<'w, Tables>,
    layouts: Res<'w, HudLayouts>,
    files: Res<'w, Assets<InterfaceTextAsset>>,
}

impl Drawing<'_> {
    pub fn scale(&self) -> f32 {
        hud_scale()
    }

    /// All controls of a file, once it has loaded.
    pub fn controls(&self, file: &str) -> Option<Vec<&Element>> {
        let tree = self.layouts.get(file, &self.files)?;
        let controls = tree.0.iter().flat_map(|section| &section.structs);
        Some(controls.collect())
    }

    /// Draws `controls` on `on`, the first of them on top.
    pub fn draw<'a>(
        &self,
        commands: &mut Commands,
        controls: impl IntoIterator<Item = &'a Element>,
        on: Entity,
    ) -> LayoutEntities {
        let strings = &self.tables.ui_strings;
        let font = TextFont::from(self.fonts.two.clone());
        let server = &self.asset_server;
        spawn_tree(commands, server, strings, &font, controls, on, self.scale())
    }

    pub fn font(&self) -> TextFont {
        text_font(&self.fonts, self.scale())
    }

    pub fn picture(&self, path: impl Into<String>) -> ImageNode {
        ImageNode::new(self.asset_server.load(path.into()))
    }

    /// A text of the user's client, or its key where it has none.
    pub fn word(&self, key: &str) -> String {
        let word = self.tables.ui_strings.get(key);
        word.unwrap_or(key).to_owned()
    }
}

/// Whether the `ID` of a control is one of these.
pub fn is_one_of(control: &Element, ids: &[i32]) -> bool {
    let id = control.entries.get("ID");
    matches!(id, Some(Value::Integer(id)) if ids.contains(id))
}
