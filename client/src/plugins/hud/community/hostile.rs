//! The guilds that the player's is at war with, on the page of its relations
//! ([`super::relations`]).
//!
//! `ifhostileguild.txt` says what is there and `ifhostileguildslot.txt` what a row of the
//! list has. Both are read from the player's own files. What shows is made anew when the
//! guild, its wars or the view of them changes.
//!
//! The list goes by the numbers of the wars until a press on its head sorts it by the name.
//! A press on a row picks the war that the left box and "Request to end the war" are about.
//! No packet says who leads the other guild and how many it has, nor its level
//! [F OpenVSRO, e404152d5].
//!
//! **Stated deviation (ADR 0009).** The list scrolls by the mouse wheel and draws no scroll
//! bar.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{InteractionDisabled, Overflow, ScrollPosition};
use bevy::ui_widgets::{Activate, Button};

use crate::assets::resinfo::interface_text::InterfaceTextAsset;
use crate::assets::FontAssets;
use crate::plugins::hud::community::model::{CommunityPage, CommunityState};
use crate::plugins::hud::community::page::{scroll_by_wheel, spawn_row, spawn_tree};
use crate::plugins::hud::community::relations::{RelationsHalf, PAGE_FILE};
use crate::plugins::hud::community::ui::CommunityPageRoot;
use crate::plugins::hud::community::war_box::WarBox;
use crate::plugins::hud::layout::{
    control, control_rect, section_with, spawn_controls, HudLayouts,
};
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::net::guild::{GuildAction, GuildRoster};
use crate::plugins::textdata::Tables;

/// The trees of the half and of one row.
pub(super) const HOSTILE_FILE: &str = "ifhostileguild.txt";
pub(super) const ROW_FILE: &str = "ifhostileguildslot.txt";

/// The list in the first of them.
const LIST: &str = "GDR_HOSTILE_LIST_SCROLLMGR";

/// The statics that a live value goes into, by their `ID`.
const PICKED: i32 = 17;
const PICKED_MASTER: i32 = 20;
const PICKED_MEMBERS: i32 = 21;
const NONE_PICKED: i32 = 22;
const ROW_NAME: i32 = 11;
const ROW_LEVEL: i32 = 12;

const UNKNOWN: (&str, &str) = ("UIIT_CTL_GUILD_DONOTKNOW", "Unconfirmed");

/// How the half shows the wars.
#[derive(Resource, Default, Debug, PartialEq, Eq)]
pub struct HostileView {
    /// The number of the war whose row was pressed.
    picked: Option<u32>,
    by_name: bool,
}

/// What there is to press besides the rows.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
enum HostileButton {
    SortByName,
    SortByNumber,
    Declare,
    GiveUp,
}

/// The buttons by their `ID`. The head for the level, which nobody knows, brings the order
/// of the wars back.
const BUTTONS: [(i32, HostileButton); 4] = [
    (33, HostileButton::SortByName),
    (34, HostileButton::SortByNumber),
    (51, HostileButton::Declare),
    (52, HostileButton::GiveUp),
];

/// A row, by the number of its war.
#[derive(Component)]
struct HostileRow(u32);

/// What scrolls; its children are the rows.
#[derive(Component)]
pub struct HostileList;

/// Whether the control of this `ID` shows: some say something of the picked guild, and one
/// that there is none.
fn shows(id: i32, picked: bool) -> bool {
    match id {
        13..=21 => picked,
        NONE_PICKED => !picked,
        _ => true,
    }
}

/// Make the half anew when what it shows has changed, and first when its trees have loaded.
/// The list stays where it was scrolled to.
pub fn update_hostile_guilds(
    (state, half): (Res<CommunityState>, Res<RelationsHalf>),
    (roster, view, vitals): (Res<GuildRoster>, Res<HostileView>, Res<PlayerVitals>),
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    pages: Query<(Entity, &CommunityPageRoot, Has<Children>)>,
    lists: Query<&ScrollPosition, With<HostileList>>,
    mut commands: Commands,
) {
    let mut pages = pages.iter();
    let Some((page, _, drawn)) = pages.find(|(_, page, _)| page.0 == CommunityPage::GuildRelations)
    else {
        return;
    };
    let turned = state.is_changed() || half.is_changed();
    let changed = turned || roster.is_changed() || view.is_changed();
    let seen = state.shows(CommunityPage::GuildRelations) && *half == RelationsHalf::Hostile;
    if !seen || (drawn && !changed) {
        return;
    }
    let [Some(page_tree), Some(tree), Some(row_tree)] =
        [PAGE_FILE, HOSTILE_FILE, ROW_FILE].map(|file| layouts.get(file, &files))
    else {
        return;
    };

    let s = hud_scale();
    let ui_strings = &tables.ui_strings;
    let font = TextFont::from(fonts.two.clone());
    let look = (&*asset_server, ui_strings, &font);
    let scrolled = lists.iter().next().cloned().unwrap_or_default();
    let place = half.spawn_place(&mut commands, look, (page, page_tree), s);
    let Some(place) = place else {
        return;
    };
    // The first section lies under the others, and in each the first control on top.
    let sections = tree.0.iter().rev();
    let parts = spawn_tree(
        &mut commands,
        &asset_server,
        ui_strings,
        &font,
        sections.flat_map(|section| &section.structs),
        place,
        s,
    );

    let picked = view.picked.and_then(|war_id| roster.wars.get(&war_id));
    for (id, part) in &parts.by_id {
        if !shows(*id, picked.is_some()) {
            commands.entity(*part).despawn();
        }
    }
    if let Some(war) = picked {
        let unknown = ui_strings.get_or(UNKNOWN.0, UNKNOWN.1);
        for (id, text) in [
            (PICKED, war.enemy.as_str()),
            (PICKED_MASTER, unknown),
            (PICKED_MEMBERS, unknown),
        ] {
            if let Some(part) = parts.text_by_id.get(&id) {
                commands.entity(*part).insert(Text::new(text));
            }
        }
    }

    let own = roster.member(&vitals.name);
    let is_master = own.is_some_and(|member| member.is_master());
    for (id, button) in BUTTONS {
        let Some(part) = parts.by_id.get(&id) else {
            continue;
        };
        let may = match button {
            HostileButton::SortByName | HostileButton::SortByNumber => true,
            HostileButton::Declare => is_master,
            HostileButton::GiveUp => {
                is_master && !roster.wars.is_empty() && roster.closes.is_none()
            }
        };
        let mut part = commands.entity(*part);
        part.insert((button, Button, Hovered::default(), Pickable::default()))
            .observe(on_hostile_button);
        if !may {
            part.insert(InteractionDisabled);
        }
    }

    let (Some(list), Some(rect)) = (
        parts.by_name.get(LIST),
        section_with(tree, LIST).and_then(|section| control(section, LIST)),
    ) else {
        return;
    };
    commands
        .entity(*list)
        .insert((HostileList, scrolled, Pickable::default()))
        .observe(scroll_by_wheel)
        .entry::<Node>()
        .and_modify(|mut node| node.overflow = Overflow::scroll_y());
    let (.., width, _) = control_rect(rect);
    let mut wars: Vec<_> = roster.wars.iter().collect();
    if view.by_name {
        wars.sort_by(|(_, one), (_, other)| one.enemy.cmp(&other.enemy));
    }
    for (row, (war_id, war)) in wars.into_iter().enumerate() {
        let picked = view.picked == Some(*war_id);
        let row = spawn_row(&mut commands, &asset_server, (*list, width), row, picked, s)
            .insert(HostileRow(*war_id))
            .observe(on_hostile_row)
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
        for (id, text) in [(ROW_NAME, war.enemy.as_str()), (ROW_LEVEL, "-")] {
            if let Some(cell) = cells.text_by_id.get(&id) {
                commands.entity(*cell).insert(Text::new(text));
            }
        }
    }
}

fn on_hostile_row(
    mut press: On<PointerPress>,
    rows: Query<&HostileRow>,
    mut view: ResMut<HostileView>,
) {
    press.propagate(false);
    if let Ok(row) = rows.get(press.entity) {
        view.picked = Some(row.0);
    }
}

/// The end of a war is asked about first, and there is none without a picked war.
fn on_hostile_button(
    press: On<Activate>,
    buttons: Query<&HostileButton>,
    roster: Res<GuildRoster>,
    mut view: ResMut<HostileView>,
    mut war_box: ResMut<WarBox>,
    mut pending: ResMut<PendingPetition>,
) {
    match buttons.get(press.entity) {
        Ok(HostileButton::SortByName) => view.by_name = true,
        Ok(HostileButton::SortByNumber) => view.by_name = false,
        Ok(HostileButton::Declare) => {
            war_box.set_if_neq(WarBox::Terms);
        }
        Ok(HostileButton::GiveUp) => {
            let picked = view
                .picked
                .filter(|war_id| roster.wars.contains_key(war_id));
            if let Some(war_id) = picked {
                pending.0 = Some(Question::Guild(GuildAction::EndWar(war_id)));
            }
        }
        Err(_) => {}
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::plugins::hud::community::guild::test::{member, record};
    use crate::plugins::hud::community::relations::{RelationsTab, TILE};
    use crate::plugins::hud::community::union;
    use crate::plugins::hud::window_smoke::{click, hud_app, plant_tree};
    use crate::plugins::net::guild::war::War;

    /// The half as the master of a guild at war with the Wolves and the Bears has it.
    fn hostile_half() -> App {
        let mut app = hud_app();
        let places = [RelationsHalf::Union, RelationsHalf::Hostile].map(RelationsHalf::place);
        let page = [(places[0], 9), (places[1], 10), (TILE, 1)];
        plant_tree(&mut app, PAGE_FILE, &page);
        plant_tree(&mut app, union::UNION_FILE, &[("UNION", 1)]);
        plant_tree(&mut app, union::ROW_FILE, &[("NAME", 11)]);
        let statics = [PICKED, PICKED_MASTER, PICKED_MEMBERS, NONE_PICKED];
        let controls = statics.into_iter().chain(BUTTONS.map(|(id, _)| id));
        let controls = controls.map(|id| ("STATIC", id)).chain([(LIST, 32)]);
        plant_tree(&mut app, HOSTILE_FILE, &Vec::from_iter(controls));
        let row = [("NAME", ROW_NAME), ("LEVEL", ROW_LEVEL)];
        plant_tree(&mut app, ROW_FILE, &row);

        let mut roster = app.world_mut().resource_mut::<GuildRoster>();
        roster.data = Some(record());
        for (war_id, enemy) in [(5, "Wolves"), (6, "Bears")] {
            let war = War {
                enemy: enemy.into(),
                ..default()
            };
            roster.wars.insert(war_id, war);
        }
        app.world_mut().resource_mut::<PlayerVitals>().name = "Master".into();
        let mut state = app.world_mut().resource_mut::<CommunityState>();
        state.open = true;
        state.page = CommunityPage::GuildRelations;
        app.update();
        let mut tabs = app.world_mut().query::<(Entity, &RelationsTab)>();
        let mut tabs = tabs.iter(app.world());
        let (entity, _) = tabs
            .find(|(_, tab)| tab.0 == RelationsHalf::Hostile)
            .expect("the page has its tabs");
        app.world_mut().trigger(Activate { entity });
        app.update();
        app
    }

    fn button(app: &mut App, which: HostileButton) -> Entity {
        let mut buttons = app.world_mut().query::<(Entity, &HostileButton)>();
        let mut buttons = buttons.iter(app.world());
        buttons.find(|(_, button)| **button == which).unwrap().0
    }

    fn press(app: &mut App, which: HostileButton) {
        let entity = button(app, which);
        app.world_mut().trigger(Activate { entity });
        app.update();
    }

    fn rows(app: &mut App) -> Vec<(Entity, u32)> {
        let world = app.world_mut();
        let mut lists = world.query_filtered::<&Children, With<HostileList>>();
        let rows = lists.single(world).expect("the list").iter();
        rows.filter_map(|row| Some((row, world.get::<HostileRow>(row)?.0)))
            .collect()
    }

    fn numbers(app: &mut App) -> Vec<u32> {
        rows(app).into_iter().map(|(_, war_id)| war_id).collect()
    }

    fn asked(app: &App) -> Option<GuildAction> {
        match &app.world().resource::<PendingPetition>().0 {
            Some(Question::Guild(action)) => Some(action.clone()),
            _ => None,
        }
    }

    #[test]
    fn the_head_sorts_the_wars_by_the_name() {
        let mut app = hostile_half();
        assert_eq!(numbers(&mut app), [5, 6]);
        press(&mut app, HostileButton::SortByName);
        assert_eq!(numbers(&mut app), [6, 5]);
        press(&mut app, HostileButton::SortByNumber);
        assert_eq!(numbers(&mut app), [5, 6]);
    }

    #[test]
    fn the_picked_war_is_given_up_after_a_question() {
        let mut app = hostile_half();
        press(&mut app, HostileButton::GiveUp);
        assert_eq!(asked(&app), None);
        let (bears, _) = rows(&mut app)[1];
        click(&mut app, bears);
        press(&mut app, HostileButton::GiveUp);
        assert_eq!(asked(&app), Some(GuildAction::EndWar(6)));
    }

    /// Only the master may ask for a war or for its end, and for that not while one ends.
    #[test]
    fn a_member_can_press_neither_button() {
        let mut app = hostile_half();
        let locked = |app: &mut App| {
            [HostileButton::Declare, HostileButton::GiveUp].map(|which| {
                let button = button(app, which);
                app.world().get::<InteractionDisabled>(button).is_some()
            })
        };
        assert_eq!(locked(&mut app), [false, false]);
        app.world_mut().resource_mut::<GuildRoster>().closes = Some(default());
        app.update();
        assert_eq!(locked(&mut app), [false, true]);
        let mut roster = app.world_mut().resource_mut::<GuildRoster>();
        roster.closes = None;
        roster.data.as_mut().unwrap().members = vec![member("Master", false)];
        app.update();
        assert_eq!(locked(&mut app), [true, true]);
    }
}
