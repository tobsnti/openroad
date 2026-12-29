//! The window of the war for the shrines: `res_ui/reputation.2dt`, with a plate for each of the two
//! shrines `[F OpenVSRO, e404152d5]`.
//!
//! Idea: the file lays the plates out and this module fills them, once when the window is built
//! (the names and the titles) and again whenever [`ShrineWar`] changes (the rest). The two plates
//! have the same numbers for their controls, so the plates are spawned here and the controls
//! that change carry a marker. The bar of a plate is two images in the file's one place: the
//! colour of the right side all along, and over it that of the left side, cut off at its share.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use packets::agent::shrine::{ShrinePoints, ShrineStand};
use sro_layout::tree::{Art, LayoutNode};
use sro_ui::gauge::Gauge;

use super::ShrineWar;
use crate::assets::twodt::Jmxv2dtType;
use crate::plugins::hud::file_window::FileWindows;
use crate::plugins::textdata::{ClientUiStrings, Tables};

pub(super) const LAYOUT: &str = "media://res_ui/reputation.2dt";
/// What the frame of the window leaves of the 385 x 509 in the file.
pub(super) const CONTENT_SIZE: (f32, f32) = (361.0, 457.0);

/// The plates in the file: that of the shrine of Anubis, and that of Haroeris.
const PLATES: [i32; 2] = [4, 20];
/// The two halls that a plate is named after.
const HALLS: [[&str; 2]; 2] = [
    ["SN_ZONE_21837_2", "SN_ZONE_21836_2"],
    ["SN_ZONE_21836_4", "SN_ZONE_21836_5"],
];

// The numbers of the controls of a plate, which are the same on both.
const NAME: i32 = 6;
const UNION_TITLE: i32 = 7;
pub(super) const UNION: i32 = 8;
const TIME_TITLE: i32 = 9;
pub(super) const TIME: i32 = 10;
const PERIOD_TITLE: i32 = 11;
pub(super) const PERIOD: i32 = 12;
const BAR: i32 = 14;
pub(super) const TRADERS_AND_HUNTERS: i32 = 18;
pub(super) const THIEVES: i32 = 19;

/// The file draws the bar in the green of the left side. This lies under it.
const RIGHT_ART: &str = "interface\\ifcommon\\com_orange_grad_gage.ddj";
/// Each side keeps this much of the bar, whatever it earned.
pub(super) const LEAST_SHARE: f32 = 0.1;

#[derive(Component)]
pub struct ShrineWindow;

/// A control of a plate whose words follow how the shrine stands.
#[derive(Component)]
pub(super) struct ShrineText {
    pub(super) plate: usize,
    pub(super) control: i32,
}

/// The bar of a plate, whose [`Gauge`] follows the points.
#[derive(Component)]
pub(super) struct ShrineBar(pub(super) usize);

/// The window is there from the answer of the server until the player closes it.
pub(super) fn sync_window(
    war: Res<ShrineWar>,
    windows: Query<Entity, With<ShrineWindow>>,
    mut files: FileWindows,
) {
    if !war.open {
        for window in &windows {
            files.commands.entity(window).despawn();
        }
        return;
    }
    if !windows.is_empty() {
        return;
    }
    let close = |_: On<Activate>, mut war: ResMut<ShrineWar>| war.open = false;
    let title = ("UIIT_PAG_EGYPT_SHRINE_REPUTATION", "Temple area Point");
    let opened = files.open(ShrineWindow, LAYOUT, CONTENT_SIZE, title, close);
    let Some((window, parts)) = opened else {
        return;
    };
    for part in &parts {
        let (entity, _) = files.spawn(part, window);
        if let Some(plate) = PLATES.iter().position(|id| *id == part.id) {
            spawn_plate(&mut files, plate, part, entity);
        }
    }
}

/// The controls of one plate. The ones that say how the shrine stands wait for [`show`].
fn spawn_plate(files: &mut FileWindows, plate: usize, node: &LayoutNode, parent: Entity) {
    for control in &node.children {
        if control.id == BAR {
            spawn_bar(files, plate, control, parent);
            continue;
        }
        let (_, text) = files.spawn(control, parent);
        let Some(text) = text else {
            continue;
        };
        let words = fixed_words(&files.tables, plate, control.id);
        let mut text = files.commands.entity(text);
        match words {
            Some(words) => text.insert(Text::new(words)),
            None => text.insert(ShrineText {
                plate,
                control: control.id,
            }),
        };
    }
}

/// The bar of the file in the place of the control: the colour of the right side along all of it,
/// and over that the left side's, which [`show`] cuts off.
fn spawn_bar(files: &mut FileWindows, plate: usize, track: &LayoutNode, parent: Entity) {
    let class = |kind: Jmxv2dtType| kind.class_name().to_owned();
    let right = LayoutNode {
        class: class(Jmxv2dtType::CNIFStatic),
        art: Art::Image(RIGHT_ART.to_owned()),
        ..track.clone()
    };
    let left = LayoutNode {
        class: class(Jmxv2dtType::CNIFGauge),
        ..track.clone()
    };
    files.spawn(&right, parent);
    let (bar, _) = files.spawn(&left, parent);
    files.commands.entity(bar).insert(ShrineBar(plate));
}

/// What the plates say, for each shrine that the server has told of.
pub(super) fn show(
    war: Res<ShrineWar>,
    tables: Res<Tables>,
    built: Query<(), Added<ShrineWindow>>,
    mut texts: Query<(&ShrineText, &mut Text)>,
    mut bars: Query<(&ShrineBar, &mut Gauge)>,
) {
    if !war.is_changed() && built.is_empty() {
        return;
    }
    for (&ShrineText { plate, control }, mut text) in &mut texts {
        let Some(stand) = war.shrines[plate] else {
            continue;
        };
        let Some(words) = stand_words(&tables.ui_strings, control, stand) else {
            continue;
        };
        if text.0 != words {
            text.0 = words;
        }
    }
    for (&ShrineBar(plate), mut bar) in &mut bars {
        if let Some(stand) = war.shrines[plate] {
            bar.set_if_neq(Gauge(left_share(stand.points)));
        }
    }
}

/// What a control says that does not change: the name of the shrine and the titles.
fn fixed_words(tables: &Tables, plate: usize, control: i32) -> Option<String> {
    let title =
        |(key, english): (&str, &str)| format!("[ {} ]", tables.ui_strings.get_or(key, english));
    Some(match control {
        NAME => shrine_name(tables, HALLS[plate]),
        UNION_TITLE => title((
            "UIIT_STT_EGYPT_SHRINE_ENTRANCE_UNION",
            "Available union matching for entering",
        )),
        TIME_TITLE => title((
            "UIIT_STT_EGYPT_SHRINE_ENTRANCE_TIME",
            "Next Entering time confirm",
        )),
        PERIOD_TITLE => title(("UIIT_STT_EGYPT_SHRINE_REPUTATION_PERIOD", "AP ")),
        _ => return None,
    })
}

/// The names of the two halls, which the data holds under their keys; a hall that it does not know
/// is named by its key.
fn shrine_name(tables: &Tables, halls: [&str; 2]) -> String {
    let [first, second] = halls.map(|hall| tables.text_names.name(hall).unwrap_or(hall));
    format!("{first} / {second}")
}

/// What a control says of how its shrine stands, or `None` for one that says nothing of it.
fn stand_words(strings: &ClientUiStrings, control: i32, stand: ShrineStand) -> Option<String> {
    let ShrineStand {
        side,
        times,
        points,
    } = stand;
    Some(match control {
        UNION => union_words(strings, side),
        TIME => schedule(strings, times.opens),
        PERIOD => format!(
            "{} ~ {}",
            schedule(strings, times.since),
            schedule(strings, times.opens)
        ),
        TRADERS_AND_HUNTERS => format!("{}pt", points.traders_and_hunters),
        THIEVES => format!("{}pt", points.thieves),
        _ => return None,
    })
}

/// Whom a shrine is open for.
fn union_words(strings: &ClientUiStrings, side: u8) -> String {
    let text = |(key, english): (&str, &str)| strings.get_or(key, english).to_owned();
    let traders = ("UIIT_PAG_COMPANY_MERCHANT", "Trader Guild");
    let hunters = ("UIIT_PAG_COMPANY_HENTER", "Hunter Guild");
    match side {
        0 => text(("UIIT_STT_EGYPT_SHRINE_ENTRANCE_UNION_EMPTY", "Not Possible")),
        1 => format!("{} / {}", text(traders), text(hunters)),
        2 => text(("UIIT_PAG_COMPANY_THIEF", "Thief Guild")),
        3 => text(("UIIT_STT_EGYPT_SHRINE_ENTRANCE_UNION_ALL", "Show all")),
        _ => String::new(),
    }
}

/// A date as the data writes it: `%02d` for the month, the day, the hour and the minute.
fn schedule(strings: &ClientUiStrings, date: [u8; 4]) -> String {
    let mut text = strings
        .get_or("UIIT_STT_SCHEDULE", "%02d-%02d %02d:%02d")
        .to_owned();
    for number in date {
        text = text.replacen("%02d", &format!("{number:02}"), 1);
    }
    text
}

/// How much of the bar the left side has: half when both are even, else its share of the points,
/// and never less than a tenth for either side.
fn left_share(points: ShrinePoints) -> f32 {
    if points.traders_and_hunters == points.thieves {
        return 0.5;
    }
    let left = f64::from(points.traders_and_hunters);
    let right = f64::from(points.thieves);
    ((left / (left + right)) as f32).clamp(LEAST_SHARE, 1.0 - LEAST_SHARE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_left_side_has_half_of_the_bar_when_both_are_even_and_never_less_than_a_tenth() {
        let share = |traders_and_hunters, thieves| {
            left_share(ShrinePoints {
                traders_and_hunters,
                thieves,
            })
        };
        assert_eq!(share(0, 0), 0.5);
        assert_eq!(share(40, 40), 0.5);
        assert_eq!(share(30, 10), 0.75);
        assert_eq!(share(10, 30), 0.25);
        assert_eq!(share(1, 0), 0.9);
        assert_eq!(share(0, 1), LEAST_SHARE);
        assert_eq!(share(5, 1000), LEAST_SHARE);
    }

    #[test]
    fn a_date_has_two_digits_for_each_of_its_numbers() {
        let strings =
            ClientUiStrings::from_rows(&[("UIIT_STT_SCHEDULE", "%02d/%02d at %02d.%02d")]);
        assert_eq!(schedule(&strings, [1, 2, 3, 4]), "01/02 at 03.04");
        assert_eq!(schedule(&strings, [12, 31, 20, 30]), "12/31 at 20.30");
        let none = ClientUiStrings::default();
        assert_eq!(schedule(&none, [1, 2, 3, 4]), "01-02 03:04");
    }
}
