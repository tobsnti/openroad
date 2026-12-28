//! What the player can do about an academy at the keeper of a warehouse: found one, once it is
//! asked about in the box of `hud::petition`, and read which are the best, in the window of
//! `features::honor_ranking` [F OpenVSRO, e404152d5].

use bevy::prelude::*;

use super::model::NpcDialogState;
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::net::academy::{AcademyAction, AcademyRoster};
use crate::plugins::net::entities::NetworkId;
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::Player;

/// The keys of the two lines, and what to show without one.
pub const LABEL: (&str, &str) = ("UIIT_STT_TC_OPEN", "Academy Establishment");
pub const HONOR_RANKING: (&str, &str) = ("UIIT_STT_TC_HONOR_RANKING", "Honor Rank");

const FOUNDING_LEVEL: u8 = 60;
const FOUNDING_PRICE: u64 = 100_000;
/// The server's own refusal for too little gold.
const NOT_ENOUGH_GOLD: u16 = 0x680A;

/// The player picked the line.
#[derive(Message, Clone, Copy, Debug)]
pub struct FoundAcademy;

/// Whether the player can found an academy at all: only then the menu has the line.
pub fn can_found(roster: &AcademyRoster, vitals: &PlayerVitals) -> bool {
    roster.0.is_none() && vitals.level >= FOUNDING_LEVEL
}

/// Asks whether to found it. Who cannot pay hears so at once.
pub fn on_found_academy(
    mut picked: MessageReader<FoundAcademy>,
    dialog: Res<NpcDialogState>,
    ids: Query<&NetworkId>,
    player: Query<&Inventory, With<Player>>,
    mut pending: ResMut<PendingPetition>,
    mut refusals: MessageWriter<Refusal>,
) {
    if picked.read().count() == 0 {
        return;
    }
    let Some(id) = dialog.npc().and_then(|npc| ids.get(npc).ok()) else {
        return;
    };
    if !player.single().is_ok_and(|bag| bag.gold >= FOUNDING_PRICE) {
        refusals.write(Refusal::Academy(NOT_ENOUGH_GOLD));
        return;
    }
    pending.0 = Some(Question::Academy(AcademyAction::Found { npc: id.0 }));
}

#[cfg(test)]
mod tests {
    use super::super::model::DialogPage;
    use super::*;
    use crate::plugins::net::academy::tests::academy;

    #[test]
    fn the_menu_offers_an_academy_to_who_can_found_one() {
        let level = |level| PlayerVitals { level, ..default() };
        let none = AcademyRoster::default();
        assert!(can_found(&none, &level(60)));
        assert!(!can_found(&none, &level(59)));
        assert!(!can_found(
            &AcademyRoster(Some(academy(Vec::new()))),
            &level(60)
        ));
    }

    /// The box asks only who has the gold.
    #[test]
    fn who_cannot_pay_hears_it_instead_of_the_question() {
        for (gold, asked, refused) in [(100_000, true, 0), (99_999, false, 1)] {
            let mut app = App::new();
            app.add_message::<FoundAcademy>()
                .add_message::<Refusal>()
                .init_resource::<PendingPetition>()
                .add_systems(Update, on_found_academy);
            app.world_mut()
                .spawn((Player, Inventory { gold, ..default() }));
            let npc = app.world_mut().spawn(NetworkId(7)).id();
            app.insert_resource(NpcDialogState::Open {
                npc,
                page: DialogPage::Options,
                offers: Vec::new(),
            });
            app.world_mut().write_message(FoundAcademy);
            app.update();
            let question = &app.world().resource::<PendingPetition>().0;
            let found = AcademyAction::Found { npc: 7 };
            let is_asked = matches!(question, Some(Question::Academy(action)) if *action == found);
            assert_eq!(is_asked, asked, "{gold}");
            let refusals = app.world().resource::<Messages<Refusal>>();
            assert_eq!(refusals.len(), refused, "{gold}");
        }
    }
}
