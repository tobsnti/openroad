use bevy::asset::HandleTemplate;
use bevy::prelude::*;

pub use sro_ui::skin::ImageButtonStyle;

/// Sound played when the button is pressed.
#[derive(Component, Default, Clone, FromTemplate)]
pub struct ButtonSound(#[template(HandleTemplate<AudioSource>)] pub Handle<AudioSource>);

/// Marker for the `Text` overlay that mirrors a sibling password
/// [`bevy::text::EditableText`] as asterisks. bevy_text 0.19 does not support
/// password masking natively yet, so the real input renders its glyphs
/// transparently (caret stays visible) and this overlay shows the mask.
#[derive(Component, Default, Clone)]
pub struct PasswordEcho;

/// Color a faded-in text should end up with; used by the intro v2 fade
/// systems (the analogue of the old `TextTargetColor`).
#[derive(Component, Default, Clone)]
pub struct TargetColor(pub Srgba);
