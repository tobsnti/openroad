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
