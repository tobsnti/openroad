//! The layers of the interface, from the back to the front. A root takes its
//! `GlobalZIndex` from here and nowhere else (`scripts/ratchets.toml`, `ebene`).
//! Within a layer the root that came last lies on top.
//!
//! The original has no such numbers. Its windows stand in one list, drawn from
//! the back to the front. One that opens or is picked up goes to the end of it,
//! and after it go the notices and the message boxes
//! (`CGInterface::OnWndToggled`, `RaiseOverlayWindows`). The chat, the underbar
//! and the minimap never move, so every window comes to lie over them
//! [F OpenVSRO, e404152d5].

use bevy::ui::GlobalZIndex;

const fn above(layer: GlobalZIndex) -> GlobalZIndex {
    GlobalZIndex(layer.0 + 1)
}

/// The developers' performance panel, behind everything.
pub const DEBUG: GlobalZIndex = GlobalZIndex(i32::MIN);

/// The names over the heads.
pub const NAMEPLATE: GlobalZIndex = GlobalZIndex(1);
/// What only tells: speech bubbles, system messages, the score of an arena.
pub const MESSAGE: GlobalZIndex = above(NAMEPLATE);
/// The numbers that rise from a hit.
pub const DAMAGE: GlobalZIndex = above(MESSAGE);
/// What stands on the screen all the time: chat, underbar, minimap, the panels
/// of the player, the target, the party and the pets.
pub const STANDING: GlobalZIndex = above(DAMAGE);
/// What unfolds over it: the channels of the chat, the commands of a pet, the
/// gauge of a cast.
pub const STANDING_POPUP: GlobalZIndex = above(STANDING);
/// Every window, by its shell (`game_window`).
pub const WINDOW: GlobalZIndex = above(STANDING_POPUP);
/// A window that is used next to another one and must not open behind it.
pub const FRONT_WINDOW: GlobalZIndex = above(WINDOW);
/// The bag, over the window it trades with.
pub const BAG: GlobalZIndex = above(FRONT_WINDOW);
/// The menu of a right click.
pub const MENU: GlobalZIndex = above(BAG);
/// A box that blocks what lies under it until it is answered.
pub const QUESTION: GlobalZIndex = above(MENU);
/// Notices that come and go. They stay readable over the dark around a question.
pub const NOTICE: GlobalZIndex = above(QUESTION);
pub const TOOLTIP: GlobalZIndex = above(NOTICE);
/// What hangs at the pointer.
pub const DRAGGED: GlobalZIndex = above(TOOLTIP);
/// The dark of death, and over it the box that ends it.
pub const DEATH: GlobalZIndex = above(DRAGGED);
pub const DEATH_BOX: GlobalZIndex = above(DEATH);
/// What belongs to the program and not to the game: menu, options, leaving.
pub const SYSTEM: GlobalZIndex = above(DEATH_BOX);
/// The box of a lost connection. Nothing under it can be used any more.
pub const DISCONNECTED: GlobalZIndex = above(SYSTEM);
/// The black between two scenes before the game.
pub const FADE: GlobalZIndex = above(DISCONNECTED);
/// A loading screen covers everything.
pub const LOADING: GlobalZIndex = above(FADE);
