//! Shortcuts whose targets the game already had: Community (`U`), Help (`H`),
//! Academy (`L`), Sit/Stand (`N`), Reply Whisper (`R`), Auto Pickup (`G`), the
//! last target (unbound) and the next sight mode (`F9`).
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
use super::system_message::model::SystemMessageLog;
use super::toast::{ShowToast, ToastKind};
use crate::plugins::animation_sit::SitStandToggle;
use crate::plugins::combat::PickupOrder;
use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
use crate::plugins::net::entities::RemoteEntity;
use crate::plugins::player::Player;
use crate::plugins::settings::keymap::{
    text_field_focused, KEY_ACADEMY, KEY_AUTO_PICKUP, KEY_COMMUNITY, KEY_HELP, KEY_REPLY_WHISPER,
    KEY_SIT_STAND, KEY_TARGET_RECENT,
};
use crate::plugins::settings::options::{GameOptions, SightMode};
use crate::plugins::textdata::Tables;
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

/// Select again what was selected before, if it is still there
/// [F OpenVSRO, e404152d5].
pub fn last_target(
    keys: Res<ButtonInput<KeyCode>>,
    options: Res<GameOptions>,
    there: Query<(), With<RemoteEntity>>,
    mut selected: ResMut<SelectedEntity>,
    mut now: Local<Option<Entity>>,
    mut before: Local<Option<Entity>>,
) {
    if selected.0.is_some() && selected.0 != *now {
        *before = *now;
    }
    *now = selected.0;
    if !pressed(&options, &keys, KEY_TARGET_RECENT) {
        return;
    }
    if let Some(target) = before.filter(|target| there.contains(*target)) {
        selected.0 = Some(target);
    }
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
    keys: Res<ButtonInput<KeyCode>>,
    tables: Res<Tables>,
    mut options: ResMut<GameOptions>,
    mut log: ResMut<SystemMessageLog>,
    mut toasts: MessageWriter<ShowToast>,
) {
    if !keys.just_pressed(KeyCode::F9) {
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
        app.add_systems(
            Update,
            (
                toggle_windows,
                sit_stand,
                reply_whisper,
                pick_up,
                last_target,
                next_sight,
            )
                .run_if(not(text_field_focused))
                .run_if(in_state(SceneState::GameWorld)),
        );
    }
}

#[cfg(test)]
mod tests {
    use bevy::input::ButtonState;
    use bevy::input_focus::FocusCause;
    use bevy::text::TextEdit;
    use bevy::ui_widgets::Activate;

    use super::*;
    use crate::plugins::hud::action::{ActionSlot, ACTION_COMMAND_SIT_STAND};
    use crate::plugins::hud::underbar::cast::UseItemRequest;
    use crate::plugins::hud::underbar::model::{QuickSlots, SlotAction};
    use crate::plugins::hud::window_smoke::{hud_app, key};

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

    /// Back and forth between two targets, until the one before is gone.
    #[test]
    fn the_last_target_is_selected_again() {
        let mut app = hud_app();
        let mut options = app.world_mut().resource_mut::<GameOptions>();
        assert!(options.bind_key(KEY_TARGET_RECENT, KeyCode::F5));
        let [first, second] = [(); 2].map(|()| app.world_mut().spawn(RemoteEntity::Monster).id());
        for target in [first, second] {
            app.world_mut().resource_mut::<SelectedEntity>().0 = Some(target);
            app.update();
        }
        let again = |app: &mut App| {
            key(app, KeyCode::F5, ButtonState::Pressed);
            key(app, KeyCode::F5, ButtonState::Released);
            app.world().resource::<SelectedEntity>().0
        };
        assert_eq!(again(&mut app), Some(first));
        assert_eq!(again(&mut app), Some(second));
        app.world_mut().despawn(first);
        assert_eq!(again(&mut app), Some(second));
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
