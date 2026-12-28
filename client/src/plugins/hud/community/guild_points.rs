//! The box in which a member gives skill points to the guild.
//!
//! Its controls are those of `resinfo/ifguildpointup.txt`. The field takes digits only and shows no
//! more than the player has [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use bevy::text::{EditableText, EditableTextFilter, TextEditChange};
use bevy::ui_widgets::Activate;

use crate::plugins::hud::message_box::read_number;
use crate::plugins::hud::modal_dialog::{
    plate_node, spawn_inner_box, Area, BoxBuilder, BoxButton, BoxPlan,
};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::underbar::model::PlayerProgress;
use crate::plugins::net::guild::{GuildAction, GuildRoster};

/// **Ours**, for the length of the English texts: the box is 24 higher than the original's, and what
/// it says stands in rows that wrap.
const PLAN: BoxPlan = BoxPlan {
    size: (360.0, 264.0),
    title: (99.0, 12.0, 162.0, 14.0),
    title_text: ("UIIT_STT_GP_SUBSCRIPION_ADD", "Donate GP"),
    confirm: (97.0, 224.0, 76.0, 24.0),
    cancel: Some((177.0, 224.0, 76.0, 24.0)),
};
/// The name of the guild and [`SENTENCES`] under it.
const ABOUT: Area = (20.0, 42.0, 320.0, 112.0);
const INNER_BOX: Area = (16.0, 156.0, 328.0, 62.0);
const OWN_POINTS_LABEL: Area = (28.0, 161.0, 200.0, 14.0);
const OWN_POINTS: Area = (236.0, 161.0, 69.0, 14.0);
const FIELD_GROUND: Area = (28.0, 184.0, 100.0, 24.0);
const FIELD: Area = (35.0, 191.0, 79.0, 14.0);
const BESIDE_THE_FIELD: Area = (136.0, 182.0, 200.0, 28.0);

const SENTENCES: [(&str, &str); 4] = [
    (
        "UIIT_MSG_GUILD_GP_SUBSCRIPION_LIMIT1",
        "Contribute guild points(GP) to the selected guild.",
    ),
    (
        "UIIT_MSG_GUILD_GP_SUBSCRIPION_LIMIT2",
        "GP is the point which can be obtained by a guild member by transfering his own SP into it.",
    ),
    (
        "UIIT_MSG_GUILD_GP_SUBSCRIPION_LIMIT3",
        "Can promote the guild if GP is collected to the specified amounts.",
    ),
    (
        "UIIT_MSG_GUILD_GP_SUBSCRIPION_LIMIT4",
        "Enter GP to contribute",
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
        let rows = |area| {
            let rows = Node {
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::SpaceEvenly,
                ..plate_node(area)
            };
            (rows, Pickable::IGNORE)
        };
        plate.spawn(rows(ABOUT)).with_children(|about| {
            about.spawn(boxes.words(guild.name.clone(), GUILD_TEXT, Justify::Center));
            for (key, english) in SENTENCES {
                let text = boxes.text(key, english);
                about.spawn(boxes.words(text, Color::WHITE, Justify::Center));
            }
        });
        let text = boxes.text(
            "UIIT_MSG_GUILD_GP_SUBSCRIPION_CHANGE_GP",
            "SP that are possible to convert now",
        );
        plate.spawn(boxes.label(OWN_POINTS_LABEL, text, Color::WHITE, Justify::Left));
        let own = progress.skill_points.to_string();
        plate.spawn(boxes.label(OWN_POINTS, own, OWN_POINTS_TEXT, Justify::Center));
        let text = boxes.text(
            "UIIT_MSG_GUILD_GP_SUBSCRIPION_CHANGE_GP_RESULT",
            "Turn SP into GP and donate it to the guild.",
        );
        plate.spawn(rows(BESIDE_THE_FIELD)).with_child(boxes.words(
            text,
            Color::WHITE,
            Justify::Left,
        ));
        plate
            .spawn((
                PointsField,
                boxes.field(FIELD, LONGEST, Justify::Right),
                EditableTextFilter::new(|c: char| c.is_ascii_digit()),
            ))
            .observe(cap_points);
    });
}

/// A number over what the player has becomes what the player has.
fn cap_points(
    change: On<TextEditChange>,
    progress: Res<PlayerProgress>,
    mut fields: Query<&mut EditableText>,
) {
    if let Ok(field) = fields.get_mut(change.event_target()) {
        read_number(field, progress.skill_points.into());
    }
}

/// An empty field sends 0, which the server refuses [F OpenVSRO, e404152d5].
fn on_points_button(
    activate: On<Activate>,
    buttons: Query<&BoxButton>,
    mut fields: Query<&mut EditableText, With<PointsField>>,
    progress: Res<PlayerProgress>,
    mut actions: MessageWriter<GuildAction>,
    mut commands: Commands,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    if let (true, Ok(field)) = (button.confirms, fields.single_mut()) {
        let points = read_number(field, progress.skill_points.into());
        let points = points.and_then(|points| u32::try_from(points).ok());
        actions.write(GuildAction::Donate(points.unwrap_or_default()));
    }
    commands.entity(button.root).despawn();
}

#[cfg(test)]
mod tests {
    use bevy::text::TextEdit;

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

    /// The app has no font, and without one parley selects nothing: the edits are what there is
    /// to look at, not the text they leave.
    #[test]
    fn a_number_over_what_the_player_has_becomes_it() {
        let (mut app, _) = layout_app(UVec2::new(1440, 900));
        app.insert_resource(PlayerProgress {
            skill_points: 500,
            ..default()
        });
        let corrected = vec![TextEdit::SelectAll, TextEdit::Insert("500".into())];
        for (typed, edits) in [
            ("500", vec![]),
            ("501", corrected.clone()),
            ("999999999999", corrected),
        ] {
            let mut text = EditableText::default();
            text.queue_edit(TextEdit::Insert(typed.into()));
            let field = app.world_mut().spawn(text).observe(cap_points).id();
            app.update();
            let text = app.world().get::<EditableText>(field).unwrap();
            assert_eq!(text.pending_edits, edits, "{typed}");
            app.world_mut().despawn(field);
        }
    }
}
