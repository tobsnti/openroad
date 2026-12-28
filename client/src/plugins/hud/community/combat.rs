//! The wars of the guild and what its members did in them — page 12 of the Community window
//! (`GDR_COMMUNITY_WAR_STATE`).
//!
//! `ifwarstate.txt` has the ground of the page and `ifguildwar.txt` what stands on it. Both are
//! read from the player's own files. What shows is made anew when the guild, its wars or the
//! view of them changes, and the time a war still has goes on by itself.
//!
//! A press on a row of the upper list picks the war that the page is about. The lower one has
//! every member with the points it brought the guild in all wars, by the name until a press on
//! its head sorts it by them [F OpenVSRO, e404152d5].
//!
//! **Stated deviation (ADR 0009).** The lists scroll by the mouse wheel and draw no scroll bar.

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::time::Duration;

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{Overflow, ScrollPosition};
use bevy::ui_widgets::{Activate, Button};

use crate::assets::resinfo::interface_text::InterfaceTextAsset;
use crate::assets::FontAssets;
use crate::plugins::hud::community::model::{CommunityPage, CommunityState};
use crate::plugins::hud::community::page::{
    label_static, scroll_by_wheel, spawn_row, spawn_tree, VALUE_COLOR,
};
use crate::plugins::hud::community::ui::{tab_art, CommunityPageRoot};
use crate::plugins::hud::community::war_box::{goal, UNLIMITED};
use crate::plugins::hud::game_window::abs_node;
use crate::plugins::hud::gold_amount::format_thousands;
use crate::plugins::hud::layout::{control, control_rect, section_with, HudLayouts};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::net::guild::war::War;
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::textdata::Tables;

pub(super) const PAGE_FILE: &str = "ifwarstate.txt";
pub(super) const WAR_FILE: &str = "ifguildwar.txt";

/// Where the wars stand on the page, which no file says: where the halves of the relations do.
const PLACE: (f32, f32, f32, f32) = (6.0, 29.0, 440.0, 285.0);
/// The one tab over them, 87 of `guild_w.2dt`.
const TAB: (f32, f32, f32, f32) = (13.0, 6.0, 76.0, 28.0);

/// The lists, in the data's own spelling, and what the names of their empty rows have in them.
const WARS: &str = "GDR_GUILDWAR_HOSTILELIST_SCROLLMGR";
const MEMBERS: &str = "GDR_GUILDWAR_CONTRIBUTION_SCROLLMGR";
const EMPTY_ROW: &str = "_SLOT_";

/// The heads of the lower list, by their `ID`, and whether they sort by the points. The ranks
/// go by them.
const HEADS: [(i32, bool); 3] = [(60, false), (61, true), (62, true)];

/// The statics that a live value goes into, by their `ID`.
const ENEMY: i32 = 95;
const POINTS: i32 = 96;
const ENEMY_POINTS: i32 = 97;
const GOAL: i32 = 105;
const PRIZE: i32 = 106;
const TIME_LEFT: i32 = 107;
const NONE_PICKED: i32 = 108;

/// Where the words of a row stand. No file has them, so they take the width of the heads.
const WAR_CELL: (f32, f32, f32, f32) = (0.0, 5.0, 144.0, 15.0);
const NAME_CELL: (f32, f32, f32, f32) = (0.0, 5.0, 174.0, 15.0);
const RANK_CELL: (f32, f32, f32, f32) = (174.0, 5.0, 54.0, 15.0);
const POINTS_CELL: (f32, f32, f32, f32) = (228.0, 5.0, 175.0, 15.0);

/// How the page shows the wars.
#[derive(Resource, Default, Debug, PartialEq, Eq)]
pub struct CombatView {
    /// The number of the war whose row was pressed.
    picked: Option<u32>,
    by_points: bool,
}

/// A row, by the number of its war.
#[derive(Component)]
struct WarRow(u32);

/// One of the two lists; its children are the rows.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum CombatList {
    Wars,
    Members,
}

/// The time that the picked war still has.
#[derive(Component)]
pub struct TimeLeft;

/// Whether the control of this `ID` shows: most say something of the picked war, and one that
/// there is none.
fn shows(id: i32, picked: bool) -> bool {
    match id {
        91..=107 => picked,
        NONE_PICKED => !picked,
        _ => true,
    }
}

/// The time until the war ends, or `None` for one without an end.
fn time_left(war: &War, now: Duration) -> Option<String> {
    let seconds = war.ends?.saturating_sub(now).as_secs();
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    Some(format!("{hours:02} : {minutes:02} : {:02}", seconds % 60))
}

/// The members from the top of the list, with their ranks: who brought the most has 1, and two
/// alike have the same.
fn ranks(roster: &GuildRoster, by_points: bool) -> Vec<(&str, usize, u32)> {
    let members = roster.members().into_iter();
    let points: BTreeSet<_> = members.clone().map(|member| member.contribution).collect();
    let rank = |of: u32| points.range(of..).count();
    let ranked = members.map(|m| (m.name.as_str(), rank(m.contribution), m.contribution));
    let mut ranked: Vec<_> = ranked.collect();
    ranked.sort_by_key(|(name, ..)| *name);
    if by_points {
        ranked.sort_by_key(|(_, _, points)| Reverse(*points));
    }
    ranked
}

/// Make the page anew when what it shows has changed, and first when its trees have loaded. The
/// lists stay where they were scrolled to.
pub fn update_combat_page(
    (state, roster, view): (Res<CommunityState>, Res<GuildRoster>, Res<CombatView>),
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    pages: Query<(Entity, &CommunityPageRoot, Has<Children>)>,
    lists: Query<(&CombatList, &ScrollPosition)>,
    mut commands: Commands,
) {
    let mut pages = pages.iter();
    let Some((page, _, drawn)) = pages.find(|(_, page, _)| page.0 == CommunityPage::WarState)
    else {
        return;
    };
    let changed = state.is_changed() || roster.is_changed() || view.is_changed();
    if !state.shows(CommunityPage::WarState) || (drawn && !changed) {
        return;
    }
    let [Some(page_tree), Some(tree)] = [PAGE_FILE, WAR_FILE].map(|file| layouts.get(file, &files))
    else {
        return;
    };

    let s = hud_scale();
    let ui_strings = &tables.ui_strings;
    let font = TextFont::from(fonts.two.clone());
    commands.entity(page).despawn_related::<Children>();
    let ground = page_tree.0.iter().flat_map(|section| &section.structs);
    spawn_tree(
        &mut commands,
        &asset_server,
        ui_strings,
        &font,
        ground,
        page,
        s,
    );
    let tab = ImageNode {
        image: tab_art(&asset_server, "gil_war_sub_tab", true),
        image_mode: NodeImageMode::Stretch,
        ..default()
    };
    commands.spawn((tab, abs_node(TAB, s), ChildOf(page)));
    let place = (abs_node(PLACE, s), Pickable::IGNORE, ChildOf(page));
    let place = commands.spawn(place).id();
    // The first section lies under the others, and in each the first control on top.
    let sections = tree.0.iter().rev();
    let controls = sections.flat_map(|section| &section.structs);
    let controls = controls.filter(|control| !control.name.contains(EMPTY_ROW));
    let parts = spawn_tree(
        &mut commands,
        &asset_server,
        ui_strings,
        &font,
        controls,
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
        let unlimited = ui_strings.get_or(UNLIMITED.0, UNLIMITED.1);
        let goal = goal(war.goal).map(|points| points.to_string());
        let goal = goal.unwrap_or_else(|| unlimited.to_string());
        let gold = ui_strings.get_or("UIIT_STT_GOLD", "Gold");
        for (id, text) in [
            (ENEMY, war.enemy.clone()),
            (POINTS, war.points.to_string()),
            (ENEMY_POINTS, war.enemy_points.to_string()),
            (GOAL, goal),
            (
                PRIZE,
                format!("{} {gold}", format_thousands(war.prize.into())),
            ),
            (TIME_LEFT, unlimited.to_string()),
        ] {
            if let Some(part) = parts.text_by_id.get(&id) {
                let mut part = commands.entity(*part);
                part.insert(Text::new(text));
                if id == TIME_LEFT {
                    part.insert(TimeLeft);
                }
            }
        }
    }
    for (id, by_points) in HEADS {
        if let Some(head) = parts.by_id.get(&id) {
            commands
                .entity(*head)
                .insert((Button, Hovered::default(), Pickable::default()))
                .observe(move |_: On<Activate>, mut view: ResMut<CombatView>| {
                    view.by_points = by_points;
                });
        }
    }

    let mut open = |name: &str, list: CombatList| {
        let place = *parts.by_name.get(name)?;
        let rect = section_with(tree, name).and_then(|section| control(section, name))?;
        let mut old = lists.iter();
        let scrolled = old.find(|(old, _)| **old == list);
        let scrolled = scrolled.map(|(_, scrolled)| scrolled.clone());
        let scrolled = scrolled.unwrap_or_default();
        commands
            .entity(place)
            .insert((list, scrolled, Pickable::default()))
            .observe(scroll_by_wheel)
            .entry::<Node>()
            .and_modify(|mut node| node.overflow = Overflow::scroll_y());
        let (.., width, _) = control_rect(rect);
        Some((place, width))
    };
    let wars = open(WARS, CombatList::Wars);
    let members = open(MEMBERS, CombatList::Members);
    let cell =
        |rect, text: String| label_static(rect, text, VALUE_COLOR, Justify::Center, &font, s);
    if let Some(list) = wars {
        for (row, (war_id, war)) in roster.wars.iter().enumerate() {
            let picked = view.picked == Some(*war_id);
            spawn_row(&mut commands, &asset_server, list, row, picked, s)
                .insert(WarRow(*war_id))
                .observe(on_war_row)
                .with_child(cell(WAR_CELL, war.enemy.clone()));
        }
    }
    if let Some(list) = members {
        let ranks = ranks(&roster, view.by_points).into_iter();
        for (row, (name, rank, points)) in ranks.enumerate() {
            spawn_row(&mut commands, &asset_server, list, row, false, s)
                .with_child(cell(NAME_CELL, name.to_string()))
                .with_child(cell(RANK_CELL, rank.to_string()))
                .with_child(cell(POINTS_CELL, points.to_string()));
        }
    }
}

fn on_war_row(mut press: On<PointerPress>, rows: Query<&WarRow>, mut view: ResMut<CombatView>) {
    press.propagate(false);
    if let Ok(row) = rows.get(press.entity) {
        view.picked = Some(row.0);
    }
}

pub fn count_time_left(
    time: Res<Time>,
    (roster, view): (Res<GuildRoster>, Res<CombatView>),
    mut shown: Query<&mut Text, With<TimeLeft>>,
) {
    let war = view.picked.and_then(|war_id| roster.wars.get(&war_id));
    let left = war.and_then(|war| time_left(war, time.elapsed()));
    for (mut shown, left) in shown.iter_mut().zip(left) {
        shown.set_if_neq(Text(left));
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::plugins::hud::community::guild::test::{member, record};
    use crate::plugins::hud::window_smoke::{click, hud_app, plant_tree};

    fn text(app: &mut App, of: i32) -> Option<String> {
        let world = app.world_mut();
        let mut statics = world.query::<(&Name, &Children)>();
        let name = format!("STATIC_{of}");
        let (_, children) = statics
            .iter(world)
            .find(|(named, _)| named.as_str() == name)?;
        let mut texts = children.iter().filter_map(|child| world.get::<Text>(child));
        texts.next().map(|text| text.0.clone())
    }

    #[test]
    fn the_page_is_about_the_war_whose_row_was_pressed() {
        let mut app = hud_app();
        let statics = [
            ENEMY,
            POINTS,
            ENEMY_POINTS,
            GOAL,
            PRIZE,
            TIME_LEFT,
            NONE_PICKED,
        ];
        let names = statics.map(|id| format!("STATIC_{id}"));
        let controls = names.iter().map(String::as_str).zip(statics);
        let controls = controls.chain([(WARS, 50), (MEMBERS, 80)]);
        plant_tree(&mut app, PAGE_FILE, &[("GROUND", 1)]);
        plant_tree(&mut app, WAR_FILE, &Vec::from_iter(controls));
        let mut roster = app.world_mut().resource_mut::<GuildRoster>();
        roster.data = Some(record());
        let war = War {
            enemy: "Wolves".into(),
            points: 100,
            enemy_points: 20,
            goal: 3,
            prize: 20_000,
            ends: None,
        };
        roster.wars.insert(5, war);
        let mut state = app.world_mut().resource_mut::<CommunityState>();
        state.open = true;
        state.page = CommunityPage::WarState;
        app.update();
        assert_eq!(text(&mut app, ENEMY), None);
        assert!(text(&mut app, NONE_PICKED).is_some());

        let mut rows = app.world_mut().query_filtered::<Entity, With<WarRow>>();
        let row = rows.single(app.world()).expect("one war");
        click(&mut app, row);
        for (of, expected) in [
            (ENEMY, "Wolves"),
            (POINTS, "100"),
            (ENEMY_POINTS, "20"),
            (GOAL, "50000"),
            (PRIZE, "20,000 Gold"),
            (TIME_LEFT, "Unlimited"),
        ] {
            assert_eq!(text(&mut app, of).as_deref(), Some(expected));
        }
        assert_eq!(text(&mut app, NONE_PICKED), None);
    }

    #[test]
    fn a_war_counts_its_hours() {
        let ends = |seconds| War {
            ends: Some(Duration::from_secs(seconds)),
            ..default()
        };
        let now = Duration::from_secs(1);
        let left = |war: &War| time_left(war, now);
        assert_eq!(left(&War::default()), None);
        let long = left(&ends(30 * 3600 + 62)).unwrap();
        assert_eq!(long, "30 : 01 : 01");
        assert_eq!(left(&ends(0)).unwrap(), "00 : 00 : 00");
    }

    #[test]
    fn who_brought_as_much_has_the_same_rank() {
        let mut roster = GuildRoster::default();
        let brought = [("Ann", 5), ("Bob", 9), ("Cid", 5), ("Dan", 0)];
        let members = brought.map(|(name, contribution)| {
            let mut member = member(name, false);
            member.contribution = contribution;
            member
        });
        let mut guild = record();
        guild.members = members.into();
        roster.data = Some(guild);
        let of = |by_points| {
            let ranks = ranks(&roster, by_points).into_iter();
            Vec::from_iter(ranks.map(|(name, rank, _)| (name, rank)))
        };
        assert_eq!(of(false), [("Ann", 2), ("Bob", 1), ("Cid", 2), ("Dan", 3)]);
        assert_eq!(of(true), [("Bob", 1), ("Ann", 2), ("Cid", 2), ("Dan", 3)]);
    }
}
