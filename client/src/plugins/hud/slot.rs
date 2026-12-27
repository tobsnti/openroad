//! What lies on a slot `[F OpenVSRO, e404152d5: CIFInventory::CreateSlot]`.

use bevy::prelude::*;

use crate::plugins::hud::scale::hud_scale;

/// The side of a slot. In a grid they are 36 apart, the rest is the lattice's.
pub const SLOT_SIZE: f32 = 32.0;

/// Where the icon of a slot is, as a child of the slot: over the whole of it.
pub fn over_slot() -> Node {
    let side = Val::Px(SLOT_SIZE * hud_scale());
    Node {
        position_type: PositionType::Absolute,
        left: Val::ZERO,
        top: Val::ZERO,
        width: side,
        height: side,
        ..default()
    }
}
