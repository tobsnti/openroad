//! The codes a refusal carries, `{2, code}` [F OpenVSRO, e404152d5]; most are named after
//! the client's text keys for them.

/// The entry on the board is another academy's, or is gone.
pub(super) const NOT_ONES_ENTRY: u16 = 2;
/// Who applies for an entry has applied for another, and has no answer yet.
pub(super) const APPLIES_ALREADY: u16 = 2;
/// The target is no character in the game, is dead, or is oneself, or its level is too
/// high for a member. Also who ends an academy, or asks others into it, has none.
pub(super) const INVALID_TARGET: u16 = 3;
/// The character has not selected that NPC, or it keeps no warehouse, or is not near.
pub(super) const WRONG_NPC: u16 = 3;
/// The leader does not graduate, and an apprentice has one of five opinions.
pub(super) const LEADER_OR_NO_OPINION: u16 = 5;
/// The target has an occupation: a trade, a stall, an NPC. The client has no text for
/// it, nor for the next but two.
pub(super) const TARGET_BUSY: u16 = 0x6806;
pub(super) const TOO_LOW_LEVEL: u16 = 0x6809;
pub(super) const NOT_ENOUGH_GOLD: u16 = 0x680A;
pub(super) const NO_ACADEMY: u16 = 0x680B;
/// Who asked, or whom an application goes to, is not in the game. The client has no text for
/// it.
pub(super) const CANT_FIND_LEADER: u16 = 0x680C;
/// Who applied has left the game by the yes. The client has no text for it.
pub(super) const CANT_FIND_APPLICANT: u16 = 0x680D;
/// The client has no text for it.
pub(super) const TIMEOUT: u16 = 0x680E;
pub(super) const MEMBER_ALREADY: u16 = 0x680F;
pub(super) const GUARDIANS_FULL: u16 = 0x6810;
pub(super) const INVITE_REFUSED: u16 = 0x6811;
/// The target, or who founds an academy, is in one already.
pub(super) const IN_ANOTHER_ACADEMY: u16 = 0x6812;
pub(super) const NO_SUCH_MEMBER: u16 = 0x6815;
/// Only the leader may, or only the others.
pub(super) const NOT_FOR_THIS_ROLE: u16 = 0x6816;
pub(super) const INVALID_NOTICE: u16 = 0x6817;
/// An apprentice graduates from level 40 on, and a guardian from 60 on.
pub(super) const TOO_LOW_TO_GRADUATE: u16 = 0x681A;
/// The target left an academy a day ago or less, or three as a guardian.
pub(super) const LEFT_LATELY: u16 = 0x681E;
/// The leader expelled an apprentice less than a day ago.
pub(super) const EXPELLED_LATELY: u16 = 0x681F;
/// The member that shall go came less than a day ago.
pub(super) const TOO_NEW_TO_EXPEL: u16 = 0x6820;
/// Who wants to leave came less than a day ago.
pub(super) const TOO_NEW_TO_LEAVE: u16 = 0x6821;
/// The leader has nobody graduate who has just the level for it.
pub(super) const MAY_DECIDE_ITSELF: u16 = 0x6822;
/// Who puts up an entry wears the suit of a job.
pub(super) const WEARS_A_SUIT: u16 = 0x6823;
/// Who puts up, changes or takes down an entry is in no academy.
pub(super) const IN_NO_ACADEMY: u16 = 0x6824;
/// The academy has an entry on the board already.
pub(super) const HAS_ENTRY: u16 = 0x6825;
pub(super) const NO_ENTRY: u16 = 0x6826;
/// The leader has not answered another application for the entry yet. The client has no text
/// for it.
pub(super) const ENTRY_IS_ASKED: u16 = 0x6827;
pub(super) const APPRENTICES_FULL: u16 = 0x6828;
/// No member is thrown out while the academy has an entry on the board.
pub(super) const ENTRY_IS_UP: u16 = 0x6829;
/// The entry looks for others than who applies.
pub(super) const OTHERS_SOUGHT: u16 = 0x682A;

/// A line to the academy of who is in none, in 0xB025.
pub(super) const NO_ACADEMY_TO_TALK_TO: u16 = 0x200F;
