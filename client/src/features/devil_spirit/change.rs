//! Whom a skill makes a devil: as long as it lasts, the character has the body and the gait of one,
//! glows, and stirs up dust where it runs [F OpenVSRO, e404152d5:
//! CDataManager::ApplyMatchingSkillVisuals, CICUser::OnPendingStateEntered].

use bevy::prelude::*;

use crate::assets::bsr::resource::SroResource;
use crate::assets::textdata::skillchange::{Change, Stirs};
use crate::assets::textdata::skilleffect::EffectPhase;
use crate::commands::outfit::{CostumeClips, Worn};
use crate::commands::{AnimationLibrary, SkeletonBinding};
use crate::core::animation::Gait;
use crate::plugins::capes::CapeCut;
use crate::plugins::dynamic_resource_loader::PendingItemAttachment;
use crate::plugins::hud::inventory::model::{body_wrapper, remove_attached_item};
use crate::plugins::skills::status::{spawn_buff_auras, spawn_buff_phase, ActiveBuffs};
use crate::plugins::textdata::Tables;

const DUST_OF_A_RUN: &str = "EFFECT_NASRUN_NASRUN_RUN_01";
const DUST_OF_A_WALK: &str = "EFFECT_NASRUN_NASRUN_RUN_02";

/// On a character whom a skill makes a devil.
#[derive(Component)]
#[require(Glows)]
pub(super) struct Devil {
    skill: u32,
    change: Change,
    pieces: Vec<Handle<SroResource>>,
    dressed: bool,
}

impl Devil {
    /// The rows of `skilleffect.txt` that are seen on it while its body plays a clip of this type.
    fn glows(&self, clip: Option<u32>) -> Vec<&str> {
        let dust = match (self.change.stirs, clip.and_then(Gait::of)) {
            (Stirs::AtARun | Stirs::AtEachStep, Some(Gait::Running)) => Some(DUST_OF_A_RUN),
            (Stirs::AtEachStep, Some(Gait::Walking)) => Some(DUST_OF_A_WALK),
            _ => None,
        };
        self.change
            .glow
            .as_deref()
            .into_iter()
            .chain(dust)
            .collect()
    }
}

/// The skill among the `buffs` that changes who has them, and how.
fn change_by<'a>(buffs: &ActiveBuffs, tables: &'a Tables) -> Option<(u32, &'a Change)> {
    let mut skills = buffs.0.iter().filter_map(|buff| buff.skill_id);
    skills.find_map(|skill| {
        let row = tables.skill_data.get(&(skill as i32))?;
        Some((skill, tables.changes.of(row.code_name())?))
    })
}

type Figure<'a> = (
    Entity,
    &'a CapeCut,
    Option<&'a ActiveBuffs>,
    Option<&'a Devil>,
);

/// Such a skill has begun, or is over.
pub(super) fn turn(
    figures: Query<Figure>,
    children: Query<&Children>,
    bodies: Query<(), With<SkeletonBinding>>,
    pending: Query<(Entity, &PendingItemAttachment, &ChildOf)>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (who, cut, buffs, devil) in &figures {
        let change = buffs.and_then(|buffs| change_by(buffs, &tables));
        if change.map(|(skill, _)| skill) == devil.map(|devil| devil.skill) {
            continue;
        }
        // Until its body is there, nothing can hang on it.
        let Some(body) = body_wrapper(&children, &bodies, who) else {
            continue;
        };
        for piece in devil.into_iter().flat_map(|devil| &devil.pieces) {
            remove_attached_item(&mut commands, &pending, who, body, piece.clone());
        }
        let Some((skill, change)) = change else {
            commands.entity(who).try_remove::<Devil>();
            continue;
        };
        let models = if cut.man {
            &change.on_man
        } else {
            &change.on_woman
        };
        let load = |model: &String| asset_server.load(format!("data://{model}"));
        commands.entity(who).try_insert(Devil {
            skill,
            change: change.clone(),
            pieces: models.iter().map(load).collect(),
            dressed: false,
        });
    }
}

/// Its pieces hang on it all at once. The first one takes its clothes away, and until the last one
/// is there it would stand there without.
pub(super) fn dress(
    mut devils: Query<(Entity, &mut Devil)>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (who, mut devil) in &mut devils {
        let settled = |piece: &Handle<SroResource>| {
            let state = asset_server.recursive_dependency_load_state(piece);
            state.is_loaded() || state.is_failed()
        };
        if devil.dressed || !devil.pieces.iter().all(settled) {
            continue;
        }
        for piece in &devil.pieces {
            commands.spawn((
                Name::from("devil"),
                PendingItemAttachment(piece.clone()),
                Worn::Devil,
                CostumeClips(devil.change.clips.clone()),
                ChildOf(who),
            ));
        }
        devil.dressed = true;
    }
}

/// The rows of `skilleffect.txt` that are seen on a character, each with its effects that last.
#[derive(Component, Default)]
pub(super) struct Glows(Vec<(String, Vec<Entity>)>);

/// They are seen where the devil is, which a cape and the suit of a job hide.
#[allow(clippy::too_many_arguments)]
pub(super) fn glow(
    mut figures: Query<(Entity, Option<&Devil>, &mut Glows)>,
    children: Query<&Children>,
    bodies: Query<(), With<SkeletonBinding>>,
    skeletons: Query<&SkeletonBinding>,
    costumes: Query<&CostumeClips>,
    clips: Query<(&AnimationLibrary, &AnimationPlayer)>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (who, devil, mut glows) in &mut figures {
        let Some(body) = body_wrapper(&children, &bodies, who) else {
            continue;
        };
        let costume = costumes.get(body).ok().map(|clips| &clips.0);
        let seen = devil.filter(|devil| costume == Some(&devil.change.clips));
        let clip = clips.get(body).ok();
        let clip = clip.and_then(|(library, player)| library.showing(player));
        let wanted = seen.map(|devil| devil.glows(clip.map(|clip| clip.anim_type)));
        let wanted = wanted.unwrap_or_default();

        glows.0.retain(|(row, effects)| {
            let stays = wanted.contains(&row.as_str());
            if !stays {
                for effect in effects {
                    commands.entity(*effect).try_despawn();
                }
                if let Some(entry) = tables.skill_effects.get(row) {
                    let ends = EffectPhase::Deact;
                    spawn_buff_phase(entry, ends, body, &skeletons, &asset_server, &mut commands);
                }
            }
            stays
        });
        for row in wanted {
            if glows.0.iter().any(|(seen, _)| seen == row) {
                continue;
            }
            let entry = tables.skill_effects.get(row);
            let effects = entry.map(|entry| {
                spawn_buff_auras(entry, body, &skeletons, &asset_server, &mut commands)
            });
            glows.0.push((row.to_string(), effects.unwrap_or_default()));
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::app::TaskPoolPlugin;
    use bevy::asset::AssetPlugin;

    use super::*;
    use crate::assets::bsr::resource::ANIM_TYPE_RUN;
    use crate::assets::efp::JMXVEFF;
    use crate::assets::textdata::skillchange::Changes;
    use crate::assets::textdata::skilldata::SkillData;
    use crate::assets::textdata::test_row;
    use crate::commands::AnimationLibraryEntry;
    use crate::plugins::skills::status::BuffInstance;
    use crate::plugins::textdata::{ClientSkillData, ClientSkillEffects};

    const POWER: u32 = 31_144;
    const CODE: &str = "SKILL_MALL_NASRUN_ECCENTRICDEMON_01";
    const GLOW: &str = "AVATAR_MALL_NASRUN_ECCENTRICDEMON_01";

    /// The body of the devil that only runs in a cloud of dust `[V PK2]`.
    fn tables() -> Tables {
        let mut skill = vec![String::from("0"); 119];
        (skill[1], skill[3]) = (POWER.to_string(), CODE.into());
        let skill = (POWER as i32, test_row(skill));
        let mut change = ["0"; 21];
        (change[0], change[3], change[6]) = ("1", "3", "2");
        (change[9], change[10], change[18]) = (CODE, GLOW, "avatar_nasrun2");
        change[19] = "res\\item\\avatar\\avatar_m_nasrun.bsr";
        change[20] = "res\\item\\avatar\\avatar_w_nasrun.bsr";
        Tables {
            skill_data: ClientSkillData::from_data(SkillData([skill].into())),
            changes: Changes::parse(&change.join("\t")).unwrap(),
            skill_effects: ClientSkillEffects::from_emissions(&[
                [GLOW, "ACT_L", "glow.efp", "none"],
                [DUST_OF_A_RUN, "ACT_L", "dust.efp", "none"],
            ]),
            ..default()
        }
    }

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<SroResource>()
            .init_asset::<JMXVEFF>()
            .insert_resource(tables());
        app
    }

    fn body() -> SkeletonBinding {
        SkeletonBinding {
            bones: default(),
            bind_poses: default(),
        }
    }

    #[test]
    fn who_has_the_power_is_a_devil_until_it_is_over() {
        let mut app = app();
        app.add_systems(Update, turn);
        let power = BuffInstance {
            codename: String::new(),
            timer: Timer::from_seconds(60.0, TimerMode::Once),
            loop_effects: Vec::new(),
            icon: None,
            instance_id: None,
            skill_id: Some(POWER),
            partner: None,
        };
        let world = app.world_mut();
        let woman = (CapeCut { man: false }, ActiveBuffs(vec![power]));
        let woman = world.spawn(woman).id();
        world.spawn((body(), ChildOf(woman)));

        app.update();
        let devil = app.world().get::<Devil>(woman).unwrap();
        let pieces = devil.pieces.iter().filter_map(|piece| piece.path());
        let pieces: Vec<_> = pieces.map(|path| path.to_string()).collect();
        assert_eq!(pieces, ["data://res/item/avatar/avatar_w_nasrun.bsr"]);

        let mut buffs = app.world_mut().get_mut::<ActiveBuffs>(woman).unwrap();
        buffs.0.clear();
        app.update();
        assert!(app.world().get::<Devil>(woman).is_none());
    }

    #[test]
    fn a_devil_glows_as_long_as_it_is_seen_and_stirs_up_dust_as_it_runs() {
        let mut app = app();
        app.add_systems(Update, glow);
        let world = app.world_mut();
        let change = world.resource::<Tables>().changes.of(CODE).unwrap().clone();
        let clips = CostumeClips(change.clips.clone());
        let run = AnimationLibraryEntry {
            group: change.clips.clone(),
            anim_type: ANIM_TYPE_RUN,
            label: String::new(),
            node: AnimationNodeIndex::new(1),
            events: Vec::new(),
        };
        let devil = Devil {
            skill: POWER,
            change,
            pieces: Vec::new(),
            dressed: true,
        };
        let who = world.spawn(devil).id();
        let mut player = AnimationPlayer::default();
        player.play(run.node);
        let library = AnimationLibrary { entries: vec![run] };
        let body = (body(), clips, library, player, ChildOf(who));
        let body = world.spawn(body).id();
        let seen = |app: &App| {
            let world = app.world();
            let effects = world.get::<Children>(body).map(|effects| effects.to_vec());
            let name = |effect| world.get::<Name>(effect).map(|name| name.to_string());
            let names = effects.into_iter().flatten().filter_map(name);
            names.collect::<Vec<_>>()
        };

        app.update();
        let (glows, dust) = ("skill effect: glow.efp", "skill effect: dust.efp");
        assert_eq!(seen(&app), [glows, dust]);

        let mut player = app.world_mut().get_mut::<AnimationPlayer>(body).unwrap();
        player.stop_all();
        app.update();
        assert_eq!(seen(&app), [glows]);

        // Under a cape.
        app.world_mut().entity_mut(body).remove::<CostumeClips>();
        app.update();
        assert!(seen(&app).is_empty());
    }
}
