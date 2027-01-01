//! A line of text that is wider than its control gets a smaller font.
//!
//! Idea: a control of the data knows its width, and the original's words fit it in the original's
//! font. Ours, or the player's, may run wider. The original draws such a line over the edge of its
//! control `[F OpenVSRO, e404152d5]`; we make it smaller instead, in whole pixels of the screen and
//! never below four fifths. The layout has measured the line, so one look at it gives the new size;
//! after that the size only falls, a pixel at a time, until the line, its room or its font changes.
//! A size that could also rise would jump between two values, as glyphs do not scale evenly.

use bevy::prelude::*;
use bevy::text::TextLayoutInfo;

/// On a `Text` alone in its control: it is kept within the control's padding.
#[derive(Component, Debug, Clone, Default)]
pub struct FitText {
    /// The size the text was given, in logical pixels.
    given: f32,
    /// What the present size was found for.
    found: Option<Found>,
}

#[derive(Debug, Clone, PartialEq)]
struct Found {
    text: String,
    room: f32,
    scale: f32,
    size: f32,
}

/// The font size in whole pixels that brings a line of `width`, set in `size`, into `room`.
fn fitted(size: f32, width: f32, room: f32) -> f32 {
    if width <= room {
        return size;
    }
    (size * room / width).floor().max(least(size))
}

/// Four fifths of `size`, in whole pixels. **Ours**: smaller is hard to read.
fn least(size: f32) -> f32 {
    (size * 4.0 / 5.0).ceil()
}

/// Runs after the layout; a new size shows in the next frame.
pub(crate) fn fit_texts(
    mut texts: Query<(
        &Text,
        Ref<TextLayoutInfo>,
        &mut TextFont,
        &mut FitText,
        &ChildOf,
    )>,
    controls: Query<Ref<ComputedNode>>,
) {
    for (text, line, mut font, mut fit, parent) in &mut texts {
        let Ok(control) = controls.get(parent.parent()) else {
            continue;
        };
        if !line.is_changed() && !control.is_changed() {
            continue;
        }
        let (width, room) = (line.size.x, control.content_box().width());
        let FontSize::Px(now) = font.font_size else {
            continue;
        };
        if width <= 0.0 || room <= 0.0 {
            continue;
        }
        // A size that is not ours was given from outside.
        if fit.found.as_ref().is_none_or(|found| found.size != now) {
            fit.given = now;
            fit.found = None;
        }
        let scale = control.inverse_scale_factor().recip();
        // Bevy draws whole pixels of the screen.
        let [given, drawn] = [fit.given, now].map(|size| (size * scale).round());
        let same = fit
            .found
            .as_ref()
            .is_some_and(|f| f.text == text.0 && f.room == room && f.scale == scale);
        let pixels = if !same {
            fitted(given, width * given / drawn, room)
        } else if width > room {
            (drawn - 1.0).max(least(given)).min(drawn)
        } else {
            continue;
        };
        let size = if pixels == given {
            fit.given
        } else {
            pixels / scale
        };
        if size != now {
            font.font_size = FontSize::Px(size);
        }
        fit.found = Some(Found {
            text: text.0.clone(),
            room,
            scale,
            size,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The layout's part: a line is as wide as its letters at its size in whole pixels.
    /// `uneven` widens the small sizes, as the grid of a screen does.
    fn lay_out(world: &mut World, line: Entity, letter: f32, uneven: f32) {
        let control = world.get::<ChildOf>(line).unwrap().parent();
        let scale = world
            .get::<ComputedNode>(control)
            .unwrap()
            .inverse_scale_factor
            .recip();
        let letters = world.get::<Text>(line).unwrap().0.chars().count() as f32;
        let pixels = (size_of(world, line) * scale).round();
        let extra = if pixels < 12.0 * scale { uneven } else { 0.0 };
        let size = Vec2::new(letters * letter * pixels + extra, pixels);
        world.get_mut::<TextLayoutInfo>(line).unwrap().size = size;
    }

    fn size_of(world: &World, line: Entity) -> f32 {
        match world.get::<TextFont>(line).unwrap().font_size {
            FontSize::Px(size) => size,
            other => panic!("{other:?}"),
        }
    }

    /// A line of 12 px in a control `room` wide, and the system.
    fn app(text: &str, room: f32, scale: f32) -> (App, Entity) {
        let mut app = App::new();
        app.add_systems(Update, fit_texts);
        let control = ComputedNode {
            size: Vec2::new(room, 20.0) * scale,
            inverse_scale_factor: scale.recip(),
            ..default()
        };
        let control = app.world_mut().spawn(control).id();
        let font = TextFont {
            font_size: FontSize::Px(12.0),
            ..default()
        };
        let line = (Text::new(text), font, FitText::default(), ChildOf(control));
        let line = app.world_mut().spawn(line).id();
        (app, line)
    }

    /// The sizes of the line over the next five frames.
    fn sizes(app: &mut App, line: Entity, uneven: f32) -> [f32; 5] {
        std::array::from_fn(|_| {
            lay_out(app.world_mut(), line, 0.5, uneven);
            app.update();
            size_of(app.world(), line)
        })
    }

    #[test]
    fn a_line_shrinks_into_its_control_and_no_further_than_four_fifths() {
        // ten letters are 60 wide at 12
        for (room, size) in [(60.0, 12.0), (59.0, 11.0), (50.0, 10.0), (20.0, 10.0)] {
            let (mut app, line) = app("abcdefghij", room, 1.0);
            assert_eq!(sizes(&mut app, line, 0.0), [size; 5], "{room}");
        }
        // twice the pixels: half sizes are whole pixels, too
        let (mut app, line) = app("abcdefghij", 59.0, 2.0);
        assert_eq!(sizes(&mut app, line, 0.0), [11.5; 5]);
    }

    /// At 11 the line is still too wide, so it goes to 10 and stays there, though 10 alone would
    /// lead back to 11.
    #[test]
    fn a_size_only_falls_while_nothing_changes() {
        let (mut app, line) = app("abcdefghij", 56.0, 1.0);
        assert_eq!(
            sizes(&mut app, line, 2.0),
            [11.0, 10.0, 10.0, 10.0, 10.0],
            "55 + 2 is wider than 56"
        );
    }

    #[test]
    fn a_shorter_text_a_wider_control_and_a_new_font_start_anew() {
        let (mut app, line) = app("abcdefghij", 50.0, 1.0);
        assert_eq!(sizes(&mut app, line, 0.0)[4], 10.0);
        app.world_mut().get_mut::<Text>(line).unwrap().0 = "abc".into();
        assert_eq!(sizes(&mut app, line, 0.0)[4], 12.0);
        app.world_mut().get_mut::<Text>(line).unwrap().0 = "abcdefghij".into();
        assert_eq!(sizes(&mut app, line, 0.0)[4], 10.0);
        app.world_mut().get_mut::<TextFont>(line).unwrap().font_size = FontSize::Px(8.0);
        assert_eq!(sizes(&mut app, line, 0.0)[4], 8.0);
        app.world_mut().get_mut::<TextFont>(line).unwrap().font_size = FontSize::Px(12.0);
        assert_eq!(sizes(&mut app, line, 0.0)[4], 10.0);
        let control = app.world().get::<ChildOf>(line).unwrap().parent();
        app.world_mut()
            .get_mut::<ComputedNode>(control)
            .unwrap()
            .size
            .x = 70.0;
        assert_eq!(sizes(&mut app, line, 0.0)[4], 12.0);
    }
}
