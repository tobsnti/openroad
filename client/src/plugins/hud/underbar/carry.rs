//! What is carried to a quickslot: an action lifted off another slot, or taken
//! out of the skill window or the action window.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use super::model::SlotAction;
use super::ui::icon_path;
use crate::plugins::hud::inventory::ui::{drag_ghost_bundle, DragGhost, DRAG_GHOST_SIZE};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::textdata::Tables;

/// What is being carried to an underbar slot. A skill from the window is a
/// vanilla click-carry (survives stray releases; Escape/right-click
/// cancels); lifted *from* an underbar slot it's a hold-drag — releasing
/// outside a slot discards it (vanilla drag-out).
/// Parallel to the inventory's `InventoryState.drag`, sharing the same
/// `DragGhost` cursor icon.
#[derive(Resource, Default)]
pub struct SlotDrag {
    pub action: Option<SlotAction>,
    /// The slot of [`QuickSlots::slots`] it was lifted from.
    ///
    /// [`QuickSlots::slots`]: super::model::QuickSlots::slots
    pub from: Option<u8>,
}

/// Takes an action to the pointer.
#[derive(SystemParam)]
pub struct Carry<'w, 's> {
    drag: ResMut<'w, SlotDrag>,
    ghosts: Query<'w, 's, Entity, With<DragGhost>>,
    cameras: Query<'w, 's, Entity, With<Camera2d>>,
    tables: Res<'w, Tables>,
    asset_server: Res<'w, AssetServer>,
    commands: Commands<'w, 's>,
}

impl Carry<'_, '_> {
    pub fn holds_something(&self) -> bool {
        self.drag.action.is_some()
    }

    /// Takes `action` to the pointer at `cursor`, in place of what is there.
    /// `from` is the slot it was lifted from.
    pub fn lift(&mut self, action: SlotAction, from: Option<u8>, cursor: Vec2) {
        *self.drag = SlotDrag {
            action: Some(action),
            from,
        };
        for ghost in &self.ghosts {
            self.commands.entity(ghost).despawn();
        }
        let Ok(camera) = self.cameras.single() else {
            return;
        };
        let icon = icon_path(action, &self.tables).map(|path| self.asset_server.load(path));
        self.commands.spawn(drag_ghost_bundle(
            "Slot Drag Ghost",
            icon.unwrap_or_default(),
            cursor,
            DRAG_GHOST_SIZE * hud_scale(),
            camera,
        ));
    }
}

/// End a carry to the underbar on Escape, right-click, or a left press that missed
/// every slot (dropping on terrain / other UI discards, like vanilla) — a
/// click-carry otherwise survives until an underbar slot consumes it.
pub fn cancel_slot_drag(
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut drag: ResMut<SlotDrag>,
    ghosts: Query<Entity, With<DragGhost>>,
    mut pending_discard: Local<bool>,
    mut escape: ResMut<crate::plugins::hud::focus::EscConsumed>,
    mut commands: Commands,
) {
    if drag.action.is_none() {
        *pending_discard = false;
        return;
    }
    // a carry lifted off an underbar slot is a hold-drag: releasing it
    // outside a slot discards it (the slot observers consumed the drop in
    // the frame the release happened, so one frame of grace suffices).
    // A left press with the carry still live means it missed every slot —
    // the slot/cell observers run in PreUpdate and would have consumed or
    // rewritten the drag by now (`is_changed` also skips the frame the
    // carry itself started).
    let discard = *pending_discard
        || mouse.just_pressed(MouseButton::Right)
        // a transient of the Escape chain: it takes the press (`sro_ui::focus`)
        || (crate::plugins::hud::focus::esc_pressed(&keys) && escape.claim())
        || (mouse.just_pressed(MouseButton::Left) && !drag.is_changed());
    if discard {
        *drag = SlotDrag::default();
        *pending_discard = false;
        for ghost in ghosts.iter() {
            commands.entity(ghost).despawn();
        }
        return;
    }
    if drag.from.is_some() && mouse.just_released(MouseButton::Left) {
        *pending_discard = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::hud::focus::EscConsumed;

    /// Escape drops a carry and takes the press, so the same press does not
    /// also close a window or open the Esc menu.
    #[test]
    fn escape_drops_the_carry_and_takes_the_press() {
        let mut app = App::new();
        app.init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<EscConsumed>()
            .insert_resource(SlotDrag {
                action: Some(SlotAction::Skill { ref_id: 1 }),
                from: None,
            })
            .add_systems(Update, cancel_slot_drag);
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Escape);
        app.update();
        assert!(app.world().resource::<SlotDrag>().action.is_none());
        assert!(app.world().resource::<EscConsumed>().0);
    }
}
