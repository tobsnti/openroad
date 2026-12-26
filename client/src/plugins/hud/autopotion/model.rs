//! The automatic potions: what the player set, and whether their window is open.
//!
//! Idea: each of the three drinks from a quickslot, HP and MP at a share of the
//! maximum, the cure at any ailment. The settings live on the server. The record
//! (0x3013) brings them at every entry, and what the player confirms in the
//! window goes back in the same words (0x7158). What the bits mean, and what
//! stands without any, is [F OpenVSRO, e404152d5].

use std::time::Duration;

use bevy::prelude::*;

use packets::agent::character_data::{ClientSettingsSave, PlayerExtras};

use crate::plugins::hud::chat::model::ChatState;
use crate::plugins::hud::underbar::model::{PAGES, SLOTS_PER_PAGE};
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::player::Player;
use crate::plugins::settings::keymap::KEY_AUTO_POTION;
use crate::plugins::settings::options::GameOptions;

/// The slots a potion can come from, all pages of the bar.
const SLOTS: u8 = PAGES * SLOTS_PER_PAGE;

/// The delay in 100 ms that holds without one of the player's own.
const DELAY: u8 = 5;

/// The least and the most the player's own can be.
pub const OWN_DELAY: (u8, u8) = (5, 95);

/// The words of a player who has set nothing: all three off, HP and MP at half
/// from the first two slots, the cure from the third, one second as the player's
/// own delay.
const UNSET: ([u16; 3], u8) = ([0x3211, 0x3212, 0x0013], 0x8A);

/// What is drunk by itself, in the order of the window and of the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Potion {
    Hp,
    Mp,
    /// Against ailments; "Abnormal status" in the window.
    Cure,
}

/// The setting of one [`Potion`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AutoPotion {
    pub on: bool,
    /// Drunk at this share of the maximum or below it. Not used by the cure.
    pub percent: u8,
    /// The slot it comes from, an index into
    /// [`QuickSlots::slots`](crate::plugins::hud::underbar::model::QuickSlots).
    pub slot: u8,
}

impl AutoPotion {
    /// A slot there is not is the last one, as in the original.
    fn from_word(word: u16) -> AutoPotion {
        let [place, percent] = word.to_le_bytes();
        let nth = (place >> 4) * SLOTS_PER_PAGE + (place & 0x0F);
        let slot = nth.checked_sub(SLOTS_PER_PAGE + 1);
        AutoPotion {
            on: percent & 0x80 != 0,
            percent: (percent & 0x7F).min(100),
            slot: slot.filter(|slot| *slot < SLOTS).unwrap_or(SLOTS - 1),
        }
    }

    fn word(self) -> u16 {
        let (page, column) = (self.slot / SLOTS_PER_PAGE, self.slot % SLOTS_PER_PAGE);
        let place = ((page + 1) << 4) | (column + 1);
        u16::from_le_bytes([place, (u8::from(self.on) << 7) | self.percent])
    }

    /// The same slot of the next page, after the last page of the first.
    pub fn turn_page(&mut self) {
        self.slot = (self.slot + SLOTS_PER_PAGE) % SLOTS;
    }

    /// The next slot of the same page, after the last the first.
    pub fn turn_slot(&mut self) {
        let (page, column) = (self.slot / SLOTS_PER_PAGE, self.slot % SLOTS_PER_PAGE);
        self.slot = page * SLOTS_PER_PAGE + (column + 1) % SLOTS_PER_PAGE;
    }
}

/// The settings that hold, as the server has them.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct AutoPotionSettings {
    /// By [`Potion`].
    pub potions: [AutoPotion; 3],
    /// Whether [`delay`](Self::delay) holds.
    pub own_delay: bool,
    /// The time between two potions of the same kind, in 100 ms.
    pub delay: u8,
}

impl Default for AutoPotionSettings {
    fn default() -> Self {
        let (words, delay) = UNSET;
        Self::from_words(words, delay)
    }
}

impl AutoPotionSettings {
    pub fn from_extras(extras: &PlayerExtras) -> Self {
        let mut words = [extras.auto_hp, extras.auto_mp, extras.auto_universal];
        let mut delay = extras.auto_potion_delay;
        if delay == 0 {
            (words, delay) = UNSET;
        }
        let [hp_slot, _] = words[0].to_le_bytes();
        if hp_slot == 0 {
            words[0] = UNSET.0[0];
        }
        Self::from_words(words, delay)
    }

    fn from_words(words: [u16; 3], delay: u8) -> Self {
        Self {
            potions: words.map(AutoPotion::from_word),
            own_delay: delay & 0x80 != 0,
            delay: (delay & 0x7F).clamp(OWN_DELAY.0, OWN_DELAY.1),
        }
    }

    pub fn save(self) -> ClientSettingsSave {
        let [hp, mp, universal] = self.potions.map(AutoPotion::word);
        ClientSettingsSave::AutoPotion {
            hp,
            mp,
            universal,
            delay: (u8::from(self.own_delay) << 7) | self.delay,
        }
    }

    /// How long after a potion the next of the same kind is due.
    pub fn interval(&self) -> Duration {
        let tenths = if self.own_delay { self.delay } else { DELAY };
        Duration::from_millis(100 * u64::from(tenths))
    }
}

/// What the open window shows. It becomes the [`AutoPotionSettings`] when the
/// player confirms it, and is gone when the window closes otherwise.
#[derive(Resource, Default)]
pub struct AutoPotionDraft(pub AutoPotionSettings);

/// Open/closed state of the auto-potion window.
///
/// Opened by the `KeyAutoPotion` shortcut ([`toggle_autopotion_window`]), by
/// vanilla's own opener — the under-bar MENU popup's "Auto Potion (T)" row
/// (`underbar/menu_popup.rs`) — and by the offline preview scene. The shortcut is
/// a second entry point to the same state, not a replacement for the menu row.
#[derive(Resource, Default)]
pub struct AutoPotionState {
    pub open: bool,
}

/// Toggle with the `KeyAutoPotion` shortcut (unless the chat input is capturing
/// keys). The key is the player's, from the options window's Key Map tab.
pub fn toggle_autopotion_window(
    keys: Res<ButtonInput<KeyCode>>,
    chat: Res<ChatState>,
    options: Res<GameOptions>,
    mut state: ResMut<AutoPotionState>,
) {
    let Some(key) = options.key_for(KEY_AUTO_POTION) else {
        return;
    };
    if keys.just_pressed(key) && !chat.input_open {
        state.open = !state.open;
    }
}

/// Takes the settings out of a fresh record (0x3013).
pub fn seed_autopotion_from_character_info(
    fresh: Query<&CharacterInfo, (With<Player>, Added<CharacterInfo>)>,
    mut settings: ResMut<AutoPotionSettings>,
) {
    for extras in fresh.iter().filter_map(|info| info.extras.as_ref()) {
        *settings = AutoPotionSettings::from_extras(extras);
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::plugins::settings::keymap::action;

    fn left(hp: u16, mp: u16, universal: u16, delay: u8) -> AutoPotionSettings {
        AutoPotionSettings::from_extras(&PlayerExtras {
            auto_hp: hp,
            auto_mp: mp,
            auto_universal: universal,
            auto_potion_delay: delay,
            ..default()
        })
    }

    fn potion(on: bool, percent: u8, slot: u8) -> AutoPotion {
        AutoPotion { on, percent, slot }
    }

    /// The one captured frame of the original client: the HP on, at half from the
    /// first slot. The others were never set, and it took no slot for the last.
    #[test]
    fn the_settings_are_the_words_of_the_original() {
        let settings = left(0xB211, 0x014A, 0x004A, 5);
        let others = [potion(false, 1, 39), potion(false, 0, 39)];
        assert_eq!(
            settings.potions,
            [potion(true, 50, 0), others[0], others[1]]
        );
        assert_eq!(settings.interval(), Duration::from_millis(500));
        let sent = ClientSettingsSave::AutoPotion {
            hp: 0xB211,
            mp: 0x014A,
            universal: 0x004A,
            delay: 5,
        };
        assert_eq!(settings.save(), sent);
    }

    /// Page and slot count from 1, and the tenth slot is a ten.
    #[test]
    fn every_slot_has_its_byte() {
        for (slot, place) in [(0, 0x11), (9, 0x1A), (10, 0x21), (39, 0x4A)] {
            let from_there = potion(true, 50, slot);
            assert_eq!(from_there.word(), 0xB200 | place);
            assert_eq!(AutoPotion::from_word(0xB200 | place), from_there);
        }
        for none in [0x00, 0x51] {
            assert_eq!(AutoPotion::from_word(none).slot, 39);
        }
    }

    /// No delay means no settings, and no slot for the HP no setting for the HP.
    #[test]
    fn what_was_never_set_stands_as_in_the_original() {
        let unset = left(0, 0, 0, 0);
        let (hp, mp) = (potion(false, 50, 0), potion(false, 50, 1));
        assert_eq!(unset.potions, [hp, mp, potion(false, 0, 2)]);
        assert_eq!(unset.interval(), Duration::from_secs(1));
        assert_eq!(left(0x9E00, 0xB212, 0x8013, 5).potions[0], hp);
    }

    #[test]
    fn the_lists_go_round() {
        let mut last = potion(true, 50, 39);
        last.turn_page();
        assert_eq!(last.slot, 9);
        last.turn_slot();
        assert_eq!(last.slot, 0);
    }

    /// The window was built, registered and unreachable: `open` was set only by
    /// its own close button and the preview scene. With 3024 bound the shortcut
    /// now flips it — and, like its two siblings, it must stay quiet while the
    /// chat input is capturing keys, or typing "t" in chat would open windows.
    #[test]
    fn the_shortcut_toggles_the_window_but_not_while_chat_is_capturing() {
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ChatState>()
            .init_resource::<GameOptions>()
            .init_resource::<AutoPotionState>()
            .add_systems(Update, toggle_autopotion_window);

        // #662 landed the documented defaults, so 3024 now resolves to `T`
        // out of the box (`keymap.rs:177-181`, textuisystem L2271). This test
        // binds it explicitly anyway, so it asserts *this* window's behaviour
        // rather than the contents of a table it does not own.
        assert!(app
            .world_mut()
            .resource_mut::<GameOptions>()
            .bind_key(KEY_AUTO_POTION, KeyCode::KeyT));

        // `reset`, not `clear`: `clear()` drops only the just_pressed/just_released
        // sets, and `press()` records a just_pressed **only when the key was not
        // already in `pressed`** (`bevy_input::ButtonInput::press`), so a held key
        // makes a clear+press pair register nothing at all and the toggle never
        // fires. `reset` removes the held state too, which is what "a fresh
        // keypress" means here. There is no `InputPlugin` in this app to clear the
        // sets for us, so the fixture has to do it.
        let press = |app: &mut App| {
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .reset(KeyCode::KeyT);
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .press(KeyCode::KeyT);
            app.update();
        };

        press(&mut app);
        assert!(app.world().resource::<AutoPotionState>().open);
        press(&mut app);
        assert!(!app.world().resource::<AutoPotionState>().open);

        app.world_mut().resource_mut::<ChatState>().input_open = true;
        press(&mut app);
        assert!(!app.world().resource::<AutoPotionState>().open);
    }

    /// The window resolves its shortcut through the shared 32-action registry,
    /// not through a key constant of its own — which is what lets the keymap
    /// defaults land without touching this module.
    ///
    /// **This deliberately no longer pins `default_key`.** It used to assert
    /// `key_for(3024) == None`, described in its own comment as "a checkpoint,
    /// not a prohibition" against a drive-by default slipping in under a HUD
    /// ticket. #662 is now landing exactly that default — `T`, sourced from
    /// `textuisystem.txt:2271` — which is the flip that comment invited. So the
    /// checkpoint has served its purpose and is retired rather than fought:
    /// re-asserting `None` would break #662's merge, and asserting
    /// `Some(KeyCode::KeyT)` would both duplicate #662's own test and couple
    /// this window to the contents of a table it does not own. What remains
    /// this module's business is that it points at the right row.
    #[test]
    fn the_shortcut_resolves_through_the_shared_action_registry() {
        assert_eq!(KEY_AUTO_POTION, 3024);
        let registered = action(KEY_AUTO_POTION).expect("3024 is a registry action");
        assert_eq!(registered.name, "KeyAutoPotion");
    }
}
