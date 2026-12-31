//! The two windows of deleting a character, from the player's own
//! `pscharacterselect.txt`: section `Warning` asks before the delete, section
//! `Remain` shows how long a pending character still has. Both leave their
//! frame (`GDR_STA_WPOPUP`, `GDR_STA_REMAINTIME`) in section `Select` at `0,0`;
//! our `or_charselect.txt` brings it in and says where the window stands.

use std::time::Duration;

use bevy::prelude::*;
use bevy::ui::UiTargetCamera;
use bevy::ui_widgets::Activate;
use sro_ui::bind::{Bind, LayoutRef, WindowPlace, WindowSpec};
use sro_ui::command::{UiCtl, WindowId};
use sro_ui::windows::{WindowRoot, Windows};

use crate::plugins::textdata::ClientUiStrings;

use super::character_select::on_delete_confirm_activate;
use super::chrome::hang_on_lower_bar;
use super::fill_placeholders;
use super::scrim::cover_with_scrim;

/// The controls of section `Warning`, by their NAME.
const WARNING_NAME: &str = "GDR_STA_WNAME";
const WARNING_TEXT: &str = "GDR_TB_INFO";
const ACCEPT: &str = "GDR_BTN_WACCEPT";
const CANCEL: &str = "GDR_BTN_WCANCEL";
/// The controls of section `Remain` that change.
const REMAIN_LINE: &str = "GDR_PML_WREMINTIME2";
const REMAIN_GAUGE: &str = "GDR_REMAING";

/// How long a deleted character is kept: the 7 days `UIO_STT_CHAR_DEL_CONFIRM`
/// promises, and the `10080` minutes a fresh delete carries on the wire [V].
const KEPT_MINUTES: u32 = 7 * 24 * 60;

pub struct CharDeleteWindow;

/// The character the warning asks about, and the warning itself.
#[derive(Resource, Default, Debug, Clone, PartialEq)]
pub struct DeleteWarning {
    pub name: String,
    pub text: String,
}

impl DeleteWarning {
    pub fn of(name: &str, strings: &ClientUiStrings) -> Self {
        // The window would show the data's text key as is, but this row keeps
        // its line breaks as the two characters `\` `n`.
        let text = strings
            .get("UIO_STT_CHAR_DEL_CONFIRM")
            .unwrap_or("The character will be deleted.");
        Self {
            name: name.to_string(),
            text: super::unescape_newlines(text),
        }
    }
}

impl WindowSpec for CharDeleteWindow {
    const ID: WindowId = WindowId("char_delete");
    const LAYOUT: LayoutRef = LayoutRef::ClassSection {
        class: "CPSCharacterSelect",
        section: "Warning",
    };
    const PLACES: Option<&'static str> = Some("or_charselect.txt");
    const PLACE: WindowPlace = WindowPlace::ScreenCenter;
    type Zustand = DeleteWarning;

    fn bind(z: &DeleteWarning, b: &mut Bind) {
        b.text(WARNING_NAME, z.name.clone());
        b.text(WARNING_TEXT, z.text.clone());
    }
}

pub struct CharRemainWindow;

/// What the remaining-time window of a pending character shows.
#[derive(Resource, Default, Debug, Clone, PartialEq)]
pub struct DeleteRemain {
    pub line: String,
    pub share: f32,
}

impl DeleteRemain {
    /// `minutes` are still left. The gauge shows the time that has passed: it is
    /// empty after a fresh delete and fills up [F original client, 1.188].
    pub fn of(minutes: u32, strings: &ClientUiStrings) -> Self {
        let line = strings.get_message_or("UIO_MSG_CHAR_DEL_TIME", "%ddays %dhours %dminutes left");
        Self {
            line: fill_placeholders(&line, &days_hours_minutes(minutes)),
            share: 1.0 - (minutes as f32 / KEPT_MINUTES as f32).min(1.0),
        }
    }
}

/// What is left of `minutes` after `passed`. It stays at one until the server
/// has deleted the character [F original client, 1.188].
pub fn minutes_left(minutes: u32, passed: Duration) -> u32 {
    let passed = u32::try_from(passed.as_secs() / 60).unwrap_or(u32::MAX);
    minutes.saturating_sub(passed).max(1)
}

fn days_hours_minutes(minutes: u32) -> [u32; 3] {
    [minutes / (24 * 60), minutes % (24 * 60) / 60, minutes % 60]
}

impl WindowSpec for CharRemainWindow {
    const ID: WindowId = WindowId("char_remain");
    const LAYOUT: LayoutRef = LayoutRef::ClassSection {
        class: "CPSCharacterSelect",
        section: "Remain",
    };
    const PLACES: Option<&'static str> = Some("or_charselect.txt");
    type Zustand = DeleteRemain;

    fn bind(z: &DeleteRemain, b: &mut Bind) {
        b.text(REMAIN_LINE, z.line.clone());
        b.progress(REMAIN_GAUGE, z.share);
    }
}

/// Both windows go onto the intro's camera. The remaining time hangs on the
/// lower bar; the warning gets its scrim, and its buttons delete or close.
pub fn wire_char_delete(
    add: On<Add<WindowRoot>>,
    roots: Query<&WindowRoot>,
    controls: Query<(Entity, &UiCtl)>,
    cameras: Query<Entity, With<Camera2d>>,
    mut nodes: Query<&mut Node>,
    mut commands: Commands,
) {
    let Ok(WindowRoot(id)) = roots.get(add.entity) else {
        return;
    };
    if ![CharDeleteWindow::ID, CharRemainWindow::ID].contains(id) {
        return;
    }
    let camera = cameras.iter().next();
    if let Some(camera) = camera {
        commands.entity(add.entity).insert(UiTargetCamera(camera));
    }
    if *id != CharDeleteWindow::ID {
        if let Ok(mut node) = nodes.get_mut(add.entity) {
            hang_on_lower_bar(&mut node);
        }
        return;
    }
    cover_with_scrim(&mut commands, add.entity, *id, camera);
    for (entity, ctl) in &controls {
        if ctl.0.window != CharDeleteWindow::ID {
            continue;
        }
        match ctl.0.key.0.as_str() {
            ACCEPT => {
                commands.entity(entity).observe(on_delete_confirm_activate);
            }
            CANCEL => {
                commands
                    .entity(entity)
                    .observe(|_: On<Activate>, mut windows: Windows| {
                        windows.close(CharDeleteWindow::ID);
                    });
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use sro_layout::places::is_placement;
    use sro_ui::bind::{Op, Target};

    use super::super::char_info_window::tests::{our_section, placed_in_the_players_file};
    use super::*;

    fn named(b: &Bind, key: &str) -> Option<Op> {
        b.ops()
            .iter()
            .find(|(t, _)| matches!(t, Target::Ctl(k) if k.0 == key))
            .map(|(_, op)| op.clone())
    }

    /// Our layout file builds without the player's data: each section only
    /// places its frame, and copies nothing.
    #[test]
    fn our_delete_layouts_only_place() {
        for (name, rect, frame) in [
            ("Warning", [0, 0, 344, 192], "GDR_STA_WPOPUP"),
            ("Remain", [-164, -102, 328, 92], "GDR_STA_REMAINTIME"),
        ] {
            let section = our_section(name);
            assert_eq!(section.rect, rect, "{name}");
            let names: Vec<&str> = section.structs.iter().map(|e| e.name.as_str()).collect();
            assert_eq!(names, [frame], "{name}");
            assert!(section.structs.iter().all(is_placement), "{name}");
        }
    }

    /// The placements name controls of the player's `pscharacterselect.txt`,
    /// and each window has every control `bind` and the wiring use.
    /// Run with `SRO_MEDIA_DIR=<dir> cargo test -p client char_delete -- --ignored`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn our_delete_placements_are_in_the_players_pscharacterselect() {
        let warning = placed_in_the_players_file("Warning");
        for name in [WARNING_NAME, WARNING_TEXT, ACCEPT, CANCEL, "GDR_STA_WPOPUP"] {
            assert!(warning.root.iter().any(|n| n.name == name), "{name}");
        }
        let remain = placed_in_the_players_file("Remain");
        for name in [REMAIN_LINE, REMAIN_GAUGE, "GDR_STA_REMAINTIME"] {
            assert!(remain.root.iter().any(|n| n.name == name), "{name}");
        }
    }

    /// The name and the warning go onto the window by the controls' names.
    #[test]
    fn the_warning_is_bound_by_name() {
        let mut b = Bind::default();
        let warning = DeleteWarning {
            name: "Gilgamesh".into(),
            text: "a\nb".into(),
        };
        CharDeleteWindow::bind(&warning, &mut b);
        assert_eq!(named(&b, WARNING_NAME), Some(Op::Text("Gilgamesh".into())));
        assert_eq!(named(&b, WARNING_TEXT), Some(Op::Text("a\nb".into())));
    }

    /// The gauge fills from the delete to the end, and the time runs down by the
    /// minute but not to nothing.
    #[test]
    fn the_time_runs_down_and_the_gauge_fills() {
        let share = |minutes| DeleteRemain::of(minutes, &ClientUiStrings::default()).share;
        assert_eq!(share(10080), 0.0);
        assert_eq!(share(5040), 0.5);
        assert_eq!(share(20000), 0.0);
        let left = |secs| minutes_left(3, Duration::from_secs(secs));
        assert_eq!([left(0), left(59), left(60)], [3, 3, 2]);
        assert_eq!([left(180), left(6000)], [1, 1]);
    }

    /// `deletion_time` is minutes; a fresh delete carries 10080 of them. The line
    /// is the data's `%d` template, filled in order.
    #[test]
    fn the_remaining_time_fills_the_line_and_the_gauge() {
        assert_eq!(days_hours_minutes(10080), [7, 0, 0]);
        assert_eq!(days_hours_minutes(10080 - 90), [6, 22, 30]);
        assert_eq!(days_hours_minutes(45), [0, 0, 45]);
        let remain = DeleteRemain {
            line: fill_placeholders("%dd %dh %dm", &days_hours_minutes(125)),
            share: 0.5,
        };
        assert_eq!(remain.line, "0d 2h 5m");
        let mut b = Bind::default();
        CharRemainWindow::bind(&remain, &mut b);
        assert_eq!(named(&b, REMAIN_LINE), Some(Op::Text("0d 2h 5m".into())));
        assert_eq!(named(&b, REMAIN_GAUGE), Some(Op::Progress(0.5)));
    }
}
