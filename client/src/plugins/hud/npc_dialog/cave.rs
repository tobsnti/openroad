//! The cave of a fortress: the guild that holds the fortress opens it, and whoever of that guild
//! or of its union pays goes in.
//!
//! Idea: a page of the NPC's window ([`DialogPage::Cave`]), as [`super::staff`] is one. The line
//! of the manager asks the server how it is with the cave, and the answer opens the page
//! [F OpenVSRO, e404152d5]. How often it is opened in a day and what the way in costs is in the
//! user's data.

use packets::agent::siege_request::{SiegeAsk, SiegeDone};
use sro_textdata::siegefortress::FortressCave;

use super::model::DialogPage;
use crate::plugins::hud::gold_amount::format_thousands;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::net::siege::FortressHolders;
use crate::plugins::textdata::Tables;

type UiText = (&'static str, &'static str);

/// The line of the manager.
pub const CAVE: UiText = (
    "UIIT_STT_FORTRESS_DUNGEON",
    "Cave of Discipline (Fortress Instance Dungeon)",
);
/// The line of the teleporter in the cave.
pub const EXIT: UiText = (
    "UIIT_STT_FORTRESS_DUNGEON_EXIT",
    "Exit Fortress Instance Dungeon",
);

const SPEECH: UiText = (
    "UIIT_MSG_FORTRESS_DUNGEON_INTRODUCE",
    "Number of Generation Available Today - %d %s",
);
const IS_OPEN: UiText = (
    "UIIT_MSG_FORTRESS_DUNGEON_INTRODUCE_CREATED",
    "The fortress instance dungeon has been created.",
);
const IS_SHUT: UiText = (
    "UIIT_MSG_FORTRESS_DUNGEON_INTRODUCE_NOT_CREATED",
    "No fortress instance dungeon has been created.",
);
const OPEN: UiText = (
    "UIIT_STT_FORTRESS_DUNGEON_CREATE",
    "Generate Cave of Discipline (Fortress Instance Dungeon)",
);
const ENTER: UiText = (
    "UIIT_STT_FORTRESS_DUNGEON_ENTER",
    "Enter Cave of Discipline (Fortress Instance Dungeon) (%d/%d)",
);
const QUESTION: UiText = (
    "UIIT_STT_GUILD_DUNGEON_CREATE_GP_GOLD_CONSUME",
    "Will you enter the Cave of Discipline (Fortress Instance Dungeon)?  [%d] Gold and [%d] GP are \
     required to enter.",
);

/// How often somebody goes into a cave before it is full [V Shard].
const MOST: &str = "30";

/// How it is with the cave of the fortress.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaveState {
    /// How often it was opened today.
    openings: u8,
    /// How often somebody went in, while it is open.
    entered: Option<u8>,
    /// Whether the player goes in for free.
    has_paid: bool,
}

/// A line of the page.
#[derive(Debug, PartialEq)]
pub struct Line {
    pub label: String,
    pub ask: SiegeAsk,
    /// What the player is asked first.
    pub question: Option<Vec<String>>,
    pub is_open: bool,
}

/// The page that this answer opens. That the cave is open now changes the page that is there.
pub fn page(done: &SiegeDone, before: &DialogPage) -> Option<DialogPage> {
    let cave = match (done, before) {
        (
            SiegeDone::Cave {
                created,
                counter,
                entry,
                ..
            },
            _,
        ) => CaveState {
            openings: *created,
            entered: *counter,
            has_paid: *entry != 0,
        },
        (SiegeDone::CaveOpened, DialogPage::Cave(before)) => CaveState {
            openings: before.openings.saturating_add(1),
            entered: Some(0),
            has_paid: false,
        },
        _ => return None,
    };
    Some(DialogPage::Cave(cave))
}

/// The cave of the fortress, if it has one.
pub fn of(tables: &Tables, fortress_id: u32) -> Option<&FortressCave> {
    let mut rows = tables.fortress_caves.rows().iter();
    rows.find(|row| row.fortress_id == fortress_id)
}

/// The fortress whose cave the player asks to leave. The original names the one in which the
/// player last spoke to somebody [F OpenVSRO, e404152d5], and it knows none after a new start.
/// Deviation (ADR 0009): the first one that is held by the player's guild or its union.
pub fn left_by(tables: &Tables, holders: &FortressHolders, roster: &GuildRoster) -> u32 {
    let mut caves = tables.fortress_caves.rows().iter();
    let own = caves.find(|row| holders.is_held_by_kin(row.fortress_id, roster));
    own.map_or(0, |row| row.fortress_id)
}

/// How often the cave of the fortress can still be opened today.
fn left(tables: &Tables, fortress_id: u32, cave: CaveState) -> u8 {
    of(tables, fortress_id).map_or(0, |row| row.openings.saturating_sub(cave.openings))
}

/// What the manager says on the page.
pub fn speech(tables: &Tables, fortress_id: u32, cave: CaveState) -> String {
    let text = |(key, fallback): UiText| tables.ui_strings.get_or(key, fallback);
    let left = left(tables, fortress_id, cave).to_string();
    let state = if cave.entered.is_some() {
        IS_OPEN
    } else {
        IS_SHUT
    };
    format_template(text(SPEECH), &[&left, text(state)])
}

/// The lines of the page. `may_open` is whether the player has a post for it in the guild that
/// holds the fortress: the original asks the server also for one who has none.
pub fn lines(tables: &Tables, fortress_id: u32, cave: CaveState, may_open: bool) -> [Line; 2] {
    let text = |(key, fallback): UiText| tables.ui_strings.get_or(key, fallback);
    let is_unpaid = cave.entered.is_some() && !cave.has_paid;
    let price = of(tables, fortress_id).filter(|_| is_unpaid).map(|row| {
        let (gold, points) = (format_thousands(row.gold), row.guild_points.to_string());
        let question = format_template(text(QUESTION), &[&gold, &points]);
        // Two spaces part its sentences, and each of them has a line of its own.
        question.split("  ").map(str::to_owned).collect()
    });
    let entered = cave.entered.unwrap_or(0).to_string();
    [
        Line {
            label: text(OPEN).to_owned(),
            ask: SiegeAsk::OpenCave { fortress_id },
            question: None,
            is_open: may_open && cave.entered.is_none() && left(tables, fortress_id, cave) > 0,
        },
        Line {
            label: format_template(text(ENTER), &[&entered, MOST]),
            ask: SiegeAsk::EnterCave { fortress_id },
            question: price,
            is_open: cave.entered.is_some(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use bevy::prelude::default;
    use sro_textdata::Table;

    use super::*;
    use crate::plugins::hud::community::guild::test::record;

    fn tables() -> Tables {
        let caves = "1\t1\t61\t2\t600000\t3000\t";
        Tables {
            fortress_caves: Table::parse(caves).expect("a row of the file"),
            ..default()
        }
    }

    fn cave(openings: u8, entered: Option<u8>, has_paid: bool) -> CaveState {
        CaveState {
            openings,
            entered,
            has_paid,
        }
    }

    #[test]
    fn a_post_opens_the_cave_while_it_is_shut_and_an_opening_is_left() {
        let open = |cave, may_open| lines(&tables(), 1, cave, may_open).map(|line| line.is_open);
        assert_eq!(open(cave(1, None, false), true), [true, false]);
        assert_eq!(open(cave(1, None, false), false), [false, false]);
        assert_eq!(open(cave(1, Some(0), false), true), [false, true]);
        assert_eq!(open(cave(2, None, false), true), [false, false]);
    }

    #[test]
    fn who_goes_in_is_asked_for_the_price_once() {
        let enter = |has_paid| {
            let [_, enter] = lines(&tables(), 1, cave(1, Some(4), has_paid), false);
            enter
        };
        let first = enter(false);
        let label = "Enter Cave of Discipline (Fortress Instance Dungeon) (4/30)";
        assert_eq!(first.label, label);
        let price = "[600,000] Gold and [3000] GP are required to enter.";
        assert_eq!(first.question.unwrap()[1], price);
        assert_eq!(enter(true).question, None);
        let [_, shut] = lines(&tables(), 1, cave(1, None, false), false);
        assert_eq!(shut.question, None, "the server says that it is shut");
    }

    #[test]
    fn the_cave_that_somebody_leaves_is_of_a_fortress_of_his_guild() {
        let roster = GuildRoster {
            data: Some(record()),
            ..default()
        };
        let left = |holder: &str| {
            let holders = FortressHolders::with(1, holder, "Master");
            left_by(&tables(), &holders, &roster)
        };
        assert_eq!(left(&record().name), 1);
        assert_eq!(left("Others"), 0);
    }

    #[test]
    fn the_answers_of_the_manager_are_on_the_page() {
        let shut = SiegeDone::Cave {
            created: 1,
            open: 0,
            counter: None,
            entry: 0,
        };
        let shown = page(&shut, &DialogPage::Options).unwrap();
        assert_eq!(shown, DialogPage::Cave(cave(1, None, false)));
        let opened = page(&SiegeDone::CaveOpened, &shown);
        assert_eq!(opened, Some(DialogPage::Cave(cave(2, Some(0), false))));
        assert_eq!(page(&SiegeDone::CaveOpened, &DialogPage::Options), None);

        let said = speech(&tables(), 1, cave(1, None, false));
        let left =
            "Number of Generation Available Today - 1 No fortress instance dungeon has been \
                    created.";
        assert_eq!(said, left);
    }
}
