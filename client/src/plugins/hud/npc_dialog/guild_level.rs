//! The box in which a guild's master buys its next level.
//!
//! Its controls are those of `resinfo/ifguildlevelup.txt`. It says what the level costs and leaves
//! it to the server whether the guild can have it [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use packets::agent::guild::GuildData;

use super::guild::AtNpc;
use crate::plugins::hud::modal_dialog::{
    plate_node, spawn_inner_box, Area, BoxBuilder, BoxButton, BoxPlan,
};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::net::guild::level::Price;
use crate::plugins::net::guild::GuildAction;

const PLAN: BoxPlan = BoxPlan {
    size: (360.0, 220.0),
    title: (99.0, 12.0, 162.0, 14.0),
    title_text: ("UIIT_STT_GUILD_LEVEL_UP", "Guild promotion"),
    confirm: (98.0, 178.0, 76.0, 24.0),
    cancel: Some((178.0, 178.0, 76.0, 24.0)),
};
const GUILD: Area = (14.0, 45.0, 333.0, 15.0);
/// From the left end of the guild's name, and from its right end.
const MARK: Area = (-18.0, -2.0, 16.0, 16.0);
const LEVEL: Area = (20.0, 0.0, 63.0, 15.0);
const INNER_BOX: Area = (14.0, 67.0, 333.0, 70.0);
const CONDITION: Area = (112.0, 72.0, 136.0, 15.0);
const POINTS: Area = (88.0, 97.0, 189.0, 15.0);
const GOLD: Area = (88.0, 115.0, 152.0, 15.0);
const QUESTION: Area = (50.0, 151.0, 281.0, 15.0);

const LEVEL_TEXT: Color = Color::srgb(1.0, 217.0 / 255.0, 83.0 / 255.0);
const CONDITION_TEXT: Color = Color::srgb(239.0 / 255.0, 218.0 / 255.0, 164.0 / 255.0);
const MARK_DDJ: &str = "media://interface/guild/gil_mark01.ddj";

/// Asks the master at the NPC of this unique id whether to buy the next level at this price.
pub fn open_level_box(
    npc: u32,
    guild: &GuildData,
    price: &Price,
    boxes: &BoxBuilder,
    commands: &mut Commands,
) {
    let next = (guild.level + 1).to_string();
    let condition = boxes.text(
        "UIIT_MSG_GUILD_LEVEL_UP_CONDITION",
        "Guild [%d]LV requirements",
    );
    let points = boxes.text("UIIT_STT_NEED_GP", "Required guild point (GP)");
    let amount = boxes.text("UIIT_STT_CIRCULATION_NEEDMONEY", "Required Amount");
    let gold = boxes.text("UIIT_STT_GOLD", "Gold");
    let question = boxes.text(
        "UIIT_MSG_QUESTION_GUILD_LEVEL_UP",
        "Will you promote [%s]guild to [%d]LV?",
    );
    let rows = [
        (
            CONDITION,
            format_template(&condition, &[&next]),
            CONDITION_TEXT,
            Justify::Center,
        ),
        (
            POINTS,
            format!("{points} :  {} GP", price.points),
            Color::WHITE,
            Justify::Left,
        ),
        (
            GOLD,
            format!("{amount} :  {} {gold}", price.gold),
            Color::WHITE,
            Justify::Left,
        ),
        (
            QUESTION,
            format_template(&question, &[&guild.name, &next]),
            Color::WHITE,
            Justify::Left,
        ),
    ];
    let level = boxes.text("UIIT_STT_LV_LEVEL", "Lv %d");
    let level = format_template(&level, &[&guild.level.to_string()]);

    let root = (AtNpc(npc), Name::from("Guild Level"));
    boxes.open(commands, root, &PLAN, on_level_button, |plate| {
        spawn_inner_box(plate, &boxes.asset_server, INNER_BOX, hud_scale());
        plate
            .spawn((
                Node {
                    justify_content: JustifyContent::Center,
                    ..plate_node(GUILD)
                },
                Pickable::IGNORE,
            ))
            .with_children(|line| {
                line.spawn((Node::default(), Pickable::IGNORE))
                    .with_children(|name| {
                        name.spawn(boxes.words(guild.name.clone(), Color::WHITE, Justify::Center));
                        name.spawn(boxes.art(MARK, MARK_DDJ));
                        let end = Node {
                            position_type: PositionType::Absolute,
                            left: Val::Percent(100.0),
                            ..default()
                        };
                        let level = boxes.label(LEVEL, level, LEVEL_TEXT, Justify::Left);
                        name.spawn((end, Pickable::IGNORE)).with_child(level);
                    });
            });
        for (area, text, color, justify) in rows {
            plate.spawn(boxes.label(area, text, color, justify));
        }
    });
}

fn on_level_button(
    activate: On<Activate>,
    buttons: Query<&BoxButton>,
    places: Query<&AtNpc>,
    mut actions: MessageWriter<GuildAction>,
    mut commands: Commands,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    if let (true, Ok(place)) = (button.confirms, places.get(button.root)) {
        actions.write(GuildAction::Promote { npc: place.0 });
    }
    commands.entity(button.root).despawn();
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::plugins::error_text::{Refusal, GUILD_HIGHEST_LEVEL};
    use crate::plugins::hud::community::guild::test::record;
    use crate::plugins::hud::modal_dialog::press;
    use crate::plugins::hud::npc_dialog::guild::{close_guild_questions, on_guild_line, GuildLine};
    use crate::plugins::hud::npc_dialog::model::{DialogPage, NpcDialogState};
    use crate::plugins::hud::window_smoke::hud_app;
    use crate::plugins::net::entities::NetworkId;
    use crate::plugins::net::guild::GuildRoster;

    /// The HUD after the master of a guild of this level picked the line for the next one, at the
    /// NPC of the unique id 7.
    fn asked(level: u8) -> App {
        let mut app = hud_app();
        let world = app.world_mut();
        let npc = world.spawn(NetworkId(7)).id();
        *world.resource_mut::<NpcDialogState>() = NpcDialogState::Open {
            npc,
            page: DialogPage::Options,
            offers: Vec::new(),
        };
        world.resource_mut::<GuildRoster>().data = Some(GuildData { level, ..record() });
        world.write_message(GuildLine::Promote);
        world.run_system_once(on_guild_line).unwrap();
        app
    }

    fn open_boxes(world: &mut World) -> usize {
        world.query::<&AtNpc>().iter(world).count()
    }

    #[test]
    fn the_box_names_the_price_and_buys_at_its_npc() {
        for (confirms, sent) in [
            (true, vec![GuildAction::Promote { npc: 7 }]),
            (false, vec![]),
        ] {
            let mut app = asked(3);
            let world = app.world_mut();
            let mut texts = world.query::<&Text>();
            for line in [
                "Roadmen",
                "Lv 3",
                "Guild [4]LV requirements",
                "Required guild point (GP) :  135000 GP",
                "Required Amount :  15000000 Gold",
                "Will you promote [Roadmen]guild to [4]LV?",
            ] {
                assert!(texts.iter(world).any(|text| text.0 == line), "{line}");
            }
            press(world, confirms);
            let mut actions = world.resource_mut::<Messages<GuildAction>>();
            assert_eq!(actions.drain().collect::<Vec<_>>(), sent);
            assert_eq!(open_boxes(world), 0);
        }
    }

    #[test]
    fn the_highest_level_is_refused_without_a_box() {
        let mut app = asked(5);
        let world = app.world_mut();
        assert_eq!(open_boxes(world), 0);
        let mut refusals = world.resource_mut::<Messages<Refusal>>();
        let refused: Vec<Refusal> = refusals.drain().collect();
        assert_eq!(refused, [Refusal::Guild(GUILD_HIGHEST_LEVEL)]);
    }

    #[test]
    fn the_box_goes_with_the_menu_of_its_npc() {
        let mut app = asked(3);
        let world = app.world_mut();
        world.run_system_once(close_guild_questions).unwrap();
        assert_eq!(open_boxes(world), 1);
        *world.resource_mut::<NpcDialogState>() = NpcDialogState::Closed;
        world.run_system_once(close_guild_questions).unwrap();
        assert_eq!(open_boxes(world), 0);
    }
}
