//! Where a window's text keys come from. The client owns the loaded
//! `textuisystem.txt` (`ClientUiStrings`); `sro_ui` only asks for a key, so it
//! does not need to know the client.

use std::collections::HashMap;

use bevy::prelude::{Res, Resource};

/// A text key (`UIIT_STT_*`) to the player's text.
pub trait UiStrings {
    fn get(&self, key: &str) -> Option<&str>;
}

impl UiStrings for HashMap<String, String> {
    fn get(&self, key: &str) -> Option<&str> {
        HashMap::get(self, key).map(String::as_str)
    }
}

/// Window systems hold their strings as `Res<…>` and pass `&res`.
impl<T: UiStrings + Resource> UiStrings for Res<'_, T> {
    fn get(&self, key: &str) -> Option<&str> {
        T::get(self, key)
    }
}
