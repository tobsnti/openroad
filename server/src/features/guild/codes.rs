//! The codes a refusal carries, `{2, code}` [F OpenVSRO, 3fd41c714]; most are
//! named after the client's text keys for them.

/// Who asked is in no guild any more by the yes.
pub(super) const NO_GUILD: u16 = 2;
/// The character has not selected that NPC, or it is not there for guilds, or
/// not near.
pub(super) const WRONG_NPC: u16 = 3;
/// The target is dead. For a union too: it is not in the game, or is asked
/// something already.
pub(super) const INVALID_TARGET: u16 = 3;
/// Who shall be the master is it already.
pub(super) const MASTER_ALREADY: u16 = 3;
/// A gift of no points.
pub(super) const NOTHING_GIVEN: u16 = 2;
/// A war on terms the client does not offer.
pub(super) const NO_SUCH_TERMS: u16 = 2;
/// The guild fights no such war.
pub(super) const NO_SUCH_WAR: u16 = 2;
pub(super) const WAR_ON_ONESELF: u16 = 3;
/// The guild, or who gives, would have more points than the original counts.
pub(super) const TOO_MANY_POINTS: u16 = 2;
/// The mercenaries have two abilities, or none to lose.
pub(super) const ABILITIES_STAY: u16 = 2;
/// There is a crest already, or none to delete.
pub(super) const CREST_STAYS: u16 = 2;
/// The client has no text for it.
pub(super) const NO_GUILD_FOR_CREST: u16 = 0x18BA;
pub(super) const TOO_LOW_FOR_CREST: u16 = 0x18BB;
/// Only the master of a guild uses the item, and only if the guild's level is high enough.
pub(super) const NOT_QUALIFIED: u16 = 0x18BC;
pub(super) const NO_UNION_FOR_CREST: u16 = 0x18BD;
/// The target has an occupation: a trade, a stall, an NPC.
pub(super) const TARGET_BUSY: u16 = 0x4C06;
pub(super) const TOO_LOW_CREATOR_LEVEL: u16 = 0x4C0A;
pub(super) const NOT_ENOUGH_GOLD: u16 = 0x4C0C;
/// The client has no text for it.
pub(super) const NOT_IN_A_GUILD: u16 = 0x4C0D;
/// Who asked has left the game by the yes.
pub(super) const CANT_FIND_INVITER: u16 = 0x4C0E;
pub(super) const TIMEOUT: u16 = 0x4C10;
pub(super) const EXISTING_MEMBER: u16 = 0x4C12;
pub(super) const MEMBER_FULL: u16 = 0x4C13;
pub(super) const JOIN_GUILD_REFUSED: u16 = 0x4C16;
pub(super) const WAR_REFUSED: u16 = 0x4C16;
/// The target, or who founds a guild, is in one already.
pub(super) const MEMBER_OF_ANOTHER_GUILD: u16 = 0x4C17;
pub(super) const INVALID_NAME_LENGTH: u16 = 0x4C18;
pub(super) const NAME_NOT_ALLOWED: u16 = 0x4C19;
pub(super) const SAME_NAME_EXISTS: u16 = 0x4C1A;
pub(super) const NO_SUCH_MEMBER: u16 = 0x4C1D;
/// Only the master may, or who has the right for it.
pub(super) const PERMISSION_DENIED: u16 = 0x4C1E;
pub(super) const CANT_EXPEL_MASTER: u16 = 0x4C1F;
pub(super) const HIGHEST_LEVEL: u16 = 0x4C21;
pub(super) const INVALID_NOTICE_TITLE: u16 = 0x4C22;
pub(super) const INVALID_NOTICE_TEXT: u16 = 0x4C23;
/// The target is not the master of its guild.
pub(super) const TARGET_PERMISSION_DENIED: u16 = 0x4C24;
pub(super) const CANT_FIND_TARGET_GUILD: u16 = 0x4C25;
pub(super) const CANT_ALLY_TO_OWN_GUILD: u16 = 0x4C26;
/// The guild of the target is in a union, whichever that is.
pub(super) const TARGET_GUILD_HAS_UNION: u16 = 0x4C28;
pub(super) const UNION_FULL: u16 = 0x4C29;
pub(super) const TOO_LOW_FOR_UNION: u16 = 0x4C2A;
pub(super) const TARGET_TOO_LOW_FOR_UNION: u16 = 0x4C2B;
/// The client has no text for it, nor for the next two.
pub(super) const JOIN_UNION_REFUSED: u16 = 0x4C2E;
/// The guild is in no union.
pub(super) const NO_UNION: u16 = 0x4C2F;
/// The guild that shall go is not in the union.
pub(super) const NOT_IN_THE_UNION: u16 = 0x4C30;
pub(super) const NOT_ENOUGH_GOLD_TO_RISE: u16 = 0x4C31;
/// The guild has too few for the next level, or a member for its gift.
pub(super) const NOT_ENOUGH_POINTS: u16 = 0x4C32;
/// The master was in the game in the last 45 days, or is.
pub(super) use packets::agent::guild_leadership::GUILD_ELECTION_NOT_VOTE_TIME as MASTER_WAS_THERE;
pub(super) const CANT_EXPEL_ONESELF: u16 = 0x4C36;
/// The client has no text for it.
pub(super) const ELECTION_RUNS: u16 = 0x4C37;
/// Who is on the list of an election stays in the guild until it is over.
pub(super) const CANT_LEAVE_ELECTION: u16 = 0x4C38;
pub(super) const CANT_EXPEL_FROM_ELECTION: u16 = 0x4C39;
pub(super) const AT_WAR_ALREADY: u16 = 0x4C3A;
/// The target left a guild less than three days ago.
pub(super) const PENALTY: u16 = 0x4C3D;
pub(super) const TOO_MANY_WARS: u16 = 0x4C3E;
pub(super) const TARGET_HAS_TOO_MANY_WARS: u16 = 0x4C3F;
pub(super) const WAR_IN_THE_UNION: u16 = 0x4C41;
pub(super) const CANT_ALLY_TO_ENEMY: u16 = 0x4C42;
/// Who declares the war has less than that. Who shall take it on is told of any gold
/// ([`NOT_ENOUGH_GOLD`]).
pub(super) const CANT_LAY_DOWN_STAKE: u16 = 0x4C43;
pub(super) const CANT_DISBAND_AT_WAR: u16 = 0x4C46;
/// Who asks for the storage has it open. The client has no text for it.
pub(super) const STORAGE_OPEN_ALREADY: u16 = 0x4C47;
/// A member has the storage open.
pub(super) use packets::agent::guild_storage::GUILD_STORAGE_IN_USE as STORAGE_IN_USE;
/// Who closes the storage does not have it open. The client has no text for it.
pub(super) const STORAGE_NOT_OPEN: u16 = 0x4C49;
/// The guild has no storage yet.
pub(super) const TOO_LOW_FOR_STORAGE: u16 = 0x4C4A;
/// So many members may talk to the union, and no more.
pub(super) const UNION_CHAT_FULL: u16 = 0x4C4B;
/// Who has the storage open would lose the right for it.
pub(super) const RIGHT_IN_USE: u16 = 0x4C4C;
pub(super) const NICKNAME_NOT_ALLOWED: u16 = 0x4C4D;
/// The client has no text for it.
pub(super) const TOO_LOW_FOR_NICKNAMES: u16 = 0x4C51;
/// For the abilities of the mercenaries.
pub(super) const TOO_LOW_FOR_ABILITIES: u16 = 0x4C52;
pub(super) const HAS_THE_ABILITY: u16 = 0x4C54;
/// The target wears the suit of a job.
pub(super) const TARGET_IN_SUIT: u16 = 0x4C56;
pub(super) const FOUNDER_IN_SUIT: u16 = 0x4C57;
/// The guild is in the war for a fortress.
pub(super) const CANT_HAND_OVER_IN_SIEGE: u16 = 0x4C5D;
/// Our client has no text for it: its field takes no more than the highest stake.
pub(super) const STAKE_TOO_HIGH: u16 = 0x4C5E;
/// The master of the other guild is not in the game, or too far away.
pub(super) const MASTER_NOT_NEAR: u16 = 0x4C60;
pub(super) const CANT_DISBAND_WITH_FORTRESS: u16 = 0x4C70;
// The rest up to 0x4C77: the guild, or the other one, is in the war for a fortress.
pub(super) const CANT_INVITE_IN_SIEGE: u16 = 0x4C71;
pub(super) const CANT_LEAVE_IN_SIEGE: u16 = 0x4C72;
pub(super) const CANT_EXPEL_IN_SIEGE: u16 = 0x4C73;
/// The guild has applied for the war for a fortress, which need not have begun.
pub(super) const CANT_DISBAND_APPLICANT: u16 = 0x4C74;
pub(super) const CANT_ALLY_IN_SIEGE: u16 = 0x4C75;
pub(super) const CANT_LEAVE_UNION_IN_SIEGE: u16 = 0x4C76;
pub(super) const CANT_EXPEL_GUILD_IN_SIEGE: u16 = 0x4C77;

// Those of 0xB106 and 0xB107.
/// The client has no text for it.
pub(super) const NO_SUCH_ELECTION: u16 = 0x5006;
/// Who votes, or whom it votes for.
pub(super) const NOT_ON_THE_LIST: u16 = 0x5008;

/// A line to the union of who is in no guild, in 0xB025.
pub(super) const NO_GUILD_TO_TALK_TO: u16 = 0x200B;
pub(super) const NO_UNION_TO_TALK_TO: u16 = 0x200C;
/// The member has not the right to talk to the union.
pub(super) const UNION_CHAT_DENIED: u16 = 0x200E;
