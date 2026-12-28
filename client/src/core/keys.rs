//! Key actions as an extension point (KONZEPT/06 §6.4.6): a feature adds the
//! KeyMap action it carries out with [`KeyAppExt::add_key_action`] and reads
//! its presses as [`KeyActionPressed`].
//!
//! Idea: the key is the player's, not the feature's. `settings/keymap.rs` stays
//! the one binding (the 32 actions of `OptionSet.csv`, their defaults and what
//! the player rebound), and one system here asks it which key each added action
//! has. A feature names its action by the `OptionSet.csv` id and never reads a
//! `KeyCode`; nothing fires while a field has the keyboard ([`FieldFocus`]).

use bevy::app::{RunFixedMainLoop, RunFixedMainLoopSystems};
use bevy::prelude::*;

use sro_ui::focus::FieldFocus;

use crate::plugins::settings::keymap::action;
use crate::plugins::settings::options::GameOptions;

/// A KeyMap action a feature carries out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyAction {
    /// The `OptionSet.csv` id, one of the `KEY_*` constants of the keymap.
    pub option: u16,
}

/// The actions the features added.
#[derive(Resource, Debug, Default)]
pub struct KeyActions(Vec<KeyAction>);

/// The key of an added action went down this frame.
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyActionPressed {
    pub option: u16,
}

impl KeyActionPressed {
    /// Whether this is a press of `action`.
    pub fn is(&self, action: KeyAction) -> bool {
        self.option == action.option
    }
}

pub trait KeyAppExt {
    /// Adds `action` to the keys that are read. An id `OptionSet.csv` does not
    /// have, and an action added twice, are programming errors and panic at
    /// start: a key does one thing.
    fn add_key_action(&mut self, action: KeyAction) -> &mut Self;
}

impl KeyAppExt for App {
    fn add_key_action(&mut self, key: KeyAction) -> &mut Self {
        assert!(
            action(key.option).is_some(),
            "key action {} is not in OptionSet.csv",
            key.option
        );
        if !self.world().contains_resource::<KeyActions>() {
            // Between `PreUpdate`, where the options pane takes a key it is
            // binding, and `Update`, where the features read the press.
            self.init_resource::<KeyActions>()
                .add_message::<KeyActionPressed>()
                .add_systems(
                    RunFixedMainLoop,
                    press_key_actions
                        .run_if(|field: FieldFocus| !field.holds_keys())
                        .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
                );
        }
        let mut actions = self.world_mut().resource_mut::<KeyActions>();
        assert!(
            !actions.0.contains(&key),
            "key action {} is added twice",
            key.option
        );
        actions.0.push(key);
        self
    }
}

/// The added actions whose key went down, as the keymap binds them.
fn press_key_actions(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    options: Option<Res<GameOptions>>,
    actions: Res<KeyActions>,
    mut pressed: MessageWriter<KeyActionPressed>,
) {
    let (Some(keys), Some(options)) = (keys, options) else {
        return;
    };
    for key in &actions.0 {
        if options
            .key_for(key.option)
            .is_some_and(|code| keys.just_pressed(code))
        {
            pressed.write(KeyActionPressed { option: key.option });
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::input_focus::tab_navigation::TabGroup;
    use bevy::input_focus::InputFocus;
    use bevy::text::EditableText;

    use super::*;
    use crate::plugins::settings::keymap::{KEY_INVENTORY, KEY_SKILL, KEY_TARGET_SEE};

    /// Two test features, each with one action and one reader of its presses.
    const BAG: KeyAction = KeyAction {
        option: KEY_INVENTORY,
    };
    const BOOK: KeyAction = KeyAction { option: KEY_SKILL };

    #[derive(Resource, Default)]
    struct Got(Vec<u16>);

    #[derive(Resource, Default)]
    struct GotB(Vec<u16>);

    fn feature_a(mut pressed: MessageReader<KeyActionPressed>, mut got: ResMut<Got>) {
        got.0
            .extend(pressed.read().filter(|p| p.is(BAG)).map(|p| p.option));
    }

    fn feature_b(mut pressed: MessageReader<KeyActionPressed>, mut got: ResMut<GotB>) {
        got.0
            .extend(pressed.read().filter(|p| p.is(BOOK)).map(|p| p.option));
    }

    fn app() -> App {
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<GameOptions>()
            .init_resource::<Got>()
            .init_resource::<GotB>()
            .add_key_action(BAG)
            .add_systems(Update, feature_a)
            .add_key_action(BOOK)
            .add_systems(Update, feature_b);
        app
    }

    fn press(app: &mut App, key: KeyCode) {
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.reset_all();
        keys.press(key);
        app.update();
    }

    /// A press reaches its owner in the same frame, and no one else. Without
    /// a stored binding the key is the `OptionSet.csv` default (I and S).
    #[test]
    fn a_press_reaches_only_its_owner() {
        let mut app = app();
        press(&mut app, KeyCode::KeyI);
        assert_eq!(app.world().resource::<Got>().0, [KEY_INVENTORY]);
        assert!(app.world().resource::<GotB>().0.is_empty());
        press(&mut app, KeyCode::KeyS);
        assert_eq!(app.world().resource::<GotB>().0, [KEY_SKILL]);
    }

    /// The player's binding wins over the default.
    #[test]
    fn a_rebound_key_moves_the_action() {
        let mut app = app();
        let mut options = app.world_mut().resource_mut::<GameOptions>();
        assert!(options.bind_key(KEY_INVENTORY, KeyCode::KeyB));
        press(&mut app, KeyCode::KeyI);
        press(&mut app, KeyCode::KeyB);
        assert_eq!(app.world().resource::<Got>().0, [KEY_INVENTORY]);
    }

    /// Typing into a text field is not a shortcut.
    #[test]
    fn nothing_fires_while_a_text_field_has_the_focus() {
        let mut app = app();
        let field = app.world_mut().spawn(EditableText::new("")).id();
        app.world_mut()
            .insert_resource(InputFocus::from_entity(field));
        press(&mut app, KeyCode::KeyI);
        assert!(app.world().resource::<Got>().0.is_empty());
    }

    /// Nor is a key pressed inside an open modal window, such as a letter;
    /// once it closes, the key is a shortcut again.
    #[test]
    fn nothing_fires_while_a_modal_window_has_the_focus() {
        let mut app = app();
        let window = app.world_mut().spawn(TabGroup::modal()).id();
        let button = app.world_mut().spawn(ChildOf(window)).id();
        app.world_mut()
            .insert_resource(InputFocus::from_entity(button));
        press(&mut app, KeyCode::KeyI);
        assert!(app.world().resource::<Got>().0.is_empty());
        // the focus still names the despawned button until Bevy clears it
        app.world_mut().despawn(window);
        press(&mut app, KeyCode::KeyI);
        assert_eq!(app.world().resource::<Got>().0, [KEY_INVENTORY]);
    }

    /// An action that ships unbound has no key to press.
    #[test]
    fn an_unbound_action_never_fires() {
        let mut app = app();
        app.add_key_action(KeyAction {
            option: KEY_TARGET_SEE,
        });
        press(&mut app, KeyCode::KeyI);
        let pressed = app.world().resource::<Messages<KeyActionPressed>>();
        let mut reader = pressed.get_cursor();
        let options: Vec<_> = reader.read(pressed).map(|p| p.option).collect();
        assert_eq!(options, [KEY_INVENTORY]);
    }

    #[test]
    #[should_panic(expected = "added twice")]
    fn an_action_is_added_once() {
        App::new().add_key_action(BAG).add_key_action(BAG);
    }

    #[test]
    #[should_panic(expected = "not in OptionSet.csv")]
    fn an_id_must_be_a_keymap_action() {
        App::new().add_key_action(KeyAction { option: 3010 });
    }
}
