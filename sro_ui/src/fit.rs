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

use crate::tooltip::{Tooltip, TooltipSource};

/// On a `Text` alone in its control: it is kept within the control's padding.
#[derive(Component, Debug, Clone, Default)]
pub struct FitText {
    /// The size the text was given, in logical pixels.
    given: f32,
    /// What the present size was found for.
    found: Option<Found>,
    /// How far the line stays from both sides of its room, in logical pixels.
    margin: f32,
}

impl FitText {
    /// For a control with a frame in its picture, which the padding does not count.
    pub fn in_frame(margin: f32) -> Self {
        Self {
            margin,
            ..default()
        }
    }
}

/// Beside [`FitText`], for a line with no free place beside its label: the whole line, of which
/// the label shows as much as its least size has room for. If that is not all, dots end it and
/// the tooltip of the label has the rest. Who sets the line writes here, not into the `Text`.
/// **Ours**, as the sizes are.
#[derive(Component, Debug, Clone, PartialEq)]
pub struct CutText(pub String);

const DOTS: &str = "...";

/// `text`, which is `width` wide, without the letters that `room` has no place for.
fn shortened(text: &str, width: f32, room: f32) -> String {
    let stem = text.strip_suffix(DOTS).unwrap_or(text);
    let fit = (text.chars().count() as f32 * room / width) as usize;
    let fit = fit.saturating_sub(DOTS.len());
    let fewer = stem.chars().count().saturating_sub(1);
    let stem: String = stem.chars().take(fit.min(fewer)).collect();
    format!("{}{DOTS}", stem.trim_end())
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
        &mut Text,
        Ref<TextLayoutInfo>,
        &mut TextFont,
        &mut FitText,
        Option<Ref<CutText>>,
        &ChildOf,
    )>,
    controls: Query<Ref<ComputedNode>>,
    mut commands: Commands,
) {
    for (mut text, line, mut font, mut fit, cut, parent) in &mut texts {
        let Ok(control) = controls.get(parent.parent()) else {
            continue;
        };
        let scale = control.inverse_scale_factor().recip();
        let room = control.content_box().width() - 2.0 * fit.margin * scale;
        let width = line.size.x;
        if let Some(cut) = &cut {
            let found = fit.found.as_ref();
            let moved = found.is_some_and(|f| f.room != room || f.scale != scale);
            if (cut.is_changed() || moved) && text.0 != cut.0 {
                text.0.clone_from(&cut.0);
                if fit.found.take().is_some() {
                    font.font_size = FontSize::Px(fit.given);
                }
                commands
                    .entity(parent.parent())
                    .remove::<TooltipSource>()
                    .insert(Pickable::IGNORE);
                continue;
            }
        }
        if !line.is_changed() && !control.is_changed() {
            continue;
        }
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
        // Bevy draws whole pixels of the screen.
        let [given, drawn] = [fit.given, now].map(|size| (size * scale).round());
        if let Some(cut) = cut.filter(|_| width > room && drawn <= least(given)) {
            let shorter = shortened(&text.0, width, room);
            if text.0 != shorter {
                text.0 = shorter;
                let whole = TooltipSource(Tooltip::plain(cut.0.as_str()));
                commands
                    .entity(parent.parent())
                    .insert((whole, Pickable::default()));
            }
            continue;
        }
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

    #[test]
    fn a_line_stays_off_the_frame_of_its_control() {
        for (margin, size) in [(0.0, 12.0), (3.0, 11.0)] {
            let (mut app, line) = app("abcdefghij", 61.0, 2.0);
            let fit = FitText::in_frame(margin);
            app.world_mut().entity_mut(line).insert(fit);
            assert_eq!(sizes(&mut app, line, 0.0), [size; 5], "{margin}");
        }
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
    fn a_line_that_is_cut_ends_in_dots_and_its_label_tells_the_rest() {
        let (mut app, line) = app("", 60.0, 1.0);
        let control = app.world().get::<ChildOf>(line).unwrap().parent();
        let set = |app: &mut App, whole: &str| {
            app.world_mut()
                .entity_mut(line)
                .insert(CutText(whole.into()));
            let size = sizes(app, line, 0.0)[4];
            let tip = app.world().get::<TooltipSource>(control).cloned();
            let text = app.world().get::<Text>(line).unwrap().0.clone();
            (text, size, tip.map(|tip| tip.0))
        };
        // twenty letters are 100 wide at 10
        let whole = "abcdefghijklmnopqrst";
        let tip = Some(Tooltip::plain(whole));
        assert_eq!(set(&mut app, whole), ("abcdefghi...".into(), 10.0, tip));
        assert_eq!(set(&mut app, "abc"), ("abc".into(), 12.0, None));
        // the field grows: the whole line is back
        set(&mut app, whole);
        let mut node = app.world_mut().get_mut::<ComputedNode>(control).unwrap();
        node.size.x = 120.0;
        assert_eq!(sizes(&mut app, line, 0.0)[4], 12.0);
        assert_eq!(app.world().get::<Text>(line).unwrap().0, whole);
        assert!(!app.world().entity(control).contains::<TooltipSource>());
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
