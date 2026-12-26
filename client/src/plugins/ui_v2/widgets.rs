use bevy::input_focus::tab_navigation::TabIndex;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::{EditableText, FontSourceTemplate, TextCursorStyle};
use bevy::ui_widgets::{Button, TextInput};

use crate::assets::resinfo::interface_text::font_index_px;

use super::focus_ring::FocusRing;
use super::style::{ImageButtonStyle, PasswordEcho, TargetColor};

/// A game-styled image button built on the headless widget button: emits
/// `Activate` on click, visual state handled by `update_image_button_visuals`.
pub fn image_button(style: ImageButtonStyle, width: f32, height: f32) -> impl Scene {
    let ImageButtonStyle {
        normal,
        hover,
        press,
        disable,
    } = style;
    let initial = normal.clone();
    bsn! {
        Button
        Hovered
        FocusRing
        Node {
            width: px(width),
            height: px(height),
            justify_content: JustifyContent::Center,
            align_self: AlignSelf::Center,
        }
        ImageNode { image: {initial} }
        ImageButtonStyle { normal: {normal}, hover: {hover}, press: {press}, disable: {disable} }
    }
}

/// Centered label, typically spawned as a child of an [`image_button`].
#[allow(dead_code)]
pub fn button_label(text: &str, font: Handle<Font>) -> impl Scene {
    label(text, font, 16.0)
}

/// Label that starts fully transparent and carries a [`TargetColor`], so the
/// intro's fade systems can fade it in (mirrors the old intro's `text()`).
pub fn label(text: &str, font: Handle<Font>, font_size: f32) -> impl Scene {
    let text = text.to_string();
    bsn! {
        Text({text})
        TextFont { font: FontSourceTemplate::Handle({font}), font_size: {FontSize::Px(font_size)} }
        TextColor(Color::NONE)
        TargetColor(Srgba::WHITE)
        TextLayout::justify(Justify::Center)
        Node {
            justify_content: JustifyContent::Center,
            align_self: AlignSelf::Center,
        }
        Pickable::IGNORE
    }
}

/// Top padding that vertically centers the 12px input text (line box ≈14.4px)
/// in the 20px input fields; `EditableText` has no vertical alignment API.
const INPUT_PAD_TOP: f32 = 3.0;

/// The two controls these widgets are built for are the login edits, and both
/// name their size: `GDR_EDIT_ID` and `GDR_EDIT_PASS` carry `FontIndex=0`
/// (`resinfo/pstitle.txt:161,142`, indices on `:167,148`; the europe tree says
/// the same at `:63,44` -> `:69,50`), which is 12 px on the ladder
/// ([`font_index_px`]). Same number as the literal it replaces — the point is
/// that [`INPUT_PAD_TOP`] above now centres a size the data states instead of
/// one this file picked.
const EDIT_FONT_INDEX: usize = 0;

/// Single-line text input. Click to focus, typing/caret/selection handled by
/// bevy's `TextInputPlugin`.
///
/// `TextInput` is not decoration: all eight keyboard, pointer and IME
/// observers in `bevy_ui_widgets::text_input` filter on `With<TextInput>`, so
/// an `EditableText` without it compiles and then silently accepts no input.
pub fn text_input(font: Handle<Font>, tab: i32) -> impl Scene {
    bsn! {
        TextInput
        EditableText { visible_lines: {Some(1.0)}, allow_newlines: false }
        FocusRing
        Node {
            width: percent(100),
            height: percent(100),
            padding: {UiRect::top(Val::Px(INPUT_PAD_TOP))},
        }
        TextFont { font: FontSourceTemplate::Handle({font}), font_size: {FontSize::Px(font_index_px(EDIT_FONT_INDEX))} }
        TextColor(Color::WHITE)
        TargetColor(Srgba::WHITE)
        TextCursorStyle { color: Color::WHITE }
        TabIndex({tab})
    }
}

/// Single-line password input: the editable text renders transparent glyphs
/// (caret stays visible) while a sibling overlay shows asterisks. `M` is a
/// marker component placed on the inner `EditableText` entity so callers can
/// query the value.
pub fn password_input<M: Component + Default + Clone + Unpin>(
    font: Handle<Font>,
    tab: i32,
) -> impl Scene {
    let echo_font = font.clone();
    bsn! {
        // the ring belongs to the wrapper, not to the inner `EditableText`
        // that carries the `TabIndex` — see `focus_ring::update_focus_ring`
        FocusRing
        Node { width: percent(100), height: percent(100) }
        Children [
            M
            TextInput
            EditableText { visible_lines: {Some(1.0)}, allow_newlines: false }
            Node {
                width: percent(100),
                height: percent(100),
                padding: {UiRect::top(Val::Px(INPUT_PAD_TOP))},
            }
            TextFont { font: FontSourceTemplate::Handle({font}), font_size: {FontSize::Px(font_index_px(EDIT_FONT_INDEX))} }
            TextColor(Color::NONE)
            TextCursorStyle { color: Color::WHITE }
            TabIndex({tab})
        --
            PasswordEcho
            Text("")
            Node {
                position_type: PositionType::Absolute,
                left: px(0),
                top: px(0),
                width: percent(100),
                height: percent(100),
                padding: {UiRect::top(Val::Px(INPUT_PAD_TOP))},
            }
            TextFont { font: FontSourceTemplate::Handle({echo_font}), font_size: {FontSize::Px(font_index_px(EDIT_FONT_INDEX))} }
            TextColor(Color::WHITE)
            // fade with the rest of the screen; the inner EditableText
            // must NOT get a TargetColor (its glyphs stay transparent so
            // the plaintext password is never shown)
            TargetColor(Srgba::WHITE)
            Pickable::IGNORE
    ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::hud::window_smoke::{type_text, typing_app};
    use bevy::input_focus::{FocusCause, InputFocus};
    use bevy::scene::WorldSceneExt;

    /// Bevy 0.20 split the text field in two: `EditableText` holds the buffer,
    /// `TextInput` marks the entity as a text input, and all eight keyboard,
    /// pointer and IME observers in `bevy_ui_widgets::text_input` filter on
    /// `With<TextInput>`. An `EditableText` without it still compiles, still
    /// renders and still takes focus — and swallows every keystroke. No
    /// compiler error and no failing build; only typing into the login field
    /// finds it.
    ///
    /// The gate is therefore a keystroke, not a component check: focus the
    /// field this module builds, type, read the buffer back. Measured red
    /// control: with `TextInput` removed from `text_input()` the buffer stays
    /// `""` where the test wants `"a"`.
    #[test]
    fn a_keystroke_reaches_the_text_input_widget() {
        let mut app = typing_app();
        let field = app
            .world_mut()
            .spawn_scene(text_input(Handle::default(), 0))
            .expect("the widget scene must spawn")
            .id();

        app.world_mut()
            .resource_mut::<InputFocus>()
            .set(field, FocusCause::Navigated);
        type_text(&mut app, "a");

        let typed = app
            .world()
            .get::<EditableText>(field)
            .expect("the widget must carry EditableText")
            .value()
            .to_string();
        assert_eq!(typed, "a", "the keystroke never reached the field");
    }
}
