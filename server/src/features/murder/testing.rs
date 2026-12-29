use super::crimes::{settle, Crimes};
use crate::world::World;

/// The character `uid` has so many penalty points.
pub(crate) fn guilty(world: &mut World, uid: u32, points: u32) {
    world.act(|world| settle(world, uid, |crimes| Crimes { points, ..crimes }));
}
