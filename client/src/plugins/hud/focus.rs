//! Where the one Escape/Enter chain (`sro_ui::focus`) stands among the client's
//! own stages, and when the keyboard belongs to someone else.

pub use sro_ui::focus::*;

use bevy::prelude::*;

use crate::plugins::hud::chat::model::ChatState;

pub struct HudFocusPlugin;

impl Plugin for HudFocusPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FocusPlugin)
            // Ahead of the chat box, which owns Enter when no dialog is up.
            .configure_sets(
                Update,
                FocusSystems::Confirm
                    .before(crate::plugins::hud::chat::input::handle_chat_enter)
                    .run_if(keyboard_is_free),
            )
            // Between the two ends of the Escape chain: after the transients that
            // cancel and consume (an armed item, a drop prompt, a carry), before the Esc menu. Stated here rather than at
            // each participant so the whole order is readable in one place.
            .configure_sets(
                Update,
                FocusSystems::Close
                    .after(crate::plugins::hud::inventory::use_on_item::cancel_armed_item)
                    .after(crate::plugins::hud::inventory::drop_item::cancel_drop_confirm)
                    .after(crate::plugins::hud::underbar::carry::cancel_slot_drag)
                    .before(crate::plugins::system_window::toggle_system_window)
                    .run_if(keyboard_is_free),
            );
    }
}

/// Escape and Enter while typing belong to the chat input, and while the options
/// window is up to that window — the same two guards `toggle_system_window`
/// carries, for the same reasons.
fn keyboard_is_free(
    chat: Res<ChatState>,
    options: Query<(), With<crate::plugins::options_window::OptionsWindow>>,
) -> bool {
    !chat.input_open && options.is_empty()
}

#[cfg(test)]
mod test {
    use bevy::input_focus::tab_navigation::TabIndex;

    #[test]
    fn a_text_field_can_take_the_focus() {
        let mut app = crate::plugins::hud::window_smoke::hud_app();
        let field = app.world_mut().spawn(bevy::ui_widgets::TextInput).id();
        assert!(app.world().get::<TabIndex>(field).is_some());
    }
}
