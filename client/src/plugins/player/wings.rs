//! Wings beat with the one who wears them.
//!
//! A worn piece with bones of its own brings its own clips, under the types of a body. In the data
//! 28 pieces for the back and one hat have one to stand and one to run. The demon of the Saytan
//! Dress walks as well.
//!
//! **Ours** is that a piece stands while its body does what it has no clip for.

use bevy::prelude::*;

use super::MovementAnims;
use crate::commands::attach::WornBy;
use crate::commands::AnimationLibrary;
use crate::core::animation::{resolve_clip, Act, AnimInput, GroupSel};
use crate::scenes::in_playable_world;

pub(super) fn plugin(app: &mut App) {
    app.add_systems(Update, beat.run_if(in_playable_world));
}

fn beat(
    bodies: Query<&MovementAnims>,
    mut pieces: Query<(&WornBy, &AnimationLibrary, &mut AnimationPlayer)>,
) {
    for (worn_by, library, mut player) in &mut pieces {
        let Ok(body) = bodies.get(worn_by.0) else {
            continue;
        };
        let Some(clip) = clip_for(library, body.current) else {
            continue;
        };
        if !player.is_playing_animation(clip) {
            player.stop_all();
            player.play(clip).repeat();
        }
    }
}

/// What a piece plays while its body plays a clip of the type `body`.
fn clip_for(library: &AnimationLibrary, body: u32) -> Option<AnimationNodeIndex> {
    let follow = AnimInput {
        group: GroupSel::Any,
        act: Act::Follow(body),
    };
    resolve_clip(library, &follow).map(|clip| clip.node)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::bsr::resource::{ANIM_TYPE_RUN, ANIM_TYPE_STAND, ANIM_TYPE_WALK};
    use crate::commands::AnimationLibraryEntry;

    #[test]
    fn wings_run_with_their_body_and_stand_for_what_they_have_no_clip_for() {
        let clip = |anim_type, node| AnimationLibraryEntry {
            group: "default".into(),
            anim_type,
            label: String::new(),
            node: AnimationNodeIndex::new(node),
            events: Vec::new(),
        };
        let wings = AnimationLibrary {
            entries: vec![clip(ANIM_TYPE_STAND, 1), clip(ANIM_TYPE_RUN, 2)],
        };
        let played = |body| clip_for(&wings, body).map(|node| node.index());
        assert_eq!(played(ANIM_TYPE_RUN), Some(2));
        assert_eq!(played(ANIM_TYPE_STAND), Some(1));
        assert_eq!(played(ANIM_TYPE_WALK), Some(1));
        assert_eq!(played(u32::MAX), Some(1), "a swing");
    }
}
