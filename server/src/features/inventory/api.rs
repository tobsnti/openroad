//! What the other modules may use of this feature (ADR 0016).

#[cfg(test)]
pub(crate) use super::deal::settle;
pub(crate) use super::deal::{hand_over, Deed, Offer, DEAL_IMPOSSIBLE, NOTHING_OFFERED};
pub(crate) use super::giving::{give, stow, tell_given, GIVEN};
pub(crate) use super::gold::tell_gold;
pub(crate) use super::moving::{add, finish_move, in_slot, landing, rearrange};
pub(crate) use super::operation::{
    answer, operation, NOTHING_THERE, NOT_ENOUGH_GOLD, NOT_POSSIBLE, NO_AMOUNT, NO_ROOM,
    NO_SUCH_SLOT, TOO_MANY,
};
pub(crate) use super::storing::{stored_items, Stored};
pub(crate) use super::taking::{held, take, tell_left, TAKEN};
pub(crate) use super::wearing::{exchange, fits, strip};
