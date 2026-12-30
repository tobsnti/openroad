//! The window in which the player gives the character other looks, the original's
//! `CIFChangePlayerModel` `[F OpenVSRO, e404152d5: CIFChangePlayerModel]`. Using the item opens it,
//! and what is chosen goes out with the item. The figure of the bag tries the looks on.

use bevy::prelude::*;
use bevy::ui::{InteractionDisabled, Pressed, RelativeCursorPosition};
use bevy::ui_widgets::Activate;
use packets::agent::character_data::CharacterStats;
use packets::agent::prelude::ItemUseRequest;

use crate::plugins::hud::inventory::paperdoll::{
    Looks, PaperDollTarget, PaperDollYaw, TriedLooks, TurnsPaperDoll, RT_H, RT_W,
};
use crate::plugins::hud::message_box::MessageBoxes;
use crate::plugins::hud::modal_dialog::plate_node;
use crate::plugins::hud::underbar::cast::{pack_type_id, ItemUses, UseItemRequest};
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::body_shape::BodyShape;
use crate::plugins::player::Player;
use crate::plugins::textdata::{ClientCharacterData, Tables};
use crate::scenes::intro_v2::character_create::{figure_variants, Gender, Race};
use crate::scenes::SceneState;

/// The type ids of the item.
pub const OTHER_LOOKS: (u32, u32, u32, u32) = (3, 3, 13, 9);

const FILE: &str = "media://resinfo/ifchangeplayermodel.txt";
const SECTION: &str = "Create";
/// The buttons of a slider, from its corner.
const SLIDER_SECTION: &str = "SliderBtn";
/// As `ginterface.txt` has it.
const SIZE: (f32, f32) = (372.0, 400.0);
const TITLE: (&str, &str) = (
    "UIIT_PAG_CHAR_SKIN_CHANGE",
    "Changing the character's external shape.",
);

// The controls of the file, by their `ID`.
const CONFIRM: i32 = 17;
const CANCEL: i32 = 18;
/// The buttons of the sexes, in the order of [`Choice::models`].
const SEXES: [i32; 2] = [31, 32];
const SLIDERS: [(i32, Slider); 3] = [
    (33, Slider::Figure),
    (34, Slider::Height),
    (35, Slider::Volume),
];
const TURN_LEFT: i32 = 41;
const FROM_THE_FRONT: i32 = 42;
const TURN_RIGHT: i32 = 43;
const VIEW: i32 = 100;
const DOWN: i32 = 71;
const UP: i32 = 72;
const THUMB: i32 = 73;

/// The width and the height of [`VIEW`].
const VIEW_SIZE: (f32, f32) = (108.0, 245.0);
const SLIDER_WIDTH: f32 = 148.0;
const THUMB_WIDTH: f32 = 16.0;
/// Where the thumb of a slider starts, and how far it goes.
const THUMB_LEFT: f32 = 24.0;
const THUMB_WAY: f32 = 84.0;
/// The last step of the height and of the volume.
const LAST_STEP: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slider {
    Figure,
    Height,
    Volume,
}

/// The item whose window is open, and what is chosen there.
#[derive(Resource, Default)]
struct AppearanceChange(Option<Choice>);

struct Choice {
    item: UseItemRequest,
    /// The models to choose from: the men of the character's country, then the women.
    models: [Vec<u32>; 2],
    sex: usize,
    figure: usize,
    shape: BodyShape,
}

impl Choice {
    /// At first the looks that the character has. `None` if its model is not one to choose.
    fn new(item: UseItemRequest, own: &CharacterStats, rows: &ClientCharacterData) -> Option<Self> {
        [Race::Chinese, Race::European].iter().find_map(|&race| {
            let models = [Gender::Male, Gender::Female].map(|sex| {
                let figures = figure_variants(rows, race, sex).into_iter();
                figures.map(|(model, _)| model as u32).collect::<Vec<_>>()
            });
            let place = |sex: usize| models[sex].iter().position(|model| *model == own.ref_id);
            let (sex, figure) = (0..2).find_map(|sex| Some((sex, place(sex)?)))?;
            Some(Self {
                item,
                models,
                sex,
                figure,
                shape: BodyShape(own.scale),
            })
        })
    }

    fn looks(&self) -> Looks {
        Looks {
            model: self.models[self.sex][self.figure],
            shape: self.shape,
        }
    }

    /// The place of a slider, and the last one that it has.
    fn place(&self, slider: Slider) -> (usize, usize) {
        let BodyShape(shape) = self.shape;
        match slider {
            Slider::Figure => (self.figure, self.models[self.sex].len() - 1),
            Slider::Height => (usize::from(shape & 0x0F), LAST_STEP),
            Slider::Volume => (usize::from(shape >> 4), LAST_STEP),
        }
    }

    fn put(&mut self, slider: Slider, place: usize) {
        let place = place.min(self.place(slider).1);
        let shape = &mut self.shape.0;
        match slider {
            Slider::Figure => self.figure = place,
            Slider::Height => *shape = (*shape & 0xF0) | place as u8,
            Slider::Volume => *shape = (*shape & 0x0F) | ((place as u8) << 4),
        }
    }

    /// The figure keeps its place as far as there is one.
    fn choose_sex(&mut self, sex: usize) {
        if !self.models[sex].is_empty() {
            self.sex = sex;
            self.put(Slider::Figure, self.figure);
        }
    }
}

#[derive(Component)]
struct AppearanceWindow;

#[derive(Component)]
struct ConfirmButton;

#[derive(Component)]
struct Thumb(Slider);

/// A window that is open stays with the item that opened it.
fn open_by_use(
    mut uses: MessageReader<UseItemRequest>,
    tables: Res<Tables>,
    players: Query<&CharacterInfo, With<Player>>,
    mut change: ResMut<AppearanceChange>,
    mut yaw: ResMut<PaperDollYaw>,
) {
    for used in uses.read() {
        let row = tables.item_data.get(&(used.ref_id as i32));
        if change.0.is_some() || row.and_then(|row| row.type_ids()) != Some(OTHER_LOOKS) {
            continue;
        }
        let Some(own) = players.single().ok().and_then(|info| info.stats) else {
            continue;
        };
        change.0 = Choice::new(*used, &own, &tables.character_data);
        if change.0.is_none() {
            warn!("model {} is not one to choose", own.ref_id);
        }
        yaw.0 = 0.0;
    }
}

/// Have the window on the screen as long as it is open. While the file of its layout is loading
/// it is tried again each frame.
fn sync_window(
    change: Res<AppearanceChange>,
    drawn: Query<Entity, With<AppearanceWindow>>,
    doll: Option<Res<PaperDollTarget>>,
    mut boxes: MessageBoxes,
) {
    if change.0.is_none() {
        for entity in &drawn {
            boxes.commands.entity(entity).despawn();
        }
        return;
    }
    if !drawn.is_empty() {
        return;
    }
    let mut needed = vec![CONFIRM, CANCEL, TURN_LEFT, FROM_THE_FRONT, TURN_RIGHT, VIEW];
    needed.extend(SEXES);
    needed.extend(SLIDERS.map(|(id, _)| id));
    let Some(controls) = boxes.controls_in(FILE, SECTION, &needed) else {
        return;
    };
    let Some(buttons) = boxes.controls_in(FILE, SLIDER_SECTION, &[DOWN, UP, THUMB]) else {
        return;
    };
    let root = (
        AppearanceWindow,
        Name::from("Appearance Change"),
        DespawnOnExit(SceneState::GameWorld),
    );
    let Some(opened) = boxes.open(root, SIZE, TITLE) else {
        return;
    };
    let drawn = boxes.draw(&opened, 0.0, &controls, |_| true).by_id;
    let (confirm, cancel) = (drawn[&CONFIRM], drawn[&CANCEL]);
    let mut button = boxes.commands.entity(confirm);
    button.insert(ConfirmButton).observe(on_confirm);
    boxes.commands.entity(cancel).observe(on_cancel);
    boxes.answers(&opened, confirm, cancel);

    for (sex, id) in SEXES.iter().enumerate() {
        let on_choose = move |_: On<Activate>, mut change: ResMut<AppearanceChange>| {
            if let Some(choice) = &mut change.0 {
                choice.choose_sex(sex);
            }
        };
        boxes.commands.entity(drawn[id]).observe(on_choose);
    }
    for (id, slider) in SLIDERS {
        let band = drawn[&id];
        let parts = boxes.draw_on(band, &buttons, |_| true).by_id;
        let commands = &mut boxes.commands;
        commands
            .entity(band)
            .insert(RelativeCursorPosition::default());
        commands.entity(parts[&THUMB]).insert(Thumb(slider));
        for (id, by) in [(DOWN, -1), (UP, 1)] {
            let on_step = move |_: On<Activate>, mut change: ResMut<AppearanceChange>| {
                if let Some(choice) = &mut change.0 {
                    let (place, _) = choice.place(slider);
                    choice.put(slider, place.saturating_add_signed(by));
                }
            };
            commands.entity(parts[&id]).observe(on_step);
        }
    }

    let speed = TurnsPaperDoll::SPEED;
    for (id, speed) in [(TURN_LEFT, -speed), (TURN_RIGHT, speed)] {
        let mut arrow = boxes.commands.entity(drawn[&id]);
        arrow.insert(TurnsPaperDoll(speed));
    }
    let mut middle = boxes.commands.entity(drawn[&FROM_THE_FRONT]);
    middle.observe(|_: On<Activate>, mut yaw: ResMut<PaperDollYaw>| yaw.0 = 0.0);
    if let Some(doll) = doll {
        let (width, height) = VIEW_SIZE;
        let shown = height * RT_W as f32 / RT_H as f32;
        boxes.commands.spawn((
            plate_node(((width - shown) / 2.0, 0.0, shown, height)),
            ImageNode {
                image: doll.0.clone(),
                image_mode: NodeImageMode::Stretch,
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(drawn[&VIEW]),
        ));
    }
}

/// A thumb follows the pointer as long as it is held.
fn drag_thumbs(
    held: Query<(&Thumb, &ChildOf), With<Pressed>>,
    bands: Query<&RelativeCursorPosition>,
    mut change: ResMut<AppearanceChange>,
) {
    for (&Thumb(slider), on) in &held {
        let pointer = bands.get(on.parent()).ok().and_then(|it| it.normalized);
        let (Some(pointer), Some(choice)) = (pointer, &mut change.0) else {
            continue;
        };
        let left = (pointer.x + 0.5) * SLIDER_WIDTH - THUMB_WIDTH / 2.0;
        let (_, last) = choice.place(slider);
        let place = (left - THUMB_LEFT) / THUMB_WAY * last as f32;
        choice.put(slider, place.round().max(0.0) as usize);
    }
}

/// The thumbs stand where they are put, and the figure of the bag tries the looks on. Those that
/// the character has cannot be confirmed.
fn show_choice(
    change: Res<AppearanceChange>,
    players: Query<&CharacterInfo, With<Player>>,
    mut tried: ResMut<TriedLooks>,
    mut thumbs: Query<(&Thumb, &mut Node)>,
    buttons: Query<(Entity, Has<InteractionDisabled>), With<ConfirmButton>>,
    mut commands: Commands,
) {
    let looks = change.0.as_ref().map(Choice::looks);
    tried.set_if_neq(TriedLooks(looks));
    let Some(choice) = &change.0 else {
        return;
    };
    for (&Thumb(slider), mut node) in &mut thumbs {
        let (place, last) = choice.place(slider);
        let way = THUMB_WAY * place as f32 / last.max(1) as f32;
        let left = plate_node((THUMB_LEFT + way, 0.0, 0.0, 0.0)).left;
        if node.left != left {
            node.left = left;
        }
    }
    let own = players.single().ok().and_then(|info| info.stats);
    let is_own = looks == own.as_ref().map(Looks::of);
    for (button, is_off) in &buttons {
        if is_own && !is_off {
            commands.entity(button).insert(InteractionDisabled);
        } else if !is_own && is_off {
            commands.entity(button).remove::<InteractionDisabled>();
        }
    }
}

fn on_confirm(
    _: On<Activate>,
    mut change: ResMut<AppearanceChange>,
    bags: Query<&Inventory, With<Player>>,
    mut uses: ItemUses,
) {
    let (Some(choice), Ok(bag)) = (&change.0, bags.single()) else {
        return;
    };
    let Some(item) = choice.item.item(bag) else {
        return;
    };
    let Looks { model, shape } = choice.looks();
    let (t1, t2, t3, t4) = OTHER_LOOKS;
    let request = ItemUseRequest::WithLooks {
        slot: item.slot,
        type_id: pack_type_id(t1, t2, t3, t4),
        model,
        scale: shape.0,
    };
    if uses.send(item.ref_id, request) {
        change.0 = None;
    }
}

fn on_cancel(_: On<Activate>, mut change: ResMut<AppearanceChange>) {
    change.0 = None;
}

fn close(mut change: ResMut<AppearanceChange>, mut tried: ResMut<TriedLooks>) {
    change.0 = None;
    tried.0 = None;
}

pub struct AppearanceChangePlugin;

impl Plugin for AppearanceChangePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AppearanceChange>()
            .add_systems(OnExit(SceneState::GameWorld), close)
            .add_systems(
                Update,
                (open_by_use, sync_window, drag_thumbs, show_choice)
                    .chain()
                    .run_if(in_state(SceneState::GameWorld)),
            );
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::assets::textdata::characterdata::CharacterData;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::test_row;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::config::tests::example_config;
    use crate::plugins::cos::ActiveCosList;
    use crate::plugins::error_text::Refusal;
    use crate::plugins::hud::cos_command::CosBarSubject;
    use crate::plugins::hud::item_waits::ItemWaits;
    use crate::plugins::hud::message_box::testing::{box_app, control, sections_come_in};
    use crate::plugins::hud::store::ui::testing::stack;
    use crate::plugins::hud::system_message::model::SystemMessageLog;
    use crate::plugins::hud::underbar::cast::{dispatch_item_use, ItemUseGate};
    use crate::plugins::textdata::ClientItemData;
    use crate::plugins::world_origin::WorldOrigin;

    const REF_ID: u32 = 3829;

    /// The last of three men has just used the item. There are two women.
    fn opened() -> App {
        let mut row = vec![String::from("0"); 161];
        let (t1, t2, t3, t4) = OTHER_LOOKS;
        for (column, id) in (9..).zip([t1, t2, t3, t4]) {
            row[column] = id.to_string();
        }
        let items = ItemData([(REF_ID as i32, test_row(row))].into());
        let models = [
            (1907, "CHAR_CH_MAN_A"),
            (1908, "CHAR_CH_MAN_B"),
            (1909, "CHAR_CH_MAN_C"),
            (1920, "CHAR_CH_WOMAN_A"),
            (1921, "CHAR_CH_WOMAN_B"),
        ]
        .map(|(model, code)| {
            let mut row = vec![String::from("0"); 105];
            row[2] = code.into();
            (model, test_row(row))
        });
        let mut app = box_app();
        app.insert_resource(Tables {
            item_data: ClientItemData::from_data(items),
            character_data: ClientCharacterData::from_table(CharacterData(models.into())),
            ..default()
        })
        .insert_resource(example_config())
        .init_resource::<ActiveCosList>()
        .init_resource::<CosBarSubject>()
        .init_resource::<AppearanceChange>()
        .init_resource::<ItemUseGate>()
        .init_resource::<ItemWaits>()
        .init_resource::<PaperDollYaw>()
        .init_resource::<SystemMessageLog>()
        .init_resource::<Time>()
        .init_resource::<TriedLooks>()
        .init_resource::<WorldOrigin>()
        .add_message::<Refusal>()
        .add_message::<UseItemRequest>()
        .add_systems(
            Update,
            (
                dispatch_item_use,
                open_by_use,
                sync_window,
                drag_thumbs,
                show_choice,
            )
                .chain(),
        );
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut bag = Inventory {
            slots: vec![None; 45],
            ..default()
        };
        bag.slots[13] = Some(stack(REF_ID, 1));
        let empty = bytes::Bytes::from_static(&[0; 60]);
        let mut stats = CharacterStats::try_from(empty).unwrap();
        (stats.ref_id, stats.scale) = (1909, 0x22);
        let info = CharacterInfo {
            stats: Some(stats),
            ..default()
        };
        let world = app.world_mut();
        world.spawn((connection, AgentConnection));
        world.spawn((Player, info, bag));
        world.write_message(UseItemRequest {
            ref_id: REF_ID,
            slot: None,
            target_slot: None,
        });
        app.update();
        let mut window = vec![CONFIRM, CANCEL, TURN_LEFT, FROM_THE_FRONT, TURN_RIGHT, VIEW];
        window.extend(SEXES);
        window.extend(SLIDERS.map(|(id, _)| id));
        let sections = [(SECTION, window), (SLIDER_SECTION, vec![DOWN, UP, THUMB])];
        sections_come_in(&mut app, FILE, sections);
        app
    }

    /// The button `id` of the slider that is the control `band`.
    fn button_on(app: &mut App, band: i32, id: i32) -> Entity {
        let world = app.world_mut();
        let band = control(world, band).expect("a slider");
        let name = Name::from(format!("CONTROL_{id}"));
        let mut on_it = world.get::<Children>(band).expect("its buttons").iter();
        let found = on_it.find(|button| world.get::<Name>(*button) == Some(&name));
        found.expect("the button")
    }

    /// Presses a button and gives what the server gets.
    fn press(app: &mut App, entity: Entity) -> Vec<(u16, Vec<u8>)> {
        app.world_mut().trigger(Activate { entity });
        app.update();
        let mut servers = app.world_mut().query::<&SilkroadConnection>();
        let server = servers.single(app.world()).expect("one server");
        server.queued()
    }

    fn tried(app: &App) -> Option<Looks> {
        app.world().resource::<TriedLooks>().0
    }

    /// The third man becomes the last of the two women.
    #[test]
    fn what_is_chosen_goes_out_with_the_item() {
        let mut app = opened();
        let confirm = control(app.world_mut(), CONFIRM).expect("a button");
        let is_off = |app: &App| {
            let button = app.world().entity(confirm);
            button.contains::<InteractionDisabled>()
        };
        assert!(is_off(&app));

        let women = control(app.world_mut(), SEXES[1]).expect("a button");
        assert_eq!(press(&mut app, women), []);
        let taller = button_on(&mut app, 34, UP);
        assert_eq!(press(&mut app, taller), []);
        let chosen = Looks {
            model: 1921,
            shape: BodyShape(0x23),
        };
        assert_eq!(tried(&app), Some(chosen));
        assert!(!is_off(&app));

        let request = b"\x0d\xec\x4e\x81\x07\0\0\x23".to_vec();
        assert_eq!(press(&mut app, confirm), [(0x704C, request)]);
        assert_eq!(control(app.world_mut(), CONFIRM), None);
        assert_eq!(tried(&app), None);
    }

    #[test]
    fn a_held_thumb_follows_the_pointer_as_far_as_its_way_goes() {
        let mut app = opened();
        let thumb = button_on(&mut app, 35, THUMB);
        let band = control(app.world_mut(), 35).expect("a slider");
        app.world_mut().entity_mut(thumb).insert(Pressed);
        let places = [-0.9, 0.0, 0.9].map(|pointer| {
            let mut band = app.world_mut().entity_mut(band);
            band.insert(RelativeCursorPosition {
                normalized: Some(Vec2::new(pointer, 0.0)),
                ..default()
            });
            app.update();
            let shape = tried(&app).expect("the window is open").shape;
            (shape.0, app.world().get::<Node>(thumb).unwrap().left)
        });
        let expected = [(0x02, 24.0), (0x22, 66.0), (0x42, 108.0)];
        let on_screen = |left: f32| plate_node((left, 0.0, 0.0, 0.0)).left;
        assert_eq!(
            places,
            expected.map(|(shape, left)| (shape, on_screen(left)))
        );
    }
}
