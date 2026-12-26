//! Giving a pet its name: the button of the info page, and the box one types the
//! name into. A pet is named once, so [`Question::NamePet`] has the last word.

use std::ops::RangeInclusive;

use bevy::input_focus::{FocusCause, InputFocus};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, Button};

use crate::plugins::error_text::{Refusal, PET_NAME_NOT_ALLOWED};
use crate::plugins::hud::cos::state::CosState;
use crate::plugins::hud::input_box::{Asked, InputBoxLayout, InputBoxes};
use crate::plugins::hud::modal_dialog::plate_node;
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::ui_v2::style::ImageButtonStyle;
use crate::scenes::SceneState;

/// How many letters a name has.
const NAME_LENGTH: RangeInclusive<usize> = 2..=12;

/// The original has it in its code, not in the user's `ifmessagebox.txt`
/// [F OpenVSRO, e404152d5].
const LAYOUT: InputBoxLayout = InputBoxLayout {
    plate: (306.0, 151.0),
    question: (16.0, 49.0, 275.0, 11.0),
    frame: (12.0, 71.0, 281.0, 25.0),
    field_ground: (16.0, 75.0, 273.0, 17.0),
    field: (24.0, 78.0, 245.0, 16.0),
    confirm: (72.0, 114.0, 76.0, 24.0),
    cancel: (160.0, 114.0, 76.0, 24.0),
};

#[derive(Component)]
pub struct PetNameButton;

/// The box, and the pet that gets the name.
#[derive(Component)]
struct PetNameBox(u32);

#[derive(Component)]
struct PetNameInput;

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

/// The pet that is out and has no name yet.
fn unnamed_pet(state: &CosState) -> Option<u32> {
    let pet = state.active_pet()?;
    pet.name().is_none().then_some(pet.unique_id)
}

pub fn enable_name_button(
    state: Res<CosState>,
    buttons: Query<Entity, With<PetNameButton>>,
    mut commands: Commands,
) {
    if !state.is_changed() {
        return;
    }
    for button in &buttons {
        let mut button = commands.entity(button);
        match unnamed_pet(&state) {
            Some(_) => button.remove::<InteractionDisabled>(),
            None => button.insert(InteractionDisabled),
        };
    }
}

fn open_name_box(_: On<Activate>, state: Res<CosState>, boxes: InputBoxes, mut commands: Commands) {
    let Some(pet) = unnamed_pet(&state) else {
        return;
    };
    let asked = Asked {
        question: ("UIIT_STT_COSPET_MAKENAME", "Name your pet."),
        text: "",
        longest: *NAME_LENGTH.end(),
    };
    let root = (
        PetNameBox(pet),
        Name::from("Pet Name"),
        DespawnOnExit(SceneState::GameWorld),
    );
    if let Some([confirm, cancel]) = boxes.spawn(&mut commands, &LAYOUT, asked, root, PetNameInput)
    {
        commands.entity(confirm).observe(on_ok);
        commands.entity(cancel).observe(on_cancel);
    }
}

/// Whether the original takes `name` for one [F OpenVSRO, e404152d5]. The server
/// has the last word.
fn is_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    NAME_LENGTH.contains(&name.len())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// Asks about the name, or tells that it is none and waits for another one.
fn on_ok(
    _: On<Activate>,
    boxes: Query<(Entity, &PetNameBox)>,
    fields: Query<(Entity, &EditableText), With<PetNameInput>>,
    mut pending: ResMut<PendingPetition>,
    mut refusals: MessageWriter<Refusal>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    let (Ok((root, pet)), Ok((field, text))) = (boxes.single(), fields.single()) else {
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
    commands.entity(root).despawn();
}

fn on_cancel(_: On<Activate>, boxes: Query<Entity, With<PetNameBox>>, mut commands: Commands) {
    for root in &boxes {
        commands.entity(root).despawn();
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::assets::FontAssets;
    use crate::plugins::hud::cos::info::test::wolf;
    use crate::plugins::hud::focus::{HudDialog, HudWindow};
    use crate::plugins::textdata::Tables;

    /// A wolf called `name` is out, and the button of the page is there.
    fn name_app(name: &str) -> (App, Entity) {
        let mut wolf = wolf(0, None, None);
        wolf.body.name = Some(name.into());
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
        world.query::<&PetNameBox>().iter(world).count()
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
