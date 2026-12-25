//! A window's rects, read at runtime from the player's own resinfo file.
//!
//! Idea: the original keeps each window's control rects in data
//! (`Media/resinfo/if*.txt`), and [`InterfaceText`] already parses that grammar
//! by key. So a window names its file and picks its blocks instead of
//! transcribing rects: [`InterfaceText::rect`] finds one block's `Rect`, and
//! [`WindowResinfo`] is the one way a window gets the file. Missing data is an
//! error the window reports, never a fallback to numbers written in code.

use super::resinfo::InterfaceText;
pub use super::resinfo::MissingRect;
use super::InterfaceTextAsset;
use bevy::asset::LoadState;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

/// The one way a window reads its rects at runtime.
///
/// Per system it keeps the file's handle, so the file stays loaded once a
/// window has asked for it (windows on the same path share the asset), and
/// whether the window has already said that it cannot be drawn.
#[derive(SystemParam)]
pub struct WindowResinfo<'w, 's> {
    server: Res<'w, AssetServer>,
    files: Res<'w, Assets<InterfaceTextAsset>>,
    handle: Local<'s, Option<Handle<InterfaceTextAsset>>>,
    reported: Local<'s, bool>,
}

impl WindowResinfo<'_, '_> {
    /// What `pick` takes out of the file at `path` for `window`: `None` while
    /// the file loads, and `None` for good when the file or one of its blocks
    /// is missing — warned once, naming the window and the section.
    pub fn read<T>(
        &mut self,
        window: &str,
        path: &str,
        pick: impl FnOnce(&InterfaceText) -> Result<T, MissingRect>,
    ) -> Option<T> {
        let server = &self.server;
        let handle: &Handle<InterfaceTextAsset> = self
            .handle
            .get_or_insert_with(|| server.load(path.to_owned()));
        let missing = match self.files.get(handle) {
            Some(file) => match pick(file) {
                Ok(layout) => return Some(layout),
                Err(missing) => missing.to_string(),
            },
            None => match server.load_state(handle) {
                LoadState::Failed(error) => error.to_string(),
                _ => return None,
            },
        };
        if !*self.reported {
            *self.reported = true;
            warn!("{window}: not drawn, {path} cannot lay it out: {missing}");
        }
        None
    }
}
