//! What a guild of each level has room for, and what the next level costs.
//!
//! No packet carries these numbers. The original's client has them in a table of its own, the same
//! as its server's `[F OpenVSRO, e404152d5]`. They are here to be shown: the server decides.

/// The numbers of one level.
#[derive(Debug, PartialEq, Eq)]
pub struct GuildLevel {
    /// How many members the guild has room for.
    pub members: u8,
    /// What the next level costs; nothing for the highest, which has no next.
    pub next: Option<Price>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Price {
    /// Out of the master's purse.
    pub gold: u32,
    /// Out of what the guild has.
    pub points: u32,
}

const LEVELS: [GuildLevel; 5] = [
    GuildLevel::new(15, Some((3_000_000, 5_400))),
    GuildLevel::new(20, Some((9_000_000, 50_400))),
    GuildLevel::new(25, Some((15_000_000, 135_000))),
    GuildLevel::new(35, Some((21_000_000, 378_000))),
    GuildLevel::new(50, None),
];

impl GuildLevel {
    const fn new(members: u8, next: Option<(u32, u32)>) -> Self {
        let next = match next {
            Some((gold, points)) => Some(Price { gold, points }),
            None => None,
        };
        Self { members, next }
    }

    /// The level `number`; `None` if guilds have no such level.
    pub fn of(number: u8) -> Option<&'static Self> {
        LEVELS.get(usize::from(number.checked_sub(1)?))
    }
}
