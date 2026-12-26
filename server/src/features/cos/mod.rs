//! What a character calls to its side: a COS, as the original has it. An item calls
//! it (0x704C): a horse, in whose saddle its user sits at once, or a pet.
//!
//! A horse is there only under its rider ([`Mount`]): who gets off sends it
//! away, as in the capture of the vSRO server, and nothing of it is stored. It
//! comes along to another place, but a client that leaves loses it
//! [F OpenVSRO, 3fd41c714]. A pet is on its own legs ([`Companion`]), and belongs to
//! the item that calls it (`pets`).
//!
//! Transporters are missing.
//!
//! [`Companion`]: crate::companion::Companion
//! [`Mount`]: crate::mount::Mount

mod pets;
mod riding;
mod scroll;
mod tables;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    pets::register(r);
    riding::register(r);
    scroll::register(r);
}

/// The code of the first of `refusals` that applies.
fn first_of<const N: usize>(refusals: [(bool, u16); N]) -> Result<(), u16> {
    let refusal = refusals.into_iter().find(|(applies, _)| *applies);
    refusal.map_or(Ok(()), |(_, code)| Err(code))
}
