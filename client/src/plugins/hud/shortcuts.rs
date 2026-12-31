//! Shortcuts whose targets the game already had: Community (`U`), Help (`H`),
//! Academy (`L`), Sit/Stand (`N`), Reply Whisper (`R`), Auto Pickup (`G`), the
//! next enemy (`D`, [`next_target`]), the last target and the camera to the target
//! (both unbound) and the next sight mode (`F9`).
//!
//! Idea: a key here adds no behaviour of its own. It goes through the entry
//! point its target already has — the window's `open` flag that the under-bar
//! menu, the bar's Community button and the System window's Help flip; the
//! [`ActionOrder`] a slot of the action window gives; the whisper prefill a
//! click on a sender's name runs — so a key and its button cannot drift apart.
//! The three windows share one table rather than a toggle system each.

use std::f32::consts::{PI, TAU};

use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use bevy::text::EditableText;

use super::academy::AcademyWindowState;
use super::action::{ActionOrder, ACTION_COMMAND_AUTO_GET, ACTION_COMMAND_SIT_STAND};
use super::chat::input::prefill_whisper_input;
use super::chat::model::ChatState;
use super::chat::ui::ChatInputBox;
use super::community::model::CommunityState;
use super::game_guide::GameGuideWindowState;
use super::next_target::next_target;
use super::system_message::model::SystemMessageLog;
use super::toast::{ShowToast, ToastKind};
use crate::core::keys::{FixedKey, FixedKeys, KeyAction, KeyActionPressed, KeyAppExt};
use crate::plugins::camera::{sight_axes, CameraRig};
use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
use crate::plugins::net::entities::RemoteEntity;
use crate::plugins::player::Player;
use crate::plugins::settings::keymap::{
    text_field_focused, KEY_ACADEMY, KEY_AUTO_PICKUP, KEY_COMMUNITY, KEY_HELP, KEY_REPLY_WHISPER,
    KEY_SIT_STAND, KEY_TARGET_ENEMY, KEY_TARGET_RECENT, KEY_TARGET_SEE,
};
use crate::plugins::settings::options::{GameOptions, SightMode};
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// The KeyMap actions this module carries out.
const KEYS: [u16; 9] = [
    KEY_COMMUNITY,
    KEY_HELP,
    KEY_ACADEMY,
    KEY_SIT_STAND,
    KEY_AUTO_PICKUP,
    KEY_REPLY_WHISPER,
    KEY_TARGET_ENEMY,
    KEY_TARGET_RECENT,
    KEY_TARGET_SEE,
];

/// Whether `option` is among this frame's presses.
fn pressed(presses: &mut MessageReader<KeyActionPressed>, option: u16) -> bool {
    presses.read().any(|press| press.option == option)
}

/// Flip the window whose key went down. `map_unchanged` lends out each flag
/// without marking its window changed, so the windows not pressed do not
/// rebuild. The community window opens on the guild's page.
pub fn toggle_windows(
    mut presses: MessageReader<KeyActionPressed>,
    mut community: ResMut<CommunityState>,
    guide: ResMut<GameGuideWindowState>,
    academy: ResMut<AcademyWindowState>,
) {
    let presses: Vec<u16> = presses.read().map(|press| press.option).collect();
    if presses.contains(&KEY_COMMUNITY) {
        community.toggle_guild();
    }
    for (id, mut open) in [
        (KEY_HELP, guide.map_unchanged(|w| &mut w.open)),
        (KEY_ACADEMY, academy.map_unchanged(|w| &mut w.open)),
    ] {
        if presses.contains(&id) {
            *open = !*open;
        }
    }
}

/// Order what a slot of the action window does: sit or stand, or pick up what
/// lies around.
pub fn order_actions(
    mut presses: MessageReader<KeyActionPressed>,
    mut orders: MessageWriter<ActionOrder>,
) {
    for press in presses.read() {
        let command = match press.option {
            KEY_SIT_STAND => ACTION_COMMAND_SIT_STAND,
            KEY_AUTO_PICKUP => ACTION_COMMAND_AUTO_GET,
            _ => continue,
        };
        orders.write(ActionOrder(command));
    }
}

/// Address the chat input to the last whisper's sender, the partner `/Reply`
/// answers. With nobody to answer it does nothing, as `/Reply` does.
pub fn reply_whisper(
    mut presses: MessageReader<KeyActionPressed>,
    mut focus: ResMut<InputFocus>,
    mut chat: ResMut<ChatState>,
    mut input: Query<(Entity, &mut EditableText), With<ChatInputBox>>,
) {
    if !pressed(&mut presses, KEY_REPLY_WHISPER) {
        return;
    }
    if let Some(name) = chat.last_whisper_from.clone() {
        prefill_whisper_input(&name, &mut focus, &mut chat, &mut input);
    }
}

/// Select again what was selected before, if it is still there
/// [F OpenVSRO, e404152d5].
pub fn last_target(
    mut presses: MessageReader<KeyActionPressed>,
    there: Query<(), Or<(With<RemoteEntity>, With<Player>)>>,
    mut selected: ResMut<SelectedEntity>,
    mut now: Local<Option<Entity>>,
    mut before: Local<Option<Entity>>,
) {
    if selected.0.is_some() && selected.0 != *now {
        *before = *now;
    }
    *now = selected.0;
    if !pressed(&mut presses, KEY_TARGET_RECENT) {
        return;
    }
    if let Some(target) = before.filter(|target| there.contains(*target)) {
        selected.0 = Some(target);
    }
}

/// How fast the camera turns to the target, in radians a second. **Ours**: at once
/// it would fly through the character.
const TURN_SPEED: f32 = 8.0;

/// Turn the camera to the target, the character in between [F OpenVSRO, e404152d5].
#[allow(clippy::too_many_arguments)]
pub fn see_target(
    mut presses: MessageReader<KeyActionPressed>,
    options: Res<GameOptions>,
    time: Res<Time>,
    selected: Res<SelectedEntity>,
    player: Query<&GlobalTransform, With<Player>>,
    places: Query<&GlobalTransform, Without<Player>>,
    mut rig: ResMut<CameraRig>,
    mut turning: Local<bool>,
) {
    *turning |= pressed(&mut presses, KEY_TARGET_SEE);
    // Fixed behind the character it stays there.
    *turning &= sight_axes(options.camera.sight).yaw_is_free;
    let target = selected.0.and_then(|target| places.get(target).ok());
    let (true, Some(target), Ok(player)) = (*turning, target, player.single()) else {
        *turning = false;
        return;
    };
    let away = player.translation() - target.translation();
    let left = (away.x.atan2(away.z) - rig.yaw + PI).rem_euclid(TAU) - PI;
    let step = TURN_SPEED * time.delta_secs();
    rig.yaw += left.clamp(-step, step);
    *turning = left.abs() > step;
}

/// What the game says of a sight mode, in the order of [`SightMode::ALL`].
const SIGHTS_TOLD: [(&str, &str); 3] = [
    (
        "UIIT_STT_CHANGED_SIGHT_FREE_DESC",
        "Camera angle has been set to Free visual point",
    ),
    (
        "UIIT_STT_CHANGED_SIGHT_THIRD_PERSON_DESC",
        "Camera angle has been set to Fixed behind of character",
    ),
    (
        "UIIT_STT_CHANGED_SIGHT_QUARTER_VIEW_DESC",
        "Camera angle has been set to Fixed height point",
    ),
];

/// `F9` takes the next sight mode of the options window and says which
/// [F OpenVSRO, e404152d5].
pub fn next_sight(
    keys: FixedKeys,
    tables: Res<Tables>,
    mut options: ResMut<GameOptions>,
    mut log: ResMut<SystemMessageLog>,
    mut toasts: MessageWriter<ShowToast>,
) {
    if keys.pressed(FixedKey::NextSight).is_none() {
        return;
    }
    let sight = options.camera.sight;
    let now = SightMode::ALL.iter().position(|mode| *mode == sight);
    let next = now.map_or(0, |now| (now + 1) % SightMode::ALL.len());
    options.camera.sight = SightMode::ALL[next];
    let (key, english) = SIGHTS_TOLD[next];
    let text = tables.ui_strings.get_or(key, english);
    log.tell(text);
    toasts.write(ShowToast::new(ToastKind::Warning, text));
}

pub struct ShortcutsPlugin;

impl Plugin for ShortcutsPlugin {
    fn build(&self, app: &mut App) {
        for option in KEYS {
            app.add_key_action(KeyAction { option });
        }
        app.add_systems(
            Update,
            (
                toggle_windows,
                order_actions,
                reply_whisper,
                next_target,
                last_target,
                see_target,
                next_sight,
            )
                .run_if(not(text_field_focused))
                .run_if(in_state(SceneState::GameWorld)),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::input::ButtonState;
    use bevy::input_focus::FocusCause;
    use bevy::text::TextEdit;
    use bevy::ui_widgets::Activate;

    use super::*;
    use crate::plugins::combat::PickupOrder;
    use crate::plugins::hud::action::ActionSlot;
    use crate::plugins::hud::underbar::cast::UseItemRequest;
    use crate::plugins::hud::underbar::model::{QuickSlots, SlotAction};
    use crate::plugins::hud::window_smoke::{hud_app, key};

    fn ordered(app: &mut App) -> Vec<ActionOrder> {
        let mut orders = app.world_mut().resource_mut::<Messages<ActionOrder>>();
        orders.drain().collect()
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

        // N orders what the action panel's sit slot orders.
        let sit = [ActionOrder(ACTION_COMMAND_SIT_STAND)];
        key(&mut app, KeyCode::KeyN, ButtonState::Pressed);
        assert_eq!(ordered(&mut app), sit);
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
        assert_eq!(ordered(&mut app), sit);

        // R addresses the chat input to the last whisper's sender. The test brings
        // the input, as the chat window is built from the player's data.
        let world = app.world_mut();
        let input = world.spawn((ChatInputBox, EditableText::new(""))).id();
        world.resource_mut::<ChatState>().last_whisper_from = Some("Partner".into());
        key(&mut app, KeyCode::KeyR, ButtonState::Pressed);
        let text = app.world().get::<EditableText>(input).expect("a field");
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

    /// Back and forth between two targets, until the one before is gone.
    #[test]
    fn the_last_target_is_selected_again() {
        let mut app = hud_app();
        let mut options = app.world_mut().resource_mut::<GameOptions>();
        assert!(options.bind_key(KEY_TARGET_RECENT, KeyCode::KeyJ));
        let [first, second] = [(); 2].map(|()| app.world_mut().spawn(RemoteEntity::Monster).id());
        for target in [first, second] {
            app.world_mut().resource_mut::<SelectedEntity>().0 = Some(target);
            app.update();
        }
        let again = |app: &mut App| {
            key(app, KeyCode::KeyJ, ButtonState::Pressed);
            key(app, KeyCode::KeyJ, ButtonState::Released);
            app.world().resource::<SelectedEntity>().0
        };
        assert_eq!(again(&mut app), Some(first));
        assert_eq!(again(&mut app), Some(second));
        app.world_mut().despawn(first);
        assert_eq!(again(&mut app), Some(second));
    }

    /// From 3 to -3 radians it is not far, over the back of the character.
    #[test]
    fn the_camera_turns_to_the_target_the_short_way() {
        let mut world = World::new();
        world.init_resource::<GameOptions>();
        world.init_resource::<Messages<KeyActionPressed>>();
        world.write_message(KeyActionPressed {
            option: KEY_TARGET_SEE,
        });
        world.insert_resource(CameraRig {
            yaw: 3.0,
            ..default()
        });
        world.spawn((Player::new(), GlobalTransform::default()));
        let away = Quat::from_rotation_y(-3.0) * Vec3::Z * 50.0;
        let target = world.spawn(GlobalTransform::from_translation(-away)).id();
        world.insert_resource(SelectedEntity(Some(target)));
        let mut time = Time::<()>::default();
        time.advance_by(Duration::from_millis(20));
        world.insert_resource(time);

        let see_target = world.register_system(see_target);
        let mut yaw = || {
            world.run_system(see_target).unwrap();
            world.resource::<CameraRig>().yaw
        };
        for turned in [3.16, TAU - 3.0, TAU - 3.0] {
            assert!((yaw() - turned).abs() < 1e-4);
        }
    }

    /// Three times `F9` goes once around, and each is told.
    #[test]
    fn f9_goes_through_the_sight_modes() {
        let mut app = hud_app();
        let mut seen = Vec::new();
        for _ in SightMode::ALL {
            key(&mut app, KeyCode::F9, ButtonState::Pressed);
            key(&mut app, KeyCode::F9, ButtonState::Released);
            seen.push(app.world().resource::<GameOptions>().camera.sight);
        }
        assert_eq!(
            seen,
            [SightMode::ThirdPerson, SightMode::Quarter, SightMode::Free]
        );
        let log = app.world().resource::<SystemMessageLog>();
        let told: Vec<&str> = log.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(told, [1, 2, 0].map(|mode| SIGHTS_TOLD[mode].1));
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
