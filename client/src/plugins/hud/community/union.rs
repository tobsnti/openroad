//! The Union page — page 11 of the Community window
//! (`GDR_COMMUNITY_GUILD_RELATIONS`).
//!
//! `ifguildrelations.txt` says where on the page the union stands,
//! `ifallianceguild.txt` what is there and `ifallianceguildslot.txt` what a row of
//! its list has. All three are read from the player's own files. What shows is made
//! anew when the guild, its union or the view of it changes.
//!
//! The list goes by the numbers of the guilds until a press on its head sorts it by
//! the name or by the level. A press on a row picks the guild that the lower box and
//! "Expel" are about [F OpenVSRO, e404152d5].
//!
//! **Two stated deviations (ADR 0009).** The list draws no scroll bar, since it has
//! room for every guild of a union. And the guilds that the player's is at war with,
//! which the original shows on this page too, are not here yet.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, Button};

use packets::agent::guild_union::UnionGuild;

use crate::assets::resinfo::interface_text::InterfaceTextAsset;
use crate::assets::FontAssets;
use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
use crate::plugins::hud::community::model::{CommunityPage, CommunityState};
use crate::plugins::hud::community::page::{race_mark, small_font, spawn_row, spawn_tree};
use crate::plugins::hud::community::ui::CommunityPageRoot;
use crate::plugins::hud::layout::{
    control, control_rect, section_with, spawn_controls, HudLayouts,
};
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::net::entities::{NetworkId, RemoteEntity};
use crate::plugins::net::guild::level::GuildLevel;
use crate::plugins::net::guild::union::UNION_ROOM;
use crate::plugins::net::guild::{GuildAction, GuildRoster};
use crate::plugins::textdata::Tables;

/// The trees of the page, of the union in it and of one row.
pub(super) const PAGE_FILE: &str = "ifguildrelations.txt";
pub(super) const UNION_FILE: &str = "ifallianceguild.txt";
pub(super) const ROW_FILE: &str = "ifallianceguildslot.txt";

/// Their controls, in the data's own spelling.
const PLACE: &str = "GDR_GUILD_RELATIONS_ALLIANCE";
const PAGE_TILE: &str = "GDR_GUILD_RELATIONS_BG";
const LIST: &str = "GDR_ALLIANCE_LIST_SCROLLMGR";

/// The statics that a live value goes into, by their `ID`.
const LEADER: i32 = 26;
const LEADER_RACE: i32 = 27;
const LEADER_MASTER: i32 = 28;
const HOW_MANY: i32 = 29;
const PICKED: i32 = 47;
const PICKED_LEVEL: i32 = 48;
const PICKED_RACE: i32 = 49;
const PICKED_MASTER: i32 = 50;
const PICKED_MEMBERS: i32 = 51;
const ROW_NAME: i32 = 11;
const ROW_LEVEL: i32 = 12;

/// The row of the guild that leads the union [F OpenVSRO, e404152d5].
const LEADER_COLOR: Color = Color::srgb(1.0, 180.0 / 255.0, 81.0 / 255.0);

/// How the page shows the union.
#[derive(Resource, Default, Debug, PartialEq, Eq)]
pub struct UnionView {
    /// The number of the guild whose row was pressed.
    picked: Option<u32>,
    order: Order,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
enum Order {
    #[default]
    Number,
    Name,
    Level,
}

impl UnionView {
    /// The guilds of the union, from the top of the list.
    fn guilds(&self, roster: &GuildRoster) -> Vec<UnionGuild> {
        let mut guilds = roster.allies();
        guilds.sort_by_key(|guild| guild.guild_id);
        match self.order {
            Order::Number => {}
            Order::Name => guilds.sort_by(|one, other| one.name.cmp(&other.name)),
            // The highest first, and of two alike the one with the higher number.
            Order::Level => {
                guilds.sort_by_key(|guild| guild.level);
                guilds.reverse();
            }
        }
        guilds
    }
}

/// What there is to press besides the rows.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
enum UnionButton {
    SortByName,
    SortByLevel,
    Invite,
    Leave,
    Expel,
}

/// The buttons by their `ID`.
const BUTTONS: [(i32, UnionButton); 5] = [
    (63, UnionButton::SortByName),
    (64, UnionButton::SortByLevel),
    (81, UnionButton::Invite),
    (82, UnionButton::Leave),
    (83, UnionButton::Expel),
];

/// A row, by the number of its guild.
#[derive(Component)]
struct UnionRow(u32);

/// Whether the control of this `ID` shows: some say something of the union or of the
/// picked guild, and one each says that there is none.
fn shows(id: i32, union: bool, picked: bool) -> bool {
    match id {
        21..=29 => union,
        30 => !union,
        42..=51 => picked,
        52 => !picked,
        _ => true,
    }
}

/// Make the page anew when what it shows has changed, and first when its trees have
/// loaded.
pub fn update_union_page(
    (state, roster, view): (Res<CommunityState>, Res<GuildRoster>, Res<UnionView>),
    vitals: Res<PlayerVitals>,
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    pages: Query<(Entity, &CommunityPageRoot, Has<Children>)>,
    mut commands: Commands,
) {
    let mut pages = pages.iter();
    let Some((page, _, drawn)) = pages.find(|(_, page, _)| page.0 == CommunityPage::GuildRelations)
    else {
        return;
    };
    let changed = state.is_changed() || roster.is_changed() || view.is_changed();
    if !state.shows(CommunityPage::GuildRelations) || (drawn && !changed) {
        return;
    }
    let [Some(page_tree), Some(union_tree), Some(row_tree)] =
        [PAGE_FILE, UNION_FILE, ROW_FILE].map(|file| layouts.get(file, &files))
    else {
        return;
    };
    let Some(back) = section_with(page_tree, PLACE) else {
        return;
    };

    let s = hud_scale();
    let ui_strings = &tables.ui_strings;
    let font = small_font(&fonts);
    commands.entity(page).despawn_related::<Children>();
    let back = back.structs.iter();
    let place = spawn_controls(
        &mut commands,
        &asset_server,
        ui_strings,
        &font,
        back.filter(|part| [PAGE_TILE, PLACE].contains(&part.name.as_str())),
        page,
        s,
    )
    .by_name[PLACE];
    // The first section lies under the others, and in each the first control on top.
    let sections = union_tree.0.iter().rev();
    let parts = spawn_tree(
        &mut commands,
        &asset_server,
        ui_strings,
        &font,
        sections.flat_map(|section| &section.structs),
        place,
        s,
    );

    let guilds = view.guilds(&roster);
    let find = |id: Option<u32>| guilds.iter().find(|guild| Some(guild.guild_id) == id);
    let leader = find(roster.union.as_ref().map(|union| union.master_guild));
    let picked = find(view.picked);
    for (id, part) in &parts.by_id {
        if !shows(*id, leader.is_some(), picked.is_some()) {
            commands.entity(*part).despawn();
        }
    }
    let level = |guild: &UnionGuild| {
        let row = ui_strings.get_or("UIIT_STT_LV_LEVEL", "Lv %d");
        format_template(row, &[&guild.level.to_string()])
    };
    let mut texts = Vec::new();
    let mut races = Vec::new();
    if let Some(guild) = leader {
        texts.extend([
            (LEADER, guild.name.clone()),
            (LEADER_MASTER, guild.master.clone()),
            (HOW_MANY, format!("{}/{UNION_ROOM}", guilds.len())),
        ]);
        races.push((LEADER_RACE, guild));
    }
    if let Some(guild) = picked {
        let room = GuildLevel::of(guild.level).map_or(0, |level| level.members);
        texts.extend([
            (PICKED, guild.name.clone()),
            (PICKED_LEVEL, level(guild)),
            (PICKED_MASTER, guild.master.clone()),
            (PICKED_MEMBERS, format!("{}/{room}", guild.member_count)),
        ]);
        races.push((PICKED_RACE, guild));
    }
    for (id, text) in texts {
        if let Some(part) = parts.text_by_id.get(&id) {
            commands.entity(*part).insert(Text::new(text));
        }
    }
    for (id, guild) in races {
        if let Some(part) = parts.by_id.get(&id) {
            let mark = asset_server.load(race_mark(&tables, guild.master_ref_id));
            commands.entity(*part).insert(ImageNode::new(mark));
        }
    }

    let rights = roster.union_rights(&vitals.name);
    for (id, button) in BUTTONS {
        let Some(part) = parts.by_id.get(&id) else {
            continue;
        };
        let may = match button {
            UnionButton::SortByName | UnionButton::SortByLevel => true,
            UnionButton::Invite => rights.invite,
            UnionButton::Leave => rights.leave,
            UnionButton::Expel => rights.expel,
        };
        let mut part = commands.entity(*part);
        part.insert((button, Button, Hovered::default(), Pickable::default()))
            .observe(on_union_button);
        if !may {
            part.insert(InteractionDisabled);
        }
    }

    let (Some(list), Some(rect)) = (
        parts.by_name.get(LIST),
        section_with(union_tree, LIST).and_then(|section| control(section, LIST)),
    ) else {
        return;
    };
    let (.., width, _) = control_rect(rect);
    for (row, guild) in guilds.iter().enumerate() {
        let is = |other: Option<&UnionGuild>| other == Some(guild);
        let list = (*list, width);
        let row = spawn_row(&mut commands, &asset_server, list, row, is(picked), s)
            .insert(UnionRow(guild.guild_id))
            .observe(on_union_row)
            .id();
        let cells = spawn_controls(
            &mut commands,
            &asset_server,
            ui_strings,
            &font,
            row_tree.0.iter().flat_map(|section| &section.structs),
            row,
            s,
        );
        let color = if is(leader) {
            LEADER_COLOR
        } else {
            Color::WHITE
        };
        for (id, text) in [(ROW_NAME, guild.name.clone()), (ROW_LEVEL, level(guild))] {
            if let Some(cell) = cells.text_by_id.get(&id) {
                commands
                    .entity(*cell)
                    .insert((Text::new(text), TextColor(color)));
            }
        }
    }
}

fn on_union_row(mut press: On<PointerPress>, rows: Query<&UnionRow>, mut view: ResMut<UnionView>) {
    press.propagate(false);
    if let Ok(row) = rows.get(press.entity) {
        view.picked = Some(row.0);
    }
}

/// "Apply" asks the player who is selected, and nobody without one. The other two ask
/// back first.
fn on_union_button(
    press: On<Activate>,
    buttons: Query<&UnionButton>,
    (selected, players): (Res<SelectedEntity>, Query<(&NetworkId, &RemoteEntity)>),
    roster: Res<GuildRoster>,
    mut view: ResMut<UnionView>,
    mut pending: ResMut<PendingPetition>,
    mut actions: MessageWriter<GuildAction>,
) {
    match buttons.get(press.entity) {
        Ok(UnionButton::SortByName) => view.order = Order::Name,
        Ok(UnionButton::SortByLevel) => view.order = Order::Level,
        Ok(UnionButton::Invite) => {
            let selected = selected.0.and_then(|entity| players.get(entity).ok());
            if let Some((id, RemoteEntity::Player)) = selected {
                actions.write(GuildAction::Ally(id.0));
            }
        }
        Ok(UnionButton::Leave) => {
            pending.0 = Some(Question::Guild(GuildAction::LeaveUnion));
        }
        Ok(UnionButton::Expel) => {
            let mut guilds = roster.allies().into_iter();
            if let Some(guild) = guilds.find(|guild| Some(guild.guild_id) == view.picked) {
                pending.0 = Some(Question::Guild(GuildAction::ExpelGuild(guild.guild_id)));
            }
        }
        Err(_) => {}
    }
}

#[cfg(test)]
mod test {
    use packets::agent::guild_union::UnionData;

    use super::*;
    use crate::plugins::hud::community::guild::test::{member, record};
    use crate::plugins::hud::window_smoke::{click, hud_app, plant_tree};
    use crate::plugins::net::guild::union::tests::guild;

    const NO_UNION: i32 = 30;
    const NONE_PICKED: i32 = 52;

    /// The page as the master of the guild 7 has it, in a union that this one leads.
    fn union_page() -> App {
        let mut app = hud_app();
        let statics = [
            LEADER,
            LEADER_MASTER,
            HOW_MANY,
            NO_UNION,
            PICKED,
            PICKED_LEVEL,
            PICKED_MASTER,
            PICKED_MEMBERS,
            NONE_PICKED,
        ];
        let union = statics.into_iter().chain(BUTTONS.map(|(id, _)| id));
        let union: Vec<_> = union.map(|id| ("STATIC", id)).chain([(LIST, 62)]).collect();
        plant_tree(&mut app, PAGE_FILE, &[(PLACE, 9), (PAGE_TILE, 1)]);
        plant_tree(&mut app, UNION_FILE, &union);
        plant_tree(
            &mut app,
            ROW_FILE,
            &[("NAME", ROW_NAME), ("LEVEL", ROW_LEVEL)],
        );
        let mut roster = app.world_mut().resource_mut::<GuildRoster>();
        roster.data = Some(record());
        roster.union = Some(UnionData {
            union_id: 7,
            crest: 0,
            master_guild: 7,
            guilds: vec![
                guild(9, "Bears", 2),
                guild(8, "Wolves", 5),
                guild(7, "Roadmen", 3),
            ],
        });
        app.world_mut().resource_mut::<PlayerVitals>().name = "Master".into();
        let mut state = app.world_mut().resource_mut::<CommunityState>();
        state.open = true;
        state.page = CommunityPage::GuildRelations;
        app.update();
        app
    }

    /// Every text of the page, in the order of its nodes.
    fn texts(app: &mut App) -> Vec<String> {
        let world = app.world_mut();
        let mut pages = world.query::<(Entity, &CommunityPageRoot)>();
        let mut pages = pages.iter(world);
        let is_union = |page: &CommunityPageRoot| page.0 == CommunityPage::GuildRelations;
        let (page, _) = pages.find(|(_, page)| is_union(page)).unwrap();
        let mut children = world.query::<&Children>();
        let below: Vec<_> = children.query(world).iter_descendants(page).collect();
        let texts = below.into_iter().filter_map(|part| world.get::<Text>(part));
        let texts = texts.map(|text| text.0.clone());
        texts.filter(|text| !text.is_empty()).collect()
    }

    fn button(app: &mut App, which: UnionButton) -> Entity {
        let mut buttons = app.world_mut().query::<(Entity, &UnionButton)>();
        let mut buttons = buttons.iter(app.world());
        buttons.find(|(_, button)| **button == which).unwrap().0
    }

    fn press(app: &mut App, which: UnionButton) {
        let entity = button(app, which);
        app.world_mut().trigger(Activate { entity });
        app.update();
    }

    fn rows(app: &mut App) -> Vec<(Entity, u32)> {
        let world = app.world_mut();
        let mut lists = world.query::<(&Name, &Children)>();
        let mut lists = lists.iter(world);
        let (_, rows) = lists.find(|(name, _)| name.as_str() == LIST).unwrap();
        let row = |row| Some((row, world.get::<UnionRow>(row)?.0));
        rows.iter().filter_map(row).collect()
    }

    fn numbers(app: &mut App) -> Vec<u32> {
        rows(app).into_iter().map(|(_, guild)| guild).collect()
    }

    #[test]
    fn the_page_shows_the_union_and_the_guild_whose_row_was_pressed() {
        let mut app = union_page();
        let shown = texts(&mut app);
        for text in ["Roadmen", "Master", "3/8"] {
            assert!(shown.iter().any(|shown| shown == text), "{text}: {shown:?}");
        }
        assert!(!shown.contains(&"WolvesMaster".to_string()));

        let (wolves, _) = rows(&mut app)[1];
        click(&mut app, wolves);
        let shown = texts(&mut app);
        for text in ["WolvesMaster", "12/50"] {
            assert!(shown.iter().any(|shown| shown == text), "{text}: {shown:?}");
        }

        app.world_mut().resource_mut::<GuildRoster>().union = None;
        app.update();
        let shown = texts(&mut app);
        assert!(!shown.contains(&"WolvesMaster".to_string()), "{shown:?}");
        assert!(numbers(&mut app).is_empty());
    }

    #[test]
    fn the_head_sorts_the_list() {
        let mut app = union_page();
        assert_eq!(numbers(&mut app), [7, 8, 9]);
        press(&mut app, UnionButton::SortByName);
        assert_eq!(numbers(&mut app), [9, 7, 8]);
        press(&mut app, UnionButton::SortByLevel);
        assert_eq!(numbers(&mut app), [8, 7, 9]);
    }

    #[test]
    fn the_union_is_asked_about_before_a_guild_goes() {
        let mut app = union_page();
        let asked = |app: &App| match &app.world().resource::<PendingPetition>().0 {
            Some(Question::Guild(action)) => Some(action.clone()),
            _ => None,
        };
        press(&mut app, UnionButton::Expel);
        assert_eq!(asked(&app), None);
        app.world_mut().resource_mut::<UnionView>().picked = Some(8);
        press(&mut app, UnionButton::Expel);
        assert_eq!(asked(&app), Some(GuildAction::ExpelGuild(8)));
        press(&mut app, UnionButton::Leave);
        assert_eq!(asked(&app), Some(GuildAction::LeaveUnion));
    }

    /// A player who is selected is asked, and what else is selected is not.
    #[test]
    fn apply_asks_the_selected_player() {
        let mut app = union_page();
        let mut asks = |kind| {
            let world = app.world_mut();
            let selected = world.spawn((NetworkId(77), kind)).id();
            world.resource_mut::<SelectedEntity>().0 = Some(selected);
            let entity = button(&mut app, UnionButton::Invite);
            let world = app.world_mut();
            world.resource_mut::<Messages<GuildAction>>().clear();
            world.trigger(Activate { entity });
            world.flush();
            let mut actions = world.resource_mut::<Messages<GuildAction>>();
            actions.drain().collect::<Vec<_>>()
        };
        assert_eq!(asks(RemoteEntity::Player), [GuildAction::Ally(77)]);
        assert_eq!(asks(RemoteEntity::Npc), []);
    }

    #[test]
    fn who_is_no_master_cannot_press_anything_of_the_union() {
        let mut app = union_page();
        let locked = |app: &mut App| {
            [UnionButton::Invite, UnionButton::Leave, UnionButton::Expel].map(|which| {
                let button = button(app, which);
                app.world().get::<InteractionDisabled>(button).is_some()
            })
        };
        assert_eq!(locked(&mut app), [false; 3]);
        let mut roster = app.world_mut().resource_mut::<GuildRoster>();
        roster.data.as_mut().unwrap().members = vec![member("Master", false)];
        app.update();
        assert_eq!(locked(&mut app), [true; 3]);
    }
}
