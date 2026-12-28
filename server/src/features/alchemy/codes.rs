//! The codes a refusal carries, `{2, code}` [F OpenVSRO, 3fd41c714]; the client
//! has a text for each but the first, and they are named after its keys.

/// The item can have no more blue values.
pub(super) const NO_ROOM: u16 = 2;
/// A slot named for the fuse is empty.
pub(super) const NOTHING_THERE: u16 = 3;
pub(super) const EQUIPMENT_NOT_LOADED: u16 = 0x5406;
/// Or no stone.
pub(super) const ELIXIR_NOT_LOADED: u16 = 0x5407;
pub(super) const ONLY_EQUIPMENT: u16 = 0x5408;
/// The elixir is for another kind of equipment.
pub(super) const ELIXIR_MISMATCH: u16 = 0x5409;
/// The powder is for equipment of another degree.
pub(super) const DEGREE_MISMATCH: u16 = 0x540A;
/// The item takes no elixir, or it has the highest plus there is.
pub(super) const CANT_BE_REINFORCED: u16 = 0x540F;
pub(super) const NO_REINFORCE_STUFF: u16 = 0x5410;
/// A second item of its kind, or a second fuse while one waits.
pub(super) const LOADED_TWICE: u16 = 0x5412;
pub(super) const NO_ITEM_LOADED: u16 = 0x5413;
pub(super) const INVALID_SLOT: u16 = 0x5414;
/// The stone is for equipment of another degree or another kind.
pub(super) const STONE_MISMATCH: u16 = 0x5421;
/// The item has as much of the value as a stone can give it.
pub(super) const MAGIC_STONE_MAX: u16 = 0x5422;
/// The item needs more of "Immortal" than it has of "Astral".
pub(super) const ASTRAL_ABOVE_IMMORTAL: u16 = 0x5424;
/// Only an honor item can be repaired once more.
pub(super) const NO_HONOR_ITEM: u16 = 0x5425;

/// The codes of taking apart (0xB157) and of making a stone (0xB155) [F OpenVSRO,
/// e404152d5]. No slot is named.
pub(super) const NOTHING_NAMED: u16 = 0x5810;
/// The named slot is none of the bag.
pub(super) const NO_BAG_SLOT: u16 = 0x5811;
/// What is named is not what this takes.
pub(super) const WRONG_KIND: u16 = 0x5806;
pub(super) const AVATAR: u16 = 0x5816;
pub(super) const NASRUN: u16 = 0x5817;
/// The equipment cannot be repaired.
pub(super) const UNREPAIRABLE: u16 = 0x5813;
/// The equipment was reinforced.
pub(super) const REINFORCED: u16 = 0x5815;
pub(super) const MORE_THAN_ONE: u16 = 0x5812;
pub(super) const NOT_ENOUGH_RONDO: u16 = 0x5807;
pub(super) const NO_ROOM_IN_THE_BAG: u16 = 0x5808;
/// No stack has enough of an element that the tablet takes.
pub(super) const NOT_ENOUGH_ELEMENTS: u16 = 0x5809;
/// The character is busy with something else.
pub(super) const BUSY: u16 = 0x5814;
/// Nothing is known of what would come of it.
pub(super) const NOT_POSSIBLE: u16 = 2;
