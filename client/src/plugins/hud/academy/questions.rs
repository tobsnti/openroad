//! What the box of `hud::petition` asks about an academy [F OpenVSRO, e404152d5].

use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::net::academy::AcademyAction;
use crate::plugins::textdata::{plain_text, ClientUiStrings};

/// What the box asks before the action goes out, line by line; nothing for one it does not ask
/// about.
pub fn question(action: &AcademyAction, ui: &ClientUiStrings) -> Vec<String> {
    let (key, english, name) = match action {
        AcademyAction::Found { .. } => (
            "UIIT_MSG_TC_TRAININGCAMP_OPEN",
            "Fee of 100,000 gold is needed to establish an Academy.<br>\
             Would you like to establish an Academy?",
            "",
        ),
        AcademyAction::Disband => (
            "UIIT_STT_TC_DISSOLUTION",
            "Disbanding Academy will reset all your honor points and honor grade.<br>\
             Are you sure you want to disband Academy?",
            "",
        ),
        AcademyAction::Expel(name) => (
            "UIIT_STT_TC_BAN_TRAININGCAMP",
            "When you ban an apprentice, you will receive ban penalty(excluding guardian \
             assistant). Still ban [%s]?",
            name.as_str(),
        ),
        AcademyAction::Leave => (
            "UIIT_STT_TC_OUT_TRAININGCAMP",
            "When you leave the Academy, you will receive secession penalty. Still leave the \
             Academy?",
            "",
        ),
        AcademyAction::Graduate(_) => ("UIIT_STT_TC_GRADUATION", "Graduate from Academy?", ""),
        AcademyAction::HaveGraduate(name) => (
            "UIIT_MSG_TC_GRADUATION_COMPULSION",
            "Apprentices(excluding Guardian Assistants) will not be rewarded when you force \
             graduation.<br>Do you still want to force graduate [%s]?",
            name.as_str(),
        ),
        AcademyAction::ShareSavings => (
            "UIIT_CTL_TC_PASS_BUFF",
            "Transfer cumulated experience points to Guardian?",
            "",
        ),
        AcademyAction::Invite(_) | AcademyAction::EditNotice { .. } => return Vec::new(),
    };
    lines(ui.get_or(key, english), name)
}

/// Whether to come into the academy of the player of this name.
pub fn invitation(leader: &str, ui: &ClientUiStrings) -> Vec<String> {
    let row = ui.get_or(
        "UIIT_STT_TC_JOIN_REQUEST",
        "[%s] has requested for Academy registration.<br>Approve?",
    );
    lines(row, leader)
}

/// A line for every sentence. **Ours**: the original breaks a line where its box ends.
fn lines(row: &str, name: &str) -> Vec<String> {
    let text = format_template(&plain_text(row), &[name]);
    let sentences = text.replace(". ", ".\n");
    sentences.lines().map(str::to_string).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rows of the player's tables have marks, and their sentences are too long for one line.
    #[test]
    fn a_question_has_a_line_for_every_sentence() {
        let ui = ClientUiStrings::from_rows(&[(
            "UIIT_STT_TC_BAN_TRAININGCAMP",
            "<sml2>You will receive a penalty. Still ban <font color=\"\"\"\"255,239,218,164\"\"\"\">[%s]</font>?</sml2>",
        )]);
        assert_eq!(
            question(&AcademyAction::Expel("Grunt".into()), &ui),
            ["You will receive a penalty.", "Still ban [Grunt]?"]
        );
        assert_eq!(
            invitation("Master", &ui),
            [
                "[Master] has requested for Academy registration.",
                "Approve?"
            ]
        );
    }
}
