//! The codes a refusal carries, `{2, code}` [F OpenVSRO, 3fd41c714]; most are
//! named after the client's text keys for them.

/// The character does not talk to that NPC, or it is not there for guilds.
pub(super) const WRONG_NPC: u16 = 3;
pub(super) const TOO_LOW_CREATOR_LEVEL: u16 = 0x4C0A;
pub(super) const NOT_ENOUGH_GOLD: u16 = 0x4C0C;
/// Who founds a guild is in one already.
pub(super) const MEMBER_OF_ANOTHER_GUILD: u16 = 0x4C17;
pub(super) const INVALID_NAME_LENGTH: u16 = 0x4C18;
pub(super) const NAME_NOT_ALLOWED: u16 = 0x4C19;
pub(super) const SAME_NAME_EXISTS: u16 = 0x4C1A;
/// Only the master may.
pub(super) const PERMISSION_DENIED: u16 = 0x4C1E;
