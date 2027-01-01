//! The menu of a gate that says itself where it leads: the hole into the Forgotten World, and the
//! gate of the temple of Seth. Other gates have their places from the table of the teleporters
//! [F OpenVSRO, e404152d5: CIF_NPCTalk].

use bevy::prelude::*;

use packets::agent::ingame::{GateWay, SelectEntityResponse};

use crate::plugins::hud::shrine_war;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::net::entities::{CharacterRef, Gate, NetworkEntities};
use crate::plugins::textdata::Tables;

const LAST_PLACE: (&str, &str) = ("SN_TALK_COMMON_INS_WADDUNGOT", "Move to the last location.");
const TO_REGION: (&str, &str) = ("UIIT_CTL_TELEPORT_FREE_RESULT", "Teleport to [%s]area.");
const UNKNOWN: (&str, &str) = ("UIIT_CTL_GUILD_DONOTKNOW", "Unconfirmed");

const WHERE_TO: (&str, &str) = (
    "UIIT_STT_GOD_TELTOPRT_GATE_1",
    "The currently generated dimension is the Forgotten World.",
);
const LEVELS: (&str, &str) = ("UIIT_STT_GOD_LV_EXTENT", "Level : %s");
const GRADE: (&str, &str) = ("UIIT_STT_GOD_CLASS", "Grade : %s");
const ADVICE: (&str, &str) = (
    "UIIT_STT_GOD_TELTOPRT_GATE_2",
    "Please note that you must defeat a certain monster or all monsters in order to generate the \
     special monsters to progress the plot or open up a blocked passageway.",
);

/// The gate that last said where it leads, and its ways.
#[derive(Resource, Default, PartialEq)]
pub struct GateWays(Option<(Entity, Vec<GateWay>)>);

impl GateWays {
    pub fn of(&self, gate: Entity) -> &[GateWay] {
        match &self.0 {
            Some((told, ways)) if *told == gate => ways,
            _ => &[],
        }
    }
}

/// 0xB045: a gate that the player selected says where it leads.
pub fn on_ways(
    mut answers: MessageReader<SelectEntityResponse>,
    entities: Res<NetworkEntities>,
    gates: Query<&CharacterRef, With<Gate>>,
    tables: Res<Tables>,
    mut ways: ResMut<GateWays>,
) {
    for answer in answers.read() {
        let Some(gate) = entities.get(answer.unique_id) else {
            continue;
        };
        let Ok(building) = gates.get(gate) else {
            continue;
        };
        let building = building.0 as i32;
        let ahead = shrine_war::told_ahead(tables.teleport.owner_codename(building));
        let taxed = tables.taxed_by(building).is_some();
        let told = answer.gate_ways(ahead, taxed);
        ways.set_if_neq(GateWays(Some((gate, told))));
    }
}

/// The line of the menu for a way.
pub fn label(way: &GateWay, tables: &Tables) -> String {
    let ui = |(key, english): (&str, &'static str)| tables.ui_strings.get_or(key, english);
    let said = |key| tables.speech_text.get(key);
    match way {
        GateWay::LastPlace => said(LAST_PLACE.0).unwrap_or(LAST_PLACE.1).to_owned(),
        GateWay::Named(key) => said(key).unwrap_or(key).to_owned(),
        GateWay::Region(region) => {
            let name = tables.zone_names.name(*region);
            format_template(ui(TO_REGION), &[name.unwrap_or(ui(UNKNOWN))])
        }
    }
}

/// What stands above the lines of a gate that this item opened: into what it leads, and what to
/// mind there. The item has the grade of that part of the Forgotten World in its first parameter
/// and the lowest and the highest level in its third and fourth.
pub fn words(opened_with: u32, tables: &Tables) -> Option<[String; 2]> {
    let ui = |(key, english): (&str, &'static str)| tables.ui_strings.get_or(key, english);
    let item = tables.item_data.get(&(opened_with as i32))?;
    let (grade, lowest, highest) = (item.param(1)?, item.param(3)?, item.param(4)?);
    let stars = "\u{2606}".repeat(grade.clamp(0, 4) as usize);
    let stars = tables
        .ui_strings
        .get_or(&format!("UIIT_STT_GOD_CLASS_{grade}"), &stars)
        .to_owned();
    let levels = format_template(ui(LEVELS), &[&format!("{lowest} - {highest}")]);
    let grade = format_template(ui(GRADE), &[&stars]);
    Some([
        format!("{}\n\n{levels}\n{grade}", ui(WHERE_TO)),
        ui(ADVICE).to_owned(),
    ])
}

#[cfg(test)]
mod tests {
    use bevy::ui_widgets::Activate;
    use packets::agent::entity_spawn::Pass;

    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::test_row;
    use crate::assets::textdata::zonenames::ZoneNames;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
    use crate::plugins::hud::npc_dialog::model::{DialogPage, NpcDialogState};
    use crate::plugins::hud::npc_dialog::ui::NpcSpeechScroll;
    use crate::plugins::hud::window_smoke::hud_app;
    use crate::plugins::net::entities::NetworkId;
    use crate::plugins::textdata::{ClientItemData, ClientZoneNames};

    const HOLE: u32 = 19556;
    const OPENER: u32 = 35883;
    const REGION: u16 = 32484;

    /// The item is of the second grade, for the levels 35 to 50. A click on the way ends the talk
    /// and asks for the way.
    ///
    /// Witness: the window of the client, and what it reads and sends [F OpenVSRO, e404152d5].
    /// There is no capture.
    #[test]
    fn the_hole_says_where_it_leads_and_takes_the_player_there() {
        let mut item = vec![String::from("0"); 161];
        for (column, param) in [(118, "2"), (122, "35"), (124, "50")] {
            item[column] = param.into();
        }
        let items = ItemData([(OPENER as i32, test_row(item))].into());
        let zones = ZoneNames([(REGION, "Togui Village".into())].into());
        let mut app = hud_app();
        let world = app.world_mut();
        let mut tables = world.resource_mut::<Tables>();
        tables.item_data = ClientItemData::from_data(items);
        tables.zone_names = ClientZoneNames::from_table(zones);

        let (connection, _peer) = SilkroadConnection::loopback();
        let agent = world.spawn((connection, AgentConnection)).id();
        let (pass, opened_with) = (Pass::Character("Ada".into()), OPENER);
        let gate = Gate { pass, opened_with };
        let npc = world.spawn((NetworkId(7), CharacterRef(HOLE), gate)).id();
        world.insert_resource(SelectedEntity(Some(npc)));
        let (page, offers) = (DialogPage::Options, Vec::new());
        world.insert_resource(NpcDialogState::Open { npc, page, offers });
        let place = [2_u8, 0xE4, 0x7E, 39, 4, 0, 0, 0xB5, 2, 0, 0, 0x65, 4, 0, 0];
        world.write_message(SelectEntityResponse {
            result: 1,
            unique_id: 7,
            tail: [&[1, 0x1C, 1][..], &place].concat().into(),
        });
        app.update();
        app.update();

        let world = app.world_mut();
        let mut boxes = world.query_filtered::<&Children, With<NpcSpeechScroll>>();
        let mut texts = world.query::<&Text>();
        let lines = boxes.single(world).expect("one window").iter();
        let lines = lines.filter_map(|line| Some((line, texts.get(world, line).ok()?.0.clone())));
        // the greeting is first
        let (lines, said): (Vec<_>, Vec<_>) = lines.skip(1).unzip();
        let into = "The currently generated dimension is the Forgotten World.\n\n\
                    Level : 35 - 50\nGrade : \u{2606}\u{2606}";
        let way = "1. Teleport to [Togui Village]area.";
        assert_eq!(said, [into, ADVICE.1, way, "2. End conversation."]);

        world.trigger(Activate { entity: lines[2] });
        assert_eq!(world.resource::<NpcDialogState>().npc(), None);
        let sent = world.get::<SilkroadConnection>(agent).unwrap().queued();
        let (ends, takes) = (vec![7, 0, 0, 0], vec![7, 0, 0, 0, 3, 0]);
        assert_eq!(sent, [(0x704B, ends), (0x705A, takes)]);
    }
}
