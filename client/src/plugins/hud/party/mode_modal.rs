//! The box that chooses how a party shares what a kill gives: `ifsetpartymode.txt`, on the frame
//! of the message boxes `[F OpenVSRO, e404152d5: CIFSetPartyMode::OnCreate]`.
//!
//! The choice is made before the request that founds the party goes out. One of its three bits is
//! more than a setting: `EXP_SHARED` makes the party one of eight instead of four.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::Checked;
use bevy::ui_widgets::{Activate, Button};
use sro_ui::skin::CheckedImage;

use packets::agent::party::PartySetup;

use crate::plugins::hud::game_window::abs_node;
use crate::plugins::hud::message_box::MessageBoxes;
use crate::plugins::hud::party::ui::PartyWindowRequest;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::net::party::{PartyCreateSetup, PartyRoster};

const FILE: &str = "media://resinfo/ifsetpartymode.txt";
const SECTION: &str = "Create";
const SIZE: (f32, f32) = (300.0, 200.0);

/// Its controls, by their `ID`.
const EXP: i32 = 13;
const ITEM: i32 = 14;
const INVITE: i32 = 17;
const OK: i32 = 20;
const CANCEL: i32 = 21;
/// With them the message, the two plates and the words for the last mark.
const SHOWN: [i32; 9] = [10, 11, 12, EXP, ITEM, INVITE, 18, OK, CANCEL];

/// The modal's own state. The flags mirror `PartySetup`'s three bits and are
/// committed to [`PartyCreateSetup`] only on OK — Cancel must leave a party the
/// player never confirmed unchanged.
#[derive(Resource, Debug, Default)]
pub struct PartyModeState {
    pub open: bool,
    pub exp_shared: bool,
    pub item_shared: bool,
    pub anyone_can_invite: bool,
}

impl PartyModeState {
    /// The flags as the wire byte.
    pub fn setup(&self) -> PartySetup {
        let mut bits = 0;
        if self.exp_shared {
            bits |= PartySetup::EXP_SHARED;
        }
        if self.item_shared {
            bits |= PartySetup::ITEM_SHARED;
        }
        if self.anyone_can_invite {
            bits |= PartySetup::ANYONE_CAN_INVITE;
        }
        PartySetup(bits)
    }
}

/// What a click on it chooses.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    /// Shared, or for each member alone.
    Exp(bool),
    Item(bool),
    /// On or off.
    Invite,
}

impl PartyModeState {
    fn has(&self, choice: Choice) -> bool {
        match choice {
            Choice::Exp(shared) => self.exp_shared == shared,
            Choice::Item(shared) => self.item_shared == shared,
            Choice::Invite => self.anyone_can_invite,
        }
    }

    fn choose(&mut self, choice: Choice) {
        match choice {
            Choice::Exp(shared) => self.exp_shared = shared,
            Choice::Item(shared) => self.item_shared = shared,
            Choice::Invite => self.anyone_can_invite = !self.anyone_can_invite,
        }
    }
}

#[derive(Component)]
pub struct PartyModeRoot;

/// The round mark that shows whether a choice is made.
#[derive(Component)]
#[require(ImageNode)]
struct Mark(Choice);

/// Open the modal when the roster page's "Set" button asks for it, seeded from
/// the party's own setup when there is one and from the pending choice when
/// there is not.
///
/// Seeding from `PartyCreateSetup` alone showed the player a value the party
/// might not have: the pending byte is only ever *sent*, and once a party
/// exists the server's own `setup` (0x3065) is the truth. Opening "Set" while
/// in a party must show that, not the last thing that was typed into the box.
pub fn open_party_mode_modal(
    mut requests: MessageReader<PartyWindowRequest>,
    pending: Res<PartyCreateSetup>,
    roster: Option<Res<PartyRoster>>,
    mut state: ResMut<PartyModeState>,
) {
    for request in requests.read() {
        if !matches!(request, PartyWindowRequest::Setting) {
            continue;
        }
        let setup = match roster.as_deref().filter(|roster| roster.is_active()) {
            Some(roster) => roster.setup,
            None => pending.0,
        };
        state.exp_shared = setup.is_exp_shared();
        state.item_shared = setup.is_item_shared();
        state.anyone_can_invite = setup.anyone_can_invite();
        state.open = true;
    }
}

/// Draw the box when it opens, and once its file has come.
pub fn sync_party_mode_modal(
    state: Res<PartyModeState>,
    existing: Query<Entity, With<PartyModeRoot>>,
    mut boxes: MessageBoxes,
) {
    if !state.open {
        for entity in &existing {
            boxes.commands.entity(entity).despawn();
        }
        return;
    }
    if !existing.is_empty() {
        return;
    }
    let Some(controls) = boxes.controls_in(FILE, SECTION, &SHOWN) else {
        return;
    };
    let root = (PartyModeRoot, Name::from("Party Mode Modal"));
    let title = ("UIIT_STT_CONFIRM_BOX", "Confirmation window");
    let Some(asked) = boxes.open(root, SIZE, title) else {
        return;
    };
    let drawn = boxes.draw(&asked, 0.0, &controls, |id| SHOWN.contains(&id));

    for (group, line, choice, word) in [
        (
            EXP,
            0.0,
            Choice::Exp(true),
            ("UIIT_STT_PARTY_EXP_SHARE", "Exp Auto Share"),
        ),
        (
            EXP,
            1.0,
            Choice::Exp(false),
            ("UIIT_STT_PARTY_EXP_SELF", "Exp Free-For-All"),
        ),
        (
            ITEM,
            0.0,
            Choice::Item(true),
            ("UIIT_STT_PARTY_ITEM_SHARE", "Item Auto Share"),
        ),
        (
            ITEM,
            1.0,
            Choice::Item(false),
            ("UIIT_STT_PARTY_ITEM_SELF", "Item Free-For-All"),
        ),
    ] {
        let word = boxes.word(word);
        spawn_choice(&mut boxes, drawn.by_id[&group], line, choice, word);
    }
    let invite = drawn.by_id[&INVITE];
    boxes
        .commands
        .entity(invite)
        .insert((clickable(Choice::Invite), Mark(Choice::Invite)))
        .observe(on_choice);
    let [ok, cancel] = [OK, CANCEL].map(|id| drawn.by_id[&id]);
    boxes.button(ok, "ifcommon/com_button").observe(on_ok);
    boxes
        .button(cancel, "ifcommon/com_button")
        .observe(on_cancel);
    boxes.answers(&asked, ok, cancel);
}

fn clickable(choice: Choice) -> impl Bundle {
    (choice, Button, Hovered::default(), Pickable::default())
}

/// One of the two lines of a group: the mark and its words `[F OpenVSRO, e404152d5:
/// CIFSetPartyMode::CreateModePair, CIFRadioButton::CreateButtons]`.
fn spawn_choice(boxes: &mut MessageBoxes, group: Entity, line: f32, choice: Choice, word: String) {
    let s = hud_scale();
    let place = abs_node((3.0, 4.0 + 20.0 * line, 120.0, 16.0), s);
    let words = (abs_node((20.0, 3.0, 100.0, 12.0), s), boxes.line(word));
    boxes
        .commands
        .spawn((clickable(choice), place, ChildOf(group)))
        .observe(on_choice)
        .with_children(|line| {
            let mark = abs_node((0.0, 0.0, 16.0, 16.0), s);
            line.spawn((Mark(choice), mark, Pickable::IGNORE));
            line.spawn((words, Pickable::IGNORE));
        });
}

/// The marks follow the choice. The box stays, and with it the place it was moved to.
fn paint_marks(
    state: Res<PartyModeState>,
    asset_server: Res<AssetServer>,
    new: Query<(), Added<Mark>>,
    mut marks: Query<(Entity, &Mark, &mut ImageNode, Has<CheckedImage>)>,
    mut commands: Commands,
) {
    if !state.is_changed() && new.is_empty() {
        return;
    }
    for (entity, mark, mut image, is_box) in &mut marks {
        let on = state.has(mark.0);
        // the file's box (`CIFCheckBox`) shows its `_on` image while it is
        // `Checked` (`sro_ui::widget`); painted here, that system paints it over
        if is_box {
            match on {
                true => commands.entity(entity).insert(Checked),
                false => commands.entity(entity).remove::<Checked>(),
            };
            continue;
        }
        let face = if on { "on" } else { "off" };
        let path = format!("media://interface/ifcommon/com_radiobutton_{face}.ddj");
        image.image = asset_server.load(path);
    }
}

fn on_choice(click: On<Activate>, choices: Query<&Choice>, mut state: ResMut<PartyModeState>) {
    if let Ok(choice) = choices.get(click.entity) {
        state.choose(*choice);
    }
}

/// Only this keeps the choice: it is what the next 0x7060 sends.
fn on_ok(
    _: On<Activate>,
    mut state: ResMut<PartyModeState>,
    mut pending: ResMut<PartyCreateSetup>,
) {
    pending.0 = state.setup();
    state.open = false;
}

fn on_cancel(_: On<Activate>, mut state: ResMut<PartyModeState>) {
    state.open = false;
}

pub struct PartyModeModalPlugin;

impl Plugin for PartyModeModalPlugin {
    fn build(&self, app: &mut App) {
        use crate::scenes::SceneState;

        app.init_resource::<PartyModeState>().add_systems(
            Update,
            (open_party_mode_modal, sync_party_mode_modal, paint_marks)
                .chain()
                .run_if(in_state(SceneState::GameWorld).or_else(in_state(SceneState::UiTesting))),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::hud::message_box::testing::{box_app, control, file_comes_in};

    fn opened() -> App {
        let mut app = box_app();
        app.add_message::<PartyWindowRequest>()
            .init_resource::<PartyCreateSetup>()
            .init_resource::<PartyModeState>()
            .add_systems(
                Update,
                (open_party_mode_modal, sync_party_mode_modal, paint_marks).chain(),
            );
        app.world_mut().write_message(PartyWindowRequest::Setting);
        app.update();
        file_comes_in(&mut app, FILE, SECTION, SHOWN);
        app
    }

    fn boxes(app: &mut App) -> Vec<Entity> {
        let world = app.world_mut();
        let mut boxes = world.query_filtered::<Entity, With<PartyModeRoot>>();
        boxes.iter(world).collect()
    }

    fn click(app: &mut App, choice: Choice) {
        let world = app.world_mut();
        let mut choices = world.query::<(Entity, &Choice)>();
        let found = choices.iter(world).find(|(_, found)| **found == choice);
        let (entity, _) = found.expect("the choice is drawn");
        world.trigger(Activate { entity });
        app.update();
    }

    /// The choices whose mark is on.
    fn marked(app: &mut App) -> Vec<Choice> {
        let world = app.world_mut();
        let mut marks = world.query::<(&Mark, &ImageNode)>();
        let server = world.resource::<AssetServer>();
        let is_on = |image: &ImageNode| {
            let path = server.get_path(image.image.id()).expect("the mark has art");
            path.to_string().ends_with("_on.ddj")
        };
        let on = marks.iter(world).filter(|(_, image)| is_on(image));
        on.map(|(mark, _)| mark.0).collect()
    }

    /// The three flags map onto `PartySetup`'s bits, and EXP sharing is the one
    /// that changes the party's capacity.
    #[test]
    fn the_flags_become_the_wire_byte() {
        let mut state = PartyModeState::default();
        assert_eq!(state.setup().0, 0);
        assert_eq!(state.setup().capacity(), 4);

        state.exp_shared = true;
        state.item_shared = true;
        state.anyone_can_invite = true;
        let setup = state.setup();
        assert!(setup.is_exp_shared() && setup.is_item_shared() && setup.anyone_can_invite());
        assert_eq!(setup.capacity(), 8);
    }

    #[test]
    fn a_click_moves_the_mark_and_leaves_the_box() {
        let mut app = opened();
        let opened = boxes(&mut app);
        assert_eq!(opened.len(), 1);
        let (exp, item) = (Choice::Exp, Choice::Item);
        assert_eq!(marked(&mut app), [exp(false), item(false)]);
        click(&mut app, item(true));
        click(&mut app, Choice::Invite);
        let mut marked = marked(&mut app);
        marked.sort_by_key(|choice| *choice == Choice::Invite);
        assert_eq!(marked, [exp(false), item(true), Choice::Invite]);
        assert_eq!(boxes(&mut app), opened);
    }

    /// In the player's file the invitation is a `CIFCheckBox`: its mark is the box's
    /// `Checked`, which `sro_ui` shows as the `_on` image.
    #[test]
    fn the_files_box_is_checked_not_painted() {
        let mut app = opened();
        let world = app.world_mut();
        let invite = control(world, INVITE).expect("the box is drawn");
        world
            .entity_mut(invite)
            .insert(CheckedImage(Handle::default()));
        click(&mut app, Choice::Invite);
        assert!(app.world().get::<Checked>(invite).is_some());
        click(&mut app, Choice::Invite);
        assert!(app.world().get::<Checked>(invite).is_none());
    }

    #[test]
    fn only_ok_keeps_the_choice() {
        for (answer, kept) in [(OK, PartySetup::EXP_SHARED), (CANCEL, 0)] {
            let mut app = opened();
            click(&mut app, Choice::Exp(true));
            let world = app.world_mut();
            let entity = control(world, answer).expect("the box is drawn");
            world.trigger(Activate { entity });
            assert_eq!(world.resource::<PartyCreateSetup>().0 .0, kept);
            app.update();
            assert!(boxes(&mut app).is_empty());
        }
    }
}
