//! The sound tracks of the animations: when each is due, and what it sounds like.
//!
//! Idea: the original binds SFX to *animation keytimes*, not to gameplay
//! events — a mob's death thud is "347 ms into the die clip of the default
//! group", a footstep is "N ms into the run clip" (615 `.bsr` files, 45,086
//! tracks). The .bsr loader keeps those tracks per (group, animation type) in
//! [`AnimationSounds`].
//!
//! Rather than scheduling timers when an animation starts (what the particle
//! side does, [`sync_animation_effects`](crate::plugins::effects::spawn)),
//! this samples the [`AnimationPlayer`]'s own seek time each frame and fires
//! a track when the clip's playhead crosses its keytime. That is what makes
//! a **looping** clip work: run/walk animations repeat, so their footsteps
//! have to fire once per lap, and a one-shot timer at clip start would play
//! them exactly once.
//!
//! A track holds a name, and the rows of `effectsound.txt` say what it sounds
//! like for who makes the sound [F OpenVSRO, e404152d5]: the blow of a player
//! goes by what he holds, that of a monster by its kind and its attack, and a
//! cry by the kind of who cries. Where the sheet has no row it is silent.

use std::collections::{HashMap, HashSet};

use bevy::animation::graph::AnimationNodeIndex;
use bevy::animation::{ActiveAnimation, AnimationPlayer};
use bevy::ecs::change_detection::Tick;
use bevy::ecs::entity::{EntityHashMap, EntityHashSet};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use rand::Rng;

use super::{Footfall, Hearing, SoundDistanceFactor, WorldSound};
use crate::assets::ifo::tile::TileType;
use crate::assets::textdata::effectsound::SoundAddress;
use crate::commands::{AnimationLibrary, AnimationSounds, ANIM_EVENT_STEP};
use crate::plugins::animation_culling::PausedAnimationGraph;
use crate::plugins::audio_events::pick_variant;
use crate::plugins::combat::hit_sounds::{Fighter, PLAYER};
use crate::plugins::combat::DamagePopup;
use crate::plugins::dynamic_resource_loader::HeldWeapon;
use crate::plugins::hud::head::{Head, ModelHeight};
use crate::plugins::nav::ground::Ground;
use crate::plugins::net::entities::CharacterRef;
use crate::plugins::player::OneShotAttack;
use crate::plugins::skills::cast::SkillSwingStarted;
use crate::plugins::textdata::Tables;

/// Up to this distance from the ear a row is asked for, and counts its rests
/// [F OpenVSRO, e404152d5].
const ASKED_DISTANCE: f32 = 600.0;

/// Who is taller than this is a giant [F OpenVSRO, e404152d5].
const GIANT: f32 = 200.0;

/// Playhead bookkeeping for [`AnimationSounds`]: which clip was playing last
/// frame and how far into it we already fired tracks.
#[derive(Component, Default)]
pub struct AnimationSoundCursor {
    node: Option<AnimationNodeIndex>,
    last_ms: u32,
    /// Whether feet come down in that clip.
    walks: bool,
}

/// Whether a track at `key_time_ms` becomes due this frame.
///
/// `previous_ms` is the playhead position the last frame fired up to, and
/// `now_ms` the current one. A clip that just started (or changed) has no
/// previous position and fires everything up to the current playhead, which
/// is the 0 ms tracks in practice. A wrapped playhead (`now < previous`)
/// means the clip looped, so the tail of the lap and the head of the new one
/// are both due.
fn sound_track_is_due(previous_ms: Option<u32>, now_ms: u32, key_time_ms: u32) -> bool {
    match previous_ms {
        None => key_time_ms <= now_ms,
        Some(previous_ms) if now_ms >= previous_ms => {
            key_time_ms > previous_ms && key_time_ms <= now_ms
        }
        Some(previous_ms) => key_time_ms > previous_ms || key_time_ms <= now_ms,
    }
}

/// The active animation's playhead in milliseconds.
fn seek_time_ms(active: &ActiveAnimation) -> u32 {
    (active.seek_time().max(0.0) * 1000.0) as u32
}

/// Fires the tracks and the steps of the playing animation whose keytime the
/// playhead crossed this frame.
#[allow(clippy::type_complexity)]
pub(super) fn sound_tracks(
    // `Without<PausedAnimationGraph>` is the same distance gate
    // `AnimationCullingPlugin` applies to the animation itself. That plugin
    // freezes a distant rig by removing its `AnimationGraphHandle`, but leaves
    // `AnimationPlayer` in place — so without this filter the loop below still
    // ran the `library.entries` scan, with an `is_playing_animation` lookup per
    // entry, for every animated prop out to the terrain *unload* boundary, and
    // found nothing every time. A culled rig is not animating, so it has no
    // keytimes to cross.
    mut bodies: Query<
        (
            Entity,
            &AnimationPlayer,
            &AnimationLibrary,
            &AnimationSounds,
            &mut AnimationSoundCursor,
            &InheritedVisibility,
        ),
        Without<PausedAnimationGraph>,
    >,
    hearing: Hearing,
    mut names: Names,
    mut sounds: MessageWriter<WorldSound>,
    mut footfalls: MessageWriter<Footfall>,
) {
    names.listen();
    for (body, player, library, tracks, mut cursor, seen) in &mut bodies {
        let clip = library.showing(player);
        let clip = clip.and_then(|clip| Some((clip, player.animation(clip.node)?)));
        let Some((clip, active)) = clip else {
            cursor.node = None;
            continue;
        };
        let now_ms = seek_time_ms(active);
        let previous_ms = (cursor.node == Some(clip.node)).then_some(cursor.last_ms);
        cursor.node = Some(clip.node);
        cursor.last_ms = now_ms;
        let due = |key_time_ms| sound_track_is_due(previous_ms, now_ms, key_time_ms);

        let walks = clip.events_of_type(ANIM_EVENT_STEP).next().is_some();
        let stops = std::mem::replace(&mut cursor.walks, walks) && !walks;
        if !seen.get() {
            continue;
        }
        let feet: Vec<_> = if stops {
            vec![false, true]
        } else {
            let steps = clip.events_of_type(ANIM_EVENT_STEP);
            let steps = steps.filter(|step| due(step.key_time));
            steps.map(|step| step.p2 != 0).collect()
        };
        if !feet.is_empty() {
            // Only a player sets down both feet where he stops [F OpenVSRO, e404152d5].
            let who = names.maker(body);
            if let Some(who) = who.filter(|who| walks || names.is_player(*who)) {
                footfalls.write_batch(feet.into_iter().map(|is_right| Footfall {
                    who,
                    body,
                    is_right,
                }));
            }
        }

        let tracks = tracks.0.get(&(clip.group.clone(), clip.anim_type));
        let mut crossed = tracks
            .into_iter()
            .flatten()
            .filter(|track| due(track.key_time_ms))
            .peekable();
        // how far away it is is looked up only for a track that is due
        if crossed.peek().is_none() {
            continue;
        }
        let distance = hearing.of(body).map(|(distance, _)| distance);
        if distance.is_some_and(|distance| distance <= ASKED_DISTANCE) {
            sounds.write_batch(crossed.filter_map(|track| names.sound(body, &track.name)));
        }
    }
}

/// The taller a giant, the farther away its animations are heard. Its skills and its blows
/// are not [F OpenVSRO, e404152d5].
pub(super) fn giants_carry_farther(
    bodies: Query<Entity, Added<AnimationSounds>>,
    parents: Query<&ChildOf>,
    heads: Query<Head, With<ModelHeight>>,
    mut commands: Commands,
) {
    for body in &bodies {
        let mut above = parents.iter_ancestors(body);
        let height = above.find_map(|above| Some(heads.get(above).ok()?.reach()));
        if let Some(height) = height.filter(|height| *height > GIANT) {
            let factor = SoundDistanceFactor(40.0 / height);
            commands.entity(body).try_insert(factor);
        }
    }
}

/// A skill that somebody shows.
struct Casting {
    body: Entity,
    /// When its clip began: the next one is another.
    clip: Tick,
    /// The name that the sheets have for it.
    skill: String,
}

/// What the names of the tracks lead to.
#[derive(SystemParam)]
pub(super) struct Names<'w, 's> {
    tables: Res<'w, Tables>,
    parents: Query<'w, 's, &'static ChildOf>,
    characters: Query<'w, 's, (), With<CharacterRef>>,
    fighters: Query<'w, 's, (Fighter, Option<&'static HeldWeapon>)>,
    ground: Ground<'w, 's>,
    clips: Query<'w, 's, Ref<'static, OneShotAttack>>,
    casts: MessageReader<'w, 's, SkillSwingStarted>,
    hits: MessageReader<'w, 's, DamagePopup>,
    casting: Local<'s, EntityHashMap<Casting>>,
    /// Whose last hit was a critical one.
    hard_hit: Local<'s, EntityHashSet>,
    /// How many times a row is yet to stay silent, whoever asks for it.
    rests: Local<'s, HashMap<(SoundAddress, String), u16>>,
    missing: Local<'s, HashSet<SoundAddress>>,
}

impl Names<'_, '_> {
    /// Notes who casts what, and who was hit hard.
    fn listen(&mut self) {
        // A power has no clip of its own.
        for cast in self.casts.read().filter(|cast| cast.duration_secs > 0.0) {
            if let Ok(clip) = self.clips.get(cast.wrapper) {
                let casting = Casting {
                    body: cast.wrapper,
                    clip: clip.last_changed(),
                    skill: cast.codename.clone(),
                };
                self.casting.insert(cast.owner, casting);
            }
        }
        self.casting.retain(|_, casting| {
            let clip = self.clips.get(casting.body);
            clip.is_ok_and(|clip| clip.last_changed() == casting.clip)
        });
        for hit in self.hits.read() {
            if hit.critical {
                self.hard_hit.insert(hit.anchor);
            } else {
                self.hard_hit.remove(&hit.anchor);
            }
        }
        self.hard_hit.retain(|who| self.fighters.contains(*who));
    }

    /// Who makes the sounds of `body`. What a monster rides sounds like the monster, and the
    /// characters of the lobby are silent [F OpenVSRO, e404152d5].
    fn maker(&self, body: Entity) -> Option<Entity> {
        let mut above = self.parents.iter_ancestors(body);
        above.find(|above| self.characters.contains(*above))
    }

    fn is_player(&self, who: Entity) -> bool {
        let fighter = self.fighters.get(who);
        fighter.is_ok_and(|(fighter, _)| fighter.is_player())
    }

    /// Where the rows of a track of `who` are, `None` for one that never sounds.
    fn address(&self, who: Entity, name: &str) -> Option<SoundAddress> {
        let (fighter, weapon) = self.fighters.get(who).ok()?;
        let player = fighter.is_player();
        let weapon = weapon.map_or("PUNCH", |weapon| weapon.0);
        let hard = self.hard_hit.contains(&who);
        let hit = if hard { "CRITYCAL" } else { "NORMAL" };
        let class = fighter.effects(&self.tables)?.sound_class.as_str();
        let of = |object| SoundAddress::new(object, name);
        let of_skill = |object| match self.casting.get(&who) {
            Some(casting) => of(object).with_skill(&casting.skill),
            None => of(object),
        };
        let kind = name.trim_end_matches(|last: char| last.is_ascii_digit());
        Some(match kind {
            // Without a number they are silent.
            "SND_WALK" | "SND_RUN" | "SND_SWING_S" if kind == name => return None,
            "SND_WALK" | "SND_RUN" if player => {
                let ground = self.ground.under(who).unwrap_or(TileType::Dirt);
                of(PLAYER).with_events([Some("FIELD"), Some(ground.name()), None])
            }
            "SND_SWING" if player && fighter.is_berserk() => {
                let blow = SoundAddress::new(PLAYER, "SND_SWING3");
                blow.with_events([Some("HWAN"), Some(weapon), None])
            }
            "SND_SWING" if player => of(PLAYER).with_events([Some(weapon), None, None]),
            "SND_SWING_S" if player => of_skill(PLAYER),
            "VOC_SHOUT" if player => of(class),
            "SND_SWING" | "SND_SWING_S" | "VOC_SHOUT" => of_skill(class),
            "SND_BLOCKING" if player => of(PLAYER).with_events([None, Some(hit), None]),
            "VOC_MOAN" => of(class).with_events([Some(hit), None, None]),
            "SND_PICKUP" => of("ITEM"),
            "SND_WALK" | "SND_RUN" | "SND_STAND" | "SND_DEATH" | "VOC_DEATH" => of(class),
            _ => return None,
        })
    }

    /// The sound of a track of `body`, if it has one now.
    fn sound(&mut self, body: Entity, name: &str) -> Option<WorldSound> {
        let address = self.address(self.maker(body)?, name)?;
        let table = &self.tables.effect_sounds;
        let rows = table.sounds(&address);
        let Some(row) = pick_variant(rows, rand::rng().random::<f32>()) else {
            if table.is_loaded() && self.missing.insert(address.clone()) {
                warn!("effectsound.txt has no sound for {address:?}");
            }
            return None;
        };
        if row.rests > 0 {
            let left = self.rests.entry((address, row.path.clone())).or_default();
            if *left > 0 {
                *left -= 1;
                return None;
            }
            *left = row.rests;
        }
        Some(WorldSound {
            emitter: body,
            path: row.path.clone(),
            volume: row.gain(),
            varied: ["SND_WALK", "SND_RUN"]
                .iter()
                .any(|step| name.starts_with(step)),
        })
    }
}

#[cfg(test)]
mod tests {
    use bevy::animation::graph::AnimationNodeIndex;
    use packets::agent::prelude::BODY_STATE_BERSERK;

    use super::*;
    use crate::assets::bsr::resource::SoundModEntry;
    use crate::assets::ifo::IFOAsset;
    use crate::assets::nvm::NvmAsset;
    use crate::assets::textdata::characterdata::CharacterData;
    use crate::assets::textdata::effectsound::EffectSoundTable;
    use crate::assets::textdata::skilleffect::parse_skilleffect;
    use crate::commands::{AnimEvent, AnimationLibraryEntry};
    use crate::plugins::combat::hit_sounds::tests::{hit, line};
    use crate::plugins::nav::ground::tests::spawn_ground;
    use crate::plugins::nav::NavLocation;
    use crate::plugins::net::entities::{BodyState, RemoteEntity};
    use crate::plugins::player::ClipPriority;
    use crate::plugins::textdata::{ClientCharacterData, ClientEffectSounds, ClientSkillEffects};

    /// A clip that just started fires its 0 ms tracks and nothing later.
    #[test]
    fn sound_track_fires_on_animation_start() {
        assert!(sound_track_is_due(None, 0, 0));
        assert!(!sound_track_is_due(None, 0, 347));
        // a clip entered mid-way (blend/seek) does not replay its whole past
        // twice: everything up to the playhead fires exactly once
        assert!(sound_track_is_due(None, 400, 347));
        assert!(!sound_track_is_due(Some(400), 500, 347));
    }

    /// The tombstone's death thud (347 ms) fires exactly once per lap of a
    /// looping clip — the reason this is a playhead crossing and not a timer
    /// started at clip start.
    #[test]
    fn sound_track_is_due_once_per_loop() {
        assert!(!sound_track_is_due(Some(100), 300, 347));
        assert!(sound_track_is_due(Some(300), 400, 347));
        assert!(!sound_track_is_due(Some(400), 900, 347));
        // playhead wrapped (1000 ms clip): the new lap crosses 347 again
        assert!(sound_track_is_due(Some(900), 400, 347));
        // ... and a track before the wrap point is not fired twice
        assert!(!sound_track_is_due(Some(900), 100, 347));
        assert!(sound_track_is_due(Some(900), 100, 950));
    }

    const TIGER: u32 = 1947;
    const WOMAN: u32 = 1920;

    /// An app in which the sheet has a sound for each of `rows`: its key, how often it rests and
    /// its file.
    fn app(rows: &[(&str, u16, &str)]) -> App {
        let rows = rows.iter().map(|(key, rests, file)| {
            let key = key.replace(' ', "\t");
            format!("\t{key}\t{rests}\t\t{file}\t50\t\t")
        });
        let sounds = EffectSoundTable::parse(&rows.collect::<Vec<_>>().join("\n")).unwrap();
        let kinds = [(TIGER, "TIGER", "CAT"), (WOMAN, "WOMAN_WARRIOR", "WOMAN")];
        let row = |(id, name, _)| line(105, &[(1, &format!("{id}")), (2, name)]);
        let class = |(_, name, class)| line(16, &[(0, name), (1, class)]);
        let characters = kinds.map(row).join("\n");
        let classes = kinds.map(class).join("\n");
        let effects = format!("#section\tcharacterInfo\n{classes}");
        let mut app = App::new();
        app.insert_resource(Tables {
            character_data: ClientCharacterData::from_table(
                CharacterData::parse_shard(&characters).unwrap(),
            ),
            skill_effects: ClientSkillEffects::from_table(parse_skilleffect(&effects).unwrap()),
            effect_sounds: ClientEffectSounds::from_table(sounds),
            ..default()
        })
        .add_message::<SkillSwingStarted>()
        .add_message::<DamagePopup>()
        .add_message::<WorldSound>()
        .add_message::<Footfall>()
        .init_resource::<Assets<NvmAsset>>()
        .init_resource::<Assets<IFOAsset>>()
        .add_systems(Update, sound_tracks);
        app
    }

    fn clip(node: AnimationNodeIndex, events: Vec<AnimEvent>) -> AnimationLibraryEntry {
        AnimationLibraryEntry {
            group: String::new(),
            anim_type: 0,
            label: String::new(),
            node,
            events,
        }
    }

    /// The files that are heard as `who` begins a clip with these tracks.
    fn heard(app: &mut App, who: Entity, names: &[&str]) -> Vec<String> {
        let node = AnimationNodeIndex::new(1);
        let mut player = AnimationPlayer::default();
        player.play(node);
        let track = |name: &&str| SoundModEntry {
            name: name.to_string(),
            key_time_ms: 0,
            group: String::new(),
            anim_type: 0,
        };
        let tracks = names.iter().map(track).collect();
        let world = app.world_mut();
        let body = world.spawn((
            player,
            AnimationLibrary {
                entries: vec![clip(node, Vec::new())],
            },
            AnimationSounds([((String::new(), 0), tracks)].into()),
            AnimationSoundCursor::default(),
            GlobalTransform::default(),
            InheritedVisibility::VISIBLE,
            ChildOf(who),
        ));
        let body = body.id();
        app.update();
        let world = app.world_mut();
        world.despawn(body);
        let mut sounds = world.resource_mut::<Messages<WorldSound>>();
        let name = |path: String| path.trim_start_matches("prim/snd/").to_owned();
        sounds.drain().map(|sound| name(sound.path)).collect()
    }

    /// `who` casts `skill` for as long as the clip of what this returns goes on.
    fn casts(app: &mut App, who: Entity, skill: &str) -> Entity {
        let world = app.world_mut();
        let clip = OneShotAttack(ClipPriority::Cast);
        let wrapper = world.spawn((clip, ChildOf(who))).id();
        world.write_message(SkillSwingStarted {
            owner: who,
            wrapper,
            skill_id: None,
            codename: skill.into(),
            anim_type: None,
            charge_secs: 0.0,
            hit_times: Vec::new(),
            duration_secs: 1.0,
            waits: false,
            target: None,
            flying_speed: None,
            instance: None,
            flight_secs: 0.0,
        });
        wrapper
    }

    #[test]
    fn the_blow_of_a_player_sounds_like_what_he_holds() {
        let mut app = app(&[
            ("PLAYER SND_SWING1 - SWORD - -", 0, "sword.wav"),
            ("PLAYER SND_SWING1 - PUNCH - -", 0, "fist.wav"),
            ("PLAYER SND_SWING3 - HWAN SWORD -", 0, "berserk.wav"),
            ("PLAYER SND_SWING_S1 SMASH - - -", 0, "smash.wav"),
            ("PLAYER SND_RUN1 - FIELD DIRT -", 0, "step.wav"),
            ("WOMAN VOC_SHOUT1 - - - -", 0, "shout.wav"),
        ]);
        let player = app.world_mut().spawn(CharacterRef(WOMAN)).id();
        assert_eq!(heard(&mut app, player, &["SND_SWING1"]), ["fist.wav"]);
        app.world_mut()
            .entity_mut(player)
            .insert(HeldWeapon("SWORD"));
        assert_eq!(heard(&mut app, player, &["SND_SWING1"]), ["sword.wav"]);

        let clip = casts(&mut app, player, "SMASH");
        let tracks = ["SND_RUN1", "VOC_SHOUT1", "SND_SWING_S1", "SND_RUN"];
        let sounds = ["step.wav", "shout.wav", "smash.wav"];
        assert_eq!(heard(&mut app, player, &tracks), sounds);
        // The skill is over: another clip has the body.
        app.world_mut().despawn(clip);
        assert_eq!(heard(&mut app, player, &tracks), sounds[..2]);

        let berserk = BodyState(BODY_STATE_BERSERK);
        app.world_mut().entity_mut(player).insert(berserk);
        assert_eq!(heard(&mut app, player, &["SND_SWING1"]), ["berserk.wav"]);

        let in_the_lobby = app.world_mut().spawn_empty().id();
        assert!(heard(&mut app, in_the_lobby, &tracks).is_empty());
    }

    #[test]
    fn a_monster_sounds_like_its_kind_and_its_attack() {
        let mut app = app(&[
            ("CAT SND_SWING1 BITE - - -", 0, "bite.wav"),
            ("CAT VOC_SHOUT1 BITE - - -", 0, "roar.wav"),
            ("CAT VOC_MOAN - NORMAL - -", 0, "moan.wav"),
            ("CAT VOC_MOAN - CRITYCAL - -", 0, "howl.wav"),
            ("CAT SND_RUN1 - - - -", 0, "paws.wav"),
        ]);
        let tiger = (RemoteEntity::Monster, CharacterRef(TIGER));
        let tiger = app.world_mut().spawn(tiger).id();
        let tracks = ["SND_SWING1", "VOC_SHOUT1", "VOC_MOAN", "SND_RUN1"];
        assert_eq!(heard(&mut app, tiger, &tracks), ["moan.wav", "paws.wav"]);

        casts(&mut app, tiger, "BITE");
        let critical = DamagePopup {
            critical: true,
            ..hit(tiger, 0, tiger)
        };
        app.world_mut().write_message(critical);
        // Its mount moves with it, and is no character of its own.
        let mount = app.world_mut().spawn(ChildOf(tiger)).id();
        let sounds = ["bite.wav", "roar.wav", "howl.wav", "paws.wav"];
        assert_eq!(heard(&mut app, mount, &tracks), sounds);
    }

    #[test]
    fn a_step_sounds_like_the_ground() {
        let mut app = app(&[
            ("PLAYER SND_RUN1 - FIELD DIRT -", 0, "dirt.wav"),
            ("PLAYER SND_RUN1 - FIELD SNOW -", 0, "snow.wav"),
        ]);
        spawn_ground(&mut app, TileType::Snow);
        let place = GlobalTransform::from_xyz(-500.0, 0.0, 500.0);
        let who = (CharacterRef(WOMAN), place, NavLocation::Terrain);
        let who = app.world_mut().spawn(who).id();
        assert_eq!(heard(&mut app, who, &["SND_RUN1"]), ["snow.wav"]);
        // as on a bridge
        let mut walker = app.world_mut().entity_mut(who);
        walker.insert(NavLocation::Unresolved);
        assert_eq!(heard(&mut app, who, &["SND_RUN1"]), ["dirt.wav"]);
    }

    #[test]
    fn a_player_sets_down_both_feet_where_he_stops() {
        let mut app = app(&[]);
        let mut feet = |kind: RemoteEntity| {
            let clips = [1, 2].map(AnimationNodeIndex::new);
            let step = AnimEvent {
                typ: ANIM_EVENT_STEP,
                p2: 1,
                ..default()
            };
            let entries = vec![clip(clips[0], vec![step]), clip(clips[1], Vec::new())];
            let world = app.world_mut();
            let who = world.spawn((kind, CharacterRef(WOMAN))).id();
            let body = world.spawn((
                AnimationPlayer::default(),
                AnimationLibrary { entries },
                AnimationSounds(HashMap::new()),
                AnimationSoundCursor::default(),
                InheritedVisibility::VISIBLE,
                ChildOf(who),
            ));
            let body = body.id();
            clips.map(|clip| {
                let world = app.world_mut();
                let mut player = world.get_mut::<AnimationPlayer>(body).unwrap();
                player.stop_all().play(clip);
                app.update();
                let mut feet = app.world_mut().resource_mut::<Messages<Footfall>>();
                feet.drain().map(|foot| foot.is_right).collect::<Vec<_>>()
            })
        };
        assert_eq!(feet(RemoteEntity::Player), [vec![true], vec![false, true]]);
        assert_eq!(feet(RemoteEntity::Monster), [vec![true], vec![]]);
    }

    #[test]
    fn the_steps_of_a_giant_carry_farther() {
        let mut app = App::new();
        app.add_systems(Update, giants_carry_farther);
        let mut factor = |scale: f32| {
            let place = GlobalTransform::from_scale(Vec3::splat(scale));
            let who = app.world_mut().spawn((ModelHeight(200.0), place)).id();
            let body = (AnimationSounds(HashMap::new()), ChildOf(who));
            let body = app.world_mut().spawn(body).id();
            app.update();
            let factor = app.world().get::<SoundDistanceFactor>(body);
            factor.map(|factor| factor.0)
        };
        assert_eq!(factor(1.0), None);
        assert_eq!(factor(2.0), Some(0.1));
    }

    #[test]
    fn a_row_rests_after_it_has_sounded_for_everybody() {
        let mut app = app(&[("CAT SND_STAND - - - -", 2, "purr.wav")]);
        let tiger = (RemoteEntity::Monster, CharacterRef(TIGER));
        let tigers = [(); 2].map(|()| app.world_mut().spawn(tiger).id());
        let times = tigers.into_iter().cycle().take(7);
        let heard = times.map(|tiger| heard(&mut app, tiger, &["SND_STAND"]).len());
        assert_eq!(heard.collect::<Vec<_>>(), [1, 0, 0, 1, 0, 0, 1]);
    }
}
