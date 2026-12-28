//! The layers of the world: places with the same region and coordinates that are
//! nowhere near each other.
//!
//! Idea: a group that has a dungeon to itself is in a layer of its own. Which
//! layer a place is in is a part of it ([`Position::layer`]), and only two things
//! know what that means: two layers are infinitely far apart
//! ([`crate::walk::distance`]), and each has its own squares for the sight
//! ([`crate::sight::square`]). Whoever asks how far it is or who sees whom needs to
//! know nothing of layers (ADR 0019).
//!
//! [`Position::layer`]: crate::store::Position::layer

/// A layer. The default is the world that all share.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Layer(u32);

impl Layer {
    /// The world that all share: whoever is in no copy of anything is there.
    pub const SHARED: Layer = Layer(0);

    /// Copy `copy` of the world `world` of the user's `gameworlddata.txt`, both
    /// counted from 1.
    pub fn copy(world: u16, copy: u16) -> Layer {
        Layer(u32::from(copy) << 16 | u32::from(world))
    }

    /// The world that it is a copy of.
    pub(crate) fn world(self) -> Option<u16> {
        (self != Layer::SHARED).then_some(self.0 as u16)
    }

    /// The layer as a client is told it: the world in the low half and which copy
    /// of it that is in the high one [F OpenVSRO, e404152d5]. The world that all
    /// share is the first one, `INS_DEFAULT`, which has one copy: 0x00010001 in
    /// every captured record of a party's member [V capture, peer vSRO].
    pub(crate) fn told(self) -> u32 {
        match self {
            Layer::SHARED => 0x0001_0001,
            Layer(copy) => copy,
        }
    }
}
