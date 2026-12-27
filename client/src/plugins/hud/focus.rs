//! Which HUD window Escape closes, and which dialog Enter confirms.
//!
//! It is the foremost one that is open, the focused one for short. Which one that is
//! follows from [`crate::plugins::hud::layer`] and [`crate::plugins::hud::window_order`],
//! and is read off the stack the interface is drawn by ([`ComputedStackIndex`]). The
//! original goes through its windows in a fixed order instead
//! [F OpenVSRO, e404152d5: `CGInterface::HandleEscape`].
//!
//! # Escape closes a window by pressing its own (X)
//!
//! [`HudWindow`] stores the window's close **button**, not a closer of its own,
//! and Escape triggers `Activate` on it. Every window already wires that button
//! to whatever closing means for it — clearing a `*State.open` flag, despawning
//! a rebuild-on-change tree, ending a session — so Escape reuses that path
//! instead of duplicating it, and the two cannot drift apart. Opting a window
//! in is one line next to the close-button wiring it already has.
//!
//! # The Escape chain
//!
//! Escape is now a strict priority order, and [`EscConsumed`] is what carries
//! the decision between the stages:
//!
//! 1. **transients** — an armed item, a carried skill, an open drop or practice
//!    prompt. These cancel and consume.
//! 2. **the focused window** (here).
//! 3. **the target**, then the Esc menu (`system_window::toggle_system_window`).
//!
//! Before this, stage 1 did not consume: cancelling an armed item *also* opened
//! the Esc menu in the same press, because nothing told the menu the press had
//! already been used.
//!
//! # Enter confirms a dialog by pressing its own OK
//!
//! [`HudDialog`] is the same trick for the other key: it names the dialog's
//! confirm button, and Enter triggers `Activate` on it. Every one of the ~20
//! dialogs in this tree already wires that button to whatever confirming means
//! for it — sending the request, closing the prompt, answering the petition —
//! so Enter reuses those handlers untouched and cannot drift from what the
//! mouse does. Opting in is one line next to the button the dialog already
//! builds.
//!
//! Enter has its own chain, because it already had an owner: pressing it with
//! no dialog up opens the chat box (`chat::input::handle_chat_enter`). So
//! [`EnterConsumed`] mirrors [`EscConsumed`] and the dialog stage runs first —
//! without that, one press would confirm the dialog *and* drop the player into
//! the chat input, the exact double-consumption `EscConsumed` exists to stop.

use bevy::input_focus::tab_navigation::TabIndex;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui::ComputedStackIndex;
use bevy::ui_widgets::Activate;

use crate::plugins::hud::chat::model::ChatState;
use crate::plugins::hud::window_order::is_open;

/// Marks a window root that Escape may close, and names the control it uses.
#[derive(Component, Debug, Clone, Copy)]
pub struct HudWindow {
    /// The window's own (X). Escape triggers `Activate` here — see the module
    /// docs for why this is a button rather than a closer.
    pub close_button: Entity,
}

/// Marks a dialog root that Enter may confirm, and names the control it uses.
///
/// Sits alongside [`HudWindow`] rather than extending it: a window is a
/// persistent surface with an (X), a dialog is a transient prompt with an OK,
/// and plenty of dialogs have no close button to give `HudWindow` at all. A
/// root may carry both when it genuinely has both controls.
#[derive(Component, Debug, Clone, Copy)]
pub struct HudDialog {
    /// The dialog's confirm/OK/Yes control. Enter triggers `Activate` here —
    /// see the module docs for why this is a button rather than a callback.
    pub confirm_button: Entity,
}

/// Whether this frame's Escape press has already been used.
///
/// Cleared at the top of every frame rather than by its readers, so a stage
/// that forgets to reset it cannot swallow every future press.
#[derive(Resource, Default)]
pub struct EscConsumed(pub bool);

impl EscConsumed {
    /// Take the press for this frame. Returns `false` if something earlier
    /// already did, which is the caller's cue to do nothing.
    pub fn claim(&mut self) -> bool {
        if self.0 {
            return false;
        }
        self.0 = true;
        true
    }
}

/// Whether this frame's Enter press has already been used.
///
/// The twin of [`EscConsumed`], and cleared the same way. Enter needs one
/// because it already had a default owner — the chat box — so a dialog
/// confirming on Enter must be able to say so before the chat input reads it.
#[derive(Resource, Default)]
pub struct EnterConsumed(pub bool);

impl EnterConsumed {
    /// Take the press for this frame. Returns `false` if something earlier
    /// already did, which is the caller's cue to do nothing.
    pub fn claim(&mut self) -> bool {
        if self.0 {
            return false;
        }
        self.0 = true;
        true
    }
}

/// True on the frame Enter (either one) went down.
pub fn enter_pressed(keys: &ButtonInput<KeyCode>) -> bool {
    keys.just_pressed(KeyCode::Enter) || keys.just_pressed(KeyCode::NumpadEnter)
}

pub struct HudFocusPlugin;

impl Plugin for HudFocusPlugin {
    fn build(&self, app: &mut App) {
        // A press on a node without a `TabIndex` clears the focus
        // (`bevy_input_focus`): in a field without one, nobody could type after
        // a click.
        app.register_required_components::<EditableText, TabIndex>();
        app.init_resource::<EscConsumed>()
            .init_resource::<EnterConsumed>()
            .add_systems(First, (clear_esc_consumed, clear_enter_consumed))
            // Ahead of the chat box, which owns Enter when no dialog is up.
            .add_systems(
                Update,
                confirm_focused_dialog_on_enter
                    .before(crate::plugins::hud::chat::input::handle_chat_enter),
            )
            // Ordered between the two ends of the Escape chain: after the
            // transients that cancel and consume, before the Esc menu. Stated
            // here rather than at each participant so the whole order is
            // readable in one place.
            .add_systems(
                Update,
                close_focused_window_on_esc
                    .after(crate::plugins::hud::inventory::use_on_item::cancel_armed_item)
                    .after(crate::plugins::hud::inventory::drop_item::cancel_drop_confirm)
                    .before(crate::plugins::system_window::toggle_system_window),
            );
    }
}

fn clear_esc_consumed(mut consumed: ResMut<EscConsumed>) {
    if consumed.0 {
        consumed.0 = false;
    }
}

fn clear_enter_consumed(mut consumed: ResMut<EnterConsumed>) {
    if consumed.0 {
        consumed.0 = false;
    }
}

/// Escape closes the focused window, if one is open.
pub fn close_focused_window_on_esc(
    keys: Res<ButtonInput<KeyCode>>,
    chat: Res<ChatState>,
    options: Query<(), With<crate::plugins::options_window::OptionsWindow>>,
    windows: Query<(&HudWindow, &ComputedStackIndex, &Node, &Visibility)>,
    mut consumed: ResMut<EscConsumed>,
    mut commands: Commands,
) {
    if !keys.just_pressed(KeyCode::Escape) {
        return;
    }
    // Escape while typing belongs to the chat input, and while the options
    // window is up belongs to that window's own `close_on_esc` — the same two
    // guards `toggle_system_window` carries, for the same reasons.
    if chat.input_open || !options.is_empty() {
        return;
    }
    let Some((window, ..)) = windows
        .iter()
        .filter(|(.., node, visibility)| is_open(node, visibility))
        .max_by_key(|(_, stack, ..)| stack.0)
    else {
        return;
    };
    if !consumed.claim() {
        return;
    }
    commands.trigger(Activate {
        entity: window.close_button,
    });
}

/// Enter confirms the focused dialog, if one is open.
///
/// Claiming [`EnterConsumed`] is what keeps the press from also reaching
/// `chat::input::handle_chat_enter` and opening the chat box underneath the
/// dialog the player just dismissed.
pub fn confirm_focused_dialog_on_enter(
    keys: Res<ButtonInput<KeyCode>>,
    chat: Res<ChatState>,
    options: Query<(), With<crate::plugins::options_window::OptionsWindow>>,
    dialogs: Query<(&HudDialog, &ComputedStackIndex, &Node, &Visibility)>,
    mut consumed: ResMut<EnterConsumed>,
    mut commands: Commands,
) {
    if !enter_pressed(&keys) {
        return;
    }
    // Enter while typing belongs to the chat input, and while the options
    // window is up that window owns the keyboard — the same two guards the
    // Escape stage carries, for the same reasons.
    if chat.input_open || !options.is_empty() {
        return;
    }
    let Some((dialog, ..)) = dialogs
        .iter()
        .filter(|(.., node, visibility)| is_open(node, visibility))
        .max_by_key(|(_, stack, ..)| stack.0)
    else {
        return;
    };
    if !consumed.claim() {
        return;
    }
    commands.trigger(Activate {
        entity: dialog.confirm_button,
    });
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn escape_closes_the_foremost_window_that_is_open() {
        #[derive(Resource, Default)]
        struct Pressed(Vec<Entity>);

        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ChatState>()
            .init_resource::<EscConsumed>()
            .init_resource::<Pressed>()
            .add_systems(Update, close_focused_window_on_esc)
            .add_observer(|on: On<Activate>, mut pressed: ResMut<Pressed>| {
                pressed.0.push(on.entity);
            });
        let mut window = |stack, display| {
            let close_button = app.world_mut().spawn_empty().id();
            let node = Node {
                display,
                ..default()
            };
            let place = ComputedStackIndex(stack);
            app.world_mut()
                .spawn((HudWindow { close_button }, node, place));
            close_button
        };
        window(1, Display::Flex);
        let foremost = window(3, Display::Flex);
        window(2, Display::Flex);
        window(4, Display::None);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Escape);
        app.update();
        assert_eq!(app.world().resource::<Pressed>().0, [foremost]);
    }

    #[test]
    fn a_text_field_can_take_the_focus() {
        let mut app = crate::plugins::hud::window_smoke::hud_app();
        let field = app.world_mut().spawn(bevy::ui_widgets::TextInput).id();
        assert!(app.world().get::<TabIndex>(field).is_some());
    }

    /// One press, one consumer. Before this, cancelling an armed item with
    /// Escape *also* opened the Esc menu, because nothing recorded that the
    /// press had been used.
    #[test]
    fn a_press_can_only_be_claimed_once() {
        let mut consumed = EscConsumed::default();
        assert!(consumed.claim(), "the first stage must get the press");
        assert!(!consumed.claim(), "a second stage must not also act");
        assert!(!consumed.claim());
    }

    /// The flag is per-frame: a claim in one frame must not swallow the next
    /// frame's press.
    #[test]
    fn the_claim_does_not_survive_the_frame() {
        let mut app = App::new();
        app.init_resource::<EscConsumed>()
            .add_systems(First, clear_esc_consumed);
        app.world_mut().resource_mut::<EscConsumed>().0 = true;
        app.update();
        assert!(!app.world().resource::<EscConsumed>().0);
    }
}
