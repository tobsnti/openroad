//! What a kill gives: the killer the monster's EXP ([`progress`]), and the
//! ground the monster's gold ([`ground`]). The EXP is the monster's ExpToGive
//! (characterdata), given as EXP and as SP-EXP alike. This is a deliberate
//! simplification (decision 0021 E1) and differs from the vSRO server. For a
//! Mangnyang (ExpToGive 24), vSRO gave a level 1 character 23 EXP and 119
//! SP-EXP, and gave less the higher the killer's level was above the monster's
//! [V capture, peer vSRO]; the original's formula comes with decision 0025 E7.
//! The frame names the monster as the origin (142 of 142 EXP frames after a
//! kill) [V capture, peer vSRO].

use crate::world::World;
use crate::{ground, progress};

/// Player `killer` killed monster `uid`: it gains the monster's EXP and SP-EXP,
/// and the monster drops its gold for the killer.
pub(crate) fn killed(world: &mut World, killer: u32, uid: u32) {
    let model = world.monster(uid).map(|m| m.ref_id);
    let exp = model
        .and_then(|m| world.refdata().monster(m))
        .map_or(0, |m| m.exp);
    let Some(owner) = world.player(killer).map(|p| p.character.id) else {
        return;
    };
    progress::gain(world, killer, uid, exp, exp);
    ground::monster_died(world, uid, owner);
}
