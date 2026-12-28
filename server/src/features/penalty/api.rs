//! What the program may use of this feature (ADR 0016). The other modules need nothing of it: the
//! registrar asks it ([`crate::registrar::Registrar::bars_request`]).

pub use super::{punish, Penalty};
