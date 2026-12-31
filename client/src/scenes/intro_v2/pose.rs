//! How the figures of the lineup hold themselves: one that waits to be deleted
//! sits and is a little see-through, from the moment the list says so
//! [F OpenVSRO, e404152d5]. The list is the only source: the figure follows its
//! [`CharacterInfoV2`], sits down or gets up by the clips of its body, and one
//! already waiting when the lineup is built sits there at once.

use bevy::animation::transition::AnimationTransitions;
use bevy::prelude::*;

use crate::commands::AnimationLibrary;
use crate::core::animation::{resolve_clip, Act, AnimInput, GroupSel};
use crate::plugins::dynamic_resource_loader::PreferredAnimationGroup;
use crate::plugins::player::fade::SeeThrough;
use crate::plugins::player::BodyAnim;

use super::character_select::CharacterInfoV2;

/// What is missing of a figure that waits: it is drawn at 0xCC of 0xFF
/// [F OpenVSRO, e404152d5].
const WAITING_MISSING: f32 = 1.0 - 204.0 / 255.0;

/// How see-through a figure is.
pub fn missing(waits: bool) -> f32 {
    if waits {
        WAITING_MISSING
    } else {
        0.0
    }
}

/// What the body of a figure is at.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Pose(Act);

/// What a body does after `now`, once its clip is `over`.
fn next(now: Act, sits: bool, over: bool) -> Act {
    match (now, sits) {
        (Act::Stand | Act::StandUp, true) => Act::SitDown,
        (Act::SitDown, true) if over => Act::Sit,
        (Act::SitDown | Act::Sit, false) => Act::StandUp,
        (Act::StandUp, false) if over => Act::Stand,
        _ => now,
    }
}

/// Sits the figures down and gets them up. A body without the clips for it
/// stays on its feet.
pub(super) fn pose_figures(
    figures: Query<(
        &CharacterInfoV2,
        &Children,
        Option<&PreferredAnimationGroup>,
    )>,
    mut bodies: Query<(
        &AnimationLibrary,
        BodyAnim,
        Option<&mut Pose>,
        Has<AnimationTransitions>,
    )>,
    mut commands: Commands,
) {
    for (info, children, group) in &figures {
        let group = group.map_or(GroupSel::Default, |group| GroupSel::Named(&group.0));
        for body in children.iter() {
            let Ok((library, mut player, pose, blends)) = bodies.get_mut(body) else {
                continue;
            };
            // Without it the first change of clip would be a hard cut.
            if !blends {
                let transitions = AnimationTransitions::new();
                commands.entity(body).try_insert(transitions);
                continue;
            }
            let clip = |act| resolve_clip(library, &AnimInput { group, act }).map(|clip| clip.node);
            let can_sit = [Act::SitDown, Act::Sit, Act::StandUp]
                .into_iter()
                .all(|act| clip(act).is_some());
            let sits = info.0.is_deleting && can_sit;
            let act = match &pose {
                None if sits => Act::Sit,
                None => Act::Stand,
                Some(pose) => {
                    let playing = clip(pose.0).and_then(|node| player.animation(node));
                    next(pose.0, sits, playing.is_none_or(|clip| clip.is_finished()))
                }
            };
            if pose.as_ref().is_some_and(|pose| pose.0 == act) {
                continue;
            }
            if let Some(node) = clip(act) {
                let playing = player.switch_to(node);
                if matches!(act, Act::Stand | Act::Sit) {
                    playing.repeat();
                }
            }
            match pose {
                Some(mut pose) => pose.0 = act,
                None => {
                    commands.entity(body).try_insert(Pose(act));
                }
            }
        }
    }
}

/// A figure whose wait begins or ends grows see-through or whole again.
pub fn thin_waiting(
    mut figures: Query<(&CharacterInfoV2, &mut SeeThrough), Changed<CharacterInfoV2>>,
) {
    for (info, mut see_through) in &mut figures {
        see_through.go(missing(info.0.is_deleting));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_figure_sits_down_sits_and_gets_up() {
        assert_eq!(next(Act::Stand, false, true), Act::Stand);
        assert_eq!(next(Act::Stand, true, false), Act::SitDown);
        assert_eq!(next(Act::SitDown, true, false), Act::SitDown);
        assert_eq!(next(Act::SitDown, true, true), Act::Sit);
        assert_eq!(next(Act::Sit, true, true), Act::Sit);
        assert_eq!(next(Act::Sit, false, false), Act::StandUp);
        assert_eq!(next(Act::StandUp, false, false), Act::StandUp);
        assert_eq!(next(Act::StandUp, false, true), Act::Stand);
    }
}
