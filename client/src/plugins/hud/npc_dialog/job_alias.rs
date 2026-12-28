//! The box that asks for the alias of a player with a job.
//!
//! Its controls are those of `resinfo/ifjobalias.txt`. The player can take only a name the server
//! has called free [F OpenVSRO, e404152d5].

use bevy::input_focus::{FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;
use packets::agent::job::{JobAliasResponse, JOB_ALIAS_CHECK};

use super::guild::AtNpc;
use super::job::ask;
use crate::plugins::hud::game_window::spawn_nine_slice;
use crate::plugins::hud::gold_amount::format_thousands;
use crate::plugins::hud::modal_dialog::{Area, BoxBuilder, BoxButton, BoxPlan};
use crate::plugins::hud::petition::PendingPetition;
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::net::job::JobAction;
use crate::plugins::textdata::Tables;

/// For the first alias.
const CREATE: BoxPlan = BoxPlan {
    size: (297.0, 165.0),
    title: (10.0, 11.0, 276.0, 12.0),
    title_text: ("UIIT_PAG_ALIAS_CREATE", "Create alias"),
    confirm: (74.0, 113.0, 76.0, 24.0),
    cancel: Some((159.0, 113.0, 76.0, 24.0)),
};
/// For another one, with its price.
const MODIFY: BoxPlan = BoxPlan {
    size: (297.0, 180.0),
    title_text: ("UIIT_PAG_ALIAS_MODIFY", "Change alias"),
    confirm: (74.0, 135.0, 76.0, 24.0),
    cancel: Some((159.0, 135.0, 76.0, 24.0)),
    ..CREATE
};
const NAME_LABEL: Area = (15.0, 59.0, 37.0, 15.0);
const NAME_FRAME: Area = (64.0, 53.0, 119.0, 25.0);
const NAME_GROUND: Area = (68.0, 57.0, 111.0, 17.0);
const NAME: Area = (73.0, 59.0, 102.0, 15.0);
const CHECK: Area = (189.0, 53.0, 76.0, 24.0);
const COST_LABEL: Area = (16.0, 93.0, 37.0, 15.0);
const COST_FRAME: Area = (64.0, 88.0, 203.0, 25.0);
const COST_GROUND: Area = (68.0, 92.0, 195.0, 17.0);
const COST: Area = (73.0, 95.0, 185.0, 15.0);
const FRAME_CORNER: f32 = 8.0;

const LABEL_TEXT: Color = Color::srgb(239.0 / 255.0, 218.0 / 255.0, 164.0 / 255.0);
const FIELD_GROUND_DDJ: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_e.ddj";
const FRAME_DIR: &str = "media://interface/frame/frame_msg_";

/// In bytes, as the original counts them and our server does.
const SHORTEST: usize = 2;
const LONGEST: usize = 12;
/// What another alias costs for each level of the player.
const PRICE_PER_LEVEL: u64 = 50_000;

const TAKE: (&str, &str) = (
    "UIIT_STT_ALIAS_CREATE_WINDOW",
    "Create [%s]'s alias as [%s].",
);
const CHANGE: (&str, &str) = (
    "UIIT_STT_ALIAS_MODIFY_WINDOW",
    "Change alias from [%s]to [%s].<br>[%s]gold will be spent.",
);

/// On the root of the box.
#[derive(Component)]
pub struct AliasBox {
    /// The alias the player has, if that is not empty.
    own: String,
    price: String,
    /// The name the server last called free.
    free: Option<String>,
}

#[derive(Component)]
pub struct AliasField;

#[derive(Component)]
pub struct CheckButton;

/// Asks a player of this level, whose alias is `own`, for another one at the NPC of this unique id.
pub fn open_alias_box(npc: u32, own: &str, level: u8, boxes: &BoxBuilder, commands: &mut Commands) {
    let price = format_thousands(PRICE_PER_LEVEL * u64::from(level));
    let plan = if own.is_empty() { &CREATE } else { &MODIFY };
    let asked = AliasBox {
        own: own.to_string(),
        price: price.clone(),
        free: None,
    };
    let root = (AtNpc(npc), asked, Name::from("Job Alias"));
    boxes.open(commands, root, plan, on_alias_button, |plate| {
        let framed = |plate: &mut ChildSpawnerCommands, ground, frame| {
            let server = &boxes.asset_server;
            plate.spawn(boxes.art(ground, FIELD_GROUND_DDJ));
            spawn_nine_slice(plate, server, FRAME_DIR, frame, FRAME_CORNER, hud_scale());
        };
        let label = boxes.text("UIIT_STT_ALIAS", "Alias");
        plate.spawn(boxes.label(NAME_LABEL, label, LABEL_TEXT, Justify::Left));
        framed(plate, NAME_GROUND, NAME_FRAME);
        plate.spawn((AliasField, boxes.field(NAME, LONGEST, Justify::Right)));
        let check = boxes.button(CHECK, "UIIT_STT_DUPLICATE", "Check");
        plate.spawn((CheckButton, check)).observe(on_alias_button);
        if !own.is_empty() {
            let label = boxes.text("UIIT_STT_EXPENSE", "Cost");
            plate.spawn(boxes.label(COST_LABEL, label, LABEL_TEXT, Justify::Left));
            framed(plate, COST_GROUND, COST_FRAME);
            plate.spawn(boxes.label(COST, price, Color::WHITE, Justify::Right));
        }
    });
}

/// Check asks the server about the name, and so does Enter while Confirm is grey (**ours**).
/// Confirm asks the player and closes the box, which the original keeps until a yes.
#[allow(clippy::too_many_arguments)]
fn on_alias_button(
    activate: On<Activate>,
    buttons: Query<&BoxButton>,
    open: Query<(Entity, &AtNpc, &AliasBox)>,
    fields: Query<(Entity, &EditableText), With<AliasField>>,
    vitals: Res<PlayerVitals>,
    tables: Res<Tables>,
    mut pending: ResMut<PendingPetition>,
    mut actions: MessageWriter<JobAction>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    let (Ok((root, place, asked)), Ok((field, typed))) = (open.single(), fields.single()) else {
        return;
    };
    let button = buttons.get(activate.entity).ok();
    if button.is_some_and(|button| !button.confirms) {
        commands.entity(root).despawn();
        return;
    }
    let (npc, alias) = (place.0, typed.value().to_string());
    if button.is_some() && asked.free.as_ref() == Some(&alias) {
        let ui = &tables.ui_strings;
        let text = if asked.own.is_empty() {
            format_template(ui.get_or(TAKE.0, TAKE.1), &[&vitals.name, &alias])
        } else {
            let change = ui.get_or(CHANGE.0, CHANGE.1);
            format_template(change, &[&asked.own, &alias, &asked.price])
        };
        pending.0 = Some(ask(JobAction::TakeAlias { npc, alias }, &text));
        commands.entity(root).despawn();
    } else if (SHORTEST..=LONGEST).contains(&alias.len()) {
        actions.write(JobAction::CheckAlias { npc, alias });
    } else {
        focus.set(field, FocusCause::Navigated);
    }
}

/// 0xB0E3 calls the checked name free. Confirm takes a press as long as that name stands in the
/// field, and Check as long as another does.
pub fn sync_alias_box(
    mut answers: MessageReader<JobAliasResponse>,
    mut open: Query<(Entity, &mut AliasBox)>,
    fields: Query<&EditableText, With<AliasField>>,
    checks: Query<Entity, With<CheckButton>>,
    buttons: Query<(Entity, &BoxButton, Has<InteractionDisabled>)>,
    boxes: BoxBuilder,
    mut commands: Commands,
) {
    let (Ok((root, mut asked)), Ok(typed), Ok(check)) =
        (open.single_mut(), fields.single(), checks.single())
    else {
        answers.clear();
        return;
    };
    for answer in answers.read() {
        if let JobAliasResponse::Granted {
            kind: JOB_ALIAS_CHECK,
            alias,
        } = answer
        {
            asked.free = Some(alias.clone());
        }
    }
    let free = asked.free == Some(typed.value().to_string());
    for (confirm, button, grey) in &buttons {
        if button.root == root && button.confirms && grey == free {
            boxes.enable(&mut commands.entity(confirm), free);
            boxes.enable(&mut commands.entity(check), !free);
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::plugins::hud::modal_dialog::{box_app, press};
    use crate::plugins::hud::petition::Question;

    /// The box of a player with the alias `own` is open.
    fn alias_app(own: &'static str) -> App {
        let mut app = box_app();
        app.insert_resource(PlayerVitals {
            name: "Hero".into(),
            level: 22,
            ..default()
        })
        .add_message::<JobAction>()
        .add_message::<JobAliasResponse>()
        .add_systems(Update, sync_alias_box);
        let open = move |boxes: BoxBuilder, mut commands: Commands| {
            open_alias_box(7, own, 22, &boxes, &mut commands);
        };
        app.world_mut().run_system_once(open).unwrap();
        app.update();
        app
    }

    /// What Check and Confirm do with `name` in the field, as far as they take a press.
    fn takes(app: &mut App, name: &str) -> (bool, bool) {
        let world = app.world_mut();
        let mut fields = world.query_filtered::<&mut EditableText, With<AliasField>>();
        *fields.single_mut(world).expect("a field") = EditableText::new(name);
        app.update();
        let world = app.world_mut();
        let mut checks = world.query_filtered::<Has<InteractionDisabled>, With<CheckButton>>();
        let check = !checks.single(world).expect("a button");
        let mut buttons = world.query::<(&BoxButton, Has<InteractionDisabled>)>();
        let mut buttons = buttons.iter(world);
        let (_, grey) = buttons.find(|(button, _)| button.confirms).expect("two");
        (check, !grey)
    }

    fn sent(app: &mut App) -> Vec<JobAction> {
        let mut actions = app.world_mut().resource_mut::<Messages<JobAction>>();
        actions.drain().collect()
    }

    #[test]
    fn only_a_name_called_free_can_be_taken() {
        let own_none = vec!["Create [Hero]'s alias as [Wolf]."];
        let of_fox = vec![
            "Change alias from [Fox]to [Wolf].",
            "[1,100,000]gold will be spent.",
        ];
        for (own, question) in [("", own_none), ("Fox", of_fox)] {
            let mut app = alias_app(own);
            for (name, asked) in [("W", None), ("Thirteen_long", None), ("Wolf", Some("Wolf"))] {
                assert_eq!(takes(&mut app, name), (true, false), "{name}");
                press(app.world_mut(), true);
                let expected = asked.map(|name| JobAction::CheckAlias {
                    npc: 7,
                    alias: name.to_string(),
                });
                assert_eq!(sent(&mut app), Vec::from_iter(expected), "{name}");
            }
            app.world_mut().write_message(JobAliasResponse::Granted {
                kind: JOB_ALIAS_CHECK,
                alias: "Wolf".into(),
            });
            assert_eq!(takes(&mut app, "Wolf"), (false, true));
            assert_eq!(takes(&mut app, "Wolfy"), (true, false));
            assert_eq!(takes(&mut app, "Wolf"), (false, true));

            press(app.world_mut(), true);
            assert_eq!(sent(&mut app), []);
            let world = app.world_mut();
            assert!(world.query::<&AliasBox>().single(world).is_err());
            let Some(Question::Job { action, lines }) = &world.resource::<PendingPetition>().0
            else {
                panic!("no question about a job");
            };
            let alias = "Wolf".to_string();
            assert_eq!(*action, JobAction::TakeAlias { npc: 7, alias });
            assert_eq!(*lines, question);
        }
    }
}
