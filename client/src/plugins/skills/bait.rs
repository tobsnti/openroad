//! A rogue baits the own character, which then can aim at nobody else for a while (`'hitm'`).

use bevy::prelude::*;
use packets::agent::prelude::{BuffAdd, BuffRemove};

use super::item_use::Bodies;
use crate::plugins::camera::CameraRig;
use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
use crate::plugins::hud::system_message::model::{format_template, SystemMessageLog};
use crate::plugins::hud::toast::{ShowToast, ToastKind};
use crate::plugins::net::entities::{DisplayName, NetworkEntities};
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

/// The key over who baits the own character.
const KEY: &str = "SYSTEM_SKILL_EU_ROG_STEALTHA_CHANGE_A";

/// Who has used which skill.
const USED: &str = "UIIT_MSG_SKILL_EXECUTE";

/// How far the camera looks down on who baits, in degrees.
const PITCH: f32 = 15.0;

/// Shows the key while the buff `0` runs.
#[derive(Component)]
pub(super) struct Locks(u32);

/// 0xB0BD of such a skill names who used it, behind all else. If it is on the own character, any
/// other target is let go, the camera turns to them, and the client says what they used
/// [F OpenVSRO, e404152d5].
pub(super) fn turn_to_who_baits(
    mut adds: MessageReader<BuffAdd>,
    player: Query<(Entity, &Transform), With<Player>>,
    others: Query<(&Transform, &DisplayName)>,
    net: Res<NetworkEntities>,
    tables: Res<Tables>,
    mut selected: ResMut<SelectedEntity>,
    mut rig: ResMut<CameraRig>,
    mut log: ResMut<SystemMessageLog>,
    mut toasts: MessageWriter<ShowToast>,
    mut bodies: Bodies,
    mut commands: Commands,
) {
    for add in adds.read() {
        let row = tables.skill_data.get(&(add.ref_skill_id as i32));
        let Some(row) = row.filter(|row| row.param("hitm").is_some()) else {
            continue;
        };
        let Ok((own, here)) = player.single() else {
            continue;
        };
        if net.get(add.unique_id) != Some(own) {
            continue;
        }
        let by = add.skill_fields.last_chunk().copied();
        let by = by.and_then(|by| net.get(u32::from_le_bytes(by)));
        if selected.0 != by {
            selected.0 = None;
        }
        let Some((by, (there, name))) = by.and_then(|by| Some((by, others.get(by).ok()?))) else {
            continue;
        };
        let away = here.translation - there.translation;
        rig.yaw = away.x.atan2(away.z);
        rig.pitch = PITCH.to_radians();
        let skill = row.name_key().and_then(|key| tables.text_names.name(key));
        if let Some(used) = tables.ui_strings.get(USED) {
            let text = format_template(used, &[&name.0, skill.unwrap_or(row.code_name())]);
            toasts.write(ShowToast::new(ToastKind::Warning, text.clone()));
            log.tell(text);
        }
        if let Some(key) = tables.skill_effects.get(KEY) {
            for part in bodies.show(key, by) {
                commands.entity(part).insert(Locks(add.buff_instance_id));
            }
        }
    }
}

/// With the buff goes its key.
pub(super) fn take_the_key(
    mut removes: MessageReader<BuffRemove>,
    keys: Query<(Entity, &Locks)>,
    mut commands: Commands,
) {
    let over = removes.read().flat_map(|gone| &gone.buff_instance_ids);
    let over: Vec<u32> = over.copied().collect();
    for (key, _) in keys.iter().filter(|(_, buff)| over.contains(&buff.0)) {
        commands.entity(key).try_despawn();
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use bevy::app::TaskPoolPlugin;
    use bevy::asset::AssetPlugin;

    use super::*;
    use crate::assets::efp::JMXVEFF;
    use crate::assets::textdata::test_skill;
    use crate::commands::SkeletonBinding;
    use crate::plugins::net::entities::NetworkId;
    use crate::plugins::textdata::{ClientSkillData, ClientSkillEffects, ClientUiStrings};

    /// Kiro stands at +X. First he baits Zoe, whom the own character aims at.
    #[test]
    fn the_own_character_turns_to_who_baits_it() {
        let scorn = test_skill(9366, "dura 3000 lnks 16 200 1 1 hitm");
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<JMXVEFF>()
            .init_resource::<NetworkEntities>()
            .init_resource::<SystemMessageLog>()
            .init_resource::<CameraRig>()
            .insert_resource(Tables {
                skill_data: ClientSkillData::from_rows([(9366, scorn)]),
                skill_effects: ClientSkillEffects::from_emissions(&[[
                    KEY, "ACT_L", "key.efp", "none",
                ]]),
                ui_strings: ClientUiStrings::from_rows(&[(USED, "[%s] used it.")]),
                ..default()
            })
            .add_message::<BuffAdd>()
            .add_message::<BuffRemove>()
            .add_message::<ShowToast>()
            .add_systems(Update, (turn_to_who_baits, take_the_key).chain());
        let world = app.world_mut();
        world.spawn((Player, NetworkId(1), Transform::default()));
        let [kiro, zoe] = [(2, "Kiro", Vec3::X), (3, "Zoe", Vec3::Z)].map(|(uid, name, at)| {
            let name = DisplayName(name.to_string());
            let other = (NetworkId(uid), name, Transform::from_translation(at));
            world.spawn(other).id()
        });
        let (bones, bind_poses) = default();
        let body = world.spawn((SkeletonBinding { bones, bind_poses }, ChildOf(kiro)));
        let body = body.id();
        world.insert_resource(SelectedEntity(Some(zoe)));

        let mut baits = |unique_id, buff_instance_id| {
            app.world_mut().write_message(BuffAdd {
                unique_id,
                ref_skill_id: 9366,
                buff_instance_id,
                skill_fields: 2u32.to_le_bytes().to_vec().into(),
            });
            app.update();
            let world = app.world_mut();
            let said = world.resource::<SystemMessageLog>().iter();
            let said: Vec<String> = said.map(|line| line.text.clone()).collect();
            let mut keys = world.query_filtered::<&ChildOf, With<Locks>>();
            let keys: Vec<Entity> = keys.iter(world).map(|key| key.parent()).collect();
            (world.resource::<SelectedEntity>().0, said, keys)
        };
        assert_eq!(baits(3, 7), (Some(zoe), vec![], vec![]));
        let said = vec!["[Kiro] used it.".to_string()];
        assert_eq!(baits(1, 8), (None, said, vec![body]));
        assert_eq!(app.world().resource::<CameraRig>().yaw, -FRAC_PI_2);

        let gone = |buff| BuffRemove {
            buff_instance_ids: vec![buff],
        };
        for (buff, left) in [(7, 1), (8, 0)] {
            app.world_mut().write_message(gone(buff));
            app.update();
            let world = app.world_mut();
            assert_eq!(world.query::<&Locks>().iter(world).count(), left);
        }
    }
}
