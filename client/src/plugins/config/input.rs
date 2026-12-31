//! Mouse-scheme knob for the camera/shortcut split.
//!
//! Idea: vanilla's Input pane offers a **two-state radio** — the wheel either
//! changes the view or uses a shortcut, and the right button always takes the
//! other role (`textuisystem.txt` 917/918, `docs/re/ui/options-controls.md`
//! §3). That choice is persisted as SROptionSet id **3101**
//! (`isMouseShortcutSwapped`). openroad's own scheme is neither state: the
//! wheel zooms, the right button orbits, and a click of the wheel uses the
//! mouse's slot. This setting selects between our scheme and id 3101.

use serde::Deserialize;

/// Which mouse scheme the follow camera obeys.
#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum MouseScheme {
    /// **Non-original (openroad), the default.** The wheel zooms *and* the right
    /// button orbits; a click of the wheel uses the mouse's slot.
    #[default]
    ZoomOrbit,
    /// Vanilla's two-state pair, selected by the persisted SROptionSet id 3101:
    /// one device changes the view and the other uses the mouse's slot
    /// (`hud::underbar::keys::mouse_slot_button`).
    Vanilla,
}

/// Input behaviour knobs.
#[derive(Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct InputSettings {
    /// See [`MouseScheme`]. `zoom_orbit` (default) keeps openroad's scheme;
    /// `vanilla` hands the wheel/right-button roles to option id 3101.
    pub mouse_scheme: MouseScheme,
}
