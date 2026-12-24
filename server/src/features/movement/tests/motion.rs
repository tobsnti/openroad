//! What a character is at. What it asks for, and what is told of it, is tested
//! in `features/posture`.

use super::entered;
use crate::features::movement::motion::{change_gait, Habits};
use crate::features::testing::teleport;
use crate::refdata::RefData;

#[test]
fn who_leaves_leaves_no_habit_behind() {
    let (mut world, session, uid) = entered(RefData::default());
    change_gait(&mut world, uid, true);
    teleport(&mut world, session, 979.0, 1419.0);
    assert!(world.state::<Habits>().0.is_empty());
}
