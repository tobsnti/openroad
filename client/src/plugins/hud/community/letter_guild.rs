//! Whom in the guild a letter goes to: the list that "Guild msg" brings up.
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
//! **Three stated deviations (ADR 0009).** "Select" ticks everybody, and nobody
//! once everybody is ticked; the original alternates whatever the ticks are. The
//! list scrolls by the mouse wheel and draws no scroll bar. And there is no union
//! yet, to whose masters the original writes in the same way.

use std::collections::BTreeSet;

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{InteractionDisabled, Overflow, ScrollPosition};
use bevy::ui_widgets::{Activate, Button};

use packets::agent::guild::GuildMember;

use crate::assets::resinfo::interface_text::InterfaceTextAsset;
use crate::assets::FontAssets;
use crate::plugins::hud::community::model::{CommunityPage, CommunityState, Receivers};
use crate::plugins::hud::community::page::{
    bar, bar_art, caption, image, scroll_by_wheel, spawn_list_plate, text_font, value, LIST_RECT,
    RACE_MARK_DDJ, ROW_HEIGHT, ROW_PITCH, VALUE_COLOR,
};
use crate::plugins::hud::game_window::abs_node;
use crate::plugins::hud::layout::{
    control, control_rect, section_with, spawn_controls, HudLayouts,
};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::textdata::Tables;

/// A guild below this level writes to one at a time [F OpenVSRO, e404152d5].
const LOWEST_LEVEL: u8 = 3;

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
/// The mark is that of the member's race [F OpenVSRO, e404152d5].
const EUROPE_MARK_DDJ: &str = "media://interface/ifcommon/com_kindred_europe16.ddj";

/// The members that are ticked, by their number in the guild. `None` while the
/// list is away.
#[derive(Resource, Default, Debug, PartialEq)]
pub struct GuildLetter(pub Option<BTreeSet<u32>>);

impl GuildLetter {
    /// Whom the next letter goes to: those that are ticked, or else one whose name
    /// is still to be typed.
    pub fn receivers(&self, roster: &GuildRoster) -> Receivers {
        let names: Vec<_> = members(roster)
            .into_iter()
            .filter(|member| self.is_ticked(member))
            .map(|member| member.name.clone())
            .collect();
        match names.is_empty() {
            true => Receivers::One(String::new()),
            false => Receivers::Guild(names),
        }
    }

    fn is_ticked(&self, member: &GuildMember) -> bool {
        let ticked = self.0.as_ref();
        ticked.is_some_and(|ticked| ticked.contains(&member.member_id))
    }
}

/// Everybody in the guild, the player too, in the order of their numbers
/// [F OpenVSRO, e404152d5].
fn members(roster: &GuildRoster) -> Vec<&GuildMember> {
    let guild = roster.data.iter();
    let mut members: Vec<_> = guild.flat_map(|guild| &guild.members).collect();
    members.sort_by_key(|member| member.member_id);
    members
}

/// The page's "Guild msg".
#[derive(Component)]
pub struct GuildLetterButton;

/// The host.
#[derive(Component)]
pub struct GuildLetterHost;

/// What scrolls; its children are the rows.
#[derive(Component)]
pub struct GuildLetterRows;

/// The box of a row, by its member's number.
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
        let text = ui_strings.get_or("UIIT_MSG_LETTERERR_GUILD", "Guild member");
        let text = caption(text, &text_font(&fonts, s), VALUE_COLOR, s);
        commands.entity(head).with_child(text);
    }
    commands
        .entity(parts[ROWS])
        .insert((
            GuildLetterRows,
            ScrollPosition::default(),
            Pickable::default(),
        ))
        .observe(scroll_by_wheel)
        .entry::<Node>()
        .and_modify(|mut node| node.overflow = Overflow::scroll_y());
}

/// "Guild msg" — brings the list up, or takes the ticks off it.
pub(super) fn open_guild_letter(_: On<Activate>, mut guild_letter: ResMut<GuildLetter>) {
    guild_letter.0 = Some(default());
}

fn tick_everybody(
    _: On<Activate>,
    roster: Res<GuildRoster>,
    mut guild_letter: ResMut<GuildLetter>,
) {
    let members = members(&roster);
    let ticked = match members.iter().all(|member| guild_letter.is_ticked(member)) {
        true => default(),
        false => members.iter().map(|member| member.member_id).collect(),
    };
    guild_letter.0 = Some(ticked);
}

fn tick_member(
    press: On<Activate>,
    ticks: Query<&GuildLetterTick>,
    mut guild_letter: ResMut<GuildLetter>,
) {
    let (Ok(tick), Some(ticked)) = (ticks.get(press.entity), &mut guild_letter.0) else {
        return;
    };
    if !ticked.remove(&tick.0) {
        ticked.insert(tick.0);
    }
}

/// "Guild msg" can be pressed once the guild has the level for it.
pub fn lock_guild_letter(
    roster: Res<GuildRoster>,
    buttons: Query<(Entity, Has<InteractionDisabled>), With<GuildLetterButton>>,
    mut commands: Commands,
) {
    let locks = roster.level() < Some(LOWEST_LEVEL);
    for (button, locked) in &buttons {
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
    mut hosts: Query<&mut Visibility, With<GuildLetterHost>>,
    mut rows: Query<(Entity, &mut ScrollPosition), With<GuildLetterRows>>,
    mut commands: Commands,
) {
    if !guild_letter.is_changed() && !roster.is_changed() {
        return;
    }
    let (Ok(mut host), Ok((rows, mut scrolled))) = (hosts.single_mut(), rows.single_mut()) else {
        return;
    };
    if guild_letter.0.is_none() {
        *host = Visibility::Hidden;
        **scrolled = Vec2::ZERO;
        return;
    }
    let file = layouts.get(ROW_FILE, &files);
    let Some(slot) = file.and_then(|file| section_with(file, NAME)) else {
        return;
    };
    let place = |name| control(slot, name).map(control_rect).unwrap_or_default();
    let (tick_x, tick_y, ..) = place(TICK);
    *host = Visibility::Inherited;
    let s = hud_scale();
    let font = text_font(&fonts, s);
    let mut rows = commands.entity(rows);
    rows.despawn_related::<Children>().with_children(|rows| {
        for (row, member) in members(&roster).into_iter().enumerate() {
            let plate = (0.0, row as f32 * ROW_PITCH, LIST_RECT.2, ROW_HEIGHT);
            let model = tables.character_data.get(&(member.model_id as i32));
            let mark = match model.is_some_and(|row| row.code_name().starts_with("CHAR_EU")) {
                true => EUROPE_MARK_DDJ,
                false => RACE_MARK_DDJ,
            };
            let tick = match guild_letter.is_ticked(member) {
                true => TICK_ON_DDJ,
                false => TICK_OFF_DDJ,
            };
            rows.spawn((abs_node(plate, s), Pickable::IGNORE))
                .with_children(|row| {
                    let image = |rect, path: &str| image(&asset_server, rect, s, path.to_string());
                    for (rect, piece) in bar((0.0, 0.0, plate.2, plate.3)) {
                        row.spawn(image(rect, &bar_art(piece, false)));
                    }
                    row.spawn(image((tick_x, tick_y, TICK_SIZE, TICK_SIZE), tick))
                        .insert((
                            GuildLetterTick(member.member_id),
                            Button,
                            Hovered::default(),
                            Pickable::default(),
                        ))
                        .observe(tick_member);
                    row.spawn(image(place(RACE_MARK), mark));
                    row.spawn(value(place(NAME), member.name.clone(), &font, s));
                });
        }
    });
}

#[cfg(test)]
mod test {
    use packets::agent::guild::GuildData;

    use super::*;
    use crate::assets::resinfo::interface_text::InterfaceText;
    use crate::plugins::hud::community::guild::test::{member, record};
    use crate::plugins::hud::community::model::LetterSubWindow;
    use crate::plugins::hud::window_smoke::hud_app;

    /// The page of letters in the whole HUD, in a guild of three. The player's own
    /// files are not here, so the two trees name their controls and no more.
    fn letter_page() -> App {
        let mut app = hud_app();
        for (file, names) in [
            (LIST_FILE, [SELECT, HEAD, ROWS]),
            (ROW_FILE, [TICK, RACE_MARK, NAME]),
        ] {
            let controls =
                names.map(|name| format!("{name}:CIFStatic\n{{\nRect=RECT,\"0,0,9,9\"\n}}\n"));
            let text = format!("Section = Create,\"0\",\"0\"\n{{\n{}}}", controls.concat());
            let text = InterfaceText::from(text.lines().map(str::to_string).collect::<Vec<_>>());
            let handle = app
                .world()
                .resource::<AssetServer>()
                .get_handle::<InterfaceTextAsset>(format!("media://resinfo/{file}"))
                .expect("the window asks for its file");
            app.world_mut()
                .resource_mut::<Assets<InterfaceTextAsset>>()
                .insert(&handle, text.into())
                .expect("the handle is alive");
        }
        let member = |member_id, name| GuildMember {
            member_id,
            ..member(name, false)
        };
        app.world_mut().resource_mut::<GuildRoster>().data = Some(GuildData {
            level: LOWEST_LEVEL,
            members: vec![member(3, "Abel"), member(1, "Rina"), member(2, "Devi")],
            ..record()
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

    /// "Send msg", "Read msg", "Delete msg" and "Guild msg".
    fn page_buttons(app: &mut App) -> [Entity; 4] {
        let mut guild = app
            .world_mut()
            .query_filtered::<(Entity, &ChildOf), With<GuildLetterButton>>();
        let (guild, page) = guild.single(app.world()).unwrap();
        let parts = app.world().get::<Children>(page.parent()).unwrap();
        let last = parts.iter().position(|part| part == guild).unwrap();
        parts[last - 3..=last].try_into().unwrap()
    }

    fn press_select(app: &mut App) {
        let mut names = app.world_mut().query::<(Entity, &Name)>();
        let mut named = names.iter(app.world());
        let (select, _) = named.find(|(_, name)| name.as_str() == SELECT).unwrap();
        press(app, select);
    }

    fn press_tick(app: &mut App, member_id: u32) {
        let mut ticks = app.world_mut().query::<(Entity, &GuildLetterTick)>();
        let mut ticks = ticks.iter(app.world());
        let (tick, _) = ticks.find(|(_, tick)| tick.0 == member_id).unwrap();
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

    /// "Send msg" writes to the ticked members in the order of their numbers, and
    /// with none to one whose name is still to be typed.
    #[test]
    fn a_letter_goes_to_the_ticked_members() {
        let mut app = letter_page();
        let [send, _, _, guild] = page_buttons(&mut app);
        let receivers = |app: &mut App| {
            press(app, send);
            match &app.world().resource::<CommunityState>().letter_sub {
                LetterSubWindow::Write { to, .. } => to.clone(),
                other => panic!("{other:?} is no window to write in"),
            }
        };
        press(&mut app, guild);
        assert_eq!(
            drawn(&mut app).unwrap(),
            [(1, false), (2, false), (3, false)]
        );
        assert_eq!(receivers(&mut app), Receivers::One(String::new()));
        press_tick(&mut app, 3);
        press_tick(&mut app, 1);
        assert_eq!(drawn(&mut app).unwrap(), [(1, true), (2, false), (3, true)]);
        let both = ["Rina", "Abel"].map(String::from).into();
        assert_eq!(receivers(&mut app), Receivers::Guild(both));
        press_tick(&mut app, 1);
        let one = vec!["Abel".to_string()];
        assert_eq!(receivers(&mut app), Receivers::Guild(one));
    }

    #[test]
    fn select_ticks_everybody_and_then_nobody() {
        let mut app = letter_page();
        let [.., guild] = page_buttons(&mut app);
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
        let [_, read, delete, guild] = page_buttons(&mut app);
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
    fn only_a_guild_of_the_level_writes_to_all() {
        let mut app = letter_page();
        let [.., guild] = page_buttons(&mut app);
        let mut is_locked = |level: Option<u8>| {
            let mut roster = app.world_mut().resource_mut::<GuildRoster>();
            roster.data = level.map(|level| GuildData { level, ..record() });
            app.update();
            app.world().get::<InteractionDisabled>(guild).is_some()
        };
        assert!(is_locked(None));
        assert!(!is_locked(Some(LOWEST_LEVEL)));
        assert!(is_locked(Some(LOWEST_LEVEL - 1)));
    }
}
