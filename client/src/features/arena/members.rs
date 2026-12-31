//! The window where the master of a guild names who comes along,
//! `res_ui/arena_guilduser_select.2dt` [F OpenVSRO, e404152d5].
//!
//! Idea: two lists, the guild on the left and the team on the right. An arrow moves the member
//! whose row is picked to the end of the other list. The place stays picked, not the member: the
//! next one comes into that row, so that the arrow can be pressed again.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use packets::agent::barena::ArenaRequest;
use packets::agent::guild::GuildMember;
use sro_layout::tree::LayoutNode;

use super::{cancel, Registering};
use crate::plugins::hud::consignment::ui::{add_lit_plates, button, LIT_PLATE};
use crate::plugins::hud::file_window::FileWindows;
use crate::plugins::hud::layout::rect_of;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::hud::yes_no::UiText;
use crate::plugins::net::guild::GuildRoster;

pub(super) const LAYOUT: &str = "media://res_ui/arena_guilduser_select.2dt";
/// What the frame of the window leaves of the 616 x 345 in the file.
const CONTENT_SIZE: (f32, f32) = (592.0, 293.0);
const TITLE: UiText = (
    "UIIT_STT_ARENA_CONSTITUTION_WINDOW",
    "Formation for participant",
);

pub(super) const TO_TEAM: i32 = 10;
pub(super) const TO_GUILD: i32 = 11;
pub(super) const CONFIRM: i32 = 12;
const CANCEL: i32 = 13;

/// The two lists.
const GUILD: usize = 0;
const TEAM: usize = 1;

/// The controls of a list, and the text over it: how many of how many.
pub(super) struct Place {
    pub(super) first_row: i32,
    pub(super) bar: i32,
    pub(super) count: i32,
    words: UiText,
}

pub(super) const PLACES: [Place; 2] = [
    Place {
        first_row: 100,
        bar: 6,
        count: 20,
        words: (
            "UIIT_STT_ARENA_CONSTITUTION_WINDOW_GUILDSMAN",
            "Guild member (%d/%d)",
        ),
    },
    Place {
        first_row: 200,
        bar: 7,
        count: 21,
        words: (
            "UIIT_STT_ARENA_CONSTITUTION_WINDOW_ARENA_ENTRY",
            "Arena participant (%d/%d)",
        ),
    },
];
/// How many rows of a list are in sight, and how far one is from the next.
const ROWS: i32 = 8;
const PITCH: i32 = 23;
// The controls of a row.
pub(super) const PLATE: i32 = 10;
const LEVEL: i32 = 11;
pub(super) const NAME: i32 = 12;

/// Who is in each of the two lists, by the ids of the members, and which place in it is picked.
#[derive(Component, Default, Debug, PartialEq)]
pub(super) struct Lineup {
    pub(super) lists: [Vec<u32>; 2],
    pub(super) picked: [Option<usize>; 2],
}

impl Lineup {
    fn move_from(&mut self, list: usize) {
        let other = 1 - list;
        if other == TEAM && self.lists[TEAM].len() == ArenaRequest::MOST_MEMBERS {
            return;
        }
        let picked = self.picked[list].filter(|place| *place < self.lists[list].len());
        if let Some(place) = picked {
            let member = self.lists[list].remove(place);
            self.lists[other].push(member);
        }
    }

    /// How many are in a list, and of how many.
    fn count(&self, list: usize) -> (usize, usize) {
        let [guild, team] = [GUILD, TEAM].map(|list| self.lists[list].len());
        match list {
            GUILD => (guild, guild + team),
            _ => (team, ArenaRequest::MOST_MEMBERS),
        }
    }
}

/// The rows of one of the lists go in here, each like this one of the file.
#[derive(Component)]
pub(super) struct Rows {
    list: usize,
    row: LayoutNode,
}

#[derive(Component)]
pub(super) struct Count(usize);

/// The window is there until the master has named who comes along.
pub(super) fn sync_window(
    registering: Res<Registering>,
    roster: Res<GuildRoster>,
    windows: Query<Entity, With<Lineup>>,
    mut files: FileWindows,
) {
    let registration = registering.0.as_ref();
    if registration.is_none_or(|registration| registration.members.is_some()) {
        for window in &windows {
            files.commands.entity(window).despawn();
        }
        return;
    }
    if !windows.is_empty() {
        return;
    }
    let guild = roster.members();
    let guild = guild.iter().map(|member| member.member_id).collect();
    let lineup = Lineup {
        lists: [guild, Vec::new()],
        ..default()
    };
    let opened = files.open(lineup, LAYOUT, CONTENT_SIZE, TITLE, cancel);
    let Some((window, mut parts)) = opened else {
        return;
    };
    // In the window itself the arrow to the team has the number of a plate.
    for part in &mut parts {
        add_lit_plates(&mut part.children, PLATE);
    }
    let is_bar = |id: i32| PLACES.iter().any(|place| place.bar == id);
    for part in &parts {
        if part.children.is_empty() && !is_bar(part.id) {
            spawn_part(&mut files, part, window);
        }
    }
    for (list, place) in PLACES.iter().enumerate() {
        let part = |id: i32| parts.iter().find(|part| part.id == id);
        let (Some(row), Some(bar)) = (part(place.first_row), part(place.bar)) else {
            error_once!("{LAYOUT}: a list is not in it");
            return;
        };
        let (x, y, width, _) = rect_of(row);
        let at = (x, y, width, (ROWS * PITCH) as f32);
        let row = row.clone();
        files.spawn_list(at, rect_of(bar), PITCH as f32, Rows { list, row }, window);
    }
}

/// What stands around the lists.
fn spawn_part(files: &mut FileWindows, part: &LayoutNode, window: Entity) {
    let (control, text) = files.spawn(part, window);
    let arrow = |list: usize| {
        move |_: On<Activate>, mut lineups: Query<&mut Lineup>| {
            for mut lineup in &mut lineups {
                lineup.move_from(list);
            }
        }
    };
    let mut control = files.commands.entity(control);
    match part.id {
        TO_TEAM => {
            control.observe(arrow(GUILD));
        }
        TO_GUILD => {
            control.observe(arrow(TEAM));
        }
        CONFIRM => {
            control.observe(confirm);
        }
        CANCEL => {
            control.observe(cancel);
        }
        id => {
            let list = PLACES.iter().position(|place| place.count == id);
            if let (Some(list), Some(text)) = (list, text) {
                files.commands.entity(text).insert(Count(list));
            }
        }
    }
}

/// The original lets the master go on with nobody named, too: the server refuses that.
fn confirm(_: On<Activate>, lineups: Query<&Lineup>, mut registering: ResMut<Registering>) {
    if let (Ok(lineup), Some(registration)) = (lineups.single(), &mut registering.0) {
        registration.members = Some(lineup.lists[TEAM].clone());
    }
}

/// Builds the rows anew when a click has changed them.
pub(super) fn write_lists(
    lineups: Query<&Lineup, Changed<Lineup>>,
    roster: Res<GuildRoster>,
    lists: Query<(Entity, &Rows)>,
    mut counts: Query<(&Count, &mut Text)>,
    mut files: FileWindows,
) {
    let Ok(lineup) = lineups.single() else {
        return;
    };
    for (Count(list), mut text) in &mut counts {
        let (key, english) = PLACES[*list].words;
        let (here, all) = lineup.count(*list);
        let words = files.tables.ui_strings.get_or(key, english);
        text.0 = format_template(words, &[&here.to_string(), &all.to_string()]);
    }
    let guild = roster.members();
    for (entity, Rows { list, row }) in &lists {
        files.commands.entity(entity).despawn_related::<Children>();
        let ids = &lineup.lists[*list];
        for place in 0..ids.len().max(ROWS as usize) {
            let id = ids.get(place);
            let member = id.and_then(|id| guild.iter().find(|member| member.member_id == *id));
            let mut row = row.clone();
            (row.rect.x, row.rect.y) = (0, place as i32 * PITCH);
            if lineup.picked[*list] != Some(place) || member.is_none() {
                row.children.retain(|part| part.id != LIT_PLATE);
            }
            let row = spawn_row(&mut files, &row, entity, member.copied());
            if member.is_some() {
                let list = *list;
                let pick = move |_: On<Activate>, mut lineups: Query<&mut Lineup>| {
                    for mut lineup in &mut lineups {
                        lineup.picked[list] = Some(place);
                    }
                };
                files.commands.entity(row).insert(button()).observe(pick);
            }
        }
    }
}

fn spawn_row(
    files: &mut FileWindows,
    row: &LayoutNode,
    list: Entity,
    member: Option<&GuildMember>,
) -> Entity {
    let (plate, _) = files.spawn(row, list);
    for part in &row.children {
        let (_, text) = files.spawn(part, plate);
        let words = member.and_then(|member| match part.id {
            LEVEL => Some(member.level.to_string()),
            NAME => Some(member.name.clone()),
            _ => None,
        });
        if let (Some(text), Some(words)) = (text, words) {
            files.commands.entity(text).insert(Text(words));
        }
    }
    plate
}
