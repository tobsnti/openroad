//! One way for a control openroad has not hooked up yet to say so.
//!
//! Idea: such controls answered a click with a log line only, which to the
//! player is a dead click. Each site now writes one [`Unavailable`] with its
//! own label, read from the data where the data has one, and the one reader
//! here turns it into a system message. The log doubles as the memory, so each
//! control is told once per session instead of filling the window. A line rather
//! than a toast for the same reason: it stays to be read again.

use bevy::prelude::*;

use crate::plugins::hud::system_message::model::SystemMessageLog;

/// Something the player reached that openroad does not do yet, by its label.
#[derive(Message, Clone, Debug)]
pub struct Unavailable(pub String);

/// "Once" is bound to the log: a line still in it is not said again, the log is
/// emptied when the player leaves the world, and a line pushed out of a full one
/// (`SYSTEM_MESSAGE_HISTORY_CAP`) is said again on the next click.
fn report_unavailable(mut reader: MessageReader<Unavailable>, mut log: ResMut<SystemMessageLog>) {
    for Unavailable(label) in reader.read() {
        // some labels are whole sentences (`UIIT_STT_FRPVP_ON`, an action slot)
        let label = label.trim_end_matches(['.', ' ']);
        info!("not hooked up in openroad yet: {label}");
        // Ours (ADR 0009; the data has no such sentence). It names the control,
        // not the feature, which can exist elsewhere (the Free PvP panel shows
        // itself in Free PvP mode).
        let line = format!("{label}: not hooked up in openroad yet.");
        if !log.iter().any(|told| told.text == line) {
            log.tell(line);
        }
    }
}

pub struct UnavailablePlugin;

impl Plugin for UnavailablePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<Unavailable>()
            .add_systems(Update, report_unavailable.run_if(super::hud_scenes));
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn say(app: &mut App, labels: &[&str]) -> Vec<String> {
        for label in labels {
            app.world_mut()
                .write_message(Unavailable(label.to_string()));
        }
        app.update();
        app.world()
            .resource::<SystemMessageLog>()
            .iter()
            .map(|line| line.text.clone())
            .collect()
    }

    /// One message is one line naming its label; the same label again,
    /// in the same frame or a later one, adds nothing, and another label does.
    /// A new session starts with an empty log and is told again.
    #[test]
    fn each_label_is_told_once_per_session() {
        let mut app = App::new();
        app.init_resource::<SystemMessageLog>()
            .add_message::<Unavailable>()
            .add_systems(Update, report_unavailable);

        let lines = say(&mut app, &["Craft"]);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("Craft"), "{lines:?}");
        assert_eq!(say(&mut app, &["Craft", "Craft"]), lines);
        assert_eq!(say(&mut app, &["Quest ( Q )"]).len(), 2);

        // what `system_message::ui::cleanup_window` does when a session ends
        app.world_mut().resource_mut::<SystemMessageLog>().clear();
        assert_eq!(say(&mut app, &["Craft"]), lines);
    }
}
