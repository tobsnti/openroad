//! A window's rects, read at runtime from the player's own resinfo file.
//!
//! Idea: the original keeps each window's control rects in data
//! (`Media/resinfo/if*.txt`), and [`InterfaceText`] already parses that grammar
//! by key. So a window names its file and picks its blocks instead of
//! transcribing rects: [`InterfaceText::rect`] finds one block's `Rect`, and
//! [`WindowResinfo`] is the one way a window gets the file. Missing data is an
//! error the window reports, never a fallback to numbers written in code.

use bevy::asset::LoadState;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use thiserror::Error;

use super::{InterfaceText, Value};

/// What a resinfo file lacks for a window; every case names its section.
#[derive(Error, Debug, PartialEq)]
pub enum MissingRect {
    #[error("no section {0}")]
    Section(String),
    #[error("no block {1} in section {0}")]
    Block(String, String),
    #[error("no Rect in block {1} of section {0}")]
    Rect(String, String),
}

impl InterfaceText {
    /// `block`'s `Rect` in `section` as `(x, y, width, height)`. The section
    /// is part of the key: `ifmessagebox.txt` authors a `GDR_MBS_BTN_OK` in
    /// both `MsgBoxStore` and `MsgBoxStoreMoney`, at different rects.
    pub fn rect(&self, section: &str, block: &str) -> Result<(f32, f32, f32, f32), MissingRect> {
        let element = self
            .0
            .iter()
            .find(|s| s.name == section)
            .ok_or_else(|| MissingRect::Section(section.into()))?
            .structs
            .iter()
            .find(|e| e.name == block)
            .ok_or_else(|| MissingRect::Block(section.into(), block.into()))?;
        match element.entries.get("Rect") {
            Some(Value::Rect {
                x,
                y,
                width,
                height,
            }) => Ok((*x as f32, *y as f32, *width as f32, *height as f32)),
            _ => Err(MissingRect::Rect(section.into(), block.into())),
        }
    }
}

/// The one way a window reads its rects at runtime.
///
/// Per system it keeps the file's handle, so the file stays loaded once a
/// window has asked for it (windows on the same path share the asset), and
/// whether the window has already said that it cannot be drawn.
#[derive(SystemParam)]
pub struct WindowResinfo<'w, 's> {
    server: Res<'w, AssetServer>,
    files: Res<'w, Assets<InterfaceText>>,
    handle: Local<'s, Option<Handle<InterfaceText>>>,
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
        let handle: &Handle<InterfaceText> = self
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

#[cfg(test)]
mod test {
    use super::*;

    /// A block is found by section and name: the same name in two sections
    /// answers per section (the player's `ifmessagebox.txt:605`, `:958`), and
    /// every miss names the section it looked in. The parser skips a malformed
    /// `Rect`, so that block has none.
    #[test]
    fn a_rect_is_found_by_section_and_block() {
        let file = InterfaceText::from(
            r#"
            Section = MsgBoxStore,"0,0,0,0","0"
            {
                GDR_MBS_BTN_OK:CIFButton
                {
                    Rect=RECT,"123,124,76,22"
                }
            }
            Section = MsgBoxStoreMoney,"0,0,0,0","0"
            {
                GDR_MBS_BTN_OK:CIFButton
                {
                    Rect=RECT,"123,101,76,24"
                }
                GDR_MBS_STATIC_AMOUNT:CIFStatic
                {
                    Rect=RECT,"malformed"
                }
            }
            "#
            .lines()
            .map(|line| line.trim().to_string())
            .collect::<Vec<_>>(),
        );
        let ok = |section| file.rect(section, "GDR_MBS_BTN_OK");
        assert_eq!(ok("MsgBoxStore"), Ok((123.0, 124.0, 76.0, 22.0)));
        assert_eq!(ok("MsgBoxStoreMoney"), Ok((123.0, 101.0, 76.0, 24.0)));
        for (section, block) in [
            ("MsgBoxSimple", "GDR_MBS_BTN_OK"),
            ("MsgBoxStore", "GDR_MBS_BTN_CANCEL"),
            ("MsgBoxStoreMoney", "GDR_MBS_STATIC_AMOUNT"),
        ] {
            let missing = file.rect(section, block).expect_err("nothing to find");
            assert!(missing.to_string().contains(section), "{missing}");
        }
    }
}
