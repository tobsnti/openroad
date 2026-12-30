//! What a body does on command: an animation of its own, or one from a file. The figures of a
//! scene act this way.

use bevy::prelude::*;

use super::{
    play_emotes, play_knockdowns, resolve_or_add_clip, CharacterWrapperQuery, ClipPriority,
    DeadWrapper, OneShotAttack,
};
use crate::assets::ban::{AnimationType, BanAsset};
use crate::assets::bsk::BskAsset;
use crate::assets::bsr::resource::{SroResource, ANIM_TYPE_DEAD, ANIM_TYPE_DIE, ANIM_TYPE_STAND};
use crate::commands::AnimationLibrary;
use crate::plugins::map::objects::SharedClips;
use crate::scenes::in_playable_world;

/// What the body of this character is to do. It waits until the body and the animation are
/// loaded, and is gone once that begins. A loop then goes on until the next command, any other
/// animation ends by itself, and who dies remains as he lies.
#[derive(Component)]
pub enum Acts {
    /// Nothing any more: it stands or walks.
    No,
    /// One of its own animations, by the type.
    Kind(u32),
    File(Handle<BanAsset>),
}

/// It has no gestures while it stands.
#[derive(Component)]
pub struct Still;

/// Among the other clips, see `idle::plugin`.
pub(super) fn plugin(app: &mut App) {
    let act = act.after(play_emotes).before(play_knockdowns);
    app.add_systems(Update, act.run_if(in_playable_world));
}

#[allow(clippy::too_many_arguments)]
fn act(
    acting: Query<(Entity, &Acts, &Children)>,
    mut bodies: CharacterWrapperQuery,
    mut libraries: Query<&mut AnimationLibrary>,
    sro_resources: Res<Assets<SroResource>>,
    bsk_assets: Res<Assets<BskAsset>>,
    ban_assets: Res<Assets<BanAsset>>,
    mut animation_clips: SharedClips,
    mut animation_graphs: ResMut<Assets<AnimationGraph>>,
    mut commands: Commands,
) {
    for (character, acts, children) in &acting {
        for child in children.iter() {
            let Ok((body, spawned, mut player, graph, Some(mut anims), ..)) =
                bodies.get_mut(child)
            else {
                continue;
            };
            let resource = sro_resources.get(&spawned.0);
            let group = anims.group.clone();
            let clip = match acts {
                Acts::No => Some((anims.stand, None)),
                Acts::Kind(typ) => {
                    let file = resource.and_then(|resource| {
                        let nth = resource.find_animation(group.as_deref(), *typ)?;
                        resource.animation.animations.get(nth)
                    });
                    let own = resolve_or_add_clip(
                        *typ,
                        group.as_deref(),
                        false,
                        body,
                        &spawned.0,
                        &graph,
                        &mut libraries,
                        &sro_resources,
                        &bsk_assets,
                        &ban_assets,
                        &mut animation_clips,
                        &mut animation_graphs,
                    );
                    own.map(|(node, _)| (node, file))
                }
                Acts::File(file) => resource.and_then(|resource| {
                    let skeleton = resource.skeleton.as_ref()?;
                    let clip = animation_clips.get_or_build(
                        (file.id(), ban_assets.get(file)?),
                        (skeleton.id(), bsk_assets.get(skeleton)?),
                    );
                    let mut graph = animation_graphs.get_mut(&graph.0)?;
                    let root = graph.root;
                    Some((graph.add_clip(clip, 1.0, root), Some(file)))
                }),
            };
            let Some((node, file)) = clip else {
                continue;
            };
            commands.entity(character).try_remove::<Acts>();
            let playing = player.switch_to(node);
            let mut body = commands.entity(body);
            if let Acts::No = acts {
                playing.repeat();
                anims.current = ANIM_TYPE_STAND;
                body.try_remove::<(OneShotAttack, DeadWrapper)>();
                continue;
            }
            let file = file.and_then(|file| ban_assets.get(file));
            if file.is_some_and(|ban| matches!(ban.animation_type, AnimationType::Cyclic)) {
                playing.repeat();
            }
            anims.current = u32::MAX;
            body.try_insert(OneShotAttack(ClipPriority::Cast));
            if let Acts::Kind(ANIM_TYPE_DIE | ANIM_TYPE_DEAD) = acts {
                body.try_insert(DeadWrapper);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::idle::tests::{after, character};
    use super::super::update_character_animation;
    use super::*;
    use crate::assets::bsr::resource::ANIM_TYPE_EMOTE;

    #[test]
    fn an_act_ends_by_itself_but_who_dies_remains_so() {
        const ACTS: u32 = u32::MAX;
        let (mut app, [character, body]) = character(&[ANIM_TYPE_EMOTE, ANIM_TYPE_DIE]);
        app.add_systems(Update, (update_character_animation, act).chain());
        // What the body plays at once, and what after the clip is over.
        let mut told = |acts| {
            app.world_mut().entity_mut(character).insert(acts);
            let at_once = after(&mut app, body, 0.0);
            let mut player = app.world_mut().get_mut::<AnimationPlayer>(body).unwrap();
            player.stop_all();
            [at_once, after(&mut app, body, 0.0)]
        };
        assert_eq!(told(Acts::Kind(ANIM_TYPE_EMOTE)), [ACTS, ANIM_TYPE_STAND]);
        assert_eq!(told(Acts::Kind(ANIM_TYPE_DIE)), [ACTS, ACTS]);
        assert_eq!(told(Acts::No), [ANIM_TYPE_STAND, ANIM_TYPE_STAND]);
    }
}
