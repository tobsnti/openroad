//! What a body plays for what it does, in one place (KONZEPT/06 §6.6.1).
//!
//! A body's clips sit in its [`AnimationLibrary`] under the animation group and
//! the type id its resource gives them. A caller says what the body does
//! ([`Act`]) and which group it prefers; this module knows the type ids and
//! what stands in for a clip the body lacks, so no system outside it names an
//! `ANIM_TYPE_` constant (ratchet `anim_type`). Like the original engine, a
//! type the preferred group (the class of the weapon) lacks comes from the
//! group "default", the rule of `SroResource::find_animation`.

use crate::assets::bsr::resource::{ANIM_TYPE_RUN, ANIM_TYPE_STAND, ANIM_TYPE_WALK};
use crate::commands::{AnimationLibrary, AnimationLibraryEntry};

/// What a body does, as far as the choice of its clip goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// Standing still: the loop a body starts with.
    Stand,
}

/// What the choice of a clip depends on.
pub struct AnimInput<'a> {
    /// The animation group the body prefers, such as the class of its
    /// weapon; `None` is the group "default".
    pub group: Option<&'a str>,
    pub act: Act,
}

/// The clip of `library` that plays `input`, if the body has one.
pub fn resolve_clip<'l>(
    library: &'l AnimationLibrary,
    input: &AnimInput<'_>,
) -> Option<&'l AnimationLibraryEntry> {
    let anim_type = match input.act {
        Act::Stand => ANIM_TYPE_STAND,
    };
    let of = |group: &str| {
        library
            .entries
            .iter()
            .find(|clip| clip.group == group && clip.anim_type == anim_type)
    };
    input.group.and_then(of).or_else(|| of("default"))
}

/// Which locomotion clip an entity should be playing, decided by its owner
/// (input for the local player, the server's motion state for remotes) and
/// resolved to an animation type by [`Gait::anim_type`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Gait {
    Standing,
    /// The server put this entity in the walking motion state
    /// (`MOTION_STATE_WALK`).
    Walking,
    Running,
}

impl Gait {
    /// The animation type to play. `has_walk` is whether the resource's group
    /// actually resolves a WALK clip: only 958 of the corpus's groups do
    /// (`docs/re/formats/anim-state-coverage.md`), and a walking entity
    /// without one keeps the run clip it used before this existed rather than
    /// freezing on stand.
    pub(crate) fn anim_type(self, has_walk: bool) -> u32 {
        match self {
            Gait::Standing => ANIM_TYPE_STAND,
            Gait::Walking if has_walk => ANIM_TYPE_WALK,
            Gait::Walking | Gait::Running => ANIM_TYPE_RUN,
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::animation::graph::AnimationNodeIndex;

    use super::*;

    fn library_of(clips: &[(&str, u32)]) -> AnimationLibrary {
        let entries = clips.iter().enumerate();
        AnimationLibrary {
            entries: entries
                .map(|(node, &(group, anim_type))| AnimationLibraryEntry {
                    group: group.into(),
                    anim_type,
                    label: String::new(),
                    node: AnimationNodeIndex::new(node),
                    events: Vec::new(),
                })
                .collect(),
        }
    }

    #[test]
    fn a_body_plays_the_clip_of_its_group_and_else_the_default_one() {
        const STAND: u32 = ANIM_TYPE_STAND;
        let both = [("default", STAND), ("sword", STAND)];
        let plain = [("default", STAND)];
        let sword = [("sword", STAND)];
        let running = [("sword", ANIM_TYPE_RUN)];
        // (preferred group, the body's clips, the clip played)
        let table: [(Option<&str>, &[(&str, u32)], Option<(&str, u32)>); 6] = [
            (Some("sword"), &both, Some(("sword", STAND))),
            (Some("bow"), &both, Some(("default", STAND))),
            (None, &both, Some(("default", STAND))),
            (Some("sword"), &plain, Some(("default", STAND))),
            (Some("bow"), &sword, None),
            (Some("sword"), &running, None),
        ];
        for (group, clips, played) in table {
            let body = library_of(clips);
            let input = AnimInput {
                group,
                act: Act::Stand,
            };
            let clip =
                resolve_clip(&body, &input).map(|clip| (clip.group.as_str(), clip.anim_type));
            assert_eq!(clip, played, "{group:?} over {clips:?}");
        }
    }

    /// The gait -> animation-type mapping is the whole of #275's walk wiring:
    /// a walking entity plays WALK only when its resource group actually has
    /// one, and otherwise keeps the RUN clip it played before — never stand,
    /// which would look like it froze mid-stroll.
    #[test]
    fn gait_picks_walk_only_when_the_group_has_one() {
        assert_eq!(Gait::Standing.anim_type(true), ANIM_TYPE_STAND);
        assert_eq!(Gait::Standing.anim_type(false), ANIM_TYPE_STAND);
        assert_eq!(Gait::Walking.anim_type(true), ANIM_TYPE_WALK);
        assert_eq!(Gait::Walking.anim_type(false), ANIM_TYPE_RUN);
        assert_eq!(Gait::Running.anim_type(true), ANIM_TYPE_RUN);
        assert_eq!(Gait::Running.anim_type(false), ANIM_TYPE_RUN);
    }
}
