//! What the player reads of its guild and of its academy, where the original tells it: as a line,
//! as a notice over the world, as both, or in a box [F OpenVSRO, e404152d5].

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use crate::plugins::error_text::Shown;
use crate::plugins::hud::system_message::alarm::{Alarm, ALARM, CONFIRMATION};
use crate::plugins::hud::system_message::model::{format_template, SystemMessageLog};
use crate::plugins::hud::toast::{ShowToast, ToastKind};
use crate::plugins::textdata::Tables;

/// A row of the player's `textuisystem.txt`: where it is shown, its key, and
/// the English text for where no textdata is loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row(pub Shown, pub &'static str, pub &'static str);

/// A row, and what stands in it.
#[derive(Debug, PartialEq, Eq)]
pub struct News(pub Row, pub Vec<String>);

/// Tells the player what happened. A client without a window has nowhere to, and
/// logs it.
#[derive(SystemParam)]
pub struct NewsTeller<'w> {
    log: Option<ResMut<'w, SystemMessageLog>>,
    toasts: Option<MessageWriter<'w, ShowToast>>,
    alarms: Option<MessageWriter<'w, Alarm>>,
    tables: Option<Res<'w, Tables>>,
}

impl NewsTeller<'_> {
    /// The text of `key` in the player's own tables.
    pub fn text(&self, key: &str, english: &'static str) -> &str {
        match &self.tables {
            Some(tables) => tables.ui_strings.get_or(key, english),
            None => english,
        }
    }

    pub fn tell(&mut self, News(Row(shown, key, english), values): News) {
        let template = self.text(key, english);
        let values: Vec<&str> = values.iter().map(String::as_str).collect();
        let text = format_template(template, &values);
        self.show(shown, text);
    }

    /// Shows a text that is made up already.
    pub fn show(&mut self, shown: Shown, text: String) {
        info!("news: {text}");
        if let (Shown::Notice | Shown::Both, Some(toasts)) = (shown, &mut self.toasts) {
            toasts.write(ShowToast::new(ToastKind::Warning, text.clone()));
        }
        let title = match shown {
            Shown::Alarm => Some(ALARM),
            Shown::Confirmation => Some(CONFIRMATION),
            _ => None,
        };
        if let (Some(title), Some(alarms)) = (title, &mut self.alarms) {
            alarms.write(Alarm {
                title,
                text: text.clone(),
            });
        }
        if let (Shown::Line | Shown::Both, Some(log)) = (shown, &mut self.log) {
            log.tell(text);
        }
    }
}
