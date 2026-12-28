//! What the player can do about an academy at the keeper of a warehouse: found one, once it is
//! asked about in the box of `hud::petition`, read which are the best, in the window of
//! `features::honor_ranking`, and buy for the honor points of its own [F OpenVSRO, e404152d5].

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

/// Which lines the menu has for the player that others do not see.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct KeeperLines {
    /// To found an academy.
    pub founding: bool,
    /// The store, which sells for honor points.
    pub store: bool,
}

impl KeeperLines {
    pub fn of(roster: &AcademyRoster, vitals: &PlayerVitals) -> KeeperLines {
        KeeperLines {
            founding: roster.0.is_none() && vitals.level >= FOUNDING_LEVEL,
            store: roster.is_led_by(&vitals.name),
        }
    }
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
    use packets::agent::academy::{ACADEMY_GUARDIAN, ACADEMY_LEADER};

    use super::super::model::DialogPage;
    use super::*;
    use crate::plugins::net::academy::tests::{academy, member};

    /// Who is in no academy founds one from level 60 on, and who leads one buys at the store.
    #[test]
    fn the_menu_has_the_lines_the_player_can_use() {
        let led = AcademyRoster(Some(academy(vec![
            member(1, "Hero", ACADEMY_LEADER),
            member(2, "Rin", ACADEMY_GUARDIAN),
        ])));
        let lines = |roster: &AcademyRoster, name: &str, level| {
            let name = name.to_owned();
            let vitals = PlayerVitals {
                name,
                level,
                ..default()
            };
            let KeeperLines { founding, store } = KeeperLines::of(roster, &vitals);
            (founding, store)
        };
        let none = AcademyRoster::default();
        assert_eq!(lines(&none, "Hero", 60), (true, false));
        assert_eq!(lines(&none, "Hero", 59), (false, false));
        assert_eq!(lines(&led, "Hero", 60), (false, true));
        assert_eq!(lines(&led, "Rin", 60), (false, false));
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
