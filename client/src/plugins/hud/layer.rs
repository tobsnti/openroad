//! The layers of the interface, from the back to the front. A root takes its
//! `GlobalZIndex` from here and nowhere else (`scripts/ratchets.toml`, `ebene`).
//! Within a layer the root that came last lies on top. Only the windows have an
//! order of their own ([`crate::plugins::hud::window_order`]).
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

/// What stands before the world and behind all of the interface: the character
/// in the creation.
pub const STAGE: GlobalZIndex = GlobalZIndex(LIGHTNING.0 - 1);
/// The light of a flash in the sky, and the one when the own body gets into another state.
pub const LIGHTNING: GlobalZIndex = GlobalZIndex(0);
/// The names over the heads.
pub const NAMEPLATE: GlobalZIndex = above(LIGHTNING);
/// The own name, the target's and the one under the cursor.
pub const OWN_NAMEPLATE: GlobalZIndex = above(NAMEPLATE);
/// What only tells: speech bubbles, system messages, the score of an arena.
pub const MESSAGE: GlobalZIndex = above(OWN_NAMEPLATE);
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
/// The menu of a right click.
pub const MENU: GlobalZIndex = above(WINDOW);
/// A box that blocks what lies under it until it is answered.
pub const QUESTION: GlobalZIndex = above(MENU);
/// Notices that come and go. They stay readable over the dark around a question.
pub const NOTICE: GlobalZIndex = above(QUESTION);
pub const TOOLTIP: GlobalZIndex = above(NOTICE);
/// What hangs at the pointer.
pub const DRAGGED: GlobalZIndex = above(TOOLTIP);
/// What a bomb leaves on the screen. It covers everything of the game.
pub const SPLAT: GlobalZIndex = above(DRAGGED);
/// What belongs to the program and not to the game: menu, options, leaving.
pub const SYSTEM: GlobalZIndex = above(SPLAT);
/// The one tooltip (`sro_ui::tooltip`). A help bubble lies over every window it
/// describes, the system windows too.
pub const HELP: GlobalZIndex = above(SYSTEM);
/// The box of a lost connection. Nothing under it can be used any more.
pub const DISCONNECTED: GlobalZIndex = above(HELP);
/// The black between two scenes before the game.
pub const FADE: GlobalZIndex = above(DISCONNECTED);
/// A loading screen covers everything.
pub const LOADING: GlobalZIndex = above(FADE);

/// The layer a data file names: a constant of this module by its name in lower
/// case (`system`). A new layer takes a line here.
pub fn named(name: &str) -> Option<GlobalZIndex> {
    Some(match name {
        "debug" => DEBUG,
        "lightning" => LIGHTNING,
        "nameplate" => NAMEPLATE,
        "message" => MESSAGE,
        "damage" => DAMAGE,
        "standing" => STANDING,
        "standing_popup" => STANDING_POPUP,
        "window" => WINDOW,
        "menu" => MENU,
        "question" => QUESTION,
        "notice" => NOTICE,
        "tooltip" => TOOLTIP,
        "dragged" => DRAGGED,
        "system" => SYSTEM,
        "help" => HELP,
        "disconnected" => DISCONNECTED,
        "fade" => FADE,
        "loading" => LOADING,
        _ => return None,
    })
}
