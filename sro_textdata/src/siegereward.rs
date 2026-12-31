//! What the war for the fortresses brings those who fight in it: three tables of the vSRO
//! server's shard database, which the client's `textdata` does not hold (as those of
//! [`crate::nest`]). What the server does with each column is [F OpenVSRO, e404152d5].

use crate::Row;

/// `_RefSiegeFortressRewards`: what a guild gets for a fortress that it holds after the war.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Row)]
#[row(files = ["refsiegefortressrewards.tsv"], columns = 5, service)]
pub struct RefSiegeFortressReward {
    pub fortress_id: u32,
    /// 1 for an item, which its master gets; 5 for SP-EXP, which everybody of it gets who is there.
    pub kind: u8,
    /// The item's row in `itemdata`, or how many times the EXP of a monster of its level a
    /// character gets.
    pub value: u32,
    /// How many of the item.
    pub count: u16,
}

/// `_RefSiegeQuest`: a deed in the war, done with the last of so many that a character destroys
/// or kills.
#[derive(Debug, Clone, PartialEq, Eq, Row)]
#[row(files = ["refsiegequest.tsv"], columns = 6, service)]
pub struct RefSiegeQuest {
    pub id: u32,
    /// `KILL_GUARD_10`.
    pub codename: String,
    /// Of what: 1 towers, 2 gates, 3 hearts, 4 flags, 5 command posts, 6 guards, 7 characters.
    pub kind: u8,
    pub count: u8,
    /// Whether the character's count goes on, to the next deed of the kind. It starts again
    /// otherwise.
    pub goes_on: bool,
}

/// `_RefSiegeQuestReward`: what a deed brings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Row)]
#[row(files = ["refsiegequestreward.tsv"], columns = 5, service)]
pub struct RefSiegeQuestReward {
    /// The id of the [`RefSiegeQuest`].
    pub quest: u32,
    /// 1 for an item, 2 for SP-EXP.
    pub kind: u8,
    /// The item's row in `itemdata`.
    pub item: u32,
    /// How many of the item, or how many times the EXP of a monster of its level a character gets.
    pub value: u32,
}
