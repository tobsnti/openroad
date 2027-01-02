//! Who can be hired to work in a fortress: an aide for its structures, a smith and a trainer.
//!
//! Idea: a page of the NPC's window ([`DialogPage::Staff`]). The line of the manager asks the
//! server who works there, and the answer opens the page. Its lines ask the player first, and
//! only the master of the guild that holds the fortress can press them [F OpenVSRO, e404152d5].
//! The smith and the trainer are on it where the fortress has something for them to make.

use bevy::prelude::*;
use packets::agent::siege_request::{SiegeAsk, SiegeDone, SiegeResponse};

use super::cave;
use super::model::{DialogPage, NpcDialogState, FORTRESS_MANAGER};
use crate::plugins::hud::gold_amount::format_thousands;
use crate::plugins::hud::siege::forge::wares;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::net::siege::Maker;
use crate::plugins::textdata::Tables;

type UiText = (&'static str, &'static str);

/// The line of the manager, and what he says on the page.
pub const HIRING: UiText = ("SN_FORTRESS_MANAGER_NPC", "Employing fortress NPC");
pub const WHO: UiText = ("UIIT_STT_FORT_MANAGER_HIRE", "Who will you employ?");

const FEE: UiText = (
    "SN_FORTRESS_MANAGER_EMPLOY_FEE_IMPROVE",
    "([%s] Gold, [%d]GP)",
);
const QUESTION: UiText = (
    "UIIT_MSG_FORT_MANAGER_EMPLOY_WINDOW_IMPROVE",
    "Hire [%s]?\\nIt costs [%s] gold and [%d] GP.",
);

/// What each of them costs, which the server takes [F OpenVSRO, e404152d5].
const GOLD: u64 = 30_000;
const POINTS: &str = "3000";

/// Somebody who can be hired.
struct Helper {
    /// Says in a packet that this one works there.
    bit: u8,
    line: UiText,
    name: UiText,
    /// As whom it makes something.
    maker: Option<Maker>,
}

const HELPERS: [Helper; 3] = [
    Helper {
        bit: 1,
        line: (
            "SN_FORTRESS_MANAGER_EMPLOY_BATTLEAIDE",
            "Employing combat assistant",
        ),
        name: ("SN_FORTRESS_MANAGER_NPC_NAME_BATTLEAID", "Combat Assistant"),
        maker: None,
    },
    Helper {
        bit: 2,
        line: ("SN_FORTRESS_MANAGER_EMPLOY_SMITH", "Employing Blacksmith"),
        name: ("SN_FORTRESS_MANAGER_NPC_NAME_SMITH", "Blacksmith"),
        maker: Some(Maker::Smith),
    },
    Helper {
        bit: 4,
        line: ("SN_FORTRESS_MANAGER_EMPLOY_TRAINER", "Employing trainer"),
        name: ("SN_FORTRESS_MANAGER_NPC_NAME_TRAINER", "Trainer"),
        maker: Some(Maker::Trainer),
    },
];

/// What a press asks the player, and what a yes asks the server for.
pub type Hire = (SiegeAsk, Vec<String>);

/// The lines of the page of this fortress while these work there. One without a [`Hire`] cannot
/// be pressed.
pub fn lines(
    tables: &Tables,
    fortress_id: u32,
    hired: u8,
    is_master: bool,
) -> Vec<(String, Option<Hire>)> {
    let text = |(key, fallback): UiText| tables.ui_strings.get_or(key, fallback);
    let gold = format_thousands(GOLD);
    let fee = format_template(text(FEE), &[&gold, POINTS]);
    let has_work = |maker| !wares(tables, fortress_id, maker).is_empty();
    let there = HELPERS.iter().filter(|one| one.maker.is_none_or(has_work));
    let line = |one: &Helper| {
        let label = format!("{} {fee}", text(one.line));
        let name = text(one.name).trim();
        let question = format_template(text(QUESTION), &[name, &gold, POINTS]);
        let question = question.split("\\n").map(str::to_owned).collect();
        let ask = SiegeAsk::HireHelpers {
            fortress_id,
            hired: one.bit,
        };
        let is_open = is_master && hired & one.bit == 0;
        (label, is_open.then_some((ask, question)))
    };
    there.map(line).collect()
}

/// The page opens with who works there, and is written anew when the player has hired somebody.
/// So does the page of the cave, with how it is with it. Who has bought a blessing sees again what
/// the manager offers [F OpenVSRO, e404152d5].
pub fn show_page(mut answers: MessageReader<SiegeResponse>, mut state: ResMut<NpcDialogState>) {
    for answer in answers.read() {
        let (SiegeResponse::Done(done), NpcDialogState::Open { page, offers, .. }) =
            (answer, &*state)
        else {
            continue;
        };
        if !offers.contains(&FORTRESS_MANAGER) {
            continue;
        }
        let shown = match done {
            SiegeDone::Helpers { hired } | SiegeDone::HelpersHired { hired } => {
                Some(DialogPage::Staff(*hired))
            }
            SiegeDone::BlessingBought => Some(DialogPage::Options),
            _ => cave::page(done, page),
        };
        if let (Some(shown), NpcDialogState::Open { page, .. }) = (shown, &mut *state) {
            *page = shown;
        }
    }
}

#[cfg(test)]
mod tests {
    use sro_textdata::Table;

    use super::*;

    /// The fortress 1 has something for a smith to make, and the fortress 2 has nothing.
    #[test]
    fn the_master_hires_who_has_work_there_and_nobody_twice() {
        let tables = Tables {
            forge_wares: Table::parse("1\t1\t100\t100\t5\t10\t").expect("a row of the file"),
            ..default()
        };
        let shown = |fortress_id, hired, is_master| {
            let lines = lines(&tables, fortress_id, hired, is_master);
            let shown = lines.into_iter().map(|(label, hire)| {
                let bit = hire.map(|(ask, _)| match ask {
                    SiegeAsk::HireHelpers { hired, .. } => hired,
                    other => panic!("{other:?} hires nobody"),
                });
                (label, bit)
            });
            shown.collect::<Vec<_>>()
        };
        let aide = |bit| {
            let label = "Employing combat assistant ([30,000] Gold, [3000]GP)";
            (label.to_owned(), bit)
        };
        let smith = |bit| {
            let label = "Employing Blacksmith ([30,000] Gold, [3000]GP)";
            (label.to_owned(), bit)
        };
        assert_eq!(shown(1, 0, true), [aide(Some(1)), smith(Some(2))]);
        assert_eq!(shown(1, 2, true), [aide(Some(1)), smith(None)]);
        assert_eq!(shown(1, 0, false), [aide(None), smith(None)]);
        assert_eq!(shown(2, 0, true), [aide(Some(1))]);
    }
}
