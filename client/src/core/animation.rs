//! What a body plays for what it does, in one place (KONZEPT/06 §6.6.1).
//!
//! A body's clips sit in its [`AnimationLibrary`] under the animation group and
//! the type id its resource gives them. A caller says what the body does
//! ([`Act`]) and which groups count ([`GroupSel`]); this module knows the type
//! ids and what stands in for a clip the body lacks, so no system outside it
//! names an `ANIM_TYPE_` constant (ratchet `anim_type`). Like the original
//! engine, a type the preferred group (the class of the weapon) lacks comes
//! from the group "default", the rule of `SroResource::find_animation`.

use std::ops::RangeInclusive;

use crate::assets::bsr::resource::{
    ANIM_TYPE_ATTACKS, ANIM_TYPE_DAMAGE, ANIM_TYPE_EMOTE, ANIM_TYPE_IDLE, ANIM_TYPE_PICKUP,
    ANIM_TYPE_RUN, ANIM_TYPE_SIT, ANIM_TYPE_SIT_DOWN, ANIM_TYPE_STAND, ANIM_TYPE_STAND_UP,
    ANIM_TYPE_VENDOR, ANIM_TYPE_WALK,
};
use crate::commands::{AnimationLibrary, AnimationLibraryEntry};

/// What a body does, as far as the choice of its clip goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// Standing still: the loop a body starts with.
    Stand,
    /// On its way: the run loop. Nothing stands in for it; a falcon flies with
    /// it (`plugins/skills/falcon.rs`).
    Run,
    /// Going slowly. Nothing stands in for it; the lizard on the map table of
    /// the lobby stirs with it (`scenes/intro_v2/region_select.rs`).
    Walk,
    /// A blow of its own: the first swing of a basic attack. Nothing stands in
    /// for it either; a falcon strikes with it.
    Strike,
    /// What its wearer plays, by the type of the wearer's clip: wings beat
    /// with the one who wears them. A piece stands for what it has no clip
    /// for (ours, `plugins/player/wings.rs`).
    Follow(u32),
    /// A move now and then while standing: the one the caller drew, an index
    /// below [`IDLE_MOVES`], and else the first (`plugins/player/idle.rs`).
    Idle(usize),
    /// Sitting down on the ground (`plugins/player/sit.rs`). Nothing stands
    /// in for it, nor for the three that follow.
    SitDown,
    /// Sitting there, for as long as it sits.
    Sit,
    /// Getting up from the ground.
    StandUp,
    /// Keeping a stall, until it closes.
    KeepStall,
}

/// How many idle moves [`Act::Idle`] draws from.
pub const IDLE_MOVES: usize = ANIM_TYPE_IDLE.len();

impl Act {
    /// The animation types that play this act, in the order they stand in
    /// for each other: the first one the body has a clip for plays.
    pub fn anim_types(self) -> impl Iterator<Item = u32> {
        let (first, instead) = match self {
            Act::Stand => (ANIM_TYPE_STAND, None),
            Act::Run => (ANIM_TYPE_RUN, None),
            Act::Walk => (ANIM_TYPE_WALK, None),
            Act::Strike => (ANIM_TYPE_ATTACKS[0], None),
            Act::Follow(theirs) => (theirs, Some(ANIM_TYPE_STAND)),
            Act::Idle(pick) => (ANIM_TYPE_IDLE[pick % IDLE_MOVES], Some(ANIM_TYPE_IDLE[0])),
            Act::SitDown => (ANIM_TYPE_SIT_DOWN, None),
            Act::Sit => (ANIM_TYPE_SIT, None),
            Act::StandUp => (ANIM_TYPE_STAND_UP, None),
            Act::KeepStall => (ANIM_TYPE_VENDOR, None),
        };
        std::iter::once(first).chain(instead)
    }
}

/// Which of a body's animation groups its clip may come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupSel<'a> {
    /// Only the group "default".
    Default,
    /// This group, such as the class of the body's weapon, and else "default".
    Named(&'a str),
    /// Any group, first in the library's order: the type alone decides. A worn
    /// piece brings clips of its own and has no weapon class to prefer.
    Any,
}

/// What the choice of a clip depends on.
pub struct AnimInput<'a> {
    pub group: GroupSel<'a>,
    pub act: Act,
}

/// The clip of `library` that plays `input`, if the body has one.
pub fn resolve_clip<'l>(
    library: &'l AnimationLibrary,
    input: &AnimInput<'_>,
) -> Option<&'l AnimationLibraryEntry> {
    let of = |anim_type| first_clip(library, input.group, anim_type);
    input.act.anim_types().find_map(of)
}

/// The first clip of `anim_type` among the groups `group` lets count.
fn first_clip<'l>(
    library: &'l AnimationLibrary,
    group: GroupSel<'_>,
    anim_type: u32,
) -> Option<&'l AnimationLibraryEntry> {
    let in_group = |name: &str| {
        library
            .entries
            .iter()
            .find(|clip| clip.group == name && clip.anim_type == anim_type)
    };
    match group {
        GroupSel::Default => in_group("default"),
        GroupSel::Named(name) => in_group(name).or_else(|| in_group("default")),
        GroupSel::Any => library
            .entries
            .iter()
            .find(|clip| clip.anim_type == anim_type),
    }
}

/// The types of the gestures.
const GESTURES: RangeInclusive<u32> = ANIM_TYPE_EMOTE..=ANIM_TYPE_EMOTE + 9;
/// The one gesture with the weapon in the hand.
const RUSH: u32 = ANIM_TYPE_EMOTE + 2;

/// Whether a character puts away what it holds for a clip of this type, as for a gesture and to
/// keep a stall [F OpenVSRO, e404152d5: CICharactor::ApplyActionFlagRule]. `None` leaves its hands
/// as they are (`plugins/player/hands.rs`).
pub(crate) fn empties_hands(anim_type: u32) -> Option<bool> {
    match anim_type {
        ANIM_TYPE_PICKUP => None,
        flinch if ANIM_TYPE_DAMAGE.contains(&flinch) => None,
        ANIM_TYPE_VENDOR => Some(true),
        other => Some(GESTURES.contains(&other) && other != RUSH),
    }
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

    /// The gait of a body that plays a clip of this type.
    pub(crate) fn of(anim_type: u32) -> Option<Gait> {
        let gaits = [Gait::Standing, Gait::Walking, Gait::Running];
        gaits
            .into_iter()
            .find(|gait| gait.anim_type(true) == anim_type)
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
                group: group.map_or(GroupSel::Default, GroupSel::Named),
                act: Act::Stand,
            };
            let clip =
                resolve_clip(&body, &input).map(|clip| (clip.group.as_str(), clip.anim_type));
            assert_eq!(clip, played, "{group:?} over {clips:?}");
        }
    }

    /// A body that lacks the idle move it drew does the first one.
    #[test]
    fn a_body_without_the_drawn_idle_move_does_the_first() {
        let [first, _, third] = ANIM_TYPE_IDLE;
        let body = library_of(&[("default", first), ("default", third)]);
        let played = |pick| {
            let input = AnimInput {
                group: GroupSel::Default,
                act: Act::Idle(pick),
            };
            resolve_clip(&body, &input).map(|clip| clip.anim_type)
        };
        assert_eq!(played(2), Some(third));
        assert_eq!(played(1), Some(first));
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

    #[test]
    fn a_clip_tells_the_gait_of_its_body() {
        assert_eq!(Gait::of(ANIM_TYPE_RUN), Some(Gait::Running));
        assert_eq!(Gait::of(ANIM_TYPE_WALK), Some(Gait::Walking));
        assert_eq!(Gait::of(ANIM_TYPE_SIT), None);
    }
}
