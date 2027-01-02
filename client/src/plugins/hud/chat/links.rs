//! What a line of the chat has inside that is more than text: a place, written as the two numbers
//! of the readout, `(6433, 1102)`, and an item, written as `[its name]`. A click on a place puts
//! the own mark there, the pointer over an item shows the tooltip of its kind.
//!
//! Idea: only text goes over the wire, so a link is found by the reader, and everybody can write
//! one by hand. Bevy tells which span of a text is under the pointer, so each link is a span of
//! its own with its own click, and the rest of the line keeps the click of the line.

use std::collections::HashMap;

use bevy::input_focus::{FocusCause, InputFocus};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::{EditableText, TextEdit};
use sro_ui::tooltip::{Tooltip, TooltipSource};

use crate::plugins::config::ClientConfig;
use crate::plugins::hud::inventory::tooltip::NAME_COLOR;
use crate::plugins::hud::minimap::MinimapDungeonContext;
use crate::plugins::hud::own_mark::{OwnMark, MARK_COLOR};
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::Player;
use crate::plugins::settings::options::MapMark;
use crate::plugins::textdata::Tables;

use super::model::ChatState;
use super::ui::{ChatInputBox, ChatMessageRow};

/// No place of the world has a greater number.
const FARTHEST: i32 = 30_000;

#[derive(Debug, Clone, PartialEq)]
pub enum Link {
    Place(i32, i32),
    Item(u32),
}

/// On the span of an item: its ref id, for the tooltip.
#[derive(Component)]
pub struct ItemLink(pub u32);

/// The items by the name the player's data has for them. Several have the same name; the one
/// with the lowest ref id stands for them.
#[derive(Default)]
pub struct ItemNames(HashMap<String, u32>);

impl ItemNames {
    pub fn of(tables: &Tables) -> Self {
        let mut names = HashMap::new();
        let items = tables.item_data.data();
        for (id, row) in items.into_iter().flat_map(|items| &items.0) {
            let name = row.name_key().and_then(|key| tables.text_names.name(key));
            // some names of the data end in a space
            if let Some(name) = name.map(str::trim) {
                let ref_id = *id as u32;
                let first = names.entry(name.to_string()).or_insert(ref_id);
                *first = ref_id.min(*first);
            }
        }
        Self(names)
    }
}

fn place_of(inside: &str) -> Option<Link> {
    let (x, y) = inside.split_once(',')?;
    let (x, y) = (x.trim().parse().ok()?, y.trim().parse().ok()?);
    let in_world = |at: i32| (-FARTHEST..=FARTHEST).contains(&at);
    (in_world(x) && in_world(y)).then_some(Link::Place(x, y))
}

/// The parts of a line in their order, each with its link if it is one. Without `places` or
/// `items` there are no links of that kind.
pub fn split<'a>(
    line: &'a str,
    places: bool,
    items: Option<&ItemNames>,
) -> Vec<(&'a str, Option<Link>)> {
    let mut parts = Vec::new();
    let mut done = 0;
    for (from, opening) in line.match_indices(['(', '[']) {
        if from < done {
            continue;
        }
        let inside = &line[from + 1..];
        let found = if opening == "(" {
            let inside = inside.split_once(')').filter(|_| places);
            inside.and_then(|(inside, _)| Some((inside, place_of(inside)?)))
        } else {
            let inside = inside.split_once(']').zip(items);
            inside
                .and_then(|((inside, _), items)| Some((inside, Link::Item(*items.0.get(inside)?))))
        };
        let Some((inside, link)) = found else {
            continue;
        };
        if done < from {
            parts.push((&line[done..from], None));
        }
        done = from + inside.len() + 2;
        parts.push((&line[from..done], Some(link)));
    }
    if done < line.len() {
        parts.push((&line[done..], None));
    }
    parts
}

/// Writes the item of this slot into the chat input as `[Name]`, where the caret is, and opens
/// the input if it is not. Says whether it did.
pub fn show_item(
    In(slot): In<u8>,
    config: Res<ClientConfig>,
    bags: Query<&Inventory, With<Player>>,
    tables: Res<Tables>,
    mut focus: ResMut<InputFocus>,
    mut chat: ResMut<ChatState>,
    mut input: Query<(Entity, &mut EditableText), With<ChatInputBox>>,
) -> bool {
    let item = bags.single().ok().and_then(|bag| bag.get(slot));
    let row = item.and_then(|item| tables.item_data.get(&(item.ref_id as i32)));
    let key = row.and_then(|row| row.name_key());
    let name = key.and_then(|key| tables.text_names.name(key));
    let name = name.map(str::trim);
    let (Some(name), Ok((entity, mut editable))) = (name, input.single_mut()) else {
        return false;
    };
    if !config.hud.item_links || chat.collapsed {
        return false;
    }
    editable.queue_edit(TextEdit::Insert(format!("[{name}]").into()));
    chat.input_open = true;
    focus.set(entity, FocusCause::Navigated);
    true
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
                Some(Link::Item(ref_id)) => {
                    let color = TextColor(NAME_COLOR);
                    span.insert((color, ItemLink(ref_id), Hovered::default()));
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::textdata::items_named;

    #[test]
    fn a_place_is_found_in_a_line() {
        let split = |line| split(line, true, None);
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

    /// Two kinds of item have the name "Ring". Brackets around anything else stay text.
    #[test]
    fn an_item_is_found_by_its_name() {
        let ring = [3, 1, 5, 3];
        let (item_data, text_names) = items_named([
            (9, "Ring", ring),
            (7, "Ring", ring),
            (8, "Ring (old) ", ring),
        ]);
        let tables = Tables {
            item_data,
            text_names,
            ..default()
        };
        let names = ItemNames::of(&tables);
        let split = |line| split(line, false, Some(&names));
        let parts = [
            ("Ann:[x] ", None),
            ("[Ring]", Some(Link::Item(7))),
            (" or ", None),
            ("[Ring (old)]", Some(Link::Item(8))),
            ("? (1, 2)", None),
        ];
        assert_eq!(split("Ann:[x] [Ring] or [Ring (old)]? (1, 2)"), parts);
        for plain in ["[ring]", "[Ring", "Ring]"] {
            assert_eq!(split(plain), [(plain, None)]);
        }
    }
}
