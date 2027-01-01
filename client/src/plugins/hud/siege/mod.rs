//! What the player hears and reads of the war for the fortresses: the notices of its plan, of a
//! seal that falls, of a structure that is destroyed, of an application and of a rank ([`news`]),
//! the two counters of the war in the window of the player ([`countdown`]) and its rank there
//! ([`rank`]), the window in which the master of a guild applies for it ([`apply`]), the button
//! that takes a barricade down ([`barricade`]), and the windows of a fortress: of its taxes
//! ([`taxes`]), its structures ([`plan`]), its wars ([`schedule`]) and of what its guild says of
//! itself ([`greeting`]).

mod apply;
mod barricade;
mod countdown;
pub(super) mod forge;
pub(super) mod greeting;
pub(super) mod guards;
mod news;
pub(super) mod offers;
mod plan;
mod rank;
pub(super) mod schedule;
mod taxes;
pub(super) mod tools;

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use packets::agent::siege_request::SiegeRequest;

use crate::core::hands::HandsAppExt;
use crate::plugins::hud::focus::{confirm_focused_dialog_on_enter, FocusSystems};
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::underbar::cast::dispatch_item_use;
use crate::plugins::net::siege::on_war_update;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// The name of a fortress, by its id in `siegefortress.txt`.
pub fn fortress_name(tables: &Tables, fortress_id: u32) -> Option<&str> {
    let fortress = tables.fortresses.get(fortress_id)?;
    tables.text_names.name(&fortress.name_key)
}

/// The key of a row of `textuisystem.txt`, and the English text of it for where none is loaded.
type UiText = (&'static str, &'static str);

/// On a button: what a press asks, and the request that a yes sends.
#[derive(Component, Clone, Debug, PartialEq)]
struct Ask {
    request: SiegeRequest,
    lines: Vec<String>,
}

impl Ask {
    fn question(&self) -> Question {
        Question::Fortress {
            request: self.request.clone(),
            lines: self.lines.clone(),
        }
    }
}

/// A press asks first: the request goes out when the box is answered with yes.
fn on_press(press: On<Activate>, asks: Query<&Ask>, mut pending: ResMut<PendingPetition>) {
    if let Ok(ask) = asks.get(press.entity) {
        pending.0 = Some(ask.question());
    }
}

pub struct SiegeHudPlugin;

impl Plugin for SiegeHudPlugin {
    fn build(&self, app: &mut App) {
        let told = (
            news::tell_war_news,
            // A structure that is built up is told by the name that it had before.
            news::tell_answers.before(on_war_update),
            barricade::show_button,
            (guards::post_guards, tools::use_on_chosen),
            countdown::tell_countdowns,
            countdown::spawn_icons,
            countdown::show_icon,
            rank::show_rank,
        );
        let applying = (apply::show_window, apply::show_contents).chain();
        let taxes = (taxes::show_window, taxes::show_contents).chain();
        let forge = (
            (forge::show_window, forge::show_job).chain(),
            forge::ask_how_many,
            forge::watch_number,
        );
        let plan = (
            (plan::show_window, plan::show_contents).chain(),
            plan::on_tower_chosen,
            plan::ask_times,
        );
        let greeting = (
            (greeting::show_window, greeting::count_letters).chain(),
            greeting::keep_enter.before(confirm_focused_dialog_on_enter),
        );
        // The others are not run without an offer: a small app lacks what they draw with.
        let is_offered = || any_with_component::<offers::Offer>;
        let offers = (
            offers::dismiss
                .before(FocusSystems::Close)
                .before(dispatch_item_use),
            (offers::show, offers::choose).chain().run_if(is_offered()),
            offers::build,
            (offers::aim, offers::pulse).chain().run_if(is_offered()),
        );
        app.hold_hands_while(any_with_component::<offers::PointedAt>)
            .add_observer(offers::offer);
        app.add_systems(
            OnEnter(SceneState::GameWorld),
            (
                countdown::request_layout,
                apply::request_layouts,
                taxes::request_layout,
                plan::request_layout,
                forge::request_layouts,
                schedule::request_layout,
            ),
        )
        .add_systems(
            OnExit(SceneState::GameWorld),
            (apply::close, taxes::close, plan::close, forge::close),
        )
        .add_systems(
            Update,
            (
                (told, applying, taxes, plan, forge, greeting),
                offers.chain(),
                schedule::show_window,
            )
                .run_if(in_state(SceneState::GameWorld)),
        );
    }
}

#[cfg(test)]
pub(super) mod test {
    use packets::agent::siege_request::{SiegeDone, SiegeResponse};
    use sro_textdata::names::TextdataNames;
    use sro_textdata::Table;

    use super::*;
    use crate::assets::textdata::characterdata::{CharacterData, CharacterDataRow};
    use crate::assets::textdata::test_row;
    use crate::plugins::textdata::{ClientCharacterData, ClientTextNames};

    /// An NPC of a fortress says yes to what the player asked.
    pub fn hear(app: &mut App, done: SiegeDone) {
        app.world_mut().write_message(SiegeResponse::Done(done));
        for _ in 0..3 {
            app.update();
        }
    }

    /// The number of an NPC in `characterdata` that pays the fortress of Jangan.
    pub const NPC: u32 = 2001;

    /// The fortress of Jangan, by its row of `siegefortress.txt` and its name, and an NPC of it.
    pub fn jangan() -> Tables {
        let row = "1\t1\tFORTRESS_JANGAN\t????\tSN_FORTRESS_JANGAN\tGATE_CH\t0\t300\t30\t25\t63\t1000000\tetc\\fort_jangan.ddj\tNPC_CH_FORTRESS_OFFICIAL\t";
        let names = [(
            "SN_FORTRESS_JANGAN".to_owned(),
            "Jangan Fortress".to_owned(),
        )];
        let mut npc = vec![String::from("0"); 105];
        npc[1] = NPC.to_string();
        npc[55] = "FORTRESS_JANGAN".to_owned();
        let npc: CharacterDataRow = test_row(npc);
        let npcs = CharacterData([(NPC as i32, npc)].into());
        Tables {
            fortresses: Table::parse(row).expect("a row of siegefortress.txt"),
            text_names: ClientTextNames::from_table(TextdataNames(names.into())),
            character_data: ClientCharacterData::from_table(npcs),
            ..default()
        }
    }
}
