//! What was refused, told once and where the original tells it. Whoever learns of a refusal writes
//! [`Refusal`]; its text and its place are in `plugins::error_text`.

use bevy::prelude::*;

use super::model::{SystemMessageLine, SystemMessageLog};
use crate::plugins::error_text::{Refusal, Shown};
use crate::plugins::hud::toast::{ShowToast, ToastKind};
use crate::plugins::textdata::Tables;

pub fn show_refusals(
    mut refusals: MessageReader<Refusal>,
    tables: Res<Tables>,
    mut log: ResMut<SystemMessageLog>,
    mut toasts: MessageWriter<ShowToast>,
) {
    let ui = &tables.ui_strings;
    for refused in refusals.read() {
        let Some(row) = refused.row() else {
            continue;
        };
        let text = ui.get_message_or(row.key, row.fallback);
        if row.shown != Shown::Line {
            toasts.write(ShowToast::new(ToastKind::Warning, text.clone()));
        }
        if row.shown != Shown::Notice {
            let class = refused.class();
            log.push(SystemMessageLine { class, text });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::error_text::SKILL_NOT_ENOUGH_MP;
    use crate::plugins::hud::system_message::model::SystemMessageClass;
    use crate::plugins::textdata::ClientUiStrings;

    /// No gold is a notice over the world and a line the filter for the game hides, no MP a notice
    /// alone, a stall's refusal a line no filter hides. The words are the player's own data's, and
    /// a code the original has none for stays silent.
    #[test]
    fn a_refusal_is_told_where_the_original_tells_it() {
        let mut app = App::new();
        let names = [("UIIT_MSG_FREEMARKET_NOTUSE_JOB", "row 3C3B")];
        app.insert_resource(crate::plugins::textdata::Tables {
            ui_strings: ClientUiStrings::from_rows(&names),
            ..Default::default()
        })
        .init_resource::<SystemMessageLog>()
        .add_message::<Refusal>()
        .add_message::<ShowToast>()
        .add_systems(Update, show_refusals);
        for refused in [
            Refusal::ItemOperation(0x180F),
            Refusal::SkillUse(SKILL_NOT_ENOUGH_MP),
            Refusal::Stall(0x3C3B),
            Refusal::Interaction(1),
            Refusal::Action(0x4004),
        ] {
            app.world_mut().write_message(refused);
        }
        app.update();

        let log = app.world().resource::<SystemMessageLog>();
        let lines: Vec<_> = log
            .iter()
            .map(|line| (line.class, line.text.as_str()))
            .collect();
        let game = Some(SystemMessageClass::Game);
        assert_eq!(lines, [(game, "Not enough gold"), (None, "row 3C3B")]);
        let notices: Vec<String> = app
            .world_mut()
            .resource_mut::<Messages<ShowToast>>()
            .drain()
            .map(|notice| notice.text)
            .collect();
        assert_eq!(
            notices,
            ["Not enough gold", "You don't have enough MP for this."]
        );
    }
}
