//! What a character calls to its side: a COS, as the original has it. So far the
//! horse. A scroll calls it (0x704C), and its user sits in the saddle at once.
//!
//! A horse is there only under its rider ([`Mount`]): who gets off sends it
//! away, as in the capture of the vSRO server, and nothing of it is stored. It
//! comes along to another place, but a client that leaves loses it
//! [F OpenVSRO, 3fd41c714].
//!
//! Transporters and pets are missing.
//!
//! [`Mount`]: crate::mount::Mount

mod riding;
mod scroll;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    riding::register(r);
    scroll::register(r);
}
