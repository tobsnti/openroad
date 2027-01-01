//! What uses the quickslots from the keyboard and the mouse, as in the original
//! [F OpenVSRO, e404152d5].
//!
//! `1` to `0` use the slots of the page shown, with the space bar held the slots 41
//! to 50, and `F1` to `F4` show a page. The slot left of the bar is the mouse's: `X`
//! uses it, and so does the mouse button that does not turn the camera.

use bevy::prelude::*;

use super::cast::SlotUse;
use super::model::QuickSlots;
use crate::core::keys::{FixedKey, FixedKeys, KeyAction, KeyActionPressed};
use crate::plugins::camera::mouse_camera_roles;
use crate::plugins::config::ClientConfig;
use crate::plugins::hud::store::ui::QuantityModal;
use crate::plugins::settings::keymap::KEY_MOUSE_QUICK_SLOT;
use crate::plugins::settings::options::GameOptions;

/// Shows the slots 41 to 50 while the space bar is held and writes no space.
pub fn hold_space(keys: FixedKeys, mut quickslots: ResMut<QuickSlots>) {
    let held = keys.held(FixedKey::Space);
    if quickslots.space != held {
        quickslots.space = held;
    }
}

/// Number keys 1-0 arm + activate the matching column of what shows. With
/// Ctrl held they select a member of the party instead (`hud::quick_party`).
pub fn handle_slot_keys(
    keys: FixedKeys,
    store_modal: Res<QuantityModal>,
    mut quickslots: ResMut<QuickSlots>,
    time: Res<Time>,
    mut slot_use: SlotUse,
) {
    // typing digits into the store's amount modal must not fire quickslots,
    // and with Ctrl the digits pick a member of the party
    if store_modal.prompt.is_some() || keys.held(FixedKey::Ctrl) {
        return;
    }
    let Some(column) = keys.pressed(FixedKey::Digits) else {
        return;
    };
    let index = quickslots.slot_at(column as u8);
    let action = quickslots.visible(column as u8);
    // Re-arm even when this slot is already the armed one: the stamp is
    // what keeps the ring lit, so holding down a rotation must refresh it
    // rather than let it fade under the player's own keypresses.
    if let Some(action) = action {
        quickslots.arm(index, time.elapsed_secs_f64());
        slot_use.activate(action);
    }
}

/// `F1` to `F4` show their page.
pub fn turn_page(keys: FixedKeys, mut quickslots: ResMut<QuickSlots>) {
    if let Some(page) = keys.pressed(FixedKey::BarPages) {
        quickslots.page = page as u8;
    }
}

/// The `KeyMouseQuickSlot` shortcut, `X` unless the player rebound it.
pub(crate) const MOUSE_SLOT_KEY: KeyAction = KeyAction {
    option: KEY_MOUSE_QUICK_SLOT,
};

/// The key of the mouse's slot went down.
pub fn mouse_slot_key(mut pressed: MessageReader<KeyActionPressed>) -> bool {
    pressed.read().any(|press| press.is(MOUSE_SLOT_KEY))
}

/// The button of the mouse's slot went down: the right one, or a click of the
/// wheel where the right one turns the camera.
pub fn mouse_slot_button(
    buttons: Res<ButtonInput<MouseButton>>,
    config: Res<ClientConfig>,
    options: Res<GameOptions>,
) -> bool {
    let swapped = options.keymap.mouse_shortcut_swapped;
    let camera = mouse_camera_roles(config.input.mouse_scheme, swapped);
    buttons.just_pressed(if camera.right_button_changes_view {
        MouseButton::Middle
    } else {
        MouseButton::Right
    })
}

/// Use what lies in the slot left of the bar.
pub fn use_mouse_slot(quickslots: Res<QuickSlots>, mut slot_use: SlotUse) {
    if let Some(action) = quickslots.special {
        slot_use.activate(action);
    }
}

#[cfg(test)]
mod tests {
    use bevy::input::mouse::MouseButtonInput;
    use bevy::input::ButtonState;
    use bevy::input_focus::{FocusCause, InputFocus};
    use bevy::text::EditableText;

    use super::*;
    use crate::plugins::config::input::MouseScheme;
    use crate::plugins::hud::action::ACTION_COMMAND_ALCHEMY;
    use crate::plugins::hud::alchemy::model::AlchemyState;
    use crate::plugins::hud::underbar::cast::UseItemRequest;
    use crate::plugins::hud::underbar::model::SlotAction;
    use crate::plugins::hud::window_smoke::{hud_app, key};

    /// The items the last input used, by their ref.
    fn used(app: &mut App) -> Vec<u32> {
        let mut uses = app.world_mut().resource_mut::<Messages<UseItemRequest>>();
        uses.drain().map(|used| used.ref_id).collect()
    }

    /// Space and a digit use the slots 41 to 50, but not while a text field has the focus.
    #[test]
    fn the_space_bar_brings_ten_more_slots() {
        let mut app = hud_app();
        let mut slots = app.world_mut().resource_mut::<QuickSlots>();
        slots.slots[1] = Some(SlotAction::Item { ref_id: 2 });
        slots.slots[41] = Some(SlotAction::Item { ref_id: 42 });
        let two = |app: &mut App| {
            key(app, KeyCode::Digit2, ButtonState::Pressed);
            key(app, KeyCode::Digit2, ButtonState::Released);
            used(app)
        };
        key(&mut app, KeyCode::Space, ButtonState::Pressed);
        assert_eq!(two(&mut app), [42]);
        key(&mut app, KeyCode::Space, ButtonState::Released);
        assert_eq!(two(&mut app), [2]);

        let field = app.world_mut().spawn(EditableText::default()).id();
        let mut focus = app.world_mut().resource_mut::<InputFocus>();
        focus.set(field, FocusCause::Navigated);
        key(&mut app, KeyCode::Space, ButtonState::Pressed);
        assert!(!app.world().resource::<QuickSlots>().space);
    }

    #[test]
    fn keys_and_mouse_use_their_slots() {
        let mut app = hud_app();
        let mut slots = app.world_mut().resource_mut::<QuickSlots>();
        slots.slots[0] = Some(SlotAction::Item { ref_id: 1 });
        slots.slots[20] = Some(SlotAction::Item { ref_id: 21 });
        slots.special = Some(SlotAction::Item { ref_id: 99 });
        let mut typed = |code| {
            key(&mut app, code, ButtonState::Pressed);
            key(&mut app, code, ButtonState::Released);
            used(&mut app)
        };
        assert_eq!(typed(KeyCode::Digit1), [1]);
        assert!(typed(KeyCode::F3).is_empty());
        assert_eq!(typed(KeyCode::Digit1), [21]);
        assert_eq!(typed(KeyCode::KeyX), [99]);

        // The right button turns the camera, or it is the slot's.
        for (scheme, button, other) in [
            (
                MouseScheme::ZoomOrbit,
                MouseButton::Middle,
                MouseButton::Right,
            ),
            (
                MouseScheme::Vanilla,
                MouseButton::Right,
                MouseButton::Middle,
            ),
        ] {
            let mut config = app.world_mut().resource_mut::<ClientConfig>();
            config.input.mouse_scheme = scheme;
            let mut clicked = |button| {
                for state in [ButtonState::Pressed, ButtonState::Released] {
                    app.world_mut().write_message(MouseButtonInput {
                        button,
                        state,
                        window: Entity::PLACEHOLDER,
                    });
                    app.update();
                }
                used(&mut app)
            };
            assert_eq!(clicked(button), [99]);
            assert!(clicked(other).is_empty());
        }
    }
    #[test]
    fn an_action_on_a_slot_is_carried_out() {
        let mut app = hud_app();
        let mut slots = app.world_mut().resource_mut::<QuickSlots>();
        slots.slots[1] = Some(SlotAction::Action {
            command: ACTION_COMMAND_ALCHEMY,
        });
        key(&mut app, KeyCode::Digit2, ButtonState::Pressed);
        key(&mut app, KeyCode::Digit2, ButtonState::Released);
        assert!(app.world().resource::<AlchemyState>().open);
    }
}
