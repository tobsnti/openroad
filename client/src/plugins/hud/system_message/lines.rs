//! The lines of the window, in the words of the player's client. Which of them stand here and
//! under which class is the choice of the original's code [F OpenVSRO, e404152d5].

use super::model::{format_template, SystemMessageClass, SystemMessageLine};
use crate::plugins::textdata::ClientUiStrings;

pub fn gold_gained(amount: u64, ui: &ClientUiStrings) -> SystemMessageLine {
    let template = ui.get_or("UIIT_MSG_STATE_GAIN_GOLD", "[%d]gold gained.");
    acquired(template, &[&amount.to_string()])
}

/// `pieces` is what came in of a stack, `None` for an item that does not stack.
pub fn item_gained(name: &str, pieces: Option<u16>, ui: &ClientUiStrings) -> SystemMessageLine {
    let Some(pieces) = pieces else {
        let template = ui.get_or("UIIT_MSG_STATE_GET_ITEM_NONEXPENDABLE", "item [%s]gained.");
        return acquired(template, &[name]);
    };
    let template = ui.get_or(
        "UIIT_MSG_STATE_GET_ITEM_EXPENDABLE",
        "item [%s %d pieces]gained.",
    );
    acquired(template, &[name, &pieces.to_string()])
}

/// What another member got of the loot a party shares.
pub fn item_distributed(
    name: &str,
    pieces: u16,
    member: &str,
    ui: &ClientUiStrings,
) -> SystemMessageLine {
    let template = ui.get_or(
        "UIIT_MSG_PARTYGET_ITEM_EXPENDABLE",
        "Item [%s %d pieces]is distributed to [%s].",
    );
    SystemMessageLine {
        class: Some(SystemMessageClass::Party),
        text: format_template(template, &[name, &pieces.to_string(), member]),
    }
}

/// EXP that came in, or that a death took.
pub fn exp_changed(change: i64, ui: &ClientUiStrings) -> SystemMessageLine {
    let template = if change < 0 {
        ui.get_or("UIIT_MSG_STATE_LOSE_EXP", "[%I64d]Experience Points lost.")
    } else {
        ui.get_or(
            "UIIT_MSG_STATE_GAIN_EXP",
            "[%I64d]Experience Points gained.",
        )
    };
    acquired(template, &[&change.unsigned_abs().to_string()])
}

pub fn skill_exp_gained(amount: u64, ui: &ClientUiStrings) -> SystemMessageLine {
    let template = ui.get_or(
        "UIIT_MSG_STATE_GET_SKILL_EXP",
        "[%u]skill experience point gained.",
    );
    acquired(template, &[&amount.to_string()])
}

/// Skill points that were given, not made of experience, or that a murderer lost by its
/// death. The line has no class.
pub fn skill_points_changed(change: i64, ui: &ClientUiStrings) -> String {
    let template = if change < 0 {
        ui.get_or(
            "UIIT_MSG_JSERR_SINCE_YOU_DIE_IN_MURDERER_SP_DEPRIVED_BY_SERVER",
            "[%u]of Skill Exp. is lost.",
        )
    } else {
        ui.get_or(
            "UIIT_STT_SKILL_POINT_RECOVER_RESULT",
            "[%d]skill point(s) gained.",
        )
    };
    format_template(template, &[&change.unsigned_abs().to_string()])
}

/// The points that a quest of the war for the shrines earned. The line has no class.
pub fn war_points_gained(points: u32, ui: &ClientUiStrings) -> String {
    let template = ui.get_or(
        "UIIT_STT_EGYPT_AP_POINT_RECOVER_RESULT",
        "[%d]of AP points gained.",
    );
    format_template(template, &[&points.to_string()])
}

fn acquired(template: &str, args: &[&str]) -> SystemMessageLine {
    SystemMessageLine {
        class: Some(SystemMessageClass::Acquisition),
        text: format_template(template, args),
    }
}
