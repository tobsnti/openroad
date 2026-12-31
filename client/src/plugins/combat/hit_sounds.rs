//! What a hit sounds like, from the rows of `effectsound.txt` [F OpenVSRO, e404152d5].
//! Who strikes makes the sound: a player that of the skill, a monster that of its kind
//! and its attack. The power that lies on a weapon is heard before the skill. Two things
//! are heard at who is hit: a shield that blocks, and a wall it holds, which is heard
//! instead of the blow.
//!
//! Where a wall has no sound the blow is heard; the original is silent there.

use bevy::ecs::query::QueryData;
use bevy::prelude::*;
use rand::Rng;

use super::{Blow, DamagePopup};
use crate::assets::textdata::effectsound::SoundAddress;
use crate::assets::textdata::skilleffect::{CharacterEffects, SkillAniSet};
use crate::plugins::animation_sounds::WorldSound;
use crate::plugins::audio_events::pick_variant;
use crate::plugins::net::entities::{CharacterRef, RemoteEntity};
use crate::plugins::skills::berserk::Berserk;
use crate::plugins::skills::sounds::DelayedSound;
use crate::plugins::skills::status::ActiveBuffs;
use crate::plugins::textdata::Tables;

/// A blow is heard this long after it hits [F OpenVSRO, e404152d5].
const HEARD_AFTER_SECS: f32 = 0.1;

/// The object of the rows of all players.
pub(crate) const PLAYER: &str = "PLAYER";

#[derive(QueryData)]
pub(crate) struct Fighter {
    kind: Option<&'static RemoteEntity>,
    character: Option<&'static CharacterRef>,
    buffs: Option<&'static ActiveBuffs>,
    berserk: Berserk,
}

impl FighterItem<'_, '_> {
    /// The own character is no [`RemoteEntity`].
    pub(crate) fn is_player(&self) -> bool {
        self.kind.is_none_or(|kind| *kind == RemoteEntity::Player)
    }

    pub(crate) fn is_berserk(&self) -> bool {
        self.berserk.skill().is_some()
    }

    /// The skills that run at it, the berserk among them.
    pub(super) fn running(&self) -> impl Iterator<Item = &str> {
        let buffs = self.buffs.into_iter().flat_map(|buffs| &buffs.0);
        let skills = buffs.map(|buff| buff.codename.as_str());
        skills.chain(self.berserk.skill())
    }

    /// The strongest of its blow and the skills that run at it, of those that show
    /// something at who is hit.
    pub(super) fn strikes_with<'a>(&'a self, blow: &'a str, tables: &Tables) -> &'a str {
        self.strongest(blow, tables, |aniset| aniset.damage_efp.is_some())
    }

    /// The strongest of its blow and the skills that run at it, of those `with` what is
    /// asked for. The last of equals counts, and the blow is the last to begin.
    pub(super) fn strongest<'a>(
        &'a self,
        blow: &'a str,
        tables: &Tables,
        with: impl Fn(&SkillAniSet) -> bool,
    ) -> &'a str {
        let priority = |skill: &&str| {
            let aniset = &tables.skill_effects.get(skill)?.aniset;
            with(aniset).then_some(aniset.priority)
        };
        let running = self.running().chain([blow]);
        running.max_by_key(priority).unwrap_or(blow)
    }

    /// Its row of `characterInfo`.
    pub(crate) fn effects<'a>(&self, tables: &'a Tables) -> Option<&'a CharacterEffects> {
        let id = self.character.map(|character| character.0 as i32);
        let row = id.and_then(|id| tables.character_data.get(&id));
        tables.skill_effects.character(row)
    }
}

pub(super) fn sound_hits(
    mut popups: MessageReader<DamagePopup>,
    fighters: Query<Fighter>,
    tables: Res<Tables>,
    mut commands: Commands,
) {
    // A blow that hits many at once is heard once.
    let mut heard = Vec::new();
    for popup in popups.read() {
        for cue in cues(popup, &fighters, &tables) {
            if heard.contains(&cue) {
                continue;
            }
            let (emitter, delay, address) = &cue;
            let rows = tables.effect_sounds.sounds(address);
            if let Some(row) = pick_variant(rows, rand::rng().random::<f32>()) {
                let sound = WorldSound {
                    emitter: *emitter,
                    path: row.path.clone(),
                    volume: row.gain(),
                    varied: true,
                };
                commands.spawn(DelayedSound::new(*delay, sound));
            }
            heard.push(cue);
        }
    }
}

/// The sounds of a hit: who makes each, in how many seconds, and where its rows are.
fn cues(
    popup: &DamagePopup,
    fighters: &Query<Fighter>,
    tables: &Tables,
) -> Vec<(Entity, f32, SoundAddress)> {
    let Some(blow) = popup.blow else {
        return Vec::new();
    };
    let there_is = |address: &SoundAddress| !tables.effect_sounds.sounds(address).is_empty();
    let victim = fighters.get(popup.anchor).ok();
    let mut cues = Vec::new();
    if popup.blocked && victim.as_ref().is_some_and(FighterItem::is_player) {
        let normal = [None, Some("NORMAL"), None];
        let block = SoundAddress::new(PLAYER, "SND_BLOCKING").with_events(normal);
        cues.push((popup.anchor, popup.delay, block));
    }
    let delay = popup.delay + HEARD_AFTER_SECS;
    let of_wall = |skill| SoundAddress::new(PLAYER, "SND_DDMG").with_skill(skill);
    let wall = victim
        .as_ref()
        .and_then(|victim| victim.running().map(of_wall).find(there_is));
    if let Some(wall) = wall {
        cues.push((popup.anchor, delay, wall));
    } else if let Ok(attacker) = fighters.get(blow.attacker) {
        let of_blow = blow_addresses(blow, popup.critical, &attacker, tables);
        let of_blow = of_blow.into_iter().find(there_is);
        cues.extend(of_blow.map(|address| (blow.attacker, delay, address)));
    }
    cues
}

/// Where the sound of a blow can be. The first that has rows counts.
fn blow_addresses(
    blow: Blow,
    critical: bool,
    attacker: &FighterItem,
    tables: &Tables,
) -> Vec<SoundAddress> {
    let Some(own) = tables.skill_data.look(blow.skill) else {
        return Vec::new();
    };
    let skill = attacker.strikes_with(own, tables);
    let of_skill = |object: &str, handle: &str| SoundAddress::new(object, handle).with_skill(skill);

    if attacker.is_player() {
        let hit = SoundAddress::new(PLAYER, if critical { "SND_CRIDMG" } else { "SND_DMG" });
        return vec![match (attacker.is_berserk(), critical) {
            (true, _) => hit.with_events([Some("HWAN"), None, None]),
            (false, true) => hit,
            (false, false) => hit.with_skill(skill),
        }];
    }
    let class = attacker.effects(tables).map(|row| row.sound_class.as_str());
    let critical = critical.then_some("SND_CRIDMG");
    let handles = critical.into_iter().chain(["SND_DMG"]);
    let of_class = handles.filter_map(|handle| Some(of_skill(class?, handle)));
    // Robbers strike with the skills of players and have no rows of their own; the
    // original is silent there.
    of_class.chain([of_skill(PLAYER, "SND_DMG")]).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::prelude::BODY_STATE_BERSERK;

    use super::*;
    use crate::assets::textdata::characterdata::CharacterData;
    use crate::assets::textdata::effectsound::EffectSoundTable;
    use crate::assets::textdata::skilldata::SkillData;
    use crate::assets::textdata::skilleffect::parse_skilleffect;
    use crate::plugins::combat::HitcountSet;
    use crate::plugins::net::entities::BodyState;
    use crate::plugins::skills::status::BuffInstance;
    use crate::plugins::textdata::{
        ClientCharacterData, ClientEffectSounds, ClientSkillData, ClientSkillEffects,
    };

    pub(crate) const SMASH: u32 = 3;
    const COPY_OF_BITE: u32 = 5;
    const COPY_OF_TIGER: u32 = 1948;

    pub(crate) fn line(width: usize, cells: &[(usize, &str)]) -> String {
        let mut line = vec!["0"; width];
        for &(at, cell) in cells {
            line[at] = cell;
        }
        line.join("\t")
    }

    fn tables() -> Tables {
        let skill =
            |id, code, group, original| line(118, &[(1, id), (3, code), (5, group), (6, original)]);
        let skills = [
            skill("3", "SMASH_A_01", "SMASH_A", "0"),
            skill("4", "BITE", "xxx", "0"),
            skill("5", "BITE_CLON", "xxx", "4"),
        ];
        let tiger = [(1, "1948"), (2, "TIGER_CLON"), (4, "TIGER")];
        let aniset = |skill, priority| {
            let cells = [(0, "1"), (2, skill), (3, priority), (14, "hit.efp")];
            line(27, &cells)
        };
        let effects = [
            "#section\tcharacterInfo".to_string(),
            line(16, &[(0, "TIGER"), (1, "CAT")]),
            "#section\tskillaniset2".to_string(),
            aniset("SMASH_A", "0"),
            aniset("POWER_A", "2"),
        ];
        let sound = |object, handle, skill, events: [&str; 2], file| {
            let key = [(1, object), (2, handle), (3, skill)];
            let events = [(4, events[0]), (5, events[1]), (6, "-")];
            line(
                13,
                &[&key[..], &events, &[(8, ""), (9, file), (10, "50")]].concat(),
            )
        };
        let sounds = [
            sound("PLAYER", "SND_DMG", "SMASH_A", ["-", "-"], "smash.wav"),
            sound("PLAYER", "SND_DMG", "POWER_A", ["-", "-"], "power.wav"),
            sound("PLAYER", "SND_DMG", "-", ["HWAN", "-"], "berserk.wav"),
            sound("PLAYER", "SND_CRIDMG", "-", ["-", "-"], "critical.wav"),
            sound("PLAYER", "SND_BLOCKING", "-", ["-", "NORMAL"], "block.wav"),
            sound("PLAYER", "SND_DDMG", "WALL_A", ["-", "-"], "wall.wav"),
            sound("CAT", "SND_DMG", "BITE", ["-", "-"], "bite.wav"),
        ];
        let characters = CharacterData::parse_shard(&line(105, &tiger)).unwrap();
        let sounds = EffectSoundTable::parse(&sounds.join("\n")).unwrap();
        Tables {
            skill_data: ClientSkillData::from_data(
                SkillData::parse_shard(&skills.join("\n")).unwrap(),
            ),
            skill_effects: ClientSkillEffects::from_table(
                parse_skilleffect(&effects.join("\n")).unwrap(),
            ),
            character_data: ClientCharacterData::from_table(characters),
            effect_sounds: ClientEffectSounds::from_table(sounds),
            ..default()
        }
    }

    fn world() -> World {
        let mut world = World::new();
        world.insert_resource(tables());
        world
    }

    pub(crate) fn runs(skill: &str) -> ActiveBuffs {
        ActiveBuffs(vec![BuffInstance {
            codename: skill.to_string(),
            timer: Timer::default(),
            loop_effects: Vec::new(),
            icon: None,
            instance_id: None,
            skill_id: None,
            partner: None,
        }])
    }

    pub(crate) fn hit(attacker: Entity, skill: u32, victim: Entity) -> DamagePopup {
        DamagePopup {
            anchor: victim,
            world: Vec3::ZERO,
            delay: 0.0,
            amount: 7,
            critical: false,
            blocked: false,
            resisted: false,
            killing_blow: false,
            set: HitcountSet::Other,
            knockdown: None,
            blow: Some(Blow { attacker, skill }),
        }
    }

    /// Who is heard, when, and with which file.
    fn heard(world: &mut World, hit: DamagePopup) -> Vec<(Entity, f32, String)> {
        let system = move |fighters: Query<Fighter>, tables: Res<Tables>| {
            let file =
                |address: &SoundAddress| tables.effect_sounds.sounds(address)[0].path.clone();
            let cues = cues(&hit, &fighters, &tables).into_iter();
            cues.map(|(who, delay, address)| (who, delay, file(&address)))
                .collect::<Vec<_>>()
        };
        world.run_system_once(system).unwrap()
    }

    fn sound(who: Entity, file: &str) -> (Entity, f32, String) {
        (who, HEARD_AFTER_SECS, format!("prim/snd/{file}"))
    }

    #[test]
    fn a_player_sounds_like_what_it_strikes_with() {
        let mut world = world();
        let victim = world.spawn(RemoteEntity::Monster).id();
        let own = world.spawn_empty().id();
        let blow = hit(own, SMASH, victim);
        let critical = DamagePopup {
            critical: true,
            ..blow.clone()
        };
        assert_eq!(heard(&mut world, blow.clone()), [sound(own, "smash.wav")]);
        assert_eq!(heard(&mut world, critical), [sound(own, "critical.wav")]);
        world.entity_mut(own).insert(runs("POWER_A"));
        assert_eq!(heard(&mut world, blow.clone()), [sound(own, "power.wav")]);
        let berserk = BodyState(BODY_STATE_BERSERK);
        world.entity_mut(own).insert(berserk);
        assert_eq!(heard(&mut world, blow), [sound(own, "berserk.wav")]);
    }

    /// A copy of a monster sounds like the monster, and a copy of an attack like the attack.
    #[test]
    fn a_monster_sounds_like_its_kind_and_its_attack() {
        let mut world = world();
        let victim = world.spawn_empty().id();
        let tiger = (RemoteEntity::Monster, CharacterRef(COPY_OF_TIGER));
        let tiger = world.spawn(tiger).id();
        let robber = world.spawn(RemoteEntity::Monster).id();
        let bite = DamagePopup {
            critical: true,
            ..hit(tiger, COPY_OF_BITE, victim)
        };
        assert_eq!(heard(&mut world, bite), [sound(tiger, "bite.wav")]);
        let smash = hit(robber, SMASH, victim);
        assert_eq!(heard(&mut world, smash), [sound(robber, "smash.wav")]);
    }

    #[test]
    fn a_shield_and_a_wall_are_heard_at_who_is_hit() {
        let mut world = world();
        let attacker = world.spawn(RemoteEntity::Player).id();
        let victim = world.spawn_empty().id();
        let blow = hit(attacker, SMASH, victim);
        let blocked = DamagePopup {
            blocked: true,
            ..blow.clone()
        };
        let block = (victim, 0.0, "prim/snd/block.wav".to_string());
        let smash = sound(attacker, "smash.wav");
        assert_eq!(heard(&mut world, blocked), [block, smash]);
        world.entity_mut(victim).insert(runs("WALL_A"));
        assert_eq!(heard(&mut world, blow), [sound(victim, "wall.wav")]);
    }

    #[test]
    fn a_blow_on_many_is_heard_once() {
        let mut world = world();
        world.init_resource::<Messages<DamagePopup>>();
        let own = world.spawn_empty().id();
        for _ in 0..3 {
            let victim = world.spawn(RemoteEntity::Monster).id();
            world.write_message(hit(own, SMASH, victim));
        }
        world.run_system_once(sound_hits).unwrap();
        assert_eq!(world.query::<&DelayedSound>().iter(&world).count(), 1);
    }
}
