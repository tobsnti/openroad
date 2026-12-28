//! Hover help for the options window's controls.
//!
//! # The idea
//!
//! The original ships **75** finished tooltip strings for this one window
//! (`textuisystem.txt`: `UIIT_STT_VIDIO_TTDESC_01..17` :968-984,
//! `_GAMESET_TTDESC_01..05` :985-989, `_AUDIO_TTDESC_01..03` :990-992,
//! `_VIEW_TTDESC_01..03` :993-995, `_INPUT_TTDESC_01..31` :996-1026,
//! `_GAME_NAMEVIEW_TTDESC_01..06` :1027-1032, `_GAME_OPTION_TTDESC_01..10`
//! :1033-1042). Each pane carries its own key-to-row mapping and hands the
//! text to the one tooltip of the interface (`sro_ui::tooltip`), which shows
//! it beside the control in the data's tooltip frame.

use bevy::prelude::*;
use sro_ui::tooltip::{Tooltip, TooltipSource};

/// Wires one control to its help text.
///
/// Also makes the entity hoverable: rows that are only *displayed* carry
/// `Pickable::IGNORE`, and an ignored node never gets `PointerOver`. Hover
/// is not a click — an inert row stays inert, it just explains itself.
pub fn attach_tooltip(entity: &mut EntityCommands, text: impl Into<String>) {
    let text = text.into();
    if text.is_empty() {
        return;
    }
    entity.insert((TooltipSource(Tooltip::plain(text)), Pickable::default()));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wired(text: &str) -> Option<TooltipSource> {
        let mut app = App::new();
        let control = app.world_mut().spawn(Node::default()).id();
        attach_tooltip(&mut app.world_mut().commands().entity(control), text);
        app.world_mut().flush();
        app.world().get::<TooltipSource>(control).cloned()
    }

    /// An empty string is not a tooltip. Four of the original's keys have no
    /// row in this client, and a caller that resolves one of them to "" must
    /// not leave a control claiming help it cannot show.
    #[test]
    fn an_empty_text_wires_nothing() {
        assert_eq!(wired(""), None);
    }

    /// A real text is readable back off the control, which is how a pane test
    /// asserts its key mapping without simulating pointer input.
    #[test]
    fn a_wired_control_carries_its_resolved_text() {
        let text = "Able to control the game's resolution.";
        assert_eq!(wired(text), Some(TooltipSource(Tooltip::plain(text))));
    }
}
