use crate::world::Phase;

/// The phases of a session in which a handler is called.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Phases(u8);

impl Phases {
    pub const TITLE: Phases = Phases(1);
    pub const LOBBY: Phases = Phases(1 << 1);
    pub const JOINING: Phases = Phases(1 << 2);
    pub const TELEPORTING: Phases = Phases(1 << 3);
    pub const GAME: Phases = Phases(1 << 4);
    pub const LOADING: Phases = Phases(1 << 5);
    /// All of the above. A closed session's frames reach no handler.
    pub const ANY: Phases = Phases(0b11_1111);

    pub(super) fn contain(self, phase: Phase) -> bool {
        let one = match phase {
            Phase::Title => Phases::TITLE,
            Phase::Loading(_) => Phases::LOADING,
            Phase::Lobby(_) => Phases::LOBBY,
            Phase::Joining { .. } => Phases::JOINING,
            Phase::Teleporting { .. } => Phases::TELEPORTING,
            Phase::Game { .. } => Phases::GAME,
            Phase::Closed => return false,
        };
        self.0 & one.0 != 0
    }
}
