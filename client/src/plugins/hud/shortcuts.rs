//! Six Key Map shortcuts whose targets the game already had: Community (`U`),
//! Help (`H`), Academy (`L`), Sit/Stand (`N`), Reply Whisper (`R`) and Auto
//! Pickup (`G`).
//!
//! Idea: a key here adds no behaviour of its own. It goes through the entry
//! point its target already has — the window's `open` flag that the under-bar
//! menu, the bar's Community button and the System window's Help flip; the
//! [`SitStandToggle`] the action panel's sit slot raises; the whisper prefill a
//! click on a sender's name runs; the [`PickupOrder`] of a click on an item —
//! so a key and its button cannot drift apart.
//! The three windows share one table rather than a toggle system each.

use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use bevy::text::EditableText;

use super::academy::AcademyWindowState;
use super::chat::input::prefill_whisper_input;
use super::chat::model::ChatState;
use super::chat::ui::ChatInputBox;
use super::community::model::CommunityState;
use super::game_guide::GameGuideWindowState;
use crate::plugins::animation_sit::SitStandToggle;
use crate::plugins::combat::PickupOrder;
use crate::plugins::net::entities::RemoteEntity;
use crate::plugins::player::Player;
use crate::plugins::settings::keymap::{
    text_field_focused, KEY_ACADEMY, KEY_AUTO_PICKUP, KEY_COMMUNITY, KEY_HELP, KEY_REPLY_WHISPER,
    KEY_SIT_STAND,
};
use crate::plugins::settings::options::GameOptions;
use crate::scenes::SceneState;

fn pressed(options: &GameOptions, keys: &ButtonInput<KeyCode>, id: u16) -> bool {
    options
        .key_for(id)
        .is_some_and(|key| keys.just_pressed(key))
}

/// Flip the window whose key went down. `map_unchanged` lends out each flag
/// without marking its window changed, so the windows not pressed do not
/// rebuild.
pub fn toggle_windows(
    keys: Res<ButtonInput<KeyCode>>,
    options: Res<GameOptions>,
    chat: Res<ChatState>,
    community: ResMut<CommunityState>,
    guide: ResMut<GameGuideWindowState>,
    academy: ResMut<AcademyWindowState>,
) {
    if chat.input_open {
        return;
    }
    for (id, mut open) in [
        (KEY_COMMUNITY, community.map_unchanged(|w| &mut w.open)),
        (KEY_HELP, guide.map_unchanged(|w| &mut w.open)),
        (KEY_ACADEMY, academy.map_unchanged(|w| &mut w.open)),
    ] {
        if pressed(&options, &keys, id) {
            *open = !*open;
        }
    }
}

/// Raise the toggle the action panel's sit slot raises; `hud::action` sends it.
pub fn sit_stand(
    keys: Res<ButtonInput<KeyCode>>,
    options: Res<GameOptions>,
    chat: Res<ChatState>,
    mut toggle: MessageWriter<SitStandToggle>,
) {
    if pressed(&options, &keys, KEY_SIT_STAND) && !chat.input_open {
        toggle.write(SitStandToggle);
    }
}

/// Address the chat input to the last whisper's sender, the partner `/Reply`
/// answers. With nobody to answer it does nothing, as `/Reply` does.
pub fn reply_whisper(
    keys: Res<ButtonInput<KeyCode>>,
    options: Res<GameOptions>,
    mut focus: ResMut<InputFocus>,
    mut chat: ResMut<ChatState>,
    mut input: Query<(Entity, &mut EditableText), With<ChatInputBox>>,
) {
    if !pressed(&options, &keys, KEY_REPLY_WHISPER) || chat.input_open {
        return;
    }
    if let Some(name) = chat.last_whisper_from.clone() {
        prefill_whisper_input(&name, &mut focus, &mut chat, &mut input);
    }
}

/// How far from the character [`pick_up`] looks for an item
/// [F OpenVSRO, e404152d5].
const PICK_UP_RANGE: f32 = 50.0;

/// Order the nearest item, as a click on it does. Whether it may be taken is
/// the server's to say.
pub fn pick_up(
    keys: Res<ButtonInput<KeyCode>>,
    options: Res<GameOptions>,
    chat: Res<ChatState>,
    player: Query<&Transform, With<Player>>,
    things: Query<(Entity, &RemoteEntity, &Transform), Without<Player>>,
    mut pickups: MessageWriter<PickupOrder>,
) {
    if !pressed(&options, &keys, KEY_AUTO_PICKUP) || chat.input_open {
        return;
    }
    let Ok(player) = player.single() else {
        return;
    };
    let items = things
        .iter()
        .filter(|(_, kind, _)| matches!(kind, RemoteEntity::Item));
    let far = |at: &Transform| at.translation.distance(player.translation);
    let near = items
        .map(|(item, _, at)| (far(at), item))
        .filter(|(far, _)| *far < PICK_UP_RANGE)
        .min_by(|(a, _), (b, _)| a.total_cmp(b));
    if let Some((_, item)) = near {
        pickups.write(PickupOrder(item));
    }
}

pub struct ShortcutsPlugin;

impl Plugin for ShortcutsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (toggle_windows, sit_stand, reply_whisper, pick_up)
                .run_if(not(text_field_focused))
                .run_if(in_state(SceneState::GameWorld)),
        );
    }
}

#[cfg(test)]
mod tests {
    use bevy::input::keyboard::{Key, KeyboardInput, NativeKey};
    use bevy::input::ButtonState;
    use bevy::input_focus::FocusCause;
    use bevy::text::TextEdit;
    use bevy::ui_widgets::Activate;

    use super::*;
    use crate::plugins::hud::action::{ActionSlot, ACTION_COMMAND_SIT_STAND};
    use crate::plugins::hud::underbar::cast::UseItemRequest;
    use crate::plugins::hud::underbar::model::{QuickSlots, SlotAction};
    use crate::plugins::hud::window_smoke::hud_app;

    /// One frame with `key_code` going down or up, as the window reports it.
    fn key(app: &mut App, key_code: KeyCode, state: ButtonState) {
        app.world_mut().write_message(KeyboardInput {
            key_code,
            logical_key: Key::Unidentified(NativeKey::Unidentified),
            state,
            text: None,
            repeat: false,
            window: Entity::PLACEHOLDER,
        });
        app.update();
    }

    fn sit_toggles(app: &mut App) -> usize {
        app.world_mut()
            .resource_mut::<Messages<SitStandToggle>>()
            .drain()
            .count()
    }

    /// The five keys pressed through `InputPlugin`, in the HUD as the game runs
    /// it: each reaches what its button reaches.
    #[test]
    fn each_key_reaches_what_its_button_reaches() {
        let mut app = hud_app();

        let windows: [(KeyCode, fn(&World) -> bool); 3] = [
            (KeyCode::KeyU, |world| {
                world.resource::<CommunityState>().open
            }),
            (KeyCode::KeyH, |world| {
                world.resource::<GameGuideWindowState>().open
            }),
            (KeyCode::KeyL, |world| {
                world.resource::<AcademyWindowState>().open
            }),
        ];
        for (key_code, open) in windows {
            assert!(!open(app.world()), "{key_code:?}: open before the press");
            key(&mut app, key_code, ButtonState::Pressed);
            assert!(open(app.world()), "{key_code:?} opened nothing");
            key(&mut app, key_code, ButtonState::Released);
        }

        // N raises what the action panel's sit slot raises.
        key(&mut app, KeyCode::KeyN, ButtonState::Pressed);
        assert_eq!(sit_toggles(&mut app), 1, "N raised no sit/stand toggle");
        key(&mut app, KeyCode::KeyN, ButtonState::Released);
        let mut slots = app.world_mut().query_filtered::<Entity, With<ActionSlot>>();
        let slot = slots
            .iter(app.world())
            .next()
            .expect("the action panel spawned its slots");
        app.world_mut()
            .get_mut::<ActionSlot>(slot)
            .expect("a slot is an ActionSlot")
            .command_id = Some(ACTION_COMMAND_SIT_STAND);
        app.world_mut().trigger(Activate { entity: slot });
        assert_eq!(sit_toggles(&mut app), 1, "the sit slot raised no toggle");

        // R addresses the chat input to the last whisper's sender.
        app.world_mut()
            .resource_mut::<ChatState>()
            .last_whisper_from = Some("Partner".into());
        key(&mut app, KeyCode::KeyR, ButtonState::Pressed);
        let mut inputs = app
            .world_mut()
            .query_filtered::<(Entity, &EditableText), With<ChatInputBox>>();
        let (input, text) = inputs
            .single(app.world())
            .expect("the chat window spawned its input");
        assert_eq!(
            text.pending_edits.last(),
            Some(&TextEdit::Insert("$Partner ".into()))
        );
        assert_eq!(app.world().resource::<InputFocus>().get(), Some(input));
    }

    /// A price of 100 typed into a stall drinks nothing from the first slot.
    #[test]
    fn a_text_field_keeps_its_digits_from_the_quickslots() {
        let mut app = hud_app();
        let mut slots = app.world_mut().resource_mut::<QuickSlots>();
        slots.slots[0] = Some(SlotAction::Item { ref_id: 4 });
        let used = |app: &mut App| {
            key(app, KeyCode::Digit1, ButtonState::Pressed);
            key(app, KeyCode::Digit1, ButtonState::Released);
            let mut uses = app.world_mut().resource_mut::<Messages<UseItemRequest>>();
            uses.drain().count()
        };
        let field = app.world_mut().spawn(EditableText::new("")).id();
        let mut focus = app.world_mut().resource_mut::<InputFocus>();
        focus.set(field, FocusCause::Navigated);
        assert_eq!(used(&mut app), 0);
        app.world_mut().resource_mut::<InputFocus>().clear();
        assert_eq!(used(&mut app), 1);
    }

    /// Not the monster that stands closer, and nothing beyond its reach.
    #[test]
    fn g_picks_up_the_nearest_item() {
        let mut app = hud_app();
        let mut lies = |kind, x| {
            let there = Transform::from_xyz(x, 0.0, 0.0);
            app.world_mut().spawn((kind, there)).id()
        };
        lies(RemoteEntity::Monster, 5.0);
        let near = lies(RemoteEntity::Item, -20.0);
        lies(RemoteEntity::Item, 30.0);
        let player = app.world_mut().spawn(Player).id();
        let mut ordered = |x| {
            let at = Transform::from_xyz(x, 0.0, 0.0);
            app.world_mut().entity_mut(player).insert(at);
            key(&mut app, KeyCode::KeyG, ButtonState::Pressed);
            key(&mut app, KeyCode::KeyG, ButtonState::Released);
            let mut orders = app.world_mut().resource_mut::<Messages<PickupOrder>>();
            let ordered = orders.drain().map(|PickupOrder(item)| item);
            ordered.collect::<Vec<_>>()
        };
        assert_eq!(ordered(0.0), [near]);
        assert!(ordered(-71.0).is_empty());
    }
}
