//! What the other features may ask of the jobs.

use packets::agent::job::Job;

use super::{career, character};
use crate::world::World;

/// The job whose guild the character `uid` is in, whatever it wears.
pub(crate) fn guild_of(world: &World, uid: u32) -> Option<Job> {
    career(world, character(world, uid).id).job
}
