//! What can be clicked inside a line of the chat: a place, written as the two numbers of the
//! readout, `(6433, 1102)`.
//!
//! Idea: only text goes over the wire, so a link is found by the reader, and everybody can write
//! one by hand. Bevy tells which span of a text is under the pointer, so each link is a span of
//! its own with its own click, and the rest of the line keeps the click of the line.

use bevy::prelude::*;
use sro_ui::tooltip::{Tooltip, TooltipSource};

use crate::plugins::hud::minimap::MinimapDungeonContext;
use crate::plugins::hud::own_mark::{OwnMark, MARK_COLOR};
use crate::plugins::settings::options::MapMark;

use super::ui::ChatMessageRow;

/// No place of the world has a greater number.
const FARTHEST: i32 = 30_000;

#[derive(Debug, Clone, PartialEq)]
pub enum Link {
    Place(i32, i32),
}

fn place_of(inside: &str) -> Option<Link> {
    let (x, y) = inside.split_once(',')?;
    let (x, y) = (x.trim().parse().ok()?, y.trim().parse().ok()?);
    let in_world = |at: i32| (-FARTHEST..=FARTHEST).contains(&at);
    (in_world(x) && in_world(y)).then_some(Link::Place(x, y))
}

/// The parts of a line in their order, each with its link if it is one.
pub fn split(line: &str) -> Vec<(&str, Option<Link>)> {
    let mut parts = Vec::new();
    let mut done = 0;
    for (from, _) in line.match_indices('(') {
        let Some(len) = line[from..].find(')') else {
            break;
        };
        let Some(link) = place_of(&line[from + 1..from + len]) else {
            continue;
        };
        if done < from {
            parts.push((&line[done..from], None));
        }
        done = from + len + 1;
        parts.push((&line[from..done], Some(link)));
    }
    if done < line.len() {
        parts.push((&line[done..], None));
    }
    parts
}

/// Spawns the parts as the spans of `row`. What is no link takes the pointer as the row does.
pub fn spawn_parts(
    row: &mut EntityCommands,
    parts: &[(&str, Option<Link>)],
    (font, color, pickable): (&TextFont, Color, Pickable),
) {
    row.with_children(|row| {
        for (text, link) in parts {
            // a row too, for the lines stay when the window fades
            let mut span = row.spawn((ChatMessageRow, TextSpan::new(*text), font.clone()));
            match *link {
                None => {
                    span.insert((TextColor(color), pickable));
                }
                Some(Link::Place(x, y)) => {
                    let tip = Tooltip::plain("Click to put your mark there.");
                    span.insert((TextColor(MARK_COLOR), TooltipSource(tip)));
                    span.observe(
                        move |mut click: On<PointerClick>,
                              dungeon: Option<Res<MinimapDungeonContext>>,
                              mut mark: OwnMark| {
                            click.propagate(false);
                            if click.button == PointerButton::Primary {
                                let dungeon = dungeon.map(|dungeon| dungeon.region_id);
                                mark.set(Some(MapMark::from_shown((x, y), dungeon)));
                            }
                        },
                    );
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_found_in_a_line() {
        let place = Some(Link::Place(6433, 1102));
        let line = "Ann(Guild):come (6433, 1102) now";
        let parts = [
            ("Ann(Guild):come ", None),
            ("(6433, 1102)", place.clone()),
            (" now", None),
        ];
        assert_eq!(split(line), parts);
        assert_eq!(split("((6433,1102)"), [("(", None), ("(6433,1102)", place)]);
        for plain in ["Ann:hi :(", "(6433)", "(a, b)", "(1, 2", "(99999, 1)"] {
            assert_eq!(split(plain), [(plain, None)]);
        }
    }
}
