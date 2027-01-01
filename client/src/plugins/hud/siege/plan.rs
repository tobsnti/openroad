//! The plan of a fortress, where the war aide has its structures repaired and built up.
//!
//! Idea: the window shows what [`FortressWar`] knows of the structures, as everybody in the
//! fortress is told, on the picture that the map of the world has of it. A press on a sign picks the structure, and the
//! lines and the three buttons of `iffortressmap.txt` are for the picked one: a camp is built,
//! what has lost HP is repaired, and what is whole is built up to its next step. A press asks
//! first, and a yes sends the request. All of it is [F OpenVSRO, e404152d5].
//! The window goes with the talk to the aide.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{InteractionDisabled, ScrollPosition};
use bevy::ui_widgets::{Activate, Button};
use sro_textdata::media_path;
use sro_textdata::worldmap::MapDef;
use sro_ui::screen::UiScreen;
use sro_ui::tooltip::{Tooltip, TooltipSource};

use packets::agent::siege_request::{SiegeAsk, SiegeDone, SiegeRequest, SiegeResponse};
use packets::region::REGION_SIZE;

use crate::assets::resinfo::interface_text::InterfaceTextAsset;
use crate::assets::textdata::characterdata::{CharacterDataRow, StructureKind};
use crate::assets::textdata::siegeplaces::BuildPlace;
use crate::assets::FontAssets;
use crate::net::out::NetOut;
use crate::plugins::hud::game_window::abs_node;
use crate::plugins::hud::gold_amount::format_thousands;
use crate::plugins::hud::layout::{spawn_controls, HudLayouts};
use crate::plugins::hud::layout_window::{open_layout_window, LayoutWindow};
use crate::plugins::hud::npc_dialog::model::NpcDialogState;
use crate::plugins::hud::npc_dialog::ui::STRUCTURES;
use crate::plugins::hud::petition::PendingPetition;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::hud::world_map::model::player_global_xz;
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::entities::NetworkId;
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::net::siege::{FortressPlan, FortressWar};
use crate::plugins::player::Player;
use crate::plugins::textdata::{plain_text, ClientUiStrings, Tables};
use crate::plugins::ui_v2::choice_confirm::{
    ChoiceConfirmRequest, ChoiceConfirmState, ChoiceConfirmed,
};
use crate::plugins::world_origin::WorldOrigin;
use crate::util::region::world_to_du;

use super::{Ask, UiText};

const WINDOW_FILE: &str = "iffortressmap.txt";

/// `FortressMap` in `ginterface.txt`.
const SIZE: (f32, f32) = (828.0, 450.0);

/// The frame of the map, the lines and the buttons in the window, by their `ID`.
const MAP: i32 = 100;
const NAME: i32 = 50;
const CONDITION: i32 = 52;
const STEP: i32 = 54;
const DEFENCE: i32 = 56;
const DURABILITY: i32 = 58;
const FEATURES: i32 = 60;
const LINES: [i32; 6] = [NAME, CONDITION, STEP, DEFENCE, DURABILITY, FEATURES];
const BUILD: i32 = 61;
const REPAIR: i32 = 62;
const BUILD_UP: i32 = 63;

/// What of its frame the map takes [F OpenVSRO, e404152d5].
const VIEW: (f32, f32) = (608.0, 386.0);

/// The pictures of the signs are as large, and so is the glow around the picked one.
const SIGN: (f32, f32) = (24.0, 24.0);
const GLOW: (f32, f32) = (32.0, 32.0);
const GLOW_ART: &str = "media://icon/strut_effect.ddj";

/// A place for a barricade has a fence, and a yellow one while a barricade stands there: the
/// picture and what is cut out of it. Deviation (ADR 0009): the original has the yellow one blink.
const FENCES: [(&str, Rect); 2] = [
    ("media://interface/worldmap/map/gate.ddj", fence(0.0, 16.0)),
    (
        "media://interface/worldmap/map/gate_ani.ddj",
        fence(17.0, 34.0),
    ),
];

/// The posts that the aide serves and that send a guard away, a bit each: the master and the
/// administrator of the battle.
pub(super) const POSTS: u8 = 1 | 4;

/// The tag of the question for the kind of a tower, and its texts in the order of the choices.
const TOWER: &str = "fortress tower";
const TOWER_KIND: UiText = ("UIIT_PAG_FORT_BATTLEAIDE_UPGRADETYPE", "Upgrade type");
const TOWER_KINDS: [UiText; 4] = [
    (
        "UIIT_STT_FORT_BATTLEAIDE_UPGRADE_LIGTHNING",
        "Lightning attack class",
    ),
    ("UIIT_STT_FORT_BATTLEAIDE_UPGRADE_BLAZE", "Flame class"),
    (
        "UIIT_STT_FORT_BATTLEAIDE_UPGRADE_FREEZING",
        "Freezing class",
    ),
    ("UIIT_STT_FORT_BATTLEAIDE_UPGRADE_DARK", "Darkness class"),
];

const ASK_BUILD: UiText = (
    "UIIT_MSG_FORT_BATTLEAIDE_CONSTRUCTION_WINDOW_IMPROVE",
    "Do you want to construct [%s]?<br>[%s] gold and [%d] GP are demanded for construction.",
);
const ASK_REPAIR: UiText = (
    "UIIT_MSG_FORT_BATTLEAIDE_REPAIR_WINDOW_IMPROVE",
    "Do you want to repair [%s]?<br>[%s] gold is demanded for repair.",
);
const ASK_BUILD_UP: UiText = (
    "UIIT_MSG_FORT_BATTLEAIDE_UPGRADE_WINDOW_IMPROVE",
    "Do you want to upgrade [%s]?<br>[%s] gold and [%d] GP are demanded for upgrade.",
);

const fn fence(from: f32, to: f32) -> Rect {
    Rect {
        min: Vec2::new(from, 0.0),
        max: Vec2::new(to, 16.0),
    }
}

/// On the root of the window: the NPC that it is for, and the place that is picked.
#[derive(Component)]
pub struct PlanWindow {
    npc: Entity,
    picked: Option<u32>,
}

/// On what the signs stand on.
#[derive(Component)]
pub struct Signs;

/// On a line or a button of the window: its `ID`.
#[derive(Component)]
pub struct Part(i32);

/// On a button that can be pressed: how many kinds there are to choose from first.
#[derive(Component)]
pub struct Kinds(usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Condition {
    /// The place of a camp that nobody has built.
    NotBuilt,
    Whole,
    Damaged,
    Destroyed,
}

/// A structure of the fortress as the plan shows it.
struct Structure<'a> {
    place: &'a BuildPlace,
    row: &'a CharacterDataRow,
    name: &'a str,
    hp: u32,
    /// What it can be built up to.
    steps: &'a [String],
}

impl<'a> Structure<'a> {
    fn of(tables: &'a Tables, place: u32, ref_id: u32, hp: u32) -> Option<Self> {
        let (row, name) = super::news::structure(tables, ref_id as i32)?;
        Some(Self {
            place: tables.fortress_places.get(place)?,
            row,
            name,
            hp,
            steps: tables.fortress_places.steps(row.code_name()),
        })
    }

    fn most(&self) -> u32 {
        self.row.max_hp().unwrap_or(0)
    }

    fn condition(&self) -> Condition {
        match self.hp {
            _ if self.most() == 0 => Condition::NotBuilt,
            0 => Condition::Destroyed,
            hp if hp < self.most() => Condition::Damaged,
            _ => Condition::Whole,
        }
    }

    /// Its picture, which has another ground for one that lost HP and for ruins.
    fn picture(&self) -> Option<String> {
        let path = self.row.icon_path()?;
        Some(match self.condition() {
            Condition::Damaged => path.replace(".ddj", "_r.ddj"),
            Condition::Destroyed => path.replace(".ddj", "_d.ddj"),
            _ => path,
        })
    }

    fn line(&self, id: i32, tables: &Tables) -> String {
        let ui = |key, english| tables.ui_strings.get_or(key, english);
        match (id, self.condition()) {
            (NAME, _) if self.steps.is_empty() => {
                let most = ui("UIIT_STT_FORT_BATTLEAIDE_UPGRADE_MAX", "(MAX)");
                format!("{} {most}", self.name)
            }
            (NAME, _) => self.name.to_owned(),
            (_, Condition::NotBuilt) => String::new(),
            (CONDITION, Condition::Damaged) => ui(
                "UIIT_STT_FORT_BATTLEAIDE_STRUCTSTATUS_02",
                "Repair required",
            )
            .to_owned(),
            (CONDITION, Condition::Destroyed) => {
                ui("UIIT_STT_FORT_BATTLEAIDE_STRUCTSTATUS_03", "Destroyed").to_owned()
            }
            (CONDITION, _) => ui("UIIT_STT_FORT_BATTLEAIDE_STRUCTSTATUS_01", "Normal").to_owned(),
            (STEP, _) => {
                let step = self.row.level().unwrap_or(0).to_string();
                ui("UIIT_STT_RANK", "%d step").replacen("%d", &step, 1)
            }
            (DEFENCE, _) => self.row.physical_defence().unwrap_or(0).to_string(),
            (DURABILITY, _) => format!("{}/{}", self.hp, self.most()),
            _ => self.features(tables).unwrap_or_default().to_owned(),
        }
    }

    /// What it does to those who come near.
    fn features<'t>(&self, tables: &'t Tables) -> Option<&'t str> {
        let skill = tables
            .skill_data
            .get(&(self.row.default_skills().next()? as i32))?;
        tables.text_names.name(skill.tooltip_key()?)
    }

    /// What pointing at its sign says: the lines of the window, and what the next step takes.
    /// `minutes` have to pass before it can be built up.
    fn tip(&self, tables: &Tables, minutes: u32) -> String {
        let ui = |key, english| tables.ui_strings.get_or(key, english).trim_end();
        let mut text = self.line(NAME, tables);
        if self.condition() != Condition::NotBuilt {
            for (id, key, english) in [
                (CONDITION, "UIIT_MSG_GUILD_CONDITION", "Present status"),
                (STEP, "UIIT_STT_FORT_BATTLEAIDE_UPGRADE", "Upgraded"),
                (DURABILITY, "PARAM_DUR", "Durability"),
                (DEFENCE, "UIIT_STT_FORT_BATTLEAIDE_DEFENSE", "Defense power"),
            ] {
                text += &format!("\n{} : {}", ui(key, english), self.line(id, tables));
            }
        }
        if let Some(features) = self.features(tables) {
            let label = ui("UIIT_STT_FORT_BATTLEAIDE_FEATURE", "Features:");
            text += &format!("\n\n{label}\n{features}");
        }
        let next = self.steps.first();
        let next = next.and_then(|next| tables.character_index.id(next));
        let next = next.and_then(|next| tables.character_data.get(&next));
        let next = next.and_then(|next| next.structure_costs());
        let (Some(costs), Some(next)) = (self.row.structure_costs(), next) else {
            return text;
        };
        let [head, level, gold, points] = [
            ("PARAM_CONDITION_OF_NEXT_LEVEL", "Next level condition"),
            ("PARAM_REQ_LV", "Required level"),
            ("UIIT_STT_FORT_BATTLEAIDE_UPGRADE_GOLD", "Upgrade cost"),
            ("UIIT_STT_FORT_BATTLEAIDE_UPGRADE_GP", "Upgrading GP"),
        ]
        .map(|(key, english)| ui(key, english));
        text += &format!("\n\n{head}\n{level} {}", next.level);
        text += &format!("\n{gold} {} Gold", format_thousands(costs.gold.into()));
        text += &format!("\n{points} {} GP", costs.guild_points);
        if minutes > 0 {
            let (key, english) = (
                "UIIT_STT_FORT_BATTLEAIDE_UPGRADE_TIME",
                "Allowed after %d hours and %d minutes",
            );
            let row = ui(key, english).replacen("%d", &(minutes / 60).to_string(), 1);
            text += &format!("\n\n{}", row.replacen("%d", &(minutes % 60).to_string(), 1));
        }
        text
    }

    /// What the button `id` asks for, and nothing if it does not fit how the structure is.
    fn asks(&self, id: i32, ui: &ClientUiStrings) -> Option<(SiegeAsk, Vec<String>)> {
        let (fortress_id, place) = (self.place.fortress_id, self.place.id);
        let costs = self.row.structure_costs()?;
        let build_up = SiegeAsk::Upgrade {
            fortress_id,
            place,
            choice: 0,
        };
        let has_next = !self.steps.is_empty();
        let is_camp = self.place.kind == StructureKind::Defence;
        let (ask, text, gold) = match (id, self.condition()) {
            (BUILD, Condition::NotBuilt) if is_camp && has_next => {
                (build_up, ASK_BUILD, costs.gold.into())
            }
            (BUILD_UP, Condition::Whole) if has_next => (build_up, ASK_BUILD_UP, costs.gold.into()),
            (REPAIR, Condition::Damaged | Condition::Destroyed) => {
                let ask = SiegeAsk::Repair { fortress_id, place };
                (ask, ASK_REPAIR, costs.to_repair(self.hp, self.most()))
            }
            _ => return None,
        };
        let (gold, points) = (format_thousands(gold), costs.guild_points.to_string());
        let said = [self.name, gold.as_str(), points.as_str()];
        let text = plain_text(&format_template(ui.get_or(text.0, text.1), &said));
        Some((ask, text.split('\n').map(str::to_owned).collect()))
    }
}

/// The map of the world that shows the fortress: it bears its name.
fn map_of(tables: &Tables, fortress_id: u32) -> Option<&MapDef> {
    let fortress = tables.fortresses.get(fortress_id)?;
    let mut maps = tables.world_map.table()?.maps.iter();
    maps.find(|map| map.name_key == fortress.name_key)
}

/// The middle of a place on the map.
fn on_map(map: &MapDef, place: &BuildPlace) -> Vec2 {
    let [region_x, region_z] = place.region.to_le_bytes().map(f32::from);
    let [x, _, z] = place.at;
    let (x, z) = world_to_du(region_x * REGION_SIZE + x, region_z * REGION_SIZE + z);
    map.project(x, z)
}

pub fn request_layout(mut layouts: ResMut<HudLayouts>, asset_server: Res<AssetServer>) {
    layouts.request(&asset_server, WINDOW_FILE);
}

/// What an aide said is not kept for the next game.
pub fn close(mut plan: ResMut<FortressPlan>) {
    plan.0 = None;
}

fn press_close(_: On<Activate>, mut plan: ResMut<FortressPlan>) {
    plan.0 = None;
}

/// Opens the window for what an aide said, and shuts it when that is dropped. It is for the NPC
/// that the player talks to, and ends with that talk.
pub fn show_window(
    mut plan: ResMut<FortressPlan>,
    (state, cameras): (Res<NpcDialogState>, Query<Entity, With<Camera2d>>),
    windows: Query<(Entity, &PlanWindow)>,
    (origin, players): (Res<WorldOrigin>, Query<&Transform, With<Player>>),
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    mut commands: Commands,
) {
    let npc = state.npc();
    let open = windows.iter().next();
    let talking = open.map_or(npc.is_some(), |(_, window)| Some(window.npc) == npc);
    if !talking {
        plan.set_if_neq(FortressPlan(None));
    }
    let Some(now) = &plan.0 else {
        for (window, _) in &windows {
            commands.entity(window).despawn();
        }
        return;
    };
    let (None, Some(npc), Ok(camera)) = (open, npc, cameras.single()) else {
        return;
    };
    let Some(tree) = layouts.get(WINDOW_FILE, &files) else {
        return;
    };

    let LayoutWindow { content, scale } = open_layout_window(
        &mut commands,
        (&asset_server, &fonts, &tables),
        camera,
        PlanWindow { npc, picked: None },
        SIZE,
        STRUCTURES,
        press_close,
    );
    let parts = spawn_controls(
        &mut commands,
        &asset_server,
        &tables.ui_strings,
        &TextFont::from(fonts.two.clone()),
        tree.0.iter().rev().flat_map(|section| &section.structs),
        content,
        scale,
    );
    for id in LINES {
        if let Some(text) = parts.text_by_id.get(&id) {
            commands.entity(*text).insert((Part(id), Text::default()));
        }
    }
    for id in [BUILD, REPAIR, BUILD_UP] {
        if let Some(button) = parts.by_id.get(&id) {
            let off = (Part(id), InteractionDisabled);
            commands.entity(*button).insert(off).observe(press_button);
        }
    }

    let map = map_of(&tables, now.fortress_id);
    let (Some(frame), Some(map)) = (parts.by_id.get(&MAP), map) else {
        return;
    };
    let from = players.single().map_or(Vec2::ZERO, |player| {
        let (x, z) = player_global_xz(&origin, player);
        let (x, z) = world_to_du(x, z);
        map.project(x, z) - Vec2::from(VIEW) / 2.0
    });
    let view = Node {
        overflow: Overflow::scroll(),
        ..abs_node((3.0, 2.0, VIEW.0, VIEW.1), scale)
    };
    let view = (view, ScrollPosition(from * scale), ChildOf(*frame));
    let view = commands.spawn(view).observe(drag_map).id();
    // The picture may be larger than what is drawn on it.
    let ground = Node {
        overflow: Overflow::clip(),
        ..abs_node((0.0, 0.0, map.logical_w, map.logical_h), scale)
    };
    let whole = Node {
        position_type: PositionType::Absolute,
        width: Val::Percent(100.0 * map.tex_w / map.used_w),
        height: Val::Percent(100.0 * map.tex_h / map.used_h),
        ..default()
    };
    let picture = ImageNode {
        image: asset_server.load(media_path(&map.texture)),
        image_mode: NodeImageMode::Stretch,
        ..default()
    };
    commands
        .spawn((ground.clone(), ChildOf(view)))
        .with_child((whole, picture, Pickable::IGNORE));
    commands.spawn((Signs, ground, Pickable::IGNORE, ChildOf(view)));
}

/// The map is larger than the window and is pulled about in it.
fn drag_map(
    drag: On<PointerDrag>,
    mut views: Query<(&mut ScrollPosition, &ComputedNode)>,
    screen: UiScreen,
) {
    if let Ok((mut scroll, node)) = views.get_mut(drag.entity) {
        scroll.0 = node.scroll_position * node.inverse_scale_factor() - screen.ui(drag.delta);
    }
}

/// Shows the structures on the map and what is known of the picked one, whenever one of them
/// changes and once a minute, for the time that a structure still has to stand.
pub fn show_contents(
    (plan, war, roster): (Res<FortressPlan>, Res<FortressWar>, Res<GuildRoster>),
    windows: Query<(Ref<PlanWindow>, &LayoutWindow)>,
    (players, npcs): (Query<&CharacterInfo, With<Player>>, Query<&NetworkId>),
    (signs, mut lines, buttons): (
        Query<Entity, With<Signs>>,
        Query<(&Part, &mut Text)>,
        Query<(Entity, &Part), With<Button>>,
    ),
    (asset_server, tables, time): (Res<AssetServer>, Res<Tables>, Res<Time>),
    mut commands: Commands,
    mut shown_at: Local<u64>,
) {
    let (Some(now), Ok((window, layout))) = (&plan.0, windows.single()) else {
        return;
    };
    let minute = time.elapsed().as_secs() / 60;
    let changed = plan.is_changed()
        || war.is_changed()
        || roster.is_changed()
        || window.is_changed()
        || *shown_at != minute;
    if !changed {
        return;
    }
    *shown_at = minute;
    let stand: Vec<Structure> = war
        .structures_of(now.fortress_id)
        .filter_map(|one| Structure::of(&tables, one.place, one.ref_id, one.hp))
        .collect();

    for signs in &signs {
        let mut signs = commands.entity(signs);
        signs.despawn_related::<Children>();
        let Some(map) = map_of(&tables, now.fortress_id) else {
            continue;
        };
        signs.with_children(|signs| {
            let barricades = tables.fortress_places.of_kind(StructureKind::Barricade);
            for place in barricades.filter(|place| place.fortress_id == now.fortress_id) {
                let stands = stand
                    .iter()
                    .any(|one| one.place.id == place.id && one.hp > 0);
                let (art, cut) = FENCES[usize::from(stands)];
                let middle = on_map(map, place);
                let fence = ImageNode {
                    rect: Some(cut),
                    image_mode: NodeImageMode::Stretch,
                    ..ImageNode::new(asset_server.load(art))
                };
                let node = around(middle, (cut.width(), cut.height()), layout.scale);
                signs.spawn((node, fence, Pickable::IGNORE));
            }
            for one in &stand {
                let Some(picture) = one.picture() else {
                    continue;
                };
                let id = one.place.id;
                let art = |path: String| ImageNode {
                    image_mode: NodeImageMode::Stretch,
                    ..ImageNode::new(asset_server.load(path))
                };
                let minutes = now.minutes_left(id, time.elapsed());
                let mut sign = signs.spawn((
                    Name::new(one.name.to_owned()),
                    around(on_map(map, one.place), SIGN, layout.scale),
                    art(picture),
                    TooltipSource(Tooltip::plain(one.tip(&tables, minutes))),
                    Hovered::default(),
                ));
                if window.picked == Some(id) {
                    let glow = around(Vec2::from(SIGN) / 2.0, GLOW, layout.scale);
                    sign.with_child((glow, art(GLOW_ART.to_owned()), Pickable::IGNORE));
                }
                // An attacker's post is not the aide's to serve.
                if one.place.kind != StructureKind::CommandPost {
                    let pick = move |_: On<Activate>, mut windows: Query<&mut PlanWindow>| {
                        for mut window in &mut windows {
                            window.picked = Some(id);
                        }
                    };
                    sign.insert(Button).observe(pick);
                }
            }
        });
    }

    let picked = stand.iter().find(|one| Some(one.place.id) == window.picked);
    for (Part(id), mut text) in &mut lines {
        text.0 = picked.map_or(String::new(), |one| one.line(*id, &tables));
    }
    let own = players.single().ok();
    let own = own.and_then(|info| roster.member(info.name.as_deref()?));
    let may = own.is_some_and(|own| own.fortress_position & POSTS != 0);
    let target = npcs.get(window.npc).ok().filter(|_| may);
    for (button, Part(id)) in &buttons {
        let mut button = commands.entity(button);
        let asks = picked.and_then(|one| Some((one, one.asks(*id, &tables.ui_strings)?)));
        let (Some(target), Some((one, (ask, lines)))) = (target, asks) else {
            button.insert(InteractionDisabled).remove::<Ask>();
            continue;
        };
        let request = SiegeRequest {
            target: target.0,
            ask,
        };
        let kinds = if *id == BUILD_UP { one.steps.len() } else { 1 };
        let asks = (Ask { request, lines }, Kinds(kinds));
        button.insert(asks).remove::<InteractionDisabled>();
    }
}

/// A node of this size with its middle at `middle`.
fn around(middle: Vec2, (width, height): (f32, f32), scale: f32) -> Node {
    let left = middle.x - width / 2.0;
    let top = middle.y - height / 2.0;
    abs_node((left, top, width, height), scale)
}

/// A tower can be built up to one of four, so the player first says to which.
fn press_button(
    press: On<Activate>,
    asks: Query<(&Ask, &Kinds)>,
    tables: Res<Tables>,
    mut choice: ResMut<ChoiceConfirmState>,
    mut pending: ResMut<PendingPetition>,
) {
    let Ok((ask, Kinds(kinds))) = asks.get(press.entity) else {
        return;
    };
    if *kinds < 2 {
        pending.0 = Some(ask.question());
        return;
    }
    let ui = |(key, english)| tables.ui_strings.get_or(key, english).to_owned();
    choice.ask(ChoiceConfirmRequest {
        tag: TOWER,
        prompt: ui(TOWER_KIND),
        options: TOWER_KINDS.into_iter().take(*kinds).map(ui).collect(),
    });
}

/// The kind of the tower is chosen: now comes the question that every work has.
pub fn on_tower_chosen(
    mut chosen: MessageReader<ChoiceConfirmed>,
    asks: Query<(&Ask, &Part)>,
    mut pending: ResMut<PendingPetition>,
) {
    for one in chosen.read().filter(|one| one.tag == TOWER) {
        let ask = asks.iter().find(|(_, Part(id))| *id == BUILD_UP);
        let Some(mut ask) = ask.map(|(ask, _)| ask.clone()) else {
            continue;
        };
        if let SiegeAsk::Upgrade { choice, .. } = &mut ask.request.ask {
            *choice = one.option as u8;
        }
        pending.0 = Some(ask.question());
    }
}

/// What was built up has to stand before its next step. For how long, the aide is asked again.
pub fn ask_times(
    mut answers: MessageReader<SiegeResponse>,
    windows: Query<&PlanWindow>,
    npcs: Query<&NetworkId>,
    out: NetOut,
) {
    for answer in answers.read() {
        let SiegeResponse::Done(SiegeDone::Upgraded { fortress_id, .. }) = *answer else {
            continue;
        };
        let window = windows.single().ok();
        let npc = window.and_then(|window| npcs.get(window.npc).ok());
        if let Some(NetworkId(target)) = npc {
            let ask = SiegeAsk::BuildTimes { fortress_id };
            out.send(SiegeRequest {
                target: *target,
                ask,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::guild::GuildMember;
    use packets::agent::siege::{SiegeUpdate, StructureStatus};
    use packets::agent::siege_request::BuildTime;
    use packets::region::region_id;
    use sro_textdata::names::TextdataNames;
    use sro_textdata::worldmap::WorldMapTable;

    use super::*;
    use crate::assets::textdata::characterdata::CharacterData;
    use crate::assets::textdata::siegeplaces::FortressPlaces;
    use crate::assets::textdata::test_row;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
    use crate::plugins::hud::community::guild::test::{member, record};
    use crate::plugins::hud::npc_dialog::model::DialogPage;
    use crate::plugins::hud::petition::Question;
    use crate::plugins::hud::siege::test::{hear, jangan};
    use crate::plugins::hud::window_smoke::{hud_app, plant_tree};
    use crate::plugins::textdata::{
        ClientCharacterData, ClientCharacterIndex, ClientTextNames, ClientWorldMap,
    };

    const UID: u32 = 7;

    /// The place of each structure, its number and its kind in `characterdata`.
    const HEART: (u32, u32, &str) = (43, 101, "1");
    const TOWER: (u32, u32, &str) = (44, 102, "2");
    const CAMP: (u32, u32, &str) = (45, 103, "4");
    const POST: (u32, u32, &str) = (46, 104, "5");

    /// A heart and a tower of 1000 HP, a camp that nobody has built and the post of an attacker
    /// in the fortress of Jangan, with one next step for each and four for the tower.
    fn tables() -> Tables {
        let row = |id: u32, kind: &str, cells: [(usize, u32); 7]| -> (i32, CharacterDataRow) {
            let mut fields = vec![String::from("0"); 105];
            fields[1] = id.to_string();
            fields[2] = format!("S{id}");
            fields[5] = format!("SN_S{id}");
            fields[54] = format!("etc\\s{id}.ddj");
            for (column, tid) in ["1", "2", "5", kind].into_iter().enumerate() {
                fields[9 + column] = tid.to_owned();
            }
            for (column, value) in cells {
                fields[column] = value.to_string();
            }
            (id as i32, test_row(fields))
        };
        // Whether it can be mended from ruins and for how much, the level for it, its step and
        // HP, and the gold and the points for the next step.
        let cells = |repair, level, step, hp, gold, points| {
            [
                (23, 1),
                (27, repair),
                (33, level),
                (57, step),
                (59, hp),
                (94, gold),
                (95, points),
            ]
        };
        let rows = [
            row(HEART.1, HEART.2, cells(2000, 0, 1, 1000, 10_000, 1000)),
            row(TOWER.1, TOWER.2, cells(2000, 0, 1, 1000, 10_000, 1000)),
            row(CAMP.1, CAMP.2, cells(0, 0, 0, 0, 5000, 500)),
            row(POST.1, POST.2, cells(0, 0, 1, 1000, 0, 0)),
            row(200, "1", cells(2000, 40, 2, 1200, 0, 0)),
        ];
        let place = |(id, model, _): (u32, u32, &str), kind| BuildPlace {
            id,
            fortress_id: 1,
            kind,
            shows: format!("S{model}"),
            region: region_id(168, 97),
            at: [960.0, 0.0, 960.0],
            yaw: 0.0,
        };
        let next = ["S200"; 4];
        let places = FortressPlaces::default()
            .with(place(HEART, StructureKind::Heart))
            .with(place(TOWER, StructureKind::Tower))
            .with(place(CAMP, StructureKind::Defence))
            .with(place(POST, StructureKind::CommandPost))
            .with_steps("S101", &next[..1])
            .with_steps("S102", &next)
            .with_steps("S103", &next[..1]);
        let names = [
            ("SN_FORTRESS_JANGAN", "Jangan Fortress"),
            ("SN_S101", "Heart"),
            ("SN_S102", "Tower"),
            ("SN_S103", "Camp"),
            ("SN_S104", "Post"),
        ];
        let names = names.map(|(key, name)| (key.to_owned(), name.to_owned()));
        let map = MapDef {
            id: 1001,
            tiled: false,
            texture: "interface/worldmap/map/map_fort_jangan.ddj".to_owned(),
            tex_w: 1024.0,
            tex_h: 1024.0,
            used_w: 1024.0,
            used_h: 819.0,
            logical_w: 1024.0,
            logical_h: 819.0,
            x1: 166,
            z1: 99,
            x2: 171,
            z2: 95,
            off_left: 0.0,
            off_top: 0.0,
            off_right: 0.0,
            off_bottom: 0.0,
            name_key: "SN_FORTRESS_JANGAN".to_owned(),
            enabled: true,
        };
        let map = WorldMapTable {
            maps: vec![map],
            ..default()
        };
        Tables {
            character_data: ClientCharacterData::from_table(CharacterData(rows.into())),
            character_index: ClientCharacterIndex::from_pairs([("S200".to_owned(), 200)]),
            text_names: ClientTextNames::from_table(TextdataNames(names.into())),
            fortress_places: places,
            world_map: ClientWorldMap::from_table(map),
            ..jangan()
        }
    }

    /// The player "Aide" has this post in the guild that holds the fortress and talks to the
    /// war aide, who tells the times. Everything stands whole but the camp.
    fn talk(post: u8) -> App {
        let mut app = hud_app();
        let controls = [
            ("MAP", MAP),
            ("NAME", NAME),
            ("CONDITION", CONDITION),
            ("STEP", STEP),
            ("DEFENCE", DEFENCE),
            ("DURABILITY", DURABILITY),
            ("FEATURES", FEATURES),
            ("BUILD", BUILD),
            ("REPAIR", REPAIR),
            ("BUILD_UP", BUILD_UP),
        ];
        plant_tree(&mut app, WINDOW_FILE, &controls);
        app.insert_resource(tables());
        let mut guild = record();
        guild.members.push(GuildMember {
            fortress_position: post,
            ..member("Aide", false)
        });
        app.world_mut().resource_mut::<GuildRoster>().data = Some(guild);
        let info = CharacterInfo {
            name: Some("Aide".to_owned()),
            ..default()
        };
        let world = app.world_mut();
        world.spawn((Player, info, Transform::default()));
        let npc = world.spawn(NetworkId(UID)).id();
        app.insert_resource(SelectedEntity(Some(npc)));
        app.insert_resource(NpcDialogState::Open {
            npc,
            page: DialogPage::Options,
            offers: Vec::new(),
        });
        list(&mut app, [1000, 1000]);
        let wait = BuildTime {
            place: HEART.0,
            minutes: 90,
        };
        let times = SiegeDone::BuildTimes {
            fortress_id: 1,
            times: vec![wait],
        };
        hear(&mut app, times);
        // The planted controls are labels.
        let world = app.world_mut();
        let mut buttons = world.query_filtered::<Entity, (With<Part>, Without<Text>)>();
        for button in buttons.iter(world).collect::<Vec<_>>() {
            world.entity_mut(button).insert(Button);
        }
        app
    }

    /// The structures as the server lists them, with this HP for the heart and the tower.
    fn list(app: &mut App, [heart, tower]: [u32; 2]) {
        let one = |(place, ref_id, _): (u32, u32, &str), hp| StructureStatus {
            place,
            ref_id,
            hp,
            ..default()
        };
        app.world_mut().write_message(SiegeUpdate::Structures {
            fortress_id: 1,
            structures: vec![
                one(HEART, heart),
                one(TOWER, tower),
                one(CAMP, 0),
                one(POST, 1000),
            ],
        });
        app.update();
        app.update();
    }

    fn press(app: &mut App, name: &str) {
        let world = app.world_mut();
        let mut controls = world.query::<(Entity, &Name)>();
        let mut controls = controls.iter(world);
        let control = controls.find(|(_, control)| control.as_str() == name);
        let entity = control.expect("a control of that name").0;
        world.trigger(Activate { entity });
        app.update();
        app.update();
    }

    /// What the buttons that can be pressed ask for, by their `ID`.
    fn offered(app: &mut App) -> Vec<(i32, SiegeAsk, Vec<String>)> {
        let world = app.world_mut();
        let mut buttons = world.query_filtered::<(&Part, &Ask), Without<InteractionDisabled>>();
        let buttons = buttons.iter(world);
        let asks = buttons.map(|(Part(id), ask)| {
            assert_eq!(ask.request.target, UID);
            (*id, ask.request.ask.clone(), ask.lines.clone())
        });
        asks.collect()
    }

    fn shown(app: &mut App) -> Vec<String> {
        let world = app.world_mut();
        let mut lines = world.query::<(&Part, &Text)>();
        let mut lines: Vec<_> = lines.iter(world).collect();
        lines.sort_by_key(|(Part(id), _)| *id);
        lines.into_iter().map(|(_, text)| text.0.clone()).collect()
    }

    fn built_up(place: u32, choice: u8) -> SiegeAsk {
        SiegeAsk::Upgrade {
            fortress_id: 1,
            place,
            choice,
        }
    }

    /// What is whole is built up, a camp is built and what has lost HP is repaired, each for
    /// its price. Only those who have a post for the battle can.
    #[test]
    fn the_picked_structure_offers_the_one_work_that_it_needs() {
        let mut app = talk(4);
        assert!(offered(&mut app).is_empty(), "nothing is picked yet");
        press(&mut app, "Heart");
        let lines = ["Heart", "Normal", "1 step", "0", "1000/1000", ""];
        assert_eq!(shown(&mut app), lines);
        let said = |lines: [&str; 2]| lines.map(str::to_owned).to_vec();
        let asks = said([
            "Do you want to upgrade [Heart]?",
            "[10,000] gold and [1000] GP are demanded for upgrade.",
        ]);
        let work = (BUILD_UP, built_up(HEART.0, 0), asks);
        assert_eq!(offered(&mut app), [work]);

        press(&mut app, "Camp");
        assert_eq!(shown(&mut app), ["Camp", "", "", "", "", ""]);
        let asks = said([
            "Do you want to construct [Camp]?",
            "[5,000] gold and [500] GP are demanded for construction.",
        ]);
        let work = (BUILD, built_up(CAMP.0, 0), asks);
        assert_eq!(offered(&mut app), [work]);

        press(&mut app, "Heart");
        list(&mut app, [400, 1000]);
        assert_eq!(shown(&mut app)[1], "Repair required");
        let ask = SiegeAsk::Repair {
            fortress_id: 1,
            place: HEART.0,
        };
        let asks = said([
            "Do you want to repair [Heart]?",
            "[1,200] gold is demanded for repair.",
        ]);
        assert_eq!(offered(&mut app), [(REPAIR, ask, asks)]);
        list(&mut app, [0, 1000]);
        assert_eq!(shown(&mut app)[1], "Destroyed");

        let mut app = talk(2);
        press(&mut app, "Heart");
        assert_eq!(shown(&mut app)[0], "Heart");
        assert!(offered(&mut app).is_empty(), "the deputy may not");
    }

    /// The kind of a tower is chosen before the question, and both go to the server.
    #[test]
    fn a_tower_is_built_up_to_the_kind_that_the_player_chose() {
        let mut app = talk(1);
        press(&mut app, "Tower");
        press(&mut app, "BUILD_UP");
        assert!(app.world().resource::<PendingPetition>().0.is_none());
        let asked = app.world().resource::<ChoiceConfirmState>().request.clone();
        let asked = asked.expect("the kind is asked for");
        assert_eq!(asked.options.len(), 4);
        app.world_mut().write_message(ChoiceConfirmed {
            tag: asked.tag,
            option: 2,
        });
        app.update();
        let pending = app.world().resource::<PendingPetition>().0.clone();
        let Some(Question::Fortress { request, .. }) = pending else {
            panic!("the work is asked about");
        };
        assert_eq!(request.ask, built_up(TOWER.0, 2));
    }

    /// Pointing at a structure tells what its next step takes, and its sign is another when it
    /// lost HP.
    #[test]
    fn a_sign_tells_the_next_step_and_shows_the_damage() {
        let tables = tables();
        let heart = |hp| Structure::of(&tables, HEART.0, HEART.1, hp).expect("it has a place");
        let picture = |hp| heart(hp).picture();
        assert_eq!(picture(1000).as_deref(), Some("media://icon/etc/s101.ddj"));
        assert_eq!(picture(999).as_deref(), Some("media://icon/etc/s101_r.ddj"));
        assert_eq!(picture(0).as_deref(), Some("media://icon/etc/s101_d.ddj"));
        let tip = "Heart\nPresent status : Normal\nUpgraded : 1 step\nDurability : 1000/1000\n\
                   Defense power : 0\n\nNext level condition\nRequired level 40\n\
                   Upgrade cost 10,000 Gold\nUpgrading GP 1000 GP\n\n\
                   Allowed after 1 hours and 30 minutes";
        assert_eq!(heart(1000).tip(&tables, 90), tip);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. The NPC, the kind 24 and
    /// the fortress.
    #[test]
    fn the_aide_is_asked_for_the_times_again_once_something_is_built_up() {
        let mut app = talk(1);
        let (connection, _peer) = SilkroadConnection::loopback();
        let agent = app.world_mut().spawn((connection, AgentConnection)).id();
        let done = SiegeDone::Upgraded {
            fortress_id: 1,
            place: HEART.0,
            choice: 0,
        };
        app.update();
        app.world_mut().write_message(SiegeResponse::Done(done));
        // What is asked for goes out after `Update`.
        app.world_mut().run_schedule(Update);
        let connection = app.world().get::<SilkroadConnection>(agent).unwrap();
        let asked = (0x705E_u16, vec![7_u8, 0, 0, 0, 24, 1, 0, 0, 0]);
        assert_eq!(connection.queued(), [asked]);
    }
}
