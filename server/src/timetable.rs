//! What comes round every day at set times, by the server's clock in UTC. The original keeps
//! these times in the schedule of its shard [F OpenVSRO, e404152d5].
//!
//! Idea: a table in `server/data/` says when a period starts and for how long it goes on. At
//! first it is only announced, and what it is for opens half an hour later. Nothing here has a
//! state: what is open, and what was or will be, follows from the moment that is asked about.

pub(crate) const DAY: u64 = 24 * 60 * 60;

/// How long a period is only announced, in seconds: what the original does with a row that
/// says nothing else, and none does [F OpenVSRO, e404152d5] [V Shard, _Schedule.Param].
pub(crate) const NOTICE: u64 = 30 * 60;

/// What `hh:mm` is in seconds after midnight. A mistake in it panics, as in [`crate::tsv`].
pub(crate) fn time_of_day(text: &str) -> u64 {
    let number = |text: &str| text.parse::<u64>().expect("a number");
    let (hour, minute) = text.split_once(':').expect("a time of day is hh:mm");
    number(hour) * 3600 + number(minute) * 60
}

/// A period of every day.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Period {
    /// When what it is for opens, in seconds after midnight.
    opens: u64,
    /// How long that is open, in seconds.
    lasts: u64,
}

impl Period {
    /// The period that starts at `start`, in seconds after midnight, and is over `length`
    /// seconds later.
    pub(crate) fn new(start: u64, length: u64) -> Period {
        Period {
            opens: (start + NOTICE) % DAY,
            lasts: length - NOTICE,
        }
    }

    /// As two columns of a table have it: the start as `hh:mm`, and the length in seconds. A
    /// mistake in it panics, as in [`crate::tsv`].
    pub(crate) fn read(start: &str, length: &str) -> Period {
        Period::new(time_of_day(start), length.parse().expect("a number"))
    }

    /// The last time it opened, as seen from the moment `unix`.
    fn last(self, unix: u64) -> Opening {
        let since = (unix % DAY + DAY - self.opens) % DAY;
        let from = unix - since;
        let until = from + self.lasts;
        Opening { from, until }
    }
}

/// One time that something is open, in seconds since 1970.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Opening {
    pub(crate) from: u64,
    pub(crate) until: u64,
}

/// The periods of one thing, at least one.
#[derive(Clone, Debug)]
pub(crate) struct Timetable(pub(crate) Vec<Period>);

impl Timetable {
    /// The last opening that began by the moment `unix`. It may be over.
    pub(crate) fn last(&self, unix: u64) -> Opening {
        let last = self.0.iter().map(|period| period.last(unix));
        let last = last.max_by_key(|opening| opening.from);
        last.expect("a timetable has a period")
    }

    /// When the next opening after the moment `unix` begins.
    pub(crate) fn next(&self, unix: u64) -> u64 {
        let next = self.0.iter().map(|period| period.last(unix).from + DAY);
        next.min().expect("a timetable has a period")
    }

    /// Whether it is open at the moment `unix`.
    pub(crate) fn is_open(&self, unix: u64) -> bool {
        unix < self.last(unix).until
    }

    /// One period alone, which started `minutes` ago and goes on for `length` of them.
    #[cfg(test)]
    pub(crate) fn began(minutes: u64, length: u64) -> Timetable {
        let start = crate::clock::unix_now() - minutes * 60;
        Timetable(vec![Period::new(start % DAY, length * 60)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOON: u64 = 100 * DAY + 12 * 3600;

    fn at(hour: u64, minute: u64) -> u64 {
        100 * DAY + hour * 3600 + minute * 60
    }

    /// Open from 13:30 to 15:00 and from 19:30 to 21:00.
    fn twice() -> Timetable {
        Timetable(vec![
            Period::read("13:00", "7200"),
            Period::read("19:00", "7200"),
        ])
    }

    #[test]
    fn it_opens_half_an_hour_after_the_start_and_until_the_end() {
        let table = twice();
        for (moment, open) in [
            (at(13, 29), false),
            (at(13, 30), true),
            (at(14, 59), true),
            (at(15, 0), false),
            (at(20, 0), true),
        ] {
            assert_eq!(table.is_open(moment), open, "{}", moment % DAY);
        }
    }

    #[test]
    fn the_last_and_the_next_opening_may_be_those_of_another_day() {
        let table = twice();
        assert_eq!(table.last(NOON).from, at(19, 30) - DAY);
        assert_eq!(table.next(NOON), at(13, 30));
        assert_eq!(table.last(at(14, 0)).from, at(13, 30));
        assert_eq!(table.next(at(14, 0)), at(19, 30));
        assert_eq!(table.next(at(22, 0)), at(13, 30) + DAY);
    }

    #[test]
    fn a_period_may_go_on_past_midnight() {
        let table = Timetable(vec![Period::read("23:45", "3600")]);
        let midnight = 100 * DAY;
        assert_eq!(table.next(midnight), midnight + 15 * 60);
        assert!(!table.is_open(midnight));
        assert!(table.is_open(midnight + 15 * 60));
        assert!(!table.is_open(midnight + 45 * 60));
    }
}
