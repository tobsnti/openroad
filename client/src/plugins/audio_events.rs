//! Event sounds: the `effectsound.txt` **handle** path.
//!
//! The idea: the original client never names a `.wav` at a UI/game event. It
//! names a *handle* (`snd_window_open`, `snd_error`, `snd_levup`, `snd_repair`,
//! `snd_equip`, ...) and `effectsound.txt` turns each into a file *and* a
//! per-row volume. So the call site here builds a [`SoundAddress`] and this
//! module answers it; which `.wav` plays and how loud is data, exchangeable
//! without a code change.
//!
//! Three consequences that are deliberate, not oversights:
//!
//! * **A handle with no row plays nothing.** 12 of the 66 literals
//!   (`SND_WARP`, `SND_THROW`, `SND_DROP`, …) have zero rows in the shipped
//!   table: the original can raise them and the data stays silent. Silence is
//!   the original's answer, so [`play`] returns without a warning rather than
//!   substituting anything.
//! * **The row's `volume` column scales the FX channel, it does not replace
//!   it.** Otherwise `Elixir_Use` (50) would be as loud as `Elixir_Suc` (100).
//! * **Several rows at one address are picked at random.** That is our
//!   decision, not something the data states — how the original chooses among
//!   the 2 `SND_BUTTON_CLICK` or the 3 `SND_REPAIR` rows is not derivable from
//!   the data.
//!   Rationale for random over `first()`: the table ships `uibutton_a.wav`
//!   *and* `uibutton_b.wav`, `itRepair_a/b/c.wav` — shipping three files that
//!   differ only by suffix and then always playing `_a` would make two of them
//!   dead data, which is the less likely reading of the authoring intent.
//!   ADR-0009: a deviation with a written rationale is legitimate; the defect
//!   would be leaving it unmarked.
//!
//! [`spawn_sound`] is the one place where a sound of the client starts (the
//! ratchet `audio_player` counts what is left): the other sources (a model's
//! sound palette, the zone table, the weather) find their file themselves and
//! hand it over with its [`Channel`].

use std::collections::BTreeSet;

use bevy::audio::{GlobalVolume, PlaybackMode, SpatialScale, Volume};
use bevy::prelude::*;
use rand::Rng;
use sro_ui::fade::FadeOut;
use sro_ui::focus::is_shown;

use crate::assets::textdata::effectsound::{EffectSound, SoundAddress};
use crate::assets::textdata::itemdata::ItemDataRow;
use crate::plugins::background_sound::HeardInBackground;
use crate::plugins::config::ClientConfig;
use crate::plugins::cues::{play_cues, Cue};
use crate::plugins::dropped::JustDropped;
use crate::plugins::hud::chat::blocked::Unheard;
use crate::plugins::hud::inventory::wear::DurabilityChanged;
use crate::plugins::hud::message_box::MessageBoxRoot;
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::underbar::cast::unpack_type_id;
use crate::plugins::hud::window_order::WindowToggled;
use crate::plugins::net::entities::{DropRarity, Loot, NetworkEntities};
use crate::plugins::net::inventory::{BAG_FIRST_SLOT, LOW_DURABILITY};
use crate::plugins::player::Player;
use crate::plugins::settings::options::{AudioOptions, GameOptions};
use crate::plugins::textdata::{ClientEffectSounds, Tables};

use packets::agent::chat::ChatUpdate;
use packets::agent::prelude::{EntityEquip, EntityLevelUp, ItemUseResponse};
use packets::agent::quest::{QuestNotice, QUEST_FINISHED};

/// The four sounds `scenes/intro_v2/assets.rs` still loads by fixed path, and
/// the table address each of them is a copy of.
///
/// Those four `#[asset(path = "data://prim/snd/ui/…")]` fields are the
/// pre-table fallback: `AssetCollection` needs a string literal at compile
/// time, so they cannot be fed from `effectsound.txt` in place. They are a
/// *second* truth about the same four rows — and a fallback that silently
/// drifts from the data is exactly the failure this module exists to prevent,
/// so the drift is pinned by [`test::intro_fallback_paths_match_the_table`]
/// instead of being trusted. The fallback also cannot carry the rows' volume
/// column (80); that is accepted for the handful of frames before the table
/// loads, not for normal playback.
///
/// The third entry's `error.wav` is **lowercase against the table on purpose**.
/// `UI / SND_ERROR` names `ui\Error.wav`, capital E — while the file the
/// archive ships is `Prim/snd/ui/error.wav`, capital P and lowercase e (both
/// spellings occur in `Media.pk2`/`Data.pk2`). The data has no single
/// spelling, so these literals are written in the one form both normalizations
/// agree on: [`EffectSound::path`] is lowercased at parse time and `bevy_pk2`
/// indexes case-insensitively (`sro_formats/src/pk2/archive.rs:64`). Comparing
/// against the raw column instead would make this list fail for a difference
/// that cannot reach a lookup — see
/// [`test::the_error_row_is_capitalised_in_the_data_and_lowercased_by_the_parser`].
///
/// Removing the fields outright is the right end state; it touches seven other
/// files (`login_form.rs`, `server_select.rs`, `captcha.rs`,
/// `character_create.rs`, `character_select.rs`, `net.rs`, `region_select.rs`).
///
/// The original raises `snd_window_open`, `snd_button_click` and `snd_error`
/// from its pregame screens, and `snd_window_close` from the warning of the
/// character selection [F original client, 1.188]. *Our* shard window plays that
/// one on close too (`server_select.rs`), a deviation owned by that file.
pub const INTRO_FALLBACK_SOUNDS: [(&str, &str, &str); 4] = [
    ("UI", "SND_BUTTON_CLICK", "prim/snd/ui/uibutton_a.wav"),
    ("UI", "SND_WINDOW_OPEN", "prim/snd/ui/uiwinopen.wav"),
    ("UI", "SND_WINDOW_CLOSE", "prim/snd/ui/uiwinclose.wav"),
    ("UI", "SND_ERROR", "prim/snd/ui/error.wav"),
];

/// `UI / SND_WINDOW_OPEN` -> `ui\uiwinopen.wav`, volume 80. From the table the
/// client actually loads (`textdata.rs:805` ->
/// `server_dep/silkroad/textdata/effectsound.txt:54`), whose description column
/// reads "윈도우 오픈" — window open. One row, so no variant pick.
/// The archive's second copy, `resinfo/effectsound.txt:49`, agrees on file and
/// volume.
const WINDOW_OPEN: (&str, &str) = ("UI", "SND_WINDOW_OPEN");
/// `UI / SND_WINDOW_CLOSE` -> `ui\uiwinclose.wav`, volume 80
/// (`…/textdata/effectsound.txt:55`, "윈도우 클로즈"). The handle literal has
/// **30** xrefs in the original, every one an `IFxxx` window class
/// (`docs/re/ui/ui-motion-and-sound.md` §1.4) — which is why no window plays it
/// itself ([`play_window_sounds`]).
const WINDOW_CLOSE: (&str, &str) = ("UI", "SND_WINDOW_CLOSE");
/// `UI / SND_LEVUP` -> `ui\itlevelup.wav` (80).
const LEVUP: (&str, &str) = ("UI", "SND_LEVUP");
/// `UI / SND_REPAIR` -> `ui\itRepair_a|b|c.wav` (80).
const REPAIR: (&str, &str) = ("UI", "SND_REPAIR");
/// `UI / SND_REVIVE` -> `ui\itRevive.wav` (80): the repair of a broken item.
const REVIVE: (&str, &str) = ("UI", "SND_REVIVE");
/// `UI / SND_EQBREAK` -> `ui\Itemdanger.wav` (80).
const BROKEN: (&str, &str) = ("UI", "SND_EQBREAK");
/// `UI / SND_EQDANGER` -> `ui\itembreak.wav` (80). The table has the two files
/// crosswise.
const NEARLY_BROKEN: (&str, &str) = ("UI", "SND_EQDANGER");
/// `UI / SND_QUEST_END` -> `ui\ItQuest.wav` (80).
const QUEST_END: (&str, &str) = ("UI", "SND_QUEST_END");
/// `UI / SND_QUEST` -> `ui\QuestOpen.wav` (80): a whisper without our own cue
/// (`audio.own_cues`). The original has no sound for one [F OpenVSRO, e404152d5]
/// and the table no handle. This is the one it plays when a mark at the edge of
/// the screen asks the player to look.
const WHISPER: (&str, &str) = ("UI", "SND_QUEST");
/// `UI / SND_POTION` -> `ui\itpotiondrink.wav` (80).
const POTION: (&str, &str) = ("UI", "SND_POTION");
/// `UI / SND_WARNING` -> `ui\Biff.wav` (80), described as a warning beep
/// (`…/textdata/effectsound.txt:69`; `resinfo/effectsound.txt:64` agrees). That
/// the game pane's "Warning Sound" row (`UIIT_STT_CAUTION_SOUND`) means this
/// handle rests on the two names alone [U].
const WARNING: (&str, &str) = ("UI", "SND_WARNING");
/// `ITEM / SND_EQUIP` -> one row per equipment class (38 rows, `event1` is
/// the class).
const EQUIP: (&str, &str) = ("ITEM", "SND_EQUIP");
/// An item falls to the ground.
const DROP: (&str, &str) = ("ITEM", "SND_DROPITEM");

/// `SND_LEVUP` is keyed by **race** in `event1`, not by the bare handle:
/// the shipped table has three rows, `CHINESS` / `UROPIAN` / `ARABIAN`, all
/// three `ui\itlevelup.wav` volume 80 (`effectsound_levup_rows_agree`). We do not
/// have the local character's race as a resource, so the address is resolved
/// against the three keys in table order and the first hit wins. That is
/// sound **only while the three rows agree**, which is exactly what the test
/// pins; if a data set ever differs, the test fails and forces a real race
/// lookup rather than silently playing the Chinese row to a European.
const LEVUP_RACES: [&str; 3] = ["CHINESS", "UROPIAN", "ARABIAN"];

pub struct AudioEventsPlugin;

impl Plugin for AudioEventsPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<Cue>()
            .add_systems(
                Update,
                (
                    play_cues,
                    // Every hook below reads a `Messages<T>` that only exists once
                    // the plugin owning it is in the app. The headless netcheck
                    // harness builds `MinimalPlugins + NetworkCorePlugin` and has
                    // neither the HUD nor combat, and Bevy panics the schedule on
                    // a missing system parameter instead of skipping the system,
                    // so each one is gated on its own message store.
                    play_window_sounds.run_if(resource_exists::<Messages<WindowToggled>>),
                    // The boxes are the HUD's, as the windows are.
                    play_box_sounds.run_if(resource_exists::<Messages<WindowToggled>>),
                    play_whisper_sound.run_if(resource_exists::<Messages<ChatUpdate>>),
                    play_level_up_sound.run_if(resource_exists::<Messages<EntityLevelUp>>),
                    play_durability_sounds.run_if(resource_exists::<Messages<DurabilityChanged>>),
                    play_quest_end_sound.run_if(resource_exists::<Messages<QuestNotice>>),
                    play_potion_sound.run_if(resource_exists::<Messages<ItemUseResponse>>),
                    play_equip_sound.run_if(resource_exists::<Messages<EntityEquip>>),
                    play_drop_sound.run_if(resource_exists::<Tables>),
                    // The warning reads the HUD's vitals instead, gated the same way.
                    play_caution_sound.run_if(resource_exists::<PlayerVitals>),
                ),
            )
            .add_systems(
                PreUpdate,
                follow_sound_pane.run_if(
                    crate::plugins::settings::live::options_changed
                        .or_else(resource_changed::<GlobalVolume>)
                        // a bed of the ambience that fades
                        .or_else(any_match_filter::<Changed<Looping>>),
                ),
            );
    }
}

/// Anything that can answer a [`SoundAddress`] with the rows the table holds.
///
/// Exists so this module's helpers can be exercised against a parsed
/// [`EffectSoundTable`](crate::assets::textdata::effectsound::EffectSoundTable)
/// in a test without standing up the Bevy resource that wraps it in the app.
pub trait SoundLookup {
    fn rows(&self, address: &SoundAddress) -> &[EffectSound];
}

impl SoundLookup for ClientEffectSounds {
    fn rows(&self, address: &SoundAddress) -> &[EffectSound] {
        self.sounds(address)
    }
}

impl SoundLookup for crate::assets::textdata::effectsound::EffectSoundTable {
    fn rows(&self, address: &SoundAddress) -> &[EffectSound] {
        self.sounds(address)
    }
}

/// Pick one of the rows registered at an address, given a roll in `0.0..1.0`.
///
/// Split out from [`play`] so the choice is testable without an audio device
/// and without a rng. See the module doc for why this is random at all.
pub fn pick_variant(rows: &[EffectSound], roll: f32) -> Option<&EffectSound> {
    if rows.is_empty() {
        return None;
    }
    let index = ((roll.clamp(0.0, 1.0) * rows.len() as f32) as usize).min(rows.len() - 1);
    rows.get(index)
}

/// Where a sound plays in the sound pane (ids 1001..=1006), and how it ends.
/// Each variant is one rule `AudioOptions` already holds: a one-shot on a
/// muted row does not start at all, a loop on a muted row starts paused, so
/// turning the row back on resumes it (#647).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    /// A one-shot on the effects row: the UI, skills, blows, the weather.
    Effect,
    /// A one-shot on the environment row: a zone's ranged ambient.
    Ambient,
    /// A loop on the environment row: a zone's ambience bed.
    AmbientBed,
    /// A loop on the music row.
    Music,
}

/// One sound for [`spawn_sound`].
pub struct Sound {
    pub source: Handle<AudioSource>,
    pub channel: Channel,
    /// A share of the channel's level, never a replacement for it: a table
    /// row's volume column, a distance's rolloff. 1.0 is the file's own level.
    pub gain: f32,
    /// Heard from where its entity stands, at this scale from world units to
    /// the ear's; `None` plays at the ear.
    pub spatial: Option<SpatialScale>,
    /// 1.0 is the file's own. The pitch goes with it.
    pub speed: f32,
}

impl Sound {
    /// `source` on `channel` at the file's own level, at the ear.
    pub fn new(source: Handle<AudioSource>, channel: Channel) -> Self {
        Self {
            source,
            channel,
            gain: 1.0,
            spatial: None,
            speed: 1.0,
        }
    }
}

/// The settings `channel` gives a sound at `gain` now, or `None` for a
/// one-shot on a muted row, which is not worth a sink.
pub fn playback(audio: &AudioOptions, channel: Channel, gain: f32) -> Option<PlaybackSettings> {
    let row = match channel {
        Channel::Effect => audio.fx_playback()?,
        Channel::Ambient => audio.env_oneshot()?,
        Channel::AmbientBed => audio.env_playback_settings(),
        Channel::Music => audio.bgm_playback_settings(),
    };
    Some(PlaybackSettings {
        volume: row.volume * Volume::Linear(gain),
        ..row
    })
}

/// A loop that [`spawn_sound`] started; [`follow_sound_pane`] keeps it at the
/// sound pane's level.
#[derive(Component)]
pub(crate) struct Looping {
    pub(crate) channel: Channel,
    pub(crate) gain: f32,
}

/// The one place where a sound of the client starts (KONZEPT/06 §6.6.1). Where
/// the file comes from stays with each source (`effectsound.txt`, a model's
/// sound palette, the zone table), but channel and gain are applied here and
/// nowhere else. Returns the sound's entity for the caller's own components,
/// or `None` when nothing started.
pub fn spawn_sound<'a>(
    commands: &'a mut Commands,
    audio: &AudioOptions,
    sound: Sound,
) -> Option<EntityCommands<'a>> {
    let settings = PlaybackSettings {
        spatial: sound.spatial.is_some(),
        spatial_scale: sound.spatial,
        speed: sound.speed,
        ..playback(audio, sound.channel, sound.gain)?
    };
    // Every reason not to play returns silently on purpose, so without this
    // line "nothing played" and "the wrong thing played" look identical in a
    // live run: `RUST_LOG=client::plugins::audio_events=debug`.
    debug!(
        "audio: {:?} on {:?} at {:.3}",
        sound.source.path(),
        sound.channel,
        settings.volume.to_linear()
    );
    let looped = matches!(settings.mode, PlaybackMode::Loop);
    let mut entity = commands.spawn((AudioPlayer::new(sound.source), settings));
    if looped {
        entity.insert(Looping {
            channel: sound.channel,
            gain: sound.gain,
        });
    }
    Some(entity)
}

/// Carries the live sliders and checkboxes onto every playing loop (#647,
/// #772), by the same rule that started it, and the share the focus leaves
/// (`background_sound`).
pub(crate) fn follow_sound_pane(
    options: Res<GameOptions>,
    volume: Res<GlobalVolume>,
    mut loops: Query<(&mut AudioSink, &Looping)>,
) {
    for (mut sink, looping) in &mut loops {
        let Some(now) = playback(&options.audio, looping.channel, looping.gain) else {
            continue;
        };
        sink.set_volume(now.volume * volume.volume);
        if now.paused {
            sink.pause();
        } else {
            sink.play();
        }
    }
}

/// Play the sound the data registers at `address`, or nothing at all.
///
/// Nothing happens for three different reasons that all mean the same thing
/// at this call site: FX is muted, the table has not loaded yet, or the handle
/// has no row (the 12 mute handles). None of them is an error.
pub fn play(
    commands: &mut Commands,
    asset_server: &AssetServer,
    sounds: &impl SoundLookup,
    audio: &AudioOptions,
    address: &SoundAddress,
) {
    start(commands, asset_server, sounds, audio, address);
}

/// [`play`], with the entity of the sound for the caller's own components.
fn start<'a>(
    commands: &'a mut Commands,
    asset_server: &AssetServer,
    sounds: &impl SoundLookup,
    audio: &AudioOptions,
    address: &SoundAddress,
) -> Option<EntityCommands<'a>> {
    let rows = sounds.rows(address);
    let row = pick_variant(rows, rand::rng().random::<f32>())?;
    let source = asset_server.load(row.asset_path());
    let sound = Sound {
        gain: row.gain(),
        ..Sound::new(source, Channel::Effect)
    };
    spawn_sound(commands, audio, sound)
}

/// The `(object, handle)` pair as an address.
fn address((object, handle): (&str, &str)) -> SoundAddress {
    SoundAddress::new(object, handle)
}

/// The sounds of the windows. Several at once are one sound: the original opens the
/// bag beside a shop without one of its own `[F OpenVSRO, e404152d5]`, and leaving
/// the world closes every window there is.
///
/// The pregame screens and the Esc/options windows do not use the shell of
/// [`crate::plugins::hud::game_window`] and keep whatever they do now.
fn play_window_sounds(
    mut toggled: MessageReader<WindowToggled>,
    options: Res<GameOptions>,
    tables: Option<Res<Tables>>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for toggled in toggled.read() {
        let Some(tables) = &tables else {
            continue;
        };
        let sound = match toggled {
            WindowToggled::Opened => WINDOW_OPEN,
            WindowToggled::Closed => WINDOW_CLOSE,
        };
        play(
            &mut commands,
            &asset_server,
            &tables.effect_sounds,
            &options.audio,
            &address(sound),
        );
    }
}

/// The boxes that are shown. One that fades out has gone already.
type Boxes<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Node, &'static Visibility),
    (With<MessageBoxRoot>, Without<FadeOut>),
>;

fn shown_boxes(boxes: &Boxes) -> Vec<Entity> {
    let shown = boxes.iter().filter(|(_, node, seen)| is_shown(node, seen));
    shown.map(|(entity, ..)| entity).collect()
}

/// What a change of the shown boxes sounds with. Several at once are one sound, and an
/// opening wins, as with the windows.
fn box_sound(was: &[Entity], now: &[Entity]) -> Option<(&'static str, &'static str)> {
    if now.iter().any(|shown| !was.contains(shown)) {
        Some(WINDOW_OPEN)
    } else if was.iter().any(|shown| !now.contains(shown)) {
        Some(WINDOW_CLOSE)
    } else {
        None
    }
}

/// The sounds of the message boxes: the window's open sound when a box is shown, its close
/// sound when it is hidden, fades out or is taken down. The original's boxes sound like this
/// on their own, apart from the order of the windows. A box built hidden, while it measures
/// its words, sounds when it is shown. A question from another player is a call
/// (`audio.call_sounds`).
#[allow(clippy::too_many_arguments)]
fn play_box_sounds(
    boxes: Boxes,
    mut was: Local<Vec<Entity>>,
    asked: Option<Res<PendingPetition>>,
    config: Res<ClientConfig>,
    options: Res<GameOptions>,
    tables: Option<Res<Tables>>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let now = shown_boxes(&boxes);
    let sound = box_sound(&was, &now);
    *was = now;
    let (Some(tables), Some(sound)) = (tables, sound) else {
        return;
    };
    let started = start(
        &mut commands,
        &asset_server,
        &tables.effect_sounds,
        &options.audio,
        &address(sound),
    );
    let question = asked.as_ref().and_then(|asked| asked.0.as_ref());
    let is_a_call = sound == WINDOW_OPEN && question.is_some_and(Question::is_a_call);
    if let Some(mut started) = started.filter(|_| is_a_call && config.audio.call_sounds) {
        started.insert(HeardInBackground);
    }
}

/// [`Cue::Whisper`] or [`WHISPER`] when somebody whispers whose lines are shown, unless
/// `audio.call_sounds` is off. Several at once are one sound.
fn play_whisper_sound(
    mut reader: MessageReader<ChatUpdate>,
    unheard: Unheard,
    config: Res<ClientConfig>,
    options: Res<GameOptions>,
    tables: Option<Res<Tables>>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let whispers = reader
        .read()
        .filter(|line| matches!(line, ChatUpdate::Pm { .. }) && !unheard.says(line))
        .count();
    if whispers == 0 || !config.audio.call_sounds {
        return;
    }
    let started = if config.audio.own_cues {
        let cue = Cue::Whisper.sound(&asset_server);
        spawn_sound(&mut commands, &options.audio, cue)
    } else if let Some(tables) = &tables {
        start(
            &mut commands,
            &asset_server,
            &tables.effect_sounds,
            &options.audio,
            &address(WHISPER),
        )
    } else {
        None
    };
    if let Some(mut started) = started {
        started.insert(HeardInBackground);
    }
}

/// The address `SND_LEVUP` actually answers to (see [`LEVUP_RACES`]).
fn levup_address(sounds: &impl SoundLookup) -> Option<SoundAddress> {
    LEVUP_RACES
        .iter()
        .map(|race| address(LEVUP).with_events([Some(race), None, None]))
        .find(|addr| !sounds.rows(addr).is_empty())
}

/// `SND_LEVUP` on 0x3054, but only
/// for the local character: the packet reports *any* entity's level-up and a
/// party member gaining a level is not the player's own fanfare.
fn play_level_up_sound(
    mut reader: MessageReader<EntityLevelUp>,
    net: Res<NetworkEntities>,
    players: Query<(), With<Player>>,
    options: Res<GameOptions>,
    tables: Option<Res<Tables>>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let sounds = tables.as_deref().map(|t| &t.effect_sounds);
    let Some(sounds) = sounds else {
        reader.clear();
        return;
    };
    for msg in reader.read() {
        let is_local = net.get(msg.unique_id).is_some_and(|e| players.contains(e));
        if !is_local {
            continue;
        }
        let Some(addr) = levup_address(sounds) else {
            continue;
        };
        play(&mut commands, &asset_server, sounds, &options.audio, &addr);
    }
}

/// How the durability of one item sounds when the server tells it (0x3052)
/// [F OpenVSRO, e404152d5]. What lies in the bag sounds only when it is repaired.
fn durability_sound(change: DurabilityChanged) -> Option<(&'static str, &'static str)> {
    let DurabilityChanged { slot, before, now } = change;
    let worn = slot < BAG_FIRST_SLOT;
    match now {
        _ if now > before && before == 0 => Some(REVIVE),
        _ if now > before => Some(REPAIR),
        0 if worn => Some(BROKEN),
        LOW_DURABILITY if worn => Some(NEARLY_BROKEN),
        _ => None,
    }
}

/// Several items repaired at once are one sound.
fn play_durability_sounds(
    mut changes: MessageReader<DurabilityChanged>,
    options: Res<GameOptions>,
    tables: Option<Res<Tables>>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let mut heard: Vec<_> = changes
        .read()
        .copied()
        .filter_map(durability_sound)
        .collect();
    heard.sort_unstable();
    heard.dedup();
    let Some(tables) = tables else {
        return;
    };
    for sound in heard {
        play(
            &mut commands,
            &asset_server,
            &tables.effect_sounds,
            &options.audio,
            &address(sound),
        );
    }
}

/// `SND_QUEST_END` on the notice of a finished quest [F OpenVSRO, e404152d5].
fn play_quest_end_sound(
    mut reader: MessageReader<QuestNotice>,
    options: Res<GameOptions>,
    tables: Option<Res<Tables>>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let finished = reader.read().any(|notice| notice.text == QUEST_FINISHED);
    let Some(tables) = tables.filter(|_| finished) else {
        return;
    };
    play(
        &mut commands,
        &asset_server,
        &tables.effect_sounds,
        &options.audio,
        &address(QUEST_END),
    );
}

/// Whether the player has taken a potion or a cure. They sound alike [F OpenVSRO, e404152d5].
fn drunk(used: &ItemUseResponse) -> bool {
    match used {
        ItemUseResponse::Success { type_id, .. } => {
            matches!(unpack_type_id(*type_id), (3, 3, 1 | 2, _))
        }
        ItemUseResponse::Error { .. } => false,
    }
}

/// `SND_POTION` for what the player itself drinks.
fn play_potion_sound(
    mut reader: MessageReader<ItemUseResponse>,
    options: Res<GameOptions>,
    tables: Option<Res<Tables>>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let drunk = reader.read().any(drunk);
    let Some(tables) = tables.filter(|_| drunk) else {
        return;
    };
    play(
        &mut commands,
        &asset_server,
        &tables.effect_sounds,
        &options.audio,
        &address(POTION),
    );
}

/// Whether a gauge has just fallen to the warning: one beep per drop, HP and MP
/// each on its own. Whether the original repeats it while the value stays low
/// is [U].
fn fell(was: [bool; 2], now: [bool; 2]) -> bool {
    (now[0] && !was[0]) || (now[1] && !was[1])
}

/// `SND_WARNING` when HP or MP falls to the warning the overlays show
/// ([`PlayerVitals::low`]), unless `hud.low_vitals_caution_sound` is off.
fn play_caution_sound(
    vitals: Res<PlayerVitals>,
    config: Res<ClientConfig>,
    options: Res<GameOptions>,
    tables: Option<Res<Tables>>,
    asset_server: Res<AssetServer>,
    mut was_low: Local<[bool; 2]>,
    mut commands: Commands,
) {
    let low = vitals.low(config.hud.low_vitals_caution_percent);
    let beep = fell(*was_low, low) && config.hud.low_vitals_caution_sound;
    *was_low = low;
    let Some(tables) = tables.filter(|_| beep) else {
        return;
    };
    play(
        &mut commands,
        &asset_server,
        &tables.effect_sounds,
        &options.audio,
        &address(WARNING),
    );
}

/// `event1` of the `ITEM / SND_EQUIP` row of a worn item: the class of a weapon, or for the suit of
/// a job the piece of clothes that the table has it ring as: the trader's the shoes, the thief's
/// the robe, the hunter's the gauntlet [V PK2, effectsound.txt].
fn equip_kind(row: &ItemDataRow) -> Option<&'static str> {
    match row.suit() {
        Some(1) => Some("TRADER"),
        Some(2) => Some("THIEF"),
        Some(3) => Some("HUNTER"),
        _ => row.weapon_sound(),
    }
}

/// `SND_EQUIP` on 0x3038, local
/// character only — the packet is broadcast for every entity in sight.
fn play_equip_sound(
    mut reader: MessageReader<EntityEquip>,
    net: Res<NetworkEntities>,
    players: Query<(), With<Player>>,
    options: Res<GameOptions>,
    tables: Option<Res<Tables>>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let items = tables.as_deref().map(|t| &t.item_data);
    let sounds = tables.as_deref().map(|t| &t.effect_sounds);
    let (Some(sounds), Some(items)) = (sounds, items) else {
        reader.clear();
        return;
    };
    for msg in reader.read() {
        let is_local = net.get(msg.unique_id).is_some_and(|e| players.contains(e));
        if !is_local {
            continue;
        }
        let Some(event1) = items.get(&(msg.ref_id as i32)).and_then(equip_kind) else {
            continue;
        };
        play(
            &mut commands,
            &asset_server,
            sounds,
            &options.audio,
            &address(EQUIP).with_events([Some(event1), None, None]),
        );
    }
}

/// `event1` of the `ITEM / SND_DROPITEM` row of what falls to the ground: gold, an elixir or a
/// stone of the alchemist, or a rare find [F OpenVSRO, e404152d5]. The rest has no row.
fn drop_kind(row: &ItemDataRow, rarity: DropRarity) -> Option<&'static str> {
    match row.type_ids() {
        _ if row.is_gold() => Some("GOLD"),
        Some((3, 3, 10, 1 | 4) | (3, 3, 11, 1 | 2)) => Some("ELIXIR"),
        _ => matches!(rarity.0, 2 | 6).then_some("RARE"),
    }
}

/// `SND_DROPITEM` for what falls in sight, as loud from afar as from near. Several of a kind
/// that fall at once are one sound: they would only be louder.
fn play_drop_sound(
    dropped: Query<(&Loot, &DropRarity), Added<JustDropped>>,
    options: Res<GameOptions>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let kinds: BTreeSet<_> = dropped
        .iter()
        .filter_map(|(loot, rarity)| {
            let row = tables.item_data.get(&(loot.ref_id as i32))?;
            drop_kind(row, *rarity)
        })
        .collect();
    for kind in kinds {
        play(
            &mut commands,
            &asset_server,
            &tables.effect_sounds,
            &options.audio,
            &address(DROP).with_events([Some(kind), None, None]),
        );
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::assets::textdata::effectsound::EffectSoundTable;
    use bevy::ecs::system::RunSystemOnce;

    /// Rows copied verbatim from
    /// `Media.pk2:server_dep/silkroad/textdata/effectsound.txt`:
    /// the click pair, the three window/error singles, the three race-keyed
    /// level-up rows, the three repair variants, one equip row, and
    /// `SND_WARP` is *absent* on purpose — it is one of the 12 handles the
    /// shipped table answers with nothing.
    const ROWS: &str = concat!(
        "\tUI\tSND_BUTTON_CLICK\t-\t-\t-\t-\t0\tui\\\tuibutton_a.wav\t80\tclick#1\t\r\n",
        "\tUI\tSND_BUTTON_CLICK\t-\t-\t-\t-\t0\tui\\\tuibutton_b.wav\t80\tclick#2\t\r\n",
        "\tUI\tSND_WINDOW_OPEN\t-\t-\t-\t-\t0\tui\\\tuiwinopen.wav\t80\topen\t\r\n",
        "\tUI\tSND_WINDOW_CLOSE\t-\t-\t-\t-\t0\tui\\\tuiwinclose.wav\t80\tclose\t\r\n",
        "\tUI\tSND_ERROR\t-\t-\t-\t-\t0\tui\\\tError.wav\t80\terror\t\r\n",
        "\tUI\tSND_LEVUP\t-\tCHINESS\t-\t-\t0\tui\\\titlevelup.wav\t80\tlevup\t\r\n",
        "\tUI\tSND_LEVUP\t-\tUROPIAN\t-\t-\t0\tui\\\titlevelup.wav\t80\tlevup\t\r\n",
        "\tUI\tSND_LEVUP\t-\tARABIAN\t-\t-\t0\tui\\\titlevelup.wav\t80\tlevup\t\r\n",
        "\tUI\tSND_REPAIR\t-\t-\t-\t-\t0\tui\\\titRepair_a.wav\t80\trepair\t\r\n",
        "\tUI\tSND_REPAIR\t-\t-\t-\t-\t0\tui\\\titRepair_b.wav\t80\trepair\t\r\n",
        "\tUI\tSND_REPAIR\t-\t-\t-\t-\t0\tui\\\titRepair_c.wav\t80\trepair\t\r\n",
        "\tUI\tSND_ELIXIR_USE\t-\t-\t-\t-\t0\tui\\\tElixir_Use.wav\t50\telixir\t\r\n",
        "\tITEM\tSND_EQUIP\t-\tTSWORD\t-\t-\t0\tui\\\titPolearm.wav\t80\tequip\t\r\n",
        "\tITEM\tSND_EQUIP\t-\tTRADER\t-\t-\t0\tui\\\titShoes.wav\t80\tsuit\t\r\n",
        "\tITEM\tSND_EQUIP\t-\tTHIEF\t-\t-\t0\tui\\\titRobe.wav\t80\tsuit\t\r\n",
        "\tITEM\tSND_EQUIP\t-\tHUNTER\t-\t-\t0\tui\\\titGauntlet.wav\t80\tsuit\t\r\n",
    );

    fn table() -> EffectSoundTable {
        EffectSoundTable::parse(ROWS).unwrap()
    }

    fn fx_at(volume: u32) -> AudioOptions {
        AudioOptions {
            fx_volume: volume,
            ..AudioOptions::default()
        }
    }

    #[test]
    fn row_volume_scales_the_channel_and_never_replaces_it() {
        let t = table();
        let elixir = t
            .first(&SoundAddress::new("UI", "SND_ELIXIR_USE"))
            .expect("UI/SND_ELIXIR_USE");
        // row 50 inside a half-volume FX channel = 0.25, not 0.5
        let folded = playback(&fx_at(50), Channel::Effect, elixir.gain()).expect("FX is on");
        assert!((folded.volume.to_linear() - 0.25).abs() < 1e-6);
        // and the rest of the channel's settings survive the fold
        assert!(matches!(folded.mode, bevy::audio::PlaybackMode::Despawn));
    }

    #[test]
    fn a_row_without_a_volume_column_plays_at_channel_level() {
        let row = EffectSound {
            path: String::from("prim/snd/ui/x.wav"),
            volume: None,
            rests: 0,
        };
        let folded = playback(&fx_at(75), Channel::Effect, row.gain()).expect("FX is on");
        assert!((folded.volume.to_linear() - 0.75).abs() < 1e-6);
    }

    /// KONZEPT/06 §6.6.1, "Kanal stumm": a one-shot on a muted row does not
    /// start, a loop on it starts paused and is followed, so unmuting resumes
    /// it (#647).
    #[test]
    fn a_muted_row_starts_no_one_shot_and_a_paused_loop() {
        let muted = AudioOptions {
            fx_enabled: false,
            env_enabled: false,
            bgm_enabled: false,
            ..AudioOptions::default()
        };
        let channels = [
            Channel::Effect,
            Channel::Ambient,
            Channel::AmbientBed,
            Channel::Music,
        ];
        let mut world = World::new();
        world
            .run_system_once(move |mut commands: Commands| {
                for channel in channels {
                    let sound = Sound::new(Handle::default(), channel);
                    spawn_sound(&mut commands, &muted, sound);
                }
            })
            .expect("the system runs");
        let mut loops = world.query::<(&PlaybackSettings, &Looping)>();
        let paused: Vec<bool> = loops.iter(&world).map(|(p, _)| p.paused).collect();
        assert_eq!(paused, [true, true]);
        let mut started = world.query::<&AudioPlayer>();
        assert_eq!(started.iter(&world).count(), 2);
    }

    /// The two window handles have to be spelled exactly as the table spells
    /// them: `play` answers an unknown handle with silence, which is
    /// indistinguishable from a handle the data really leaves empty. Both are
    /// single-row in the shipped table — no variant pick is involved — and they
    /// must not resolve to the *same* file, which is the copy-paste this pins.
    #[test]
    fn the_two_window_handles_resolve_to_their_own_single_row() {
        let t = table();
        let open = t.sounds(&address(WINDOW_OPEN));
        let close = t.sounds(&address(WINDOW_CLOSE));
        assert_eq!(open.len(), 1);
        assert_eq!(close.len(), 1);
        assert_eq!(open[0].volume, Some(80));
        assert_eq!(close[0].volume, Some(80));
        assert_ne!(open[0].asset_path(), close[0].asset_path());
    }

    /// The point of the whole module: a handle the table does not answer is
    /// silent, and that is the *original's* answer, not a failure. Positive
    /// control on the same read path: `SND_WINDOW_OPEN`, looked up exactly the
    /// same way, does resolve.
    #[test]
    fn handle_without_a_row_is_silent() {
        let t = table();
        assert!(pick_variant(t.sounds(&SoundAddress::new("UI", "SND_WARP")), 0.0).is_none());
        assert!(pick_variant(t.sounds(&SoundAddress::new("UI", "SND_WINDOW_OPEN")), 0.0).is_some());
    }

    #[test]
    fn a_potion_is_heard_and_a_scroll_is_not() {
        let used = |type_id| ItemUseResponse::Success {
            slot: 13,
            remaining: 49,
            type_id,
        };
        assert!(drunk(&used(0x08EC)));
        assert!(!drunk(&used(0x09EC)));
        assert!(!drunk(&ItemUseResponse::Error { code: 0x185B }));
    }

    /// One beep per drop of each gauge, none while it stays low or recovers.
    #[test]
    fn the_warning_beeps_once_per_drop_of_each_gauge() {
        assert!(fell([false, false], [true, false]));
        assert!(!fell([true, false], [true, false]));
        assert!(fell([true, false], [true, true]));
        assert!(!fell([true, true], [false, true]));
    }

    /// The click still sounds — and both variants can, which `first()` would
    /// not allow (`uibutton_b.wav` would be unreachable).
    #[test]
    fn click_reaches_both_variants() {
        let t = table();
        let rows = t.sounds(&SoundAddress::new("UI", "SND_BUTTON_CLICK"));
        assert_eq!(rows.len(), 2);
        assert_eq!(
            pick_variant(rows, 0.0).map(|r| r.path.as_str()),
            Some("prim/snd/ui/uibutton_a.wav")
        );
        assert_eq!(
            pick_variant(rows, 0.99).map(|r| r.path.as_str()),
            Some("prim/snd/ui/uibutton_b.wav")
        );
        // a roll of exactly 1.0 must not index past the end
        assert!(pick_variant(rows, 1.0).is_some());
    }

    #[test]
    fn what_is_worn_down_or_repaired_is_heard() {
        let sound = |slot, before, now| durability_sound(DurabilityChanged { slot, before, now });
        let bag = BAG_FIRST_SLOT;
        assert_eq!(sound(6, 7, 6), Some(NEARLY_BROKEN));
        assert_eq!(sound(6, 6, 5), None);
        assert_eq!(sound(6, 1, 0), Some(BROKEN));
        assert_eq!(sound(6, 0, 42), Some(REVIVE));
        assert_eq!(sound(6, 5, 42), Some(REPAIR));
        assert_eq!(sound(bag, 5, 42), Some(REPAIR));
        assert_eq!(sound(bag, 1, 0), None);
    }

    #[test]
    fn repair_reaches_all_three_variants() {
        let t = table();
        let rows = t.sounds(&SoundAddress::new("UI", "SND_REPAIR"));
        let picked: Vec<&str> = [0.0, 0.5, 0.99]
            .iter()
            .filter_map(|roll| pick_variant(rows, *roll).map(|r| r.path.as_str()))
            .collect();
        assert_eq!(
            picked,
            [
                "prim/snd/ui/itrepair_a.wav",
                "prim/snd/ui/itrepair_b.wav",
                "prim/snd/ui/itrepair_c.wav"
            ]
        );
    }

    /// Guards [`LEVUP_RACES`]: resolving the level-up handle without knowing
    /// the character's race is only honest while the three race rows agree.
    #[test]
    fn effectsound_levup_rows_agree() {
        let t = table();
        let rows: Vec<&EffectSound> = LEVUP_RACES
            .iter()
            .map(|race| {
                t.first(&SoundAddress::new("UI", "SND_LEVUP").with_events([Some(race), None, None]))
                    .unwrap_or_else(|| panic!("UI/SND_LEVUP {race}"))
            })
            .collect();
        assert!(rows.windows(2).all(|w| w[0] == w[1]), "{rows:?}");
        let addr = levup_address(&t).expect("a level-up address resolves");
        assert_eq!(
            t.first(&addr).map(|r| r.path.as_str()),
            Some("prim/snd/ui/itlevelup.wav")
        );
    }

    /// The bare handle does **not** resolve — the address needs `event1`.
    #[test]
    fn levup_needs_the_race_key() {
        let t = table();
        assert!(t.first(&SoundAddress::new("UI", "SND_LEVUP")).is_none());
    }

    /// The intro scene's four fixed asset paths must stay the paths the table
    /// names for those handles; see [`INTRO_FALLBACK_SOUNDS`]. Positive
    /// control on the same read path: the addresses do resolve here, so a
    /// failure means the paths disagree, not that the lookup broke.
    #[test]
    fn intro_fallback_paths_match_the_table() {
        let t = table();
        for (object, handle, path) in INTRO_FALLBACK_SOUNDS {
            let rows = t.sounds(&SoundAddress::new(object, handle));
            assert!(!rows.is_empty(), "{object}/{handle} has no row");
            assert!(
                rows.iter().any(|r| r.path == path),
                "{object}/{handle} does not name {path}: {rows:?}"
            );
        }
    }

    /// Why the fallback list may be lowercase where the table is not.
    ///
    /// The `SND_ERROR` row in [`ROWS`] carries the shipped `Error.wav`
    /// verbatim, capital E — and the archive's own file is
    /// `Prim/snd/ui/error.wav`, capital P and lowercase e. The data has no one
    /// spelling, so the invariant the code relies on is not "the literal equals
    /// the column" but "the parser folds case". This pins that fold, so a
    /// parser that ever stopped lowercasing fails here instead of failing as a
    /// silent missing sound on the login screen.
    #[test]
    fn the_error_row_is_capitalised_in_the_data_and_lowercased_by_the_parser() {
        assert!(
            ROWS.contains("\tError.wav\t"),
            "the fixture keeps the data's case"
        );
        let t = table();
        let row = t
            .first(&SoundAddress::new("UI", "SND_ERROR"))
            .expect("UI/SND_ERROR");
        assert_eq!(row.path, "prim/snd/ui/error.wav");
        assert_eq!(row.volume, Some(80));
        // and that is exactly the literal the intro's AssetCollection pins
        assert!(INTRO_FALLBACK_SOUNDS
            .iter()
            .any(|(_, handle, path)| *handle == "SND_ERROR" && *path == row.path));
    }

    #[test]
    fn a_drop_rings_by_what_it_is() {
        let ring = |code: &str, type_ids: [u32; 4], rarity: u8| {
            let mut fields = vec![String::from("0"); 161];
            fields[2] = code.to_string();
            for (column, id) in (9..).zip(type_ids) {
                fields[column] = id.to_string();
            }
            let row = crate::assets::textdata::test_row::<ItemDataRow>(fields);
            drop_kind(&row, DropRarity(rarity))
        };
        assert_eq!(ring("ITEM_ETC_GOLD_01", [3, 3, 5, 0], 0), Some("GOLD"));
        assert_eq!(ring("ELIXIR", [3, 3, 10, 1], 0), Some("ELIXIR"));
        assert_eq!(ring("STONE", [3, 3, 11, 2], 0), Some("ELIXIR"));
        assert_eq!(ring("SWORD_RARE", [3, 1, 6, 2], 2), Some("RARE"));
        assert_eq!(ring("SWORD", [3, 1, 6, 2], 1), None);
    }

    /// The suit of a job rings as the piece of clothes that the table keys its job by, and a weapon
    /// as before. The thief's suit rings the robe.
    #[test]
    fn a_suit_rings_as_the_table_keys_its_job() {
        let row = |type_ids: [u32; 4]| {
            let mut fields = vec![String::from("0"); 161];
            for (column, id) in (9..).zip(type_ids) {
                fields[column] = id.to_string();
            }
            crate::assets::textdata::test_row::<ItemDataRow>(fields)
        };
        let suits = [[3, 1, 7, 1], [3, 1, 7, 2], [3, 1, 7, 3], [3, 1, 6, 8]];
        let kinds = suits.map(|type_ids| equip_kind(&row(type_ids)));
        assert_eq!(
            kinds,
            [
                Some("TRADER"),
                Some("THIEF"),
                Some("HUNTER"),
                Some("TSWORD")
            ]
        );

        let t = table();
        let file = |kind: Option<&'static str>| {
            let address = SoundAddress::new("ITEM", "SND_EQUIP").with_events([kind, None, None]);
            t.first(&address).map(|row| row.path.clone())
        };
        let files = kinds.map(file);
        let wanted = ["itshoes", "itrobe", "itgauntlet", "itpolearm"];
        let wanted = wanted.map(|name| Some(format!("prim/snd/ui/{name}.wav")));
        assert_eq!(files, wanted);
    }

    /// A box sounds when it is shown, also one that was built hidden, and when it is hidden,
    /// fades out or is taken down. Several at once are one sound, as with the windows.
    #[test]
    fn a_message_box_sounds_as_it_comes_and_goes() {
        fn shown(boxes: Boxes) -> Vec<Entity> {
            let mut shown = shown_boxes(&boxes);
            shown.sort();
            shown
        }
        let mut world = World::new();
        let measuring = world
            .spawn((MessageBoxRoot, Node::default(), Visibility::Hidden))
            .id();
        let asked = world
            .spawn((MessageBoxRoot, Node::default(), Visibility::Inherited))
            .id();
        world.spawn((Node::default(), Visibility::Inherited));
        assert_eq!(world.run_system_once(shown).unwrap(), [asked]);

        *world.get_mut::<Visibility>(measuring).unwrap() = Visibility::Inherited;
        let mut both = vec![measuring, asked];
        both.sort();
        assert_eq!(world.run_system_once(shown).unwrap(), both);

        world.entity_mut(asked).insert(FadeOut { secs: 0.1 });
        assert_eq!(world.run_system_once(shown).unwrap(), [measuring]);

        assert_eq!(box_sound(&[], &[asked]), Some(WINDOW_OPEN));
        assert_eq!(box_sound(&[asked], &[asked]), None);
        assert_eq!(box_sound(&[asked], &[]), Some(WINDOW_CLOSE));
        assert_eq!(box_sound(&both, &[measuring]), Some(WINDOW_CLOSE));
        // one box gives way to another
        assert_eq!(box_sound(&[asked], &[measuring]), Some(WINDOW_OPEN));
    }
}
