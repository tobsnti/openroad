//! Whom a letter to many goes to: the list that "Guild msg" and "Union msg" bring up. The one has
//! the members of the guild in it, the other the guilds of its union, whose masters get the letter.
//!
//! `ifletter.txt`'s `MultiLetter` section (`GDR_GUILD_LETTER:CIFMultiLetter`, id
//! 60) is only a host, which lies exactly over the list of letters. What is in it
//! comes from `ifmultiletter.txt` and its rows from `ifmultiletterslot.txt`, both
//! read from the player's own files.
//!
//! The list comes up with no name ticked. "Send msg" writes to those that are,
//! and with none it writes an ordinary letter. Reading or deleting a letter takes
//! the list away, and so does leaving the page [F OpenVSRO, e404152d5].
//!
//! **Stated deviation (ADR 0009).** "Select" ticks everybody, and nobody once
//! everybody is ticked; the original alternates whatever the ticks are.

use std::collections::BTreeSet;

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{InteractionDisabled, ScrollPosition};
use bevy::ui_widgets::{Activate, Button};

use packets::agent::guild::{GuildMember, UnionGuild};

use crate::assets::resinfo::interface_text::InterfaceTextAsset;
use crate::assets::FontAssets;
use crate::plugins::hud::community::model::{
    CommunityPage, CommunityState, LetterGroup, Receivers,
};
use crate::plugins::hud::community::page::{
    caption, image, race_mark, spawn_list_on, spawn_list_plate, spawn_row, text_font, value,
    ROW_WIDTH, VALUE_COLOR,
};
use crate::plugins::hud::layout::{
    control, control_rect, section_with, spawn_controls, HudLayouts,
};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::textdata::Tables;

/// From which level of the guild on one letter can go to the group [F OpenVSRO, e404152d5].
fn lowest_level(group: LetterGroup) -> u8 {
    match group {
        LetterGroup::Guild => 3,
        LetterGroup::Union => 4,
    }
}

/// The trees of the list and of one row in it.
pub(super) const LIST_FILE: &str = "ifmultiletter.txt";
pub(super) const ROW_FILE: &str = "ifmultiletterslot.txt";

/// Their controls, in the data's own spelling.
const RING: &str = "GDR_MULTILETTER_BLACKSQUARE";
const SELECT: &str = "GDR_MULITLETTER_BTN_SELECT";
const HEAD: &str = "GDR_MULITLETTER_LIST_SORT_NAME_BTN";
const ROWS: &str = "GDR_MULITLETTER_LIST_SCROLLMGR";
const TICK: &str = "GDR_MULTILETTER_SLOT_CHECK";
const RACE_MARK: &str = "GDR_MULTILETTER_SLOT_RACE_MARK";
const NAME: &str = "GDR_MULTILETTER_SLOT_NAME";

/// The tree leaves the size of the box to its art, which it does not name.
const TICK_SIZE: f32 = 16.0;
const TICK_ON_DDJ: &str = "media://interface/ifcommon/com_checkbutton_on.ddj";
const TICK_OFF_DDJ: &str = "media://interface/ifcommon/com_checkbutton_off.ddj";

/// Whom the list has, and the numbers of those that are ticked. `None` while the list is away.
#[derive(Resource, Default, Debug, PartialEq)]
pub struct GuildLetter(pub Option<(LetterGroup, BTreeSet<u32>)>);

impl GuildLetter {
    /// Whom the next letter goes to: those that are ticked, or else one whose name
    /// is still to be typed.
    pub fn receivers(&self, roster: &GuildRoster) -> Receivers {
        let one = Receivers::One(String::new());
        let Some((group, ticked)) = &self.0 else {
            return one;
        };
        let rows = rows_of(*group, roster).into_iter();
        let rows = rows.filter(|row| ticked.contains(&row.id));
        let names: Vec<_> = rows.map(|row| row.receiver).collect();
        match names.is_empty() {
            true => one,
            false => Receivers::Many(*group, names),
        }
    }
}

/// One row of the list.
struct Row {
    /// The number of the member, or of the guild.
    id: u32,
    name: String,
    receiver: String,
    /// The character model of a member, which a guild has not.
    model_id: Option<u32>,
}

/// The rows of a group, in the order of their numbers.
fn rows_of(group: LetterGroup, roster: &GuildRoster) -> Vec<Row> {
    match group {
        LetterGroup::Guild => {
            let member = |member: &GuildMember| Row {
                id: member.member_id,
                name: member.name.clone(),
                receiver: member.name.clone(),
                model_id: Some(member.model_id),
            };
            roster.members().into_iter().map(member).collect()
        }
        LetterGroup::Union => {
            let mut guilds = roster.allies();
            guilds.sort_by_key(|guild| guild.guild_id);
            let guild = |guild: UnionGuild| Row {
                id: guild.guild_id,
                name: guild.name,
                receiver: guild.master,
                model_id: None,
            };
            guilds.into_iter().map(guild).collect()
        }
    }
}

/// "Guild msg" and "Union msg" on the page.
#[derive(Component)]
pub struct GuildLetterButton(pub LetterGroup);

/// The host.
#[derive(Component)]
pub struct GuildLetterHost;

/// What scrolls; its children are the rows.
#[derive(Component)]
pub struct GuildLetterRows;

/// What stands over the names.
#[derive(Component)]
pub struct GuildLetterHead;

/// The box of a row, by the row's number.
#[derive(Component)]
pub struct GuildLetterTick(pub u32);

/// Lay the host over the letters, out of sight.
pub(super) fn spawn_guild_letter(
    page: &mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    s: f32,
) {
    let mut host = spawn_list_plate(page, asset_server, s);
    host.insert((GuildLetterHost, Visibility::Hidden, Pickable::default()));
}

/// Fill the host once its tree has loaded.
pub fn build_guild_letter(
    hosts: Query<Entity, With<GuildLetterHost>>,
    built: Query<(), With<GuildLetterRows>>,
    layouts: Res<HudLayouts>,
    files: Res<Assets<InterfaceTextAsset>>,
    tables: Res<Tables>,
    (asset_server, fonts): (Res<AssetServer>, Res<FontAssets>),
    mut commands: Commands,
) {
    let (Ok(host), true) = (hosts.single(), built.is_empty()) else {
        return;
    };
    let file = layouts.get(LIST_FILE, &files);
    let Some(list) = file.and_then(|file| section_with(file, ROWS)) else {
        return;
    };
    let s = hud_scale();
    let ui_strings = &tables.ui_strings;
    let parts = spawn_controls(
        &mut commands,
        &asset_server,
        ui_strings,
        &text_font(&fonts, 1.0),
        // The plate of the host has its ring.
        list.structs.iter().filter(|part| part.name != RING),
        host,
        s,
    )
    .by_name;
    if let Some(&select) = parts.get(SELECT) {
        commands
            .entity(select)
            .insert((Button, Hovered::default(), Pickable::default()))
            .observe(tick_everybody);
    }
    if let Some(&head) = parts.get(HEAD) {
        let text = caption("", &text_font(&fonts, s), VALUE_COLOR, s);
        commands.entity(head).with_child((GuildLetterHead, text));
    }
    let rows = control(list, ROWS).map(control_rect).unwrap_or_default();
    let (rows, _) = spawn_list_on(&mut commands, &asset_server, rows, host, s);
    commands.entity(rows).insert(GuildLetterRows);
}

/// "Guild msg" and "Union msg" bring the list up, or take the ticks off it.
pub(super) fn open_guild_letter(
    press: On<Activate>,
    buttons: Query<&GuildLetterButton>,
    mut guild_letter: ResMut<GuildLetter>,
) {
    if let Ok(button) = buttons.get(press.entity) {
        guild_letter.0 = Some((button.0, default()));
    }
}

fn tick_everybody(
    _: On<Activate>,
    roster: Res<GuildRoster>,
    mut guild_letter: ResMut<GuildLetter>,
) {
    let Some((group, ticked)) = &mut guild_letter.0 else {
        return;
    };
    let rows = rows_of(*group, &roster);
    let all: BTreeSet<_> = rows.iter().map(|row| row.id).collect();
    *ticked = match all.is_subset(ticked) {
        true => default(),
        false => all,
    };
}

fn tick_one(
    press: On<Activate>,
    ticks: Query<&GuildLetterTick>,
    mut guild_letter: ResMut<GuildLetter>,
) {
    let (Ok(tick), Some((_, ticked))) = (ticks.get(press.entity), &mut guild_letter.0) else {
        return;
    };
    if !ticked.remove(&tick.0) {
        ticked.insert(tick.0);
    }
}

/// Each of the buttons can be pressed once the guild has the level for it.
pub fn lock_guild_letter(
    roster: Res<GuildRoster>,
    buttons: Query<(Entity, &GuildLetterButton, Has<InteractionDisabled>)>,
    mut commands: Commands,
) {
    for (button, group, locked) in &buttons {
        let locks = roster.level() < Some(lowest_level(group.0));
        if locks && !locked {
            commands.entity(button).insert(InteractionDisabled);
        } else if locked && !locks {
            commands.entity(button).remove::<InteractionDisabled>();
        }
    }
}

/// The list does not outlast its page.
pub fn close_guild_letter(state: Res<CommunityState>, mut guild_letter: ResMut<GuildLetter>) {
    if guild_letter.0.is_some() && !state.shows(CommunityPage::Letter) {
        guild_letter.0 = None;
    }
}

/// Push [`GuildLetter`] onto the page. The rows are made anew when a tick or the
/// guild changes.
pub fn update_guild_letter(
    guild_letter: Res<GuildLetter>,
    roster: Res<GuildRoster>,
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    (mut hosts, mut heads): (
        Query<&mut Visibility, With<GuildLetterHost>>,
        Query<&mut Text, With<GuildLetterHead>>,
    ),
    mut rows: Query<(Entity, &mut ScrollPosition), With<GuildLetterRows>>,
    mut commands: Commands,
) {
    if !guild_letter.is_changed() && !roster.is_changed() {
        return;
    }
    let (Ok(mut host), Ok((rows, mut scrolled))) = (hosts.single_mut(), rows.single_mut()) else {
        return;
    };
    let Some((group, ticked)) = &guild_letter.0 else {
        *host = Visibility::Hidden;
        **scrolled = Vec2::ZERO;
        return;
    };
    let file = layouts.get(ROW_FILE, &files);
    let Some(slot) = file.and_then(|file| section_with(file, NAME)) else {
        return;
    };
    let place = |name| control(slot, name).map(control_rect).unwrap_or_default();
    let (tick_x, tick_y, ..) = place(TICK);
    *host = Visibility::Inherited;
    let (key, fallback) = match group {
        LetterGroup::Guild => ("UIIT_MSG_LETTERERR_GUILD", "Guild member"),
        LetterGroup::Union => (
            "UIIT_STT_GUILD_RESPECT_ALLY_NAME",
            "Name of the allied guild",
        ),
    };
    for mut head in &mut heads {
        head.0 = tables.ui_strings.get_or(key, fallback).to_string();
    }
    let s = hud_scale();
    let font = text_font(&fonts, s);
    commands.entity(rows).despawn_related::<Children>();
    for (at, one) in rows_of(*group, &roster).into_iter().enumerate() {
        let tick = match ticked.contains(&one.id) {
            true => TICK_ON_DDJ,
            false => TICK_OFF_DDJ,
        };
        let list = (rows, ROW_WIDTH);
        spawn_row(&mut commands, &asset_server, list, at, false, s).with_children(|row| {
            let image = |rect, path: &str| image(&asset_server, rect, s, path.to_string());
            row.spawn(image((tick_x, tick_y, TICK_SIZE, TICK_SIZE), tick))
                .insert((
                    GuildLetterTick(one.id),
                    Button,
                    Hovered::default(),
                    Pickable::default(),
                ))
                .observe(tick_one);
            if let Some(model_id) = one.model_id {
                let mark = race_mark(&tables, model_id);
                row.spawn(image(place(RACE_MARK), mark));
            }
            row.spawn(value(place(NAME), one.name, &font, s));
        });
    }
}

#[cfg(test)]
mod test {
    use packets::agent::guild::{GuildData, UnionData};

    use super::*;
    use crate::plugins::hud::community::guild::test::{member, record};
    use crate::plugins::hud::community::model::LetterSubWindow;
    use crate::plugins::hud::window_smoke::{hud_app, plant_tree};
    use crate::plugins::net::guild::union::tests::guild as ally;

    /// The page of letters in the whole HUD, in a guild of three with two others in its union.
    /// The player's own files are not here, so the two trees name their controls and no more.
    fn letter_page() -> App {
        let mut app = hud_app();
        plant_tree(&mut app, LIST_FILE, &[(SELECT, 1), (HEAD, 2), (ROWS, 3)]);
        plant_tree(&mut app, ROW_FILE, &[(TICK, 1), (RACE_MARK, 2), (NAME, 3)]);
        let member = |member_id, name| GuildMember {
            member_id,
            ..member(name, false)
        };
        app.world_mut().resource_mut::<GuildRoster>().data = Some(GuildData {
            level: lowest_level(LetterGroup::Union),
            members: vec![member(3, "Abel"), member(1, "Rina"), member(2, "Devi")],
            ..record()
        });
        app.world_mut().resource_mut::<GuildRoster>().union = Some(UnionData {
            union_id: 8,
            crest: 0,
            master_guild: 8,
            guilds: vec![ally(9, "Bears", 4), ally(7, "Own", 4), ally(8, "Wolves", 4)],
        });
        show_letters(&mut app);
        app
    }

    fn show_letters(app: &mut App) {
        let mut state = app.world_mut().resource_mut::<CommunityState>();
        state.open = true;
        state.page = CommunityPage::Letter;
        app.update();
    }

    fn press(app: &mut App, entity: Entity) {
        app.world_mut().trigger(Activate { entity });
        app.update();
    }

    /// The five commands of the page, "Guild msg" and "Union msg" the last of them.
    fn page_buttons(app: &mut App) -> [Entity; 5] {
        let world = app.world_mut();
        let mut buttons = world.query::<(Entity, &GuildLetterButton, &ChildOf)>();
        let mut buttons = buttons.iter(world);
        let union = buttons.find(|(_, button, _)| button.0 == LetterGroup::Union);
        let (union, _, page) = union.unwrap();
        let parts = world.get::<Children>(page.parent()).unwrap();
        let last = parts.iter().position(|part| part == union).unwrap();
        parts[last - 4..=last].try_into().unwrap()
    }

    fn press_select(app: &mut App) {
        let mut names = app.world_mut().query::<(Entity, &Name)>();
        let mut named = names.iter(app.world());
        let (select, _) = named.find(|(_, name)| name.as_str() == SELECT).unwrap();
        press(app, select);
    }

    fn press_tick(app: &mut App, id: u32) {
        let mut ticks = app.world_mut().query::<(Entity, &GuildLetterTick)>();
        let mut ticks = ticks.iter(app.world());
        let (tick, _) = ticks.find(|(_, tick)| tick.0 == id).unwrap();
        press(app, tick);
    }

    /// The list as it is drawn, row by row: whose it is and whether it is ticked.
    fn drawn(app: &mut App) -> Option<Vec<(u32, bool)>> {
        let world = app.world_mut();
        let mut hosts = world.query_filtered::<&Visibility, With<GuildLetterHost>>();
        let mut lists = world.query_filtered::<&Children, With<GuildLetterRows>>();
        let mut ticks = world.query::<(&GuildLetterTick, &ImageNode)>();
        if hosts.single(world).unwrap() == Visibility::Hidden {
            return None;
        }
        let ticked = world.resource::<AssetServer>().load(TICK_ON_DDJ);
        let rows = lists.single(world).unwrap().iter();
        let parts = rows.flat_map(|row| world.get::<Children>(row).unwrap().iter());
        let ticks = parts.filter_map(|part| ticks.get(world, part).ok());
        Some(
            ticks
                .map(|(tick, image)| (tick.0, image.image == ticked))
                .collect(),
        )
    }

    /// Whom "Send msg" would write to.
    fn receivers(app: &mut App, send: Entity) -> Receivers {
        press(app, send);
        match &app.world().resource::<CommunityState>().letter_sub {
            LetterSubWindow::Write { to, .. } => to.clone(),
            other => panic!("{other:?} is no window to write in"),
        }
    }

    /// "Send msg" writes to the ticked members in the order of their numbers, and
    /// with none to one whose name is still to be typed.
    #[test]
    fn a_letter_goes_to_the_ticked_members() {
        let mut app = letter_page();
        let [send, _, _, guild, _] = page_buttons(&mut app);
        press(&mut app, guild);
        assert_eq!(
            drawn(&mut app).unwrap(),
            [(1, false), (2, false), (3, false)]
        );
        assert_eq!(receivers(&mut app, send), Receivers::One(String::new()));
        press_tick(&mut app, 3);
        press_tick(&mut app, 1);
        assert_eq!(drawn(&mut app).unwrap(), [(1, true), (2, false), (3, true)]);
        let members = |names: &[&str]| {
            let names = names.iter().map(|name| name.to_string());
            Receivers::Many(LetterGroup::Guild, names.collect())
        };
        assert_eq!(receivers(&mut app, send), members(&["Rina", "Abel"]));
        press_tick(&mut app, 1);
        assert_eq!(receivers(&mut app, send), members(&["Abel"]));
    }

    /// "Union msg" has the guilds of the union in the list, and the letter goes to their
    /// masters. No tick goes over from the one list to the other.
    #[test]
    fn a_letter_to_the_union_goes_to_the_masters() {
        let mut app = letter_page();
        let [send, _, _, guild, union] = page_buttons(&mut app);
        press(&mut app, guild);
        press_tick(&mut app, 3);
        press(&mut app, union);
        assert_eq!(
            drawn(&mut app).unwrap(),
            [(7, false), (8, false), (9, false)]
        );
        press_tick(&mut app, 9);
        let master = vec!["BearsMaster".to_string()];
        assert_eq!(
            receivers(&mut app, send),
            Receivers::Many(LetterGroup::Union, master)
        );
    }

    #[test]
    fn select_ticks_everybody_and_then_nobody() {
        let mut app = letter_page();
        let [.., guild, _] = page_buttons(&mut app);
        let all = |ticked| Some(vec![(1, ticked), (2, ticked), (3, ticked)]);
        press(&mut app, guild);
        press_tick(&mut app, 2);
        for ticked in [true, false, true] {
            press_select(&mut app);
            assert_eq!(drawn(&mut app), all(ticked));
        }
        press(&mut app, guild);
        assert_eq!(drawn(&mut app), all(false));
    }

    #[test]
    fn another_command_or_page_takes_the_list_away() {
        let mut app = letter_page();
        let [_, read, delete, guild, _] = page_buttons(&mut app);
        assert_eq!(drawn(&mut app), None);
        let ways: [&dyn Fn(&mut App); 4] = [
            &|app| press(app, read),
            &|app| press(app, delete),
            &|app| app.world_mut().resource_mut::<CommunityState>().page = CommunityPage::Friend,
            &|app| app.world_mut().resource_mut::<CommunityState>().open = false,
        ];
        for way in ways {
            show_letters(&mut app);
            press(&mut app, guild);
            assert!(drawn(&mut app).is_some());
            way(&mut app);
            app.update();
            assert_eq!(drawn(&mut app), None);
        }
    }

    #[test]
    fn only_a_guild_of_the_level_writes_to_a_group() {
        let mut app = letter_page();
        let [.., guild, union] = page_buttons(&mut app);
        let mut locked = |level: Option<u8>| {
            let mut roster = app.world_mut().resource_mut::<GuildRoster>();
            roster.data = level.map(|level| GuildData { level, ..record() });
            app.update();
            [guild, union].map(|button| app.world().get::<InteractionDisabled>(button).is_some())
        };
        assert_eq!(locked(None), [true, true]);
        assert_eq!(locked(Some(2)), [true, true]);
        assert_eq!(locked(Some(3)), [false, true]);
        assert_eq!(locked(Some(4)), [false, false]);
    }
}
