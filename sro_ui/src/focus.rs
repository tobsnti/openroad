//! Which window Escape closes, and which dialog Enter confirms (KONZEPT/06 §6.2.8).
//!
//! It is the foremost one that is open, the focused one for short. Which one that is
//! follows from the layers and the order of the windows the client keeps, and is read
//! off the stack the interface is drawn by ([`ComputedStackIndex`]). The original goes
//! through its windows in a fixed order instead [F OpenVSRO, e404152d5:
//! `CGInterface::HandleEscape`].
//!
//! Where the two stages stand among the client's own (the chat box, the transients,
//! the Esc menu) and when the keyboard belongs to someone else is the client's to
//! say: it orders and gates [`FocusSystems`].
//!
//! # Escape closes a window by pressing its own (X)
//!
//! [`HudWindow`] stores the window's close **button**, not a closer of its own,
//! and Escape triggers `Activate` on it. Every window already wires that button
//! to whatever closing means for it — clearing a `*State.open` flag, despawning
//! a rebuild-on-change tree, ending a session — so Escape reuses that path
//! instead of duplicating it, and the two cannot drift apart. Opting a window
//! in is one line next to the close-button wiring it already has.
//! The press makes no click (`sound`): the original closes the window without
//! pressing its button [F OpenVSRO, e404152d5].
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
//! No click either: the original's message box calls its handler on Enter
//! [F OpenVSRO, e404152d5].
//!
//! Enter has its own chain, because it already had an owner: pressing it with
//! no dialog up opens the chat box (`chat::input::handle_chat_enter`). So
//! [`EnterConsumed`] mirrors [`EscConsumed`] and the dialog stage runs first —
//! without that, one press would confirm the dialog *and* drop the player into
//! the chat input, the exact double-consumption `EscConsumed` exists to stop.

use bevy::ecs::system::SystemParam;
use bevy::input_focus::tab_navigation::{TabGroup, TabIndex, TabNavigationPlugin};
use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui::ComputedStackIndex;
use bevy::ui_widgets::Activate;

use crate::fade::FadeOut;
use crate::windows::WindowClosing;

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

/// Whether the window with this root is on the screen.
pub fn is_shown(node: &Node, visibility: &Visibility) -> bool {
    node.display != Display::None && *visibility != Visibility::Hidden
}

/// The two stages, for the client to order among its own and to gate.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FocusSystems {
    /// Enter confirms the focused dialog.
    Confirm,
    /// Escape closes the focused window.
    Close,
}

/// Whether a field has the keyboard: the focus is on a living text field, or on
/// something inside an open modal tab group. A shortcut on a key a field also
/// uses (Tab) yields then. Narrower than "anything has the focus": a clicked
/// button keeps the focus until the next click, and that must not hold a key.
#[derive(SystemParam)]
pub struct FieldFocus<'w, 's> {
    focus: Option<Res<'w, InputFocus>>,
    fields: Query<'w, 's, (), With<EditableText>>,
    groups: Query<'w, 's, &'static TabGroup>,
    parents: Query<'w, 's, &'static ChildOf>,
}

impl FieldFocus<'_, '_> {
    pub fn holds_keys(&self) -> bool {
        let Some(focused) = self.focus.as_ref().and_then(|focus| focus.get()) else {
            return false;
        };
        let modal = |entity| self.groups.get(entity).is_ok_and(|group| group.modal);
        self.fields.contains(focused)
            || std::iter::once(focused)
                .chain(self.parents.iter_ancestors(focused))
                .any(modal)
    }
}

/// Escape and Enter on the frame they went down, for the systems of the chain.
/// The one place that names the two keys, so a reader cannot step outside the
/// chain unseen (ratchet `esc_leser`), and no caller reads the keyboard itself.
#[derive(SystemParam)]
pub struct FocusKeys<'w> {
    keys: Res<'w, ButtonInput<KeyCode>>,
}

impl FocusKeys<'_> {
    pub fn esc(&self) -> bool {
        self.keys.just_pressed(KeyCode::Escape)
    }

    /// Either Enter.
    pub fn enter(&self) -> bool {
        self.keys.just_pressed(KeyCode::Enter) || self.keys.just_pressed(KeyCode::NumpadEnter)
    }
}

/// The chain: the per-frame claims, the two stages, and focus for text fields.
pub struct FocusPlugin;

impl Plugin for FocusPlugin {
    fn build(&self, app: &mut App) {
        // A press on a node without a `TabIndex` clears the focus
        // (`bevy_input_focus`): in a field without one, nobody could type after
        // a click.
        app.register_required_components::<EditableText, TabIndex>();
        // Tab moves the focus through a window's fields, in every scene.
        app.add_plugins(TabNavigationPlugin);
        app.init_resource::<EscConsumed>()
            .init_resource::<EnterConsumed>()
            .add_systems(First, (clear_esc_consumed, clear_enter_consumed))
            .add_systems(
                Update,
                (
                    confirm_focused_dialog_on_enter.in_set(FocusSystems::Confirm),
                    close_focused_window_on_esc.in_set(FocusSystems::Close),
                ),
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

/// Escape closes the focused window, if one is open; one that fades out is
/// closed already, a window or a popup (`crate::windows::popup_closes`).
pub fn close_focused_window_on_esc(
    keys: FocusKeys,
    windows: Query<
        (&HudWindow, &ComputedStackIndex, &Node, &Visibility),
        (Without<WindowClosing>, Without<FadeOut>),
    >,
    mut consumed: ResMut<EscConsumed>,
    mut commands: Commands,
) {
    if !keys.esc() {
        return;
    }
    let Some((window, ..)) = windows
        .iter()
        .filter(|(.., node, visibility)| is_shown(node, visibility))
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

/// Enter confirms the focused dialog, if one is open and not fading out.
///
/// Claiming [`EnterConsumed`] is what keeps the press from also reaching
/// the chat box and opening the chat box underneath the
/// dialog the player just dismissed.
pub fn confirm_focused_dialog_on_enter(
    keys: FocusKeys,
    dialogs: Query<
        (&HudDialog, &ComputedStackIndex, &Node, &Visibility),
        (Without<WindowClosing>, Without<FadeOut>),
    >,
    mut consumed: ResMut<EnterConsumed>,
    mut commands: Commands,
) {
    if !keys.enter() {
        return;
    }
    let Some((dialog, ..)) = dialogs
        .iter()
        .filter(|(.., node, visibility)| is_shown(node, visibility))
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
