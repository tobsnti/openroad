//! The tickets with which the gateway hands its clients over to the world.

use std::collections::hash_map::Entry;
use std::collections::HashMap;

use rand_core::{OsRng, RngCore};

use crate::store::AccountId;
use crate::world::LOGIN_STEPS;

/// What the gateway hands over for one login: whose it is, under which name.
pub(crate) struct Ticket {
    pub account: AccountId,
    pub username: String,
}

/// The tickets that nobody has used yet, by their tokens, each with the step it
/// ends at.
#[derive(Default)]
pub(crate) struct Tickets(HashMap<u32, (Ticket, u64)>);

impl Tickets {
    /// The token of `ticket`, good for [`LOGIN_STEPS`] from the step `now` on.
    /// The tickets that have ended are let go of.
    pub fn issue(&mut self, ticket: Ticket, now: u64) -> u32 {
        self.0.retain(|_, (_, end)| now < *end);
        loop {
            let token = OsRng.next_u32();
            if let Entry::Vacant(slot) = self.0.entry(token) {
                slot.insert((ticket, now + LOGIN_STEPS));
                return token;
            }
        }
    }

    /// The ticket of `token`, if it is still good at the step `now`. It is gone
    /// with that.
    pub fn take(&mut self, token: u32, now: u64) -> Option<Ticket> {
        let (ticket, end) = self.0.remove(&token)?;
        (now < end).then_some(ticket)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whoever logs in at the gateway and never comes leaves nothing behind.
    #[test]
    fn tickets_that_nobody_uses_do_not_pile_up() {
        let mut tickets = Tickets::default();
        for now in 0..3 * LOGIN_STEPS {
            let (account, username) = (AccountId(1), "Ann".to_owned());
            tickets.issue(Ticket { account, username }, now);
        }
        assert_eq!(tickets.0.len() as u64, LOGIN_STEPS);
    }
}
