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
            "An Academy costs 100,000 gold.<br>Found one?",
            "",
        ),
        AcademyAction::Disband => (
            "UIIT_STT_TC_DISSOLUTION",
            "You lose all your honor points and your honor grade.<br>Disband the Academy anyway?",
            "",
        ),
        AcademyAction::Expel(name) => (
            "UIIT_STT_TC_BAN_TRAININGCAMP",
            "Banning an apprentice brings you a penalty (banning an assistant does not). Ban [%s] anyway?",
            name.as_str(),
        ),
        AcademyAction::Leave => (
            "UIIT_STT_TC_OUT_TRAININGCAMP",
            "Leaving the Academy brings you a penalty. Leave anyway?",
            "",
        ),
        AcademyAction::Graduate(_) => ("UIIT_STT_TC_GRADUATION", "Graduate from Academy?", ""),
        AcademyAction::HaveGraduate(name) => (
            "UIIT_MSG_TC_GRADUATION_COMPULSION",
            "An Apprentice gets no reward for a forced graduation (an Assistant does).<br>Make [%s] graduate anyway?",
            name.as_str(),
        ),
        AcademyAction::ShareSavings => (
            "UIIT_CTL_TC_PASS_BUFF",
            "Give your saved experience points to the Guardian?",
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
        "[%s] wants to join the Academy.<br>Let them in?",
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
            ["[Master] wants to join the Academy.", "Let them in?"]
        );
    }
}
