//! The icons of `hud::magic_state_board` for the points of an academy: their pictures, what their
//! hint says, and what a click asks [F OpenVSRO, e404152d5].

use bevy::prelude::*;

use packets::agent::academy::ACADEMY_LEADER;

use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::net::academy::savings::{AcademyPoints, Points, PointsFrom};
use crate::plugins::net::academy::{AcademyAction, AcademyRoster};
use crate::plugins::textdata::ClientUiStrings;

pub fn icon(from: PointsFrom) -> &'static str {
    match from {
        PointsFrom::Savings => "media://icon/skill/etc/tc_reserve_buff.ddj",
        PointsFrom::Gift(_) => "media://icon/skill/etc/tc_amends_buff.ddj",
    }
}

pub fn title(from: PointsFrom, ui: &ClientUiStrings) -> String {
    let (key, english) = match from {
        PointsFrom::Savings => ("UIIT_CTL_TC_SAVE_BUFF", "Cumulated Buff"),
        PointsFrom::Gift(_) => ("UIIT_CTL_TC_RESERVE_BUFF", "Accumulated Buff"),
    };
    ui.get_or(key, english).to_string()
}

/// What the hint says below the time: who gave the points, unless it is the leader, and how many
/// they are.
pub fn lines(points: &Points, roster: &AcademyRoster, ui: &ClientUiStrings) -> Vec<String> {
    let (key, english, giver) = match points.from {
        PointsFrom::Savings => ("UIIT_CTL_TC_SAVE_BUFF_POINT", "Cumulated Size", None),
        PointsFrom::Gift(giver) => (
            "UIIT_CTL_TC_RESERVE_BUFF_POINT",
            "Accumulated Size",
            roster.by_id(giver),
        ),
    };
    let giver = giver.filter(|giver| giver.role != ACADEMY_LEADER);
    let giver = giver.map(|giver| {
        let from = ui.get_or("UIIT_STT_LETTER_SENDER", "From");
        format!("{from}: {}", giver.name)
    });
    let unit = ui.get_or("UIIT_STT_SILKMALL_P_POINT", "AP");
    let size = format!("{}: {} {unit}", ui.get_or(key, english), points.points);
    giver.into_iter().chain([size]).collect()
}

/// On the icon of the savings.
pub fn on_savings_press(
    press: On<PointerPress>,
    points: Res<AcademyPoints>,
    time: Res<Time>,
    mut pending: ResMut<PendingPetition>,
) {
    let savings = points.get(PointsFrom::Savings);
    let can_be_shared = savings.is_some_and(|savings| savings.can_be_shared(time.elapsed()));
    if press.button == PointerButton::Primary && can_be_shared {
        pending.0 = Some(Question::Academy(AcademyAction::ShareSavings));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use packets::agent::academy::ACADEMY_APPRENTICE;

    use super::*;
    use crate::plugins::net::academy::tests::{academy, member};

    /// The leader gets gifts of many apprentices, and an apprentice only its own part back.
    #[test]
    fn the_hint_names_the_giver_unless_it_is_the_leader() {
        let members = vec![
            member(1, "Master", ACADEMY_LEADER),
            member(2, "Kid", ACADEMY_APPRENTICE),
        ];
        let roster = AcademyRoster(Some(academy(members)));
        let hint = |giver| {
            let points = Points {
                from: PointsFrom::Gift(giver),
                points: 40,
                over: Duration::ZERO,
            };
            lines(&points, &roster, &ClientUiStrings::from_rows(&[]))
        };
        assert_eq!(hint(1), ["Accumulated Size: 40 AP"]);
        assert_eq!(hint(2), ["From: Kid", "Accumulated Size: 40 AP"]);
    }
}
