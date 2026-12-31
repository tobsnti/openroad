//! The bars over the heads of the characters the player asked to watch: the own character, the own
//! COS, the members of the party and the monster that is the target.
//!
//! The original gives each of them a small window of its own, two gauges in a frame, filled from the
//! HP and MP of the character and standing over its name [F OpenVSRO, e404152d5]. Here that window
//! is the player's own data (`ifquickstatewnd.txt`, and `ifquickstatehalfwnd.txt` for the half bar of
//! a COS or a monster), built by `spawn_controls` like every window, and it hangs from a
//! [`WorldAnchorRoot`] the way the name does (see `change_bar`). What is left for the code is to
//! choose who has a bar ([`choose_subjects`]) and to put each bar in its place ([`show_bars`]).

use std::collections::HashMap;

use bevy::prelude::*;
use bevy::ui::{UiTransform, Val2};
use packets::agent::pet::CosKind;
use sro_ui::gauge::Gauge;
use sro_ui::screen::UiScreen;

use super::head::{Head, Rides};
use super::layer;
use super::layout::{control_rect, spawn_controls, HudLayouts};
use super::nameplates::NAME_GAP;
use super::party::model::{member_vitals, quick_party_rows};
use super::player_mini_info::PlayerVitals;
use super::world_anchor::{
    move_ui_node, project_world_anchor, spawn_world_anchor_root, WorldAnchorRoot,
};
use crate::assets::resinfo::interface_text::{Element, InterfaceTextAsset, Value};
use crate::plugins::camera::PlayerCamera;
use crate::plugins::cos::{ActiveCosList, CosEntity, RiderState};
use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
use crate::plugins::net::entities::{DisplayName, EntityVitals, NetworkId, RemoteEntity};
use crate::plugins::net::party::PartyRoster;
use crate::plugins::options_game::toggle_on;
use crate::plugins::player::Player;
use crate::plugins::settings::options::GameOptions;
use crate::scenes::SceneState;

/// HP and MP, for a player; and HP alone, for a COS and a monster [F OpenVSRO, e404152d5].
const FULL_FILE: &str = "ifquickstatewnd.txt";
const HALF_FILE: &str = "ifquickstatehalfwnd.txt";

/// The controls of both files by their `ID`: the frame and the two gauges.
const FRAME_ID: i32 = 0;
const HP_ID: i32 = 1;
const MP_ID: i32 = 2;

/// What the gauges are filled with. The files leave the art out and the original sets it in code
/// [F OpenVSRO, e404152d5]; both images are in the player's unpacked PK2 (`interface\ifcommon\`).
const HP_ART: &str = r"interface\ifcommon\quick_hp.ddj";
const MP_ART: &str = r"interface\ifcommon\quick_mp.ddj";

/// How far the top of a bar stands over the point its name hangs from. The original puts it 25 px
/// over the middle of the name [F OpenVSRO, e404152d5]. Our name hangs by its bottom centre
/// (`nameplates.rs`), so its middle is half a line higher: a line of the 13 px font is 13 * 1.2 =
/// 15.6 px in Bevy, half of it rounds to 8. The 8 is our estimate, not data [U].
const RAISE: f32 = 25.0 + 8.0;

/// The checkboxes of the options window that switch the four kinds of bar on
/// (`UIIT_STT_QUICKSTATE_OWNER` to `_MONSTER`). All four ship off.
const QUICKSTATE_OWNER: u16 = 2021;
const QUICKSTATE_COS: u16 = 2022;
const QUICKSTATE_PARTY: u16 = 2023;
const QUICKSTATE_MONSTER: u16 = 2024;

/// A character that has a bar this frame, and how full its gauges are. `mp` is there for the full
/// bar of a player and missing for the half bar of a COS or a monster.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Subject {
    who: Entity,
    hp: f32,
    mp: Option<f32>,
}

impl Subject {
    fn full(who: Entity, (hp, mp): (f32, f32)) -> Self {
        Self {
            who,
            hp,
            mp: Some(mp),
        }
    }

    fn half(who: Entity, hp: f32) -> Self {
        Self { who, hp, mp: None }
    }
}

#[derive(Resource, Default)]
struct Subjects(Vec<Subject>);

/// A bar: whose it is, and its gauges. It hangs under a [`WorldAnchorRoot`], which stands over the
/// name of the character.
#[derive(Component)]
struct QuickBar {
    who: Entity,
    hp: Entity,
    mp: Option<Entity>,
}

/// How full a bar is. There is none for a maximum of nought [F OpenVSRO, e404152d5].
fn fraction(current: u32, max: u32) -> Option<f32> {
    (max > 0).then(|| (current as f32 / max as f32).clamp(0.0, 1.0))
}

/// The own bar needs both maxima, which the stats packet brings after the first frames.
fn own_fractions(vitals: &PlayerVitals) -> Option<(f32, f32)> {
    let hp = fraction(vitals.hp, vitals.max_hp?)?;
    let mp = fraction(vitals.mp, vitals.max_mp?)?;
    Some((hp, mp))
}

/// Of the own COS the grab pet has no bar, and a mount has none while the player sits on it
/// [F OpenVSRO, e404152d5].
fn cos_has_bar(kind: CosKind, riding: Option<u32>) -> bool {
    match kind {
        CosKind::GrabPet => false,
        kind if kind.is_rideable() => riding.is_none(),
        _ => true,
    }
}

/// Who has a bar [F OpenVSRO, e404152d5]: the player, the own COS, the other members of the party
/// (found by their name, as the party board does), and the selected monster; each kind when its
/// checkbox is on. The sets are small by this rule, so a bar needs no pool.
fn choose_subjects(
    options: Res<GameOptions>,
    vitals: Res<PlayerVitals>,
    roster: Option<Res<PartyRoster>>,
    (cos_list, rider, selected): (Res<ActiveCosList>, Res<RiderState>, Res<SelectedEntity>),
    me: Query<(Entity, Option<&DisplayName>), With<Player>>,
    players: Query<(Entity, &RemoteEntity, &DisplayName)>,
    pets: Query<(Entity, &CosEntity, &NetworkId, &EntityVitals)>,
    monsters: Query<(&RemoteEntity, &EntityVitals)>,
    mut subjects: ResMut<Subjects>,
) {
    let subjects = &mut subjects.0;
    subjects.clear();
    let me = me.single().ok();

    if toggle_on(&options, QUICKSTATE_OWNER) {
        if let (Some((who, _)), Some(fills)) = (me, own_fractions(&vitals)) {
            subjects.push(Subject::full(who, fills));
        }
    }

    if toggle_on(&options, QUICKSTATE_PARTY) {
        let local = me.and_then(|(_, name)| name).map(|name| name.0.as_str());
        let rows = roster
            .as_deref()
            .map(|roster| quick_party_rows(roster, local));
        let members: Vec<_> = rows
            .unwrap_or_default()
            .into_iter()
            .flatten()
            .filter(|member| member.hp_mp().is_some())
            .filter_map(|member| {
                Some((member.name.as_deref()?, member_vitals(member, None, false)))
            })
            .collect();
        for (who, kind, name) in &players {
            let member = members.iter().find(|member| member.0 == name.0);
            if let (RemoteEntity::Player, Some(member)) = (kind, member) {
                subjects.push(Subject::full(who, member.1));
            }
        }
    }

    if toggle_on(&options, QUICKSTATE_COS) {
        for (who, cos, id, vitals) in &pets {
            if cos_list.get(id.0).is_none() || !cos_has_bar(cos.kind, rider.0) {
                continue;
            }
            if let Some(hp) = fraction(vitals.hp, vitals.max_hp) {
                subjects.push(Subject::half(who, hp));
            }
        }
    }

    if toggle_on(&options, QUICKSTATE_MONSTER) {
        let target = selected
            .0
            .and_then(|who| Some((who, monsters.get(who).ok()?)));
        if let Some((who, (RemoteEntity::Monster, vitals))) = target {
            if let Some(hp) = fraction(vitals.hp, vitals.max_hp) {
                subjects.push(Subject::half(who, hp));
            }
        }
    }
}

fn request_layouts(mut layouts: ResMut<HudLayouts>, asset_server: Res<AssetServer>) {
    for file in [FULL_FILE, HALF_FILE] {
        layouts.request(&asset_server, file);
    }
}

fn id_of(control: &Element) -> Option<i32> {
    match control.entries.get("ID") {
        Some(Value::Integer(id)) => Some(*id),
        _ => None,
    }
}

/// The controls as the bar paints them. The files say `Text` "0" on each of them, which would draw
/// a nought, and leave the gauges without art.
fn finished(controls: &[Element]) -> Vec<Element> {
    let mut controls = controls.to_vec();
    for control in &mut controls {
        control.entries.remove("Text");
        let art = match id_of(control) {
            Some(HP_ID) => HP_ART,
            Some(MP_ID) => MP_ART,
            _ => continue,
        };
        control.entries.insert("DDJ".into(), Value::Str(art.into()));
    }
    controls
}

/// Builds the bar of `subject` from the controls of its window, already filled, and says whether it
/// could: the files are the player's, and one without its gauges gets no bar instead of a broken one.
fn build_bar(
    commands: &mut Commands,
    asset_server: &AssetServer,
    controls: &[Element],
    ui_camera: Entity,
    subject: &Subject,
) -> bool {
    let controls = finished(controls);
    let has = |wanted: i32| {
        controls
            .iter()
            .any(|control| id_of(control) == Some(wanted))
    };
    let gauges = [Some(HP_ID), subject.mp.map(|_| MP_ID)];
    let frame = controls
        .iter()
        .find(|control| id_of(control) == Some(FRAME_ID));
    let (Some(frame), true) = (frame, gauges.iter().flatten().all(|id| has(*id))) else {
        return false;
    };
    let width = control_rect(frame).2;

    let root = spawn_world_anchor_root(commands, ui_camera);
    commands
        .entity(root)
        .insert(DespawnOnExit(SceneState::GameWorld));
    let bar = commands
        .spawn((
            Name::from("quick state"),
            Node {
                position_type: PositionType::Absolute,
                ..default()
            },
            UiTransform {
                translation: Val2::px(-width / 2.0, -RAISE),
                ..default()
            },
            layer::NAMEPLATE,
            Visibility::Hidden,
            Pickable::IGNORE,
            ChildOf(root),
        ))
        .id();
    let no_text = HashMap::<String, String>::new();
    let parts = spawn_controls(
        commands,
        asset_server,
        &no_text,
        &TextFont::default(),
        controls.iter(),
        bar,
        1.0,
    );
    let hp = parts.by_id[&HP_ID];
    commands.entity(hp).insert(Gauge(subject.hp));
    let mp = subject.mp.map(|fill| {
        let gauge = parts.by_id[&MP_ID];
        commands.entity(gauge).insert(Gauge(fill));
        gauge
    });
    commands.entity(bar).insert(QuickBar {
        who: subject.who,
        hp,
        mp,
    });
    true
}

type Bars<'w, 's> = Query<'w, 's, (&'static QuickBar, &'static ChildOf, &'static mut Visibility)>;

/// Fills the bars and hangs each over the name of its character, at the point `change_bar` uses.
/// The bar of a character that has none any more goes with its root, and a missing one is built
/// as soon as the files are loaded. The fill is the share at once, with no animation
/// [F OpenVSRO, e404152d5].
fn show_bars(
    subjects: Res<Subjects>,
    (heads, rides): (Query<Head>, Rides),
    mut bars: Bars,
    mut roots: Query<&mut UiTransform, With<WorldAnchorRoot>>,
    mut gauges: Query<&mut Gauge>,
    camera: Query<(&Camera, &GlobalTransform), With<PlayerCamera>>,
    ui_camera: Query<Entity, With<Camera2d>>,
    (layouts, files, asset_server): (
        Res<HudLayouts>,
        Res<Assets<InterfaceTextAsset>>,
        Res<AssetServer>,
    ),
    mut warned: Local<bool>,
    mut commands: Commands,
    screen: UiScreen,
) {
    let camera = camera.iter().find(|(camera, _)| camera.is_active);
    for (bar, root, mut visibility) in bars.iter_mut() {
        let Some(subject) = subjects.0.iter().find(|subject| subject.who == bar.who) else {
            commands.entity(root.parent()).despawn();
            continue;
        };
        if let Ok(mut gauge) = gauges.get_mut(bar.hp) {
            gauge.set_if_neq(Gauge(subject.hp));
        }
        if let (Some(entity), Some(fill)) = (bar.mp, subject.mp) {
            if let Ok(mut gauge) = gauges.get_mut(entity) {
                gauge.set_if_neq(Gauge(fill));
            }
        }
        let head = heads.get(bar.who).ok();
        let point = head.map(|head| rides.label(&head, NAME_GAP));
        let point = point.and_then(|point| {
            camera.and_then(|(camera, eye)| project_world_anchor(camera, eye, point))
        });
        let (Some(point), Ok(mut root)) = (point, roots.get_mut(root.parent())) else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        move_ui_node(&mut root, screen.ui(point));
        visibility.set_if_neq(Visibility::Inherited);
    }

    let Some(ui_camera) = ui_camera.iter().next() else {
        return;
    };
    for subject in &subjects.0 {
        if bars.iter().any(|(bar, ..)| bar.who == subject.who) {
            continue;
        }
        let file = if subject.mp.is_some() {
            FULL_FILE
        } else {
            HALF_FILE
        };
        let tree = layouts.get(file, &files);
        let section = tree.and_then(|tree| tree.0.first());
        let built = section.is_some_and(|section| {
            build_bar(
                &mut commands,
                &asset_server,
                &section.structs,
                ui_camera,
                subject,
            )
        });
        if !built && !*warned && (tree.is_some() || layouts.failed(file, &asset_server)) {
            *warned = true;
            warn!("{file} cannot give a quick state bar");
        }
    }
}

/// Self-registration, one line in the HUD registry.
pub struct QuickStatePlugin;

impl Plugin for QuickStatePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Subjects>()
            .add_systems(OnEnter(SceneState::GameWorld), request_layouts)
            .add_systems(
                Update,
                (choose_subjects, show_bars)
                    .chain()
                    .run_if(in_state(SceneState::GameWorld)),
            );
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::ecs::world::CommandQueue;
    use bevy::ui::UiGlobalTransform;
    use packets::agent::party::PartyMemberCore;

    use super::*;
    use crate::plugins::cos::CosStatus;
    use crate::plugins::hud::window_smoke::layout_app;

    /// A world with everything [`choose_subjects`] reads, and the checkboxes `on` set.
    fn world(on: &[u16]) -> World {
        let mut options = GameOptions::default();
        for id in on {
            options.gameplay.toggles.insert(*id, true);
        }
        let mut world = World::new();
        world.insert_resource(options);
        world.insert_resource(PlayerVitals {
            hp: 50,
            mp: 30,
            max_hp: Some(100),
            max_mp: Some(60),
            ..default()
        });
        world.init_resource::<ActiveCosList>();
        world.init_resource::<RiderState>();
        world.init_resource::<SelectedEntity>();
        world.init_resource::<Subjects>();
        world
    }

    /// Who has a bar, in the order of their entities.
    fn chosen(world: &mut World) -> Vec<Subject> {
        world.run_system_once(choose_subjects).unwrap();
        let mut chosen = world.resource::<Subjects>().0.clone();
        chosen.sort_by_key(|subject| subject.who);
        chosen
    }

    fn vitals(hp: u32) -> EntityVitals {
        EntityVitals { hp, max_hp: 100 }
    }

    #[test]
    fn the_fill_is_the_share_of_the_maximum() {
        assert_eq!(fraction(50, 100), Some(0.5));
        assert_eq!(fraction(150, 100), Some(1.0));
        assert_eq!(fraction(5, 0), None);
    }

    #[test]
    fn the_own_bar_needs_its_checkbox_and_both_maxima() {
        let mut world = world(&[]);
        let me = world.spawn(Player).id();
        assert!(chosen(&mut world).is_empty(), "the checkbox ships off");
        let mut options = world.resource_mut::<GameOptions>();
        options.gameplay.toggles.insert(QUICKSTATE_OWNER, true);
        world.resource_mut::<PlayerVitals>().max_mp = None;
        assert!(chosen(&mut world).is_empty(), "the stats have not come");
        world.resource_mut::<PlayerVitals>().max_mp = Some(60);
        assert_eq!(chosen(&mut world), [Subject::full(me, (0.5, 0.5))]);
    }

    #[test]
    fn a_party_member_is_found_by_name_and_the_local_player_never() {
        let mut world = world(&[QUICKSTATE_PARTY]);
        world.spawn((Player, DisplayName("Me".into())));
        let ann = world.spawn((RemoteEntity::Player, DisplayName("Ann".into())));
        let ann = ann.id();
        for name in ["Bob", "Cy"] {
            world.spawn((RemoteEntity::Player, DisplayName(name.into())));
        }
        let member = |name: &str, hp_mp| PartyMemberCore {
            name: Some(name.into()),
            hp_mp,
            ..default()
        };
        // the nibbles of the wire: 0x65 is the HP 5 less 1 (40 %) and the MP 6 (60 %)
        let members = vec![
            member("Me", Some(0x65)),
            member("Ann", Some(0x65)),
            member("Cy", None),
        ];
        world.insert_resource(PartyRoster {
            members,
            ..default()
        });
        assert_eq!(chosen(&mut world), [Subject::full(ann, (0.4, 0.6))]);
    }

    fn spawn_cos(world: &mut World, id: u32, kind: CosKind, listed: bool) -> Entity {
        if listed {
            world.resource_mut::<ActiveCosList>().0.push(CosStatus {
                unique_id: id,
                ref_id: 0,
                kind,
                name: None,
                hp: 0,
                hp_max: 0,
                local_only: false,
            });
        }
        let cos = CosEntity {
            kind,
            owner_uid: None,
        };
        world
            .spawn((RemoteEntity::Npc, cos, NetworkId(id), vitals(50)))
            .id()
    }

    #[test]
    fn only_the_own_cos_has_a_bar_not_a_grab_pet_nor_a_mount_that_is_ridden() {
        let mut world = world(&[QUICKSTATE_COS]);
        let pet = spawn_cos(&mut world, 1, CosKind::GrowthPet, true);
        spawn_cos(&mut world, 2, CosKind::GrabPet, true);
        spawn_cos(&mut world, 3, CosKind::GrowthPet, false);
        let horse = spawn_cos(&mut world, 4, CosKind::Vehicle, true);
        let mut both = vec![pet, horse];
        both.sort();
        let who = |world: &mut World| chosen(world).iter().map(|s| s.who).collect::<Vec<_>>();
        assert_eq!(who(&mut world), both);
        world.resource_mut::<RiderState>().0 = Some(4);
        assert_eq!(who(&mut world), [pet]);
    }

    #[test]
    fn only_the_selected_monster_has_a_bar() {
        let mut world = world(&[QUICKSTATE_MONSTER]);
        let wolf = world.spawn((RemoteEntity::Monster, vitals(25))).id();
        world.spawn((RemoteEntity::Monster, vitals(25)));
        let shopkeeper = world.spawn((RemoteEntity::Npc, vitals(25))).id();
        assert!(chosen(&mut world).is_empty(), "nothing is selected");
        world.insert_resource(SelectedEntity(Some(wolf)));
        assert_eq!(chosen(&mut world), [Subject::half(wolf, 0.25)]);
        world.insert_resource(SelectedEntity(Some(shopkeeper)));
        assert!(chosen(&mut world).is_empty());
    }

    /// `ifquickstatewnd.txt` as the file has it: a `Text` of "0" on each control, and no art on
    /// the gauges.
    fn full_window() -> Vec<Element> {
        let control = |typ: &str, id: i32, [x, y, width, height]: [i32; 4], art: &str| {
            let entries = HashMap::from([
                ("ID".to_string(), Value::Integer(id)),
                (
                    "Rect".to_string(),
                    Value::Rect {
                        x,
                        y,
                        width,
                        height,
                    },
                ),
                ("DDJ".to_string(), Value::Str(art.to_string())),
                ("Text".to_string(), Value::Str("0".to_string())),
            ]);
            let (name, typ) = (format!("control {id}"), typ.to_string());
            Element { name, typ, entries }
        };
        let frame = r"interface\\ifcommon\\quick_hpmp_form.ddj";
        vec![
            control("CIFGauge", MP_ID, [2, 7, 70, 4], ""),
            control("CIFGauge", HP_ID, [2, 1, 70, 4], ""),
            control("CIFStatic", FRAME_ID, [0, 0, 74, 12], frame),
        ]
    }

    #[test]
    fn the_gauges_get_their_art_and_no_control_keeps_its_text() {
        let done = finished(&full_window());
        let art = |id: i32| {
            let control = done.iter().find(|control| id_of(control) == Some(id));
            control.and_then(|control| control.entries.get("DDJ"))
        };
        assert_eq!(art(HP_ID), Some(&Value::Str(HP_ART.into())));
        assert_eq!(art(MP_ID), Some(&Value::Str(MP_ART.into())));
        assert_eq!(art(FRAME_ID), full_window()[2].entries.get("DDJ"));
        assert!(done
            .iter()
            .all(|control| !control.entries.contains_key("Text")));
    }

    #[test]
    fn a_bar_hangs_centred_over_its_point_with_its_gauges_filled_and_no_text() {
        let (mut app, camera) = layout_app(UVec2::new(800, 600));
        let world = app.world_mut();
        let server = world.resource::<AssetServer>().clone();
        let subject = Subject::full(Entity::PLACEHOLDER, (0.25, 0.75));
        let mut queue = CommandQueue::default();
        let built = {
            let mut commands = Commands::new(&mut queue, world);
            build_bar(&mut commands, &server, &full_window(), camera, &subject)
        };
        queue.apply(world);
        assert!(built);
        let mut bars = world.query::<(Entity, &QuickBar, &ChildOf)>();
        let (bar, quick, root) = bars.single(world).unwrap();
        let (bar, hp, mp, root) = (bar, quick.hp, quick.mp.unwrap(), root.parent());
        world.get_mut::<UiTransform>(root).unwrap().translation = Val2::px(400.0, 300.0);
        app.update();

        let world = app.world_mut();
        assert_eq!(world.get::<Gauge>(hp), Some(&Gauge(0.25)));
        assert_eq!(world.get::<Gauge>(mp), Some(&Gauge(0.75)));
        assert_eq!(world.query::<&Text>().iter(world).count(), 0);
        // its corner: half the frame (74 px) to the left, and the raise over the point
        let laid_out = world.get::<UiGlobalTransform>(bar).unwrap();
        let corner = laid_out.transform_point2(Vec2::ZERO);
        assert_eq!(corner, Vec2::new(400.0 - 37.0, 300.0 - RAISE));

        let mut without_gauge = full_window();
        without_gauge.retain(|control| id_of(control) != Some(MP_ID));
        let mut queue = CommandQueue::default();
        let mut commands = Commands::new(&mut queue, world);
        assert!(!build_bar(
            &mut commands,
            &server,
            &without_gauge,
            camera,
            &subject
        ));
    }
}
