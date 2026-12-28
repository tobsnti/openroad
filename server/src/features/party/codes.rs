//! The codes a refusal carries, `{2, code}` [F OpenVSRO, 3fd41c714]; most are
//! named after the client's text keys for them.

/// An entry on the board keeps the setup it was put up with.
pub(super) const ENTRY_HAS_OTHER_SETUP: u16 = 5;
/// The target, or who applies, has another occupation: a trade, a stall, an NPC.
pub(super) const BUSY: u16 = 0x2C06;
/// A full party needs no entry on the board.
pub(super) const ALREADY_FULL: u16 = 0x2C08;
pub(super) const TOO_LOW_CREATOR_LEVEL: u16 = 0x2C0A;
pub(super) const CANT_FIND_PARTY: u16 = 0x2C0D;
pub(super) const CANT_FIND_CREATOR: u16 = 0x2C0E;
/// The applicant has left the game.
pub(super) const INVALID_USER: u16 = 0x2C0F;
pub(super) const TIMEOUT: u16 = 0x2C10;
pub(super) const EXISTING_MEMBER: u16 = 0x2C12;
/// The party is full, with shared experience and without.
pub(super) const FULL_SHARED: u16 = 0x2C13;
pub(super) const FULL: u16 = 0x2C14;
pub(super) const MEMBER_OF_ANOTHER_PARTY: u16 = 0x2C18;
/// The party has an entry already.
pub(super) const RECORD_AGAIN: u16 = 0x2C1B;
/// There is no such entry, or it is not the asker's.
pub(super) const CANT_FIND_ENTRY: u16 = 0x2C1C;
/// The party's leader may, or who put the entry up.
pub(super) const NOT_LEADER: u16 = 0x2C1D;
/// The entry looks for other levels than the applicant's.
pub(super) const OUT_OF_LEVEL: u16 = 0x2C1E;
/// The character is asked into a party, founds one or applies for one, or the
/// entry has an applicant.
pub(super) const ALREADY_ASKED: u16 = 0x2C1F;
/// The setup is not the party's, or not its entry's.
pub(super) const OTHER_SETUP: u16 = 0x2C20;
/// The party, or the purpose of the entry, is not for who wears such a suit, or none.
pub(super) const WRONG_JOB: u16 = 0x2C23;
/// The asker is asked into a party, founds one, or has an entry alone.
pub(super) const RECORD_DUPLICATE: u16 = 0x2C24;
/// The target has an entry on the board.
pub(super) const HAS_ENTRY: u16 = 0x2C25;
/// The suit of a job stays as it is, on or off, in a party and with an entry on the board
/// [F OpenVSRO, e404152d5].
pub(super) const IN_PARTY: u16 = 0x18A0;
