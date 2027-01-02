//! Key actions as an extension point: a feature adds the
//! KeyMap action it carries out with [`KeyAppExt::add_key_action`] and reads
//! its presses as [`KeyActionPressed`], or, for an action that lasts while its
//! key is down, asks [`KeyActionsHeld`].
//!
//! Idea: the key is the player's, not the feature's. `settings/keymap.rs` stays
//! the one binding (the 32 actions of `OptionSet.csv`, their defaults and what
//! the player rebound), and one system here asks it which key each added action
//! has. A feature names its action by the `OptionSet.csv` id and never reads a
//! `KeyCode`; nothing fires while a field has the keyboard ([`FieldFocus`]).

use bevy::app::{RunFixedMainLoop, RunFixedMainLoopSystems};
use bevy::ecs::system::SystemParam;
use bevy::input_focus::InputFocus;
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

/// The added actions whose key is down this frame.
#[derive(Resource, Debug, Default, PartialEq)]
pub struct KeyActionsHeld(Vec<u16>);

impl KeyActionsHeld {
    /// Whether the key of `action` is held.
    pub fn holds(&self, action: KeyAction) -> bool {
        self.0.contains(&action.option)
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
                .init_resource::<KeyActionsHeld>()
                .add_message::<KeyActionPressed>()
                .add_systems(
                    RunFixedMainLoop,
                    read_key_actions.in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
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

/// The added actions whose key went down or is held, as the keymap binds them.
/// While a field has the keyboard, no key presses or holds an action.
fn read_key_actions(
    field: FieldFocus,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    options: Option<Res<GameOptions>>,
    actions: Res<KeyActions>,
    mut pressed: MessageWriter<KeyActionPressed>,
    mut held: ResMut<KeyActionsHeld>,
) {
    let (Some(keys), Some(options), false) = (keys, options, field.holds_keys()) else {
        held.set_if_neq(KeyActionsHeld::default());
        return;
    };
    let mut down = Vec::new();
    for key in &actions.0 {
        let Some(code) = options.key_for(key.option) else {
            continue;
        };
        if keys.just_pressed(code) {
            pressed.write(KeyActionPressed { option: key.option });
        }
        if keys.pressed(code) {
            down.push(key.option);
        }
    }
    held.set_if_neq(KeyActionsHeld(down));
}

/// The keys the game binds for good. `OptionSet.csv` has a row for each of the
/// 32 actions a player can rebind; these are not among them, so no binding moves
/// them. A feature names its entry here instead of a `KeyCode`. An entry with
/// several keys counts them in the order given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixedKey {
    /// `1` to `0`: the quickslots of the page shown, with Ctrl `1` the player
    /// and `2` to `8` a member of the party [F OpenVSRO, e404152d5].
    Digits,
    /// `F1` to `F4`: the pages of the quickslot bar [F OpenVSRO, e404152d5].
    BarPages,
    /// Space held: the quickslots 41 to 50 [F OpenVSRO, e404152d5].
    Space,
    /// The arrow keys steer the character [F OpenVSRO, e404152d5].
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    /// `F9`: the next sight mode [F OpenVSRO, e404152d5].
    NextSight,
    /// `F10`: asks before it quits [F OpenVSRO, e404152d5].
    Quit,
    /// `F12`: takes the HUD away and brings it back [F OpenVSRO, e404152d5]. With Shift
    /// it is the photo mode, which is ours (`features::photo`).
    HideHud,
    /// The modifiers, either side. The keymap binds none: its Win32 VK table
    /// (`keycode_to_vk`) has no Shift, Ctrl or Alt.
    Shift,
    Ctrl,
    Alt,
}

impl FixedKey {
    const fn keys(self) -> &'static [KeyCode] {
        use KeyCode::*;
        match self {
            Self::Digits => &[
                Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9, Digit0,
            ],
            Self::BarPages => &[F1, F2, F3, F4],
            Self::Space => &[Space],
            Self::ArrowUp => &[ArrowUp],
            Self::ArrowDown => &[ArrowDown],
            Self::ArrowLeft => &[ArrowLeft],
            Self::ArrowRight => &[ArrowRight],
            Self::NextSight => &[F9],
            Self::Quit => &[F10],
            Self::HideHud => &[F12],
            Self::Shift => &[ShiftLeft, ShiftRight],
            Self::Ctrl => &[ControlLeft, ControlRight],
            Self::Alt => &[AltLeft, AltRight],
        }
    }
}

/// The fixed keys, read with the same guard as the actions: while a field
/// has the keyboard, none is pressed or held.
#[derive(SystemParam)]
pub struct FixedKeys<'w, 's> {
    keys: Option<Res<'w, ButtonInput<KeyCode>>>,
    field: FieldFocus<'w, 's>,
}

impl FixedKeys<'_, '_> {
    fn free(&self) -> Option<&ButtonInput<KeyCode>> {
        self.keys.as_deref().filter(|_| !self.field.holds_keys())
    }

    /// Which key of `key` went down this frame, counted in its order.
    pub fn pressed(&self, key: FixedKey) -> Option<usize> {
        let keys = self.free()?;
        key.keys().iter().position(|code| keys.just_pressed(*code))
    }

    /// Whether a key of `key` is held.
    pub fn held(&self, key: FixedKey) -> bool {
        self.free()
            .is_some_and(|keys| keys.any_pressed(key.keys().iter().copied()))
    }
}

/// The keys for whoever has the keyboard from everybody else: a node with the focus in a modal
/// tab group keeps it from the actions and from [`FixedKeys`], and its owner reads it here.
#[derive(SystemParam)]
pub struct TakenKeys<'w> {
    keys: Res<'w, ButtonInput<KeyCode>>,
}

impl TakenKeys<'_> {
    pub fn pressed(&self, key: FixedKey) -> bool {
        self.keys.any_just_pressed(key.keys().iter().copied())
    }

    pub fn held(&self, key: FixedKey) -> bool {
        self.keys.any_pressed(key.keys().iter().copied())
    }

    pub fn went_down(&self, code: KeyCode) -> bool {
        self.keys.just_pressed(code)
    }

    pub fn released(&self, code: KeyCode) -> bool {
        self.keys.just_released(code)
    }

    /// 1 while a key of `to` is held, -1 while one of `back` is, 0 for both or none.
    pub fn axis(&self, back: [KeyCode; 2], to: [KeyCode; 2]) -> f32 {
        let held = |codes| f32::from(u8::from(self.keys.any_pressed(codes)));
        held(to) - held(back)
    }
}

/// Lets go of every key and mouse button, and no text field keeps the focus. Whoever only has the
/// player look on runs it in every frame, after `InputSystems`.
pub fn let_go(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut buttons: ResMut<ButtonInput<MouseButton>>,
    mut focus: ResMut<InputFocus>,
) {
    keys.reset_all();
    buttons.reset_all();
    focus.clear();
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::input_focus::tab_navigation::TabGroup;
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

    /// A held key holds its action until it is let go, and typing holds nothing.
    #[test]
    fn a_held_key_holds_its_action() {
        let mut app = app();
        let held = |app: &App| app.world().resource::<KeyActionsHeld>().holds(BAG);
        press(&mut app, KeyCode::KeyI);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .clear();
        app.update();
        assert!(held(&app));
        let field = app.world_mut().spawn(EditableText::new("")).id();
        app.world_mut()
            .insert_resource(InputFocus::from_entity(field));
        app.update();
        assert!(!held(&app));
        app.world_mut().remove_resource::<InputFocus>();
        app.update();
        assert!(held(&app));
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .release(KeyCode::KeyI);
        app.update();
        assert!(!held(&app));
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

    /// A fixed key counts its keys in order, a modifier is either side, and
    /// typing presses and holds none.
    #[test]
    fn fixed_keys_are_named_and_wait_while_typing() {
        let mut app = app();
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.press(KeyCode::Digit0);
        keys.press(KeyCode::ControlRight);
        let read = |fixed: FixedKeys| {
            (
                fixed.pressed(FixedKey::Digits),
                fixed.held(FixedKey::Ctrl),
                fixed.held(FixedKey::Space),
            )
        };
        let world = app.world_mut();
        assert_eq!(world.run_system_once(read).unwrap(), (Some(9), true, false));
        let field = world.spawn(EditableText::new("")).id();
        world.insert_resource(InputFocus::from_entity(field));
        assert_eq!(world.run_system_once(read).unwrap(), (None, false, false));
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
