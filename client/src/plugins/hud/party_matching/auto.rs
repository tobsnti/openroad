//! The auto search of the party board: which entries it asks, and in what order.
//!
//! Idea: the original has no packet of its own for this. It takes the entries of the
//! page on the board that fit what the player wants, ten at most, and sends the
//! usual request to join to the first one. A no, no reply or an error sends the next
//! request, a yes ends the search [F OpenVSRO, e404152d5: CIFPartyMatchAuto::OnStartButton,
//! SGInterfaceAutoMatchQueue::ProcessNext]. So the queue is a list of match numbers, and the
//! answers of the server are what moves it.

use std::collections::VecDeque;

use packets::agent::party::PartyMatchEntry;

/// How many entries one search asks at most.
pub const MAX_ASKED: usize = 10;

/// What the player wants of a party.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wish {
    pub purpose: u8,
    /// The race of the leader, `None` for any.
    pub race: Option<u8>,
    /// The party mode, all three bits, which an entry has to carry exactly.
    pub setup: u8,
    /// The level of the player.
    pub level: u8,
}

impl Wish {
    fn fits(&self, entry: &PartyMatchEntry) -> bool {
        entry.purpose == self.purpose
            && entry.setup == self.setup
            && self.race.is_none_or(|race| entry.race_type == race)
            && (entry.level_min..=entry.level_max).contains(&self.level)
    }

    /// The numbers of the entries of `page` that fit, in the order of the page.
    pub fn pick(&self, page: &[&PartyMatchEntry]) -> Vec<u32> {
        page.iter()
            .filter(|entry| self.fits(entry))
            .take(MAX_ASKED)
            .map(|entry| entry.number)
            .collect()
    }
}

/// The entries a search has still to ask.
#[derive(Debug, Default)]
pub struct AutoQueue {
    waiting: VecDeque<u32>,
    /// A request is out, and its answer is not in.
    asked: bool,
}

impl AutoQueue {
    pub fn new(numbers: Vec<u32>) -> Self {
        Self {
            waiting: numbers.into(),
            asked: false,
        }
    }

    /// Whether a search is under way.
    pub fn is_active(&self) -> bool {
        self.asked
    }

    /// The entry to ask next, `None` when the search is through.
    pub fn next_entry(&mut self) -> Option<u32> {
        let number = self.waiting.pop_front();
        self.asked = number.is_some();
        number
    }

    /// Ends the search.
    pub fn stop(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use packets::agent::party::PARTY_PURPOSE_HUNTING;

    fn entry(number: u32) -> PartyMatchEntry {
        PartyMatchEntry {
            number,
            registered_at: 0,
            master_name: String::new(),
            race_type: 0,
            member_count: 1,
            setup: 0,
            purpose: PARTY_PURPOSE_HUNTING,
            level_min: 1,
            level_max: 140,
            title: String::new(),
        }
    }

    const WISH: Wish = Wish {
        purpose: PARTY_PURPOSE_HUNTING,
        race: None,
        setup: 0,
        level: 50,
    };

    fn picked(wish: &Wish, page: &[PartyMatchEntry]) -> Vec<u32> {
        let rows: Vec<&PartyMatchEntry> = page.iter().collect();
        wish.pick(&rows)
    }

    /// Each of the four things a wish names keeps an entry out when it differs.
    #[test]
    fn an_entry_has_to_fit_purpose_mode_race_and_level() {
        let page = [
            entry(1),
            PartyMatchEntry {
                purpose: 2,
                ..entry(2)
            },
            PartyMatchEntry {
                setup: 1,
                ..entry(3)
            },
            PartyMatchEntry {
                race_type: 1,
                ..entry(4)
            },
            PartyMatchEntry {
                level_min: 51,
                ..entry(5)
            },
            PartyMatchEntry {
                level_max: 49,
                ..entry(6)
            },
            PartyMatchEntry {
                level_min: 50,
                level_max: 50,
                ..entry(7)
            },
        ];
        assert_eq!(picked(&WISH, &page), [1, 4, 7]);

        let europe = Wish {
            race: Some(1),
            ..WISH
        };
        assert_eq!(picked(&europe, &page), [4]);
    }

    /// The first ten that fit are asked, in the order of the page.
    #[test]
    fn at_most_ten_are_asked_in_the_order_of_the_page() {
        let page: Vec<PartyMatchEntry> = (1..=12).rev().map(entry).collect();
        let numbers = picked(&WISH, &page);
        assert_eq!(numbers, [12, 11, 10, 9, 8, 7, 6, 5, 4, 3]);
    }

    /// A no sends the next one, and the end of the list ends the search.
    #[test]
    fn the_answers_move_the_queue_on_until_it_is_through() {
        let mut queue = AutoQueue::new(vec![7, 8]);
        assert!(!queue.is_active());

        assert_eq!(queue.next_entry(), Some(7));
        assert!(queue.is_active());
        assert_eq!(queue.next_entry(), Some(8));
        assert_eq!(queue.next_entry(), None);
        assert!(!queue.is_active());
    }

    /// A yes ends it at once, with entries still waiting.
    #[test]
    fn a_stopped_queue_asks_nobody() {
        let mut queue = AutoQueue::new(vec![7, 8]);
        queue.next_entry();
        queue.stop();
        assert!(!queue.is_active());
        assert_eq!(queue.next_entry(), None);
    }

    /// Nothing fits: nothing is asked.
    #[test]
    fn a_page_without_a_fitting_entry_asks_nobody() {
        let page = [PartyMatchEntry {
            purpose: 3,
            ..entry(1)
        }];
        let mut queue = AutoQueue::new(picked(&WISH, &page));
        assert_eq!(queue.next_entry(), None);
        assert!(!queue.is_active());
    }
}
