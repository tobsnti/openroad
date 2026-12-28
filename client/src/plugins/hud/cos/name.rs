//! Giving a pet its name: the button of the info page, and the box one types the
//! name into. A pet is named once, so [`Question::NamePet`] has the last word.

use std::ops::RangeInclusive;

use bevy::input_focus::{FocusCause, InputFocus};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, Button};

use packets::agent::pet::CosKind;

use crate::plugins::error_text::{Refusal, PET_NAME_NOT_ALLOWED};
use crate::plugins::hud::cos::state::ShownCos;
use crate::plugins::hud::game_window::spawn_nine_slice;
use crate::plugins::hud::modal_dialog::{plate_node, Area, BoxBuilder, BoxButton, BoxPlan};
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::ui_v2::style::ImageButtonStyle;

/// How many letters a name has.
const NAME_LENGTH: RangeInclusive<usize> = 2..=12;

// The original has the places in its code, not in the user's `ifmessagebox.txt`
// [F OpenVSRO, e404152d5].
const PLAN: BoxPlan = BoxPlan {
    size: (306.0, 151.0),
    // **Ours**: the place in the plate's top strip, as in the other boxes here.
    title: (16.0, 11.0, 274.0, 13.0),
    title_text: ("UIIT_STT_INPUT_BOX", "Input window"),
    confirm: (72.0, 114.0, 76.0, 24.0),
    cancel: Some((160.0, 114.0, 76.0, 24.0)),
};
const PROMPT: Area = (16.0, 49.0, 275.0, 11.0);
const FRAME: Area = (12.0, 71.0, 281.0, 25.0);
const FRAME_CORNER: f32 = 8.0;
const FIELD_GROUND: Area = (16.0, 75.0, 273.0, 17.0);
const FIELD: Area = (24.0, 78.0, 245.0, 16.0);

const FIELD_GROUND_DDJ: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_e.ddj";
const FRAME_DIR: &str = "media://interface/frame/frame_msg_";

#[derive(Component)]
pub struct PetNameButton;

/// The field of the box, and the pet that gets the name.
#[derive(Component)]
struct PetNameInput(u32);

/// The button of the info page.
pub fn spawn_name_button(
    page: &mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    rect: (f32, f32, f32, f32),
) {
    let art = |state: &str| {
        asset_server.load(format!(
            "media://interface/ifcommon/com_mall_button{state}.ddj"
        ))
    };
    let style = ImageButtonStyle {
        normal: art(""),
        hover: art("_focus"),
        press: art("_press"),
        disable: art("_disable"),
    };
    page.spawn((
        PetNameButton,
        Button,
        InteractionDisabled,
        Hovered::default(),
        plate_node(rect),
        ImageNode {
            image: style.disable.clone(),
            image_mode: NodeImageMode::Stretch,
            ..default()
        },
        style,
    ))
    .observe(open_name_box);
}

/// The summon that the window is about, if it is a pet and has no name yet.
fn unnamed_pet(shown: &ShownCos) -> Option<u32> {
    let pet = shown.get()?;
    let can_have_one = matches!(pet.kind, CosKind::GrowthPet | CosKind::GrabPet);
    (can_have_one && pet.name().is_none()).then_some(pet.unique_id)
}

pub fn enable_name_button(
    shown: ShownCos,
    buttons: Query<Entity, With<PetNameButton>>,
    mut commands: Commands,
) {
    if !shown.is_changed() {
        return;
    }
    for button in &buttons {
        let mut button = commands.entity(button);
        match unnamed_pet(&shown) {
            Some(_) => button.remove::<InteractionDisabled>(),
            None => button.insert(InteractionDisabled),
        };
    }
}

fn open_name_box(_: On<Activate>, shown: ShownCos, boxes: BoxBuilder, mut commands: Commands) {
    let Some(pet) = unnamed_pet(&shown) else {
        return;
    };
    let root = Name::from("Pet Name");
    boxes.open(&mut commands, root, &PLAN, on_name_button, |plate| {
        plate.spawn(boxes.art(FIELD_GROUND, FIELD_GROUND_DDJ));
        let server = &boxes.asset_server;
        spawn_nine_slice(plate, server, FRAME_DIR, FRAME, FRAME_CORNER, hud_scale());
        let prompt = boxes.text("UIIT_STT_COSPET_MAKENAME", "Name your pet.");
        plate.spawn(boxes.label(PROMPT, prompt, Color::WHITE, Justify::Center));
        let field = boxes.field(FIELD, *NAME_LENGTH.end(), Justify::Left);
        plate.spawn((PetNameInput(pet), field));
    });
}

/// Whether the original takes `name` for one [F OpenVSRO, e404152d5]. The server
/// has the last word.
fn is_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    NAME_LENGTH.contains(&name.len())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// Asks about the name, or tells that it is none and waits for another one.
fn on_name_button(
    activate: On<Activate>,
    buttons: Query<&BoxButton>,
    fields: Query<(Entity, &PetNameInput, &EditableText)>,
    mut pending: ResMut<PendingPetition>,
    mut refusals: MessageWriter<Refusal>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    if button.confirms {
        let Ok((field, pet, text)) = fields.single() else {
            return;
        };
        let name = text.value().to_string();
        if !is_name(&name) {
            refusals.write(Refusal::Pet(PET_NAME_NOT_ALLOWED));
            focus.set(field, FocusCause::Navigated);
            return;
        }
        let unique_id = pet.0;
        pending.0 = Some(Question::NamePet { unique_id, name });
    }
    commands.entity(button.root).despawn();
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::assets::FontAssets;
    use crate::plugins::cos::{ActiveCosList, CosStatus, RiderState};
    use crate::plugins::hud::cos::info::test::wolf;
    use crate::plugins::hud::cos::state::CosState;
    use crate::plugins::hud::cos_command::CosBarSubject;
    use crate::plugins::hud::focus::{HudDialog, HudWindow};
    use crate::plugins::textdata::Tables;

    /// A wolf called `name` is out, and the button of the page is there.
    fn name_app(name: &str) -> (App, Entity) {
        let mut wolf = wolf(0, None, None);
        wolf.body.name = Some(name.into());
        let summon = CosStatus {
            unique_id: wolf.unique_id,
            ref_id: wolf.ref_obj_id,
            kind: wolf.kind,
            name: None,
            hp: 1,
            hp_max: 1,
            local_only: true,
        };
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>()
        .init_resource::<InputFocus>()
        .init_resource::<PendingPetition>()
        .init_resource::<Tables>()
        .insert_resource(CosState { cos: vec![wolf] })
        .insert_resource(ActiveCosList(vec![summon]))
        .init_resource::<CosBarSubject>()
        .init_resource::<RiderState>()
        .insert_resource(FontAssets {
            one: Handle::default(),
            two: Handle::default(),
            three: Handle::default(),
            nine: Handle::default(),
        })
        .add_message::<Refusal>()
        .add_systems(Update, enable_name_button);
        app.world_mut().spawn(Camera2d);
        let button = app
            .world_mut()
            .spawn((PetNameButton, InteractionDisabled))
            .observe(open_name_box)
            .id();
        app.update();
        (app, button)
    }

    fn press(app: &mut App, entity: Entity) {
        app.world_mut().trigger(Activate { entity });
        app.update();
    }

    fn boxes(app: &mut App) -> usize {
        let world = app.world_mut();
        world.query::<&PetNameInput>().iter(world).count()
    }

    #[test]
    fn only_a_pet_without_a_name_can_get_one() {
        for (name, disabled) in [("", false), ("Rolf", true)] {
            let (app, button) = name_app(name);
            let button = app.world().entity(button);
            assert_eq!(button.contains::<InteractionDisabled>(), disabled);
        }
    }

    #[test]
    fn the_box_asks_about_a_name_and_waits_for_another_one_if_it_is_none() {
        let (mut app, button) = name_app("");
        press(&mut app, button);
        for (typed, is_name) in [
            ("R", false),
            ("Rolf Wolf", false),
            ("R\u{f6}lf", false),
            ("Rolf_the_Wolf", false),
            ("Rolf_2", true),
        ] {
            let world = app.world_mut();
            let mut fields = world.query_filtered::<&mut EditableText, With<PetNameInput>>();
            *fields.single_mut(world).expect("a field") = EditableText::new(typed);
            let mut dialogs = world.query::<&HudDialog>();
            let ok = dialogs.single(world).expect("a box").confirm_button;
            press(&mut app, ok);

            let told = app
                .world_mut()
                .resource_mut::<Messages<Refusal>>()
                .drain()
                .count();
            let asked = matches!(
                &app.world().resource::<PendingPetition>().0,
                Some(Question::NamePet { unique_id: 0x0002_6cd1, name }) if name == typed
            );
            assert_eq!((told, asked), (usize::from(!is_name), is_name), "{typed}");
            assert_eq!(boxes(&mut app), usize::from(!is_name), "{typed}");
        }
    }

    #[test]
    fn cancelling_closes_the_box() {
        let (mut app, button) = name_app("");
        press(&mut app, button);
        assert_eq!(boxes(&mut app), 1);
        let world = app.world_mut();
        let mut windows = world.query::<&HudWindow>();
        let cancel = windows.single(world).expect("a box").close_button;
        press(&mut app, cancel);
        assert_eq!(boxes(&mut app), 0);
        assert!(app.world().resource::<PendingPetition>().0.is_none());
    }
}
