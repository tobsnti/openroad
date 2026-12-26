//! The box in which a member gives skill points to the guild.
//!
//! Its controls are those of `resinfo/ifguildpointup.txt`. The field takes digits only and shows no
//! more than the player has [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use bevy::text::{EditableText, EditableTextFilter, TextEdit, TextEditChange};
use bevy::ui_widgets::Activate;

use crate::plugins::hud::modal_dialog::{spawn_inner_box, Area, BoxBuilder, BoxButton, BoxPlan};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::underbar::model::PlayerProgress;
use crate::plugins::net::guild::{GuildAction, GuildRoster};

const PLAN: BoxPlan = BoxPlan {
    size: (360.0, 240.0),
    title: (99.0, 12.0, 162.0, 14.0),
    title_text: ("UIIT_STT_GP_SUBSCRIPION_ADD", "Donate GP"),
    confirm: (97.0, 200.0, 76.0, 24.0),
    cancel: (177.0, 200.0, 76.0, 24.0),
};
const GUILD: Area = (30.0, 51.0, 80.0, 14.0);
const INNER_BOX: Area = (16.0, 132.0, 328.0, 62.0);
const OWN_POINTS: Area = (236.0, 137.0, 69.0, 14.0);
const FIELD_GROUND: Area = (28.0, 160.0, 100.0, 24.0);
const FIELD: Area = (35.0, 167.0, 79.0, 14.0);

/// Place, key and English text of the lines that never change. **Ours**, for the length of the
/// English texts: the second line lies 5 units higher than in the original and has room for two
/// rows, the fifth begins 11 units further left.
const LINES: [(Area, Justify, &str, &str); 6] = [
    (
        (111.0, 51.0, 220.0, 14.0),
        Justify::Center,
        "UIIT_MSG_GUILD_GP_SUBSCRIPION_LIMIT1",
        "Contribute guild points(GP) to the selected guild.",
    ),
    (
        (30.0, 66.0, 300.0, 24.0),
        Justify::Center,
        "UIIT_MSG_GUILD_GP_SUBSCRIPION_LIMIT2",
        "GP is the point which can be obtained by a guild member by transfering his own SP into it.",
    ),
    (
        (30.0, 91.0, 300.0, 14.0),
        Justify::Center,
        "UIIT_MSG_GUILD_GP_SUBSCRIPION_LIMIT3",
        "Can promote the guild if GP is collected to the specified amounts.",
    ),
    (
        (30.0, 111.0, 300.0, 14.0),
        Justify::Center,
        "UIIT_MSG_GUILD_GP_SUBSCRIPION_LIMIT4",
        "Enter GP to contribute",
    ),
    (
        (80.0, 137.0, 154.0, 14.0),
        Justify::Left,
        "UIIT_MSG_GUILD_GP_SUBSCRIPION_CHANGE_GP",
        "SP that are possible to convert now",
    ),
    (
        (132.0, 167.0, 202.0, 14.0),
        Justify::Left,
        "UIIT_MSG_GUILD_GP_SUBSCRIPION_CHANGE_GP_RESULT",
        "Turn SP into GP and donate it to the guild.",
    ),
];

const GUILD_TEXT: Color = Color::srgb(1.0, 138.0 / 255.0, 0.0);
const OWN_POINTS_TEXT: Color = Color::srgb(239.0 / 255.0, 218.0 / 255.0, 164.0 / 255.0);
const FIELD_GROUND_DDJ: &str = "media://interface/messagebox/msgbox_blackbox.ddj";

/// In digits.
const LONGEST: usize = 12;

#[derive(Component)]
struct PointsField;

/// The guild page's button opens the box, for who is in a guild.
pub fn on_gp_button(
    _: On<Activate>,
    roster: Res<GuildRoster>,
    progress: Res<PlayerProgress>,
    boxes: BoxBuilder,
    mut commands: Commands,
) {
    let Some(guild) = &roster.data else {
        return;
    };
    let root = Name::from("Guild Points");
    boxes.open(&mut commands, root, &PLAN, on_points_button, |plate| {
        spawn_inner_box(plate, &boxes.asset_server, INNER_BOX, hud_scale());
        plate.spawn(boxes.art(FIELD_GROUND, FIELD_GROUND_DDJ));
        let guild = guild.name.clone();
        plate.spawn(boxes.label(GUILD, guild, GUILD_TEXT, Justify::Center));
        let own = progress.skill_points.to_string();
        plate.spawn(boxes.label(OWN_POINTS, own, OWN_POINTS_TEXT, Justify::Center));
        for (area, justify, key, english) in LINES {
            let text = boxes.text(key, english);
            plate.spawn(boxes.label(area, text, Color::WHITE, justify));
        }
        plate
            .spawn((
                PointsField,
                boxes.field(FIELD, LONGEST, Justify::Right),
                EditableTextFilter::new(|c: char| c.is_ascii_digit()),
            ))
            .observe(cap_points);
    });
}

/// The number in the field, 0 for an empty one.
fn typed(field: &EditableText) -> u64 {
    field.value().to_string().parse().unwrap_or_default()
}

/// A number over what the player has becomes what the player has.
fn cap_points(
    change: On<TextEditChange>,
    progress: Res<PlayerProgress>,
    mut fields: Query<&mut EditableText>,
) {
    let Ok(mut field) = fields.get_mut(change.event_target()) else {
        return;
    };
    let own = progress.skill_points;
    if typed(&field) > u64::from(own) {
        field.queue_edit(TextEdit::SelectAll);
        field.queue_edit(TextEdit::Insert(own.to_string().into()));
    }
}

/// An empty field sends 0, which the server refuses [F OpenVSRO, e404152d5].
fn on_points_button(
    activate: On<Activate>,
    buttons: Query<&BoxButton>,
    fields: Query<&EditableText, With<PointsField>>,
    progress: Res<PlayerProgress>,
    mut actions: MessageWriter<GuildAction>,
    mut commands: Commands,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    if let (true, Ok(field)) = (button.confirms, fields.single()) {
        let own = progress.skill_points;
        let points = u32::try_from(typed(field)).map_or(own, |typed| typed.min(own));
        actions.write(GuildAction::Donate(points));
    }
    commands.entity(button.root).despawn();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::hud::community::guild::test::record;
    use crate::plugins::hud::modal_dialog::press;
    use crate::plugins::hud::window_smoke::{hud_app, layout_app};

    #[test]
    fn the_box_gives_the_number_in_its_field() {
        let mut app = hud_app();
        let world = app.world_mut();
        world.resource_mut::<PlayerProgress>().skill_points = 500;
        let page_button = world.spawn_empty().observe(on_gp_button).id();
        let mut fields = world.query_filtered::<&mut EditableText, With<PointsField>>();

        world.trigger(Activate {
            entity: page_button,
        });
        world.flush();
        assert!(fields.single(world).is_err(), "a box without a guild");

        world.resource_mut::<GuildRoster>().data = Some(record());
        for (text, confirms, given) in [
            ("", true, Some(0)),
            ("70", true, Some(70)),
            ("501", true, Some(500)),
            ("999999999999", true, Some(500)),
            ("70", false, None),
        ] {
            world.trigger(Activate {
                entity: page_button,
            });
            world.flush();
            *fields.single_mut(world).unwrap() = EditableText::new(text);
            press(world, confirms);
            let mut actions = world.resource_mut::<Messages<GuildAction>>();
            let sent: Vec<GuildAction> = actions.drain().collect();
            let expected: Vec<GuildAction> = given.map(GuildAction::Donate).into_iter().collect();
            assert_eq!(sent, expected, "{text}");
            assert!(fields.single(world).is_err(), "{text} left the box open");
        }
    }

    #[test]
    fn the_field_shows_no_more_than_the_player_has() {
        let (mut app, _) = layout_app(UVec2::new(1440, 900));
        app.insert_resource(PlayerProgress {
            skill_points: 500,
            ..default()
        });
        let world = app.world_mut();
        let field = world
            .spawn(EditableText::default())
            .observe(cap_points)
            .id();
        for (typed, shown) in [("499", "499"), ("501", "500"), ("999999999999", "500")] {
            let mut text = app.world_mut().get_mut::<EditableText>(field).unwrap();
            text.queue_edit(TextEdit::SelectAll);
            text.queue_edit(TextEdit::Insert(typed.into()));
            app.update();
            app.update();
            let text = app.world().get::<EditableText>(field).unwrap();
            assert_eq!(text.value().to_string(), shown);
        }
    }
}
