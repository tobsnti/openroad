//! A quest for kills of characters in the shrines.

use packets::agent::ingame::CharacterDied;

use super::{take, with_givers};
use crate::features::quest::journal::Journals;
use crate::features::testing::fight::died;
use crate::features::testing::transport::{add_suits, SUITS};
use crate::features::testing::{character, shard};
use crate::outfit::SUIT_SLOT;
use crate::quests::tests::given_a_war;
use crate::store::Item;

/// Hero is to kill traders and hunters, and kills Kiro, who is of `level` and wears `suit`, in
/// `region`. How many count then.
fn counted(region: u16, level: u8, suit: Option<u32>) -> u32 {
    let mut refdata = with_givers(given_a_war());
    add_suits(&mut refdata);
    let cast = ["Hero", "Kiro"].map(|name| character(name, 350.0, 1419.0));
    let (mut world, cast) = shard(refdata, |_| {}, cast.to_vec());
    let ((session, hero), (_, kiro)) = (cast[0], cast[1]);
    take(&mut world, session);

    let fallen = &mut world.player_mut(kiro).unwrap().character;
    fallen.position.region = region;
    fallen.level = level;
    let suit = suit.map(|suit| Item::one(SUIT_SLOT, suit));
    fallen.equipment = suit.into_iter().collect();
    died(&mut world, kiro, hero, CharacterDied::JOB);

    let hero = world.player(hero).unwrap().character.id;
    let journal = world.state::<Journals>().0.get(hero).unwrap();
    journal.taken[&5].get(&1).copied().unwrap_or(0)
}

/// Who dies counts in the suit of a job that the quest names, from its level on, and in the
/// shrines and the hall in front of them.
#[test]
fn a_character_counts_by_its_suit_its_level_and_where_it_dies() {
    let [trader, thief, hunter] = SUITS.map(Some);
    for (region, level, suit, count) in [
        (0x800A, 105, trader, 1),
        (0x8010, 120, hunter, 1),
        (0x8009, 105, trader, 0),
        (25000, 105, trader, 0),
        (0x800A, 104, trader, 0),
        (0x800A, 105, thief, 0),
        (0x800A, 105, None, 0),
    ] {
        let counts = counted(region, level, suit);
        assert_eq!(counts, count, "{region:#x} {level} {suit:?}");
    }
}
