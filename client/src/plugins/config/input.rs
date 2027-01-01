//! Mouse-scheme knob for the camera/shortcut split.
//!
//! Idea: vanilla's Input pane offers a **two-state radio** — the wheel either
//! changes the view or uses a shortcut, and the right button always takes the
//! other role (`textuisystem.txt` 917/918, `docs/re/ui/options-controls.md`
//! §3). That choice is persisted as SROptionSet id **3101**
//! (`isMouseShortcutSwapped`). openroad's own scheme is neither state: the
//! wheel zooms, the right button orbits, and a click of the wheel uses the
//! mouse's slot. This setting selects between our scheme and id 3101.
//!
//! Beside it: how the camera answers the mouse, which the View tab steps.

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

/// How far the view goes when a blow, a skill or a scene shakes it.
#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum CameraShake {
    Off,
    /// Half as far: a hard blow is still felt.
    Weak,
    /// As far as in the original, which has no such choice.
    #[default]
    Full,
}

impl CameraShake {
    /// The share of the original's reach.
    pub fn share(self) -> f32 {
        match self {
            CameraShake::Off => 0.0,
            CameraShake::Weak => 0.5,
            CameraShake::Full => 1.0,
        }
    }
}

/// Input behaviour knobs.
#[derive(Deserialize, Debug, Clone)]
#[serde(default)]
pub struct InputSettings {
    /// See [`MouseScheme`]. `zoom_orbit` (default) keeps openroad's scheme;
    /// `vanilla` hands the wheel/right-button roles to option id 3101.
    pub mouse_scheme: MouseScheme,
    /// How far a drag turns the camera: 1 is as far as in the original, 2 twice
    /// as far.
    pub camera_sensitivity: f32,
    /// A drag down lowers the camera instead of raising it. The original has no
    /// such choice.
    pub camera_invert_y: bool,
    /// How far from the character the wheel lets the camera go, in world units.
    /// A style key: the original ends at 150 [F OpenVSRO, e404152d5]. 400 is
    /// ours, to see a whole siege or a large monster at once.
    pub camera_farthest: f32,
    /// See [`CameraShake`].
    pub camera_shake: CameraShake,
    /// A left click uses a quickslot, as a right click does. A style key: the original's
    /// left button only drags what is on it [F OpenVSRO, e404152d5].
    pub left_click_uses_slot: bool,
    /// A click on the ground leads around what stands in between. A style key: the original
    /// walks straight on until a wall stops it [F OpenVSRO, e404152d5].
    pub walk_around: bool,
}

impl Default for InputSettings {
    fn default() -> Self {
        Self {
            mouse_scheme: MouseScheme::default(),
            camera_sensitivity: 1.0,
            camera_invert_y: false,
            camera_farthest: 400.0,
            camera_shake: CameraShake::default(),
            left_click_uses_slot: true,
            walk_around: true,
        }
    }
}
