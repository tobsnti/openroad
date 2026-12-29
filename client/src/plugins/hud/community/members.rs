//! The members on the Guild page: their list, its head and the buttons beside it.
//!
//! `ifguild.txt` says where all three stand and `ifguildmemberslot.txt` what a row
//! has. Both are read from the player's own files. What shows is made anew when the
//! guild or the view of it changes.
//!
//! The master comes first until a press on the head sorts the list by it. A press on
//! a row picks the member that "Withdraw" is about. A button is locked for as long as
//! the player may not do what it does [F OpenVSRO, e404152d5].
//!
//! **Stated deviation (ADR 0009).** The English name of a post is longer than its column. It
//! ends there, and the tooltip of the row has all of it.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{InteractionDisabled, ScrollPosition};
use bevy::ui_widgets::{Activate, Button};

use packets::agent::guild::GuildMember;

use crate::assets::resinfo::interface_text::InterfaceTextAsset;
use crate::assets::FontAssets;
use crate::plugins::hud::community::guild::GuildPane;
use crate::plugins::hud::community::model::{CommunityPage, CommunityState};
use crate::plugins::hud::community::nickname::{open_nickname_box, NicknameBox};
use crate::plugins::hud::community::page::{
    pressed_row, race_mark, spawn_row, spawn_tree, spawn_tree_list, tip, SelectedPlayer,
};
use crate::plugins::hud::community::posts::{open_posts_box, PostsBox};
use crate::plugins::hud::gold_amount::format_thousands;
use crate::plugins::hud::layout::{section_with, HudLayouts};
use crate::plugins::hud::modal_dialog::BoxBuilder;
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::net::guild::posts::post_name;
use crate::plugins::net::guild::{GuildAction, GuildRoster};
use crate::plugins::net::siege::FortressHolders;
use crate::plugins::textdata::{ClientUiStrings, Tables};

/// The trees of the page and of one row.
pub(super) const PAGE_FILE: &str = "ifguild.txt";
pub(super) const ROW_FILE: &str = "ifguildmemberslot.txt";

/// A control of each section that is about the members, in the data's own spelling.
const LIST: &str = "GDR_GUILD_USERVIEW_SCROLLMGR";
const HEAD: &str = "GDR_GUILD_SORT_BUTTON_1";
const COMMAND: &str = "GDR_GUILD_COMMAND_BUTTON_1";

/// What a live value goes into, by its `ID`.
const NAME_HEAD: i32 = 121;
const RIGHTS: i32 = 102;
/// "Leave" has a place in the tree but none on the page of the original: a member
/// leaves at an NPC. "Grant name" moves up into it, out of the place that it has in
/// common with "Position allocating".
const LEAVE: i32 = 104;
const GRANT_NAME: i32 = 105;
const ALLOCATE: i32 = 106;
const ROW_ONLINE: i32 = 9;
const ROW_RACE: i32 = 10;
const ROW_NAME: i32 = 11;
const ROW_LEVEL: i32 = 12;
const ROW_POSITION: i32 = 13;
const ROW_POINTS: i32 = 14;

/// The level a guild gives nicknames from [F OpenVSRO, e404152d5].
const NICKNAMES_FROM: u8 = 4;

const ONLINE_DDJ: &str = "media://interface/guild/gil_contact_on.ddj";
const OFFLINE_DDJ: &str = "media://interface/guild/gil_contact_off.ddj";

/// How the page shows the members.
#[derive(Resource, Default, Debug, PartialEq, Eq)]
pub struct MembersView {
    /// The number of the member whose row was pressed.
    picked: Option<u32>,
    order: Order,
    column: NameColumn,
}

/// What the first column says of a member. A button goes on to the next.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
enum NameColumn {
    #[default]
    Name,
    /// What the master calls it.
    Nickname,
    /// What it does in the war for a fortress.
    Post,
}

impl NameColumn {
    fn next(self) -> Self {
        match self {
            Self::Name => Self::Nickname,
            Self::Nickname => Self::Post,
            Self::Post => Self::Name,
        }
    }

    /// The key of the head of the column, and the English text.
    fn head(self) -> (&'static str, &'static str) {
        match self {
            Self::Name => ("UIIT_STT_GUILDSMAN", "Member"),
            Self::Nickname => ("UIIT_STT_TITLE", "Name"),
            Self::Post => ("UIIT_STT_GUILD_POSITION", "Position"),
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
enum Order {
    #[default]
    Position,
    Name,
    Level,
    Points,
}

impl MembersView {
    /// The members of the guild, from the top of the list. By the level and by the
    /// points the highest comes first, and of two alike the one with the higher number.
    fn members<'a>(
        &self,
        roster: &'a GuildRoster,
        ui_strings: &ClientUiStrings,
    ) -> Vec<&'a GuildMember> {
        let mut members = roster.members();
        match self.order {
            Order::Position => members.sort_by_key(|member| member.class),
            Order::Name => members.sort_by_cached_key(|member| self.name(member, ui_strings)),
            Order::Level => {
                members.sort_by_key(|member| member.level);
                members.reverse();
            }
            Order::Points => {
                members.sort_by_key(|member| member.guild_points);
                members.reverse();
            }
        }
        members
    }

    fn name(&self, member: &GuildMember, ui_strings: &ClientUiStrings) -> String {
        match self.column {
            NameColumn::Name => member.name.clone(),
            NameColumn::Nickname => member.nickname.clone(),
            NameColumn::Post => post_name(member)
                .map(|(key, english)| ui_strings.get_or(key, english).to_string())
                .unwrap_or_default(),
        }
    }
}

/// What there is to press besides the rows.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
enum MemberButton {
    Sort(Order),
    NextColumn,
    Invite,
    Rights,
    Expel,
    Nickname,
    Post,
}

/// The buttons by their `ID`.
const BUTTONS: [(i32, MemberButton); 10] = [
    (NAME_HEAD, MemberButton::Sort(Order::Name)),
    (122, MemberButton::Sort(Order::Level)),
    (123, MemberButton::Sort(Order::Position)),
    (124, MemberButton::Sort(Order::Points)),
    (126, MemberButton::NextColumn),
    (101, MemberButton::Invite),
    (RIGHTS, MemberButton::Rights),
    (103, MemberButton::Expel),
    (LEAVE, MemberButton::Nickname),
    (ALLOCATE, MemberButton::Post),
];

/// Where the list, its head and the buttons are.
#[derive(Component)]
pub struct MembersHost;

/// What scrolls; its children are the rows.
#[derive(Component)]
pub struct MembersList;

/// A row, by the number of its member.
#[derive(Component)]
struct MemberRow(u32);

/// The master stands out, and who is not in the game is darker [F OpenVSRO, e404152d5].
fn color_of(member: &GuildMember) -> Color {
    match (member.is_master(), member.is_offline) {
        (true, false) => Color::srgb_u8(0xFF, 0xB5, 0x41),
        (true, true) => Color::srgb_u8(0xA1, 0x72, 0x33),
        (false, false) => Color::WHITE,
        (false, true) => Color::srgb_u8(0x80, 0x80, 0x80),
    }
}

/// Make the members anew when what they show has changed, and first when the trees
/// have loaded. The list stays where it was scrolled to.
pub fn update_guild_members(
    (state, pane): (Res<CommunityState>, Res<GuildPane>),
    (roster, view, vitals): (Res<GuildRoster>, Res<MembersView>, Res<PlayerVitals>),
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    mut hosts: Query<(Entity, &mut Visibility, Has<Children>), With<MembersHost>>,
    lists: Query<&ScrollPosition, With<MembersList>>,
    mut commands: Commands,
) {
    let Ok((host, mut visibility, drawn)) = hosts.single_mut() else {
        return;
    };
    let seen = match *pane {
        GuildPane::Members => Visibility::Inherited,
        _ => Visibility::Hidden,
    };
    visibility.set_if_neq(seen);
    let changed = state.is_changed() || roster.is_changed() || view.is_changed();
    if !state.shows(CommunityPage::Guild) || (drawn && !changed) {
        return;
    }
    let [Some(page_tree), Some(row_tree)] =
        [PAGE_FILE, ROW_FILE].map(|file| layouts.get(file, &files))
    else {
        return;
    };

    let s = hud_scale();
    let ui_strings = &tables.ui_strings;
    let font = TextFont::from(fonts.two.clone());
    let scrolled = lists.iter().next().cloned().unwrap_or_default();
    commands.entity(host).despawn_related::<Children>();
    // In each section the first control lies on top, and the head over the list.
    let sections = [COMMAND, HEAD, LIST].map(|name| section_with(page_tree, name));
    let parts = spawn_tree(
        &mut commands,
        &asset_server,
        ui_strings,
        &font,
        sections
            .iter()
            .flatten()
            .flat_map(|section| &section.structs),
        host,
        s,
    );
    let own = roster.member(&vitals.name);
    let rights = own.map(GuildMember::permissions).unwrap_or_default();
    let rights_caption = match own.is_some_and(GuildMember::is_master) {
        true => ("UIIT_CTL_GUILD_UNION_CHAT_GRANT", "Give authority"),
        false => ("UIIT_CTL_GUILD_UNION_CHAT_CONFIRM", "Check authority"),
    };
    for (id, (key, fallback)) in [
        (NAME_HEAD, view.column.head()),
        (RIGHTS, rights_caption),
        (LEAVE, ("UIIT_STT_GUILD_NAME_GRANT", "Grant name")),
    ] {
        if let Some(text) = parts.text_by_id.get(&id) {
            let caption = ui_strings.get_or(key, fallback).to_string();
            commands.entity(*text).insert(Text::new(caption));
        }
    }
    if let Some(part) = parts.by_id.get(&GRANT_NAME) {
        commands.entity(*part).despawn();
    }
    for (id, button) in BUTTONS {
        let Some(part) = parts.by_id.get(&id) else {
            continue;
        };
        let may = match button {
            MemberButton::Sort(_) | MemberButton::NextColumn => true,
            MemberButton::Invite => rights.can_invite(),
            MemberButton::Rights => own.is_some(),
            MemberButton::Expel => rights.can_kick(),
            MemberButton::Nickname => {
                let grown = roster.level().is_some_and(|level| level >= NICKNAMES_FROM);
                grown && own.is_some_and(GuildMember::is_master)
            }
            MemberButton::Post => own.is_some_and(GuildMember::is_master),
        };
        let mut part = commands.entity(*part);
        part.insert((button, Button, Hovered::default(), Pickable::default()))
            .observe(on_member_button);
        if !may {
            part.insert(InteractionDisabled);
        }
    }

    let list = spawn_tree_list(&mut commands, &asset_server, (page_tree, LIST), host, s);
    let Some((list, width)) = list else {
        return;
    };
    commands.entity(list).insert((MembersList, scrolled));
    for (row, member) in view.members(&roster, ui_strings).into_iter().enumerate() {
        let picked = view.picked == Some(member.member_id);
        let row = spawn_row(&mut commands, &asset_server, (list, width), row, picked, s)
            .insert(MemberRow(member.member_id))
            .observe(on_member_row)
            .id();
        let cells = spawn_tree(
            &mut commands,
            &asset_server,
            ui_strings,
            &font,
            row_tree.0.iter().flat_map(|section| &section.structs),
            row,
            s,
        );
        let (key, fallback) = match member.is_master() {
            true => ("UIIT_STT_LEADER", "Master"),
            false => ("UIIT_STT_GUILDSMAN", "Member"),
        };
        for (id, text) in [
            (ROW_NAME, view.name(member, ui_strings)),
            (ROW_LEVEL, member.level.to_string()),
            (ROW_POSITION, ui_strings.get_or(key, fallback).to_string()),
            (ROW_POINTS, format_thousands(u64::from(member.guild_points))),
        ] {
            if let Some(cell) = cells.text_by_id.get(&id) {
                let color = TextColor(color_of(member));
                commands.entity(*cell).insert((Text::new(text), color));
            }
        }
        if view.column == NameColumn::Post {
            if let Some(cell) = cells.by_id.get(&ROW_NAME) {
                let mut cell = commands.entity(*cell);
                cell.entry::<Node>().and_modify(|mut node| {
                    node.justify_content = JustifyContent::FlexStart;
                    node.overflow = Overflow::clip_x();
                });
            }
            if let Some(post) = post_name(member) {
                commands.entity(row).insert(tip(ui_strings, post));
            }
        }
        let online = match member.is_offline {
            true => OFFLINE_DDJ,
            false => ONLINE_DDJ,
        };
        let race = race_mark(&tables, member.model_id);
        for (id, art) in [(ROW_ONLINE, online), (ROW_RACE, race)] {
            if let Some(cell) = cells.by_id.get(&id) {
                let image = ImageNode::new(asset_server.load(art));
                commands.entity(*cell).insert(image);
            }
        }
    }
}

fn on_member_row(
    mut press: On<PointerPress>,
    rows: Query<&MemberRow>,
    mut view: ResMut<MembersView>,
) {
    if let Some(row) = pressed_row(&mut press, &rows) {
        view.picked = Some(row.0);
    }
}

/// "Join" asks the player who is selected, and nobody without one. "Withdraw" asks
/// back first, "Grant name" for the name of the member, and "Position allocating" for its post.
#[allow(clippy::too_many_arguments)]
fn on_member_button(
    press: On<Activate>,
    buttons: Query<&MemberButton>,
    boxes: BoxBuilder,
    open: Query<(), Or<(With<NicknameBox>, With<PostsBox>)>>,
    selected: SelectedPlayer,
    (roster, holders): (Res<GuildRoster>, Res<FortressHolders>),
    (mut view, mut pane): (ResMut<MembersView>, ResMut<GuildPane>),
    mut pending: ResMut<PendingPetition>,
    mut actions: MessageWriter<GuildAction>,
    mut commands: Commands,
) {
    let mut members = roster.members().into_iter();
    let picked = members.find(|member| Some(member.member_id) == view.picked);
    match buttons.get(press.entity) {
        Ok(MemberButton::Sort(order)) => view.order = *order,
        Ok(MemberButton::NextColumn) => view.column = view.column.next(),
        Ok(MemberButton::Invite) => {
            if let Some(id) = selected.id() {
                actions.write(GuildAction::Invite(id));
            }
        }
        Ok(MemberButton::Rights) => *pane = GuildPane::Rights(default()),
        Ok(MemberButton::Expel) => {
            if let Some(member) = picked {
                pending.0 = Some(Question::Guild(GuildAction::Kick(member.name.clone())));
            }
        }
        Ok(MemberButton::Nickname) => {
            if let Some(member) = picked.filter(|_| open.is_empty()) {
                open_nickname_box(member, &boxes, &mut commands);
            }
        }
        Ok(MemberButton::Post) => {
            let picked = picked.filter(|_| open.is_empty());
            if let (Some(member), Some(guild)) = (picked, &roster.data) {
                open_posts_box(member, guild, &holders, &boxes, &mut commands);
            }
        }
        Err(_) => {}
    }
}

#[cfg(test)]
mod test {
    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::guild::GuildPermissions;
    use sro_ui::tooltip::TooltipSource;

    use super::*;
    use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
    use crate::plugins::hud::community::guild::test::{member, record};
    use crate::plugins::hud::window_smoke::{click, hud_app, plant_tree};
    use crate::plugins::net::entities::{NetworkId, RemoteEntity};

    /// The page as `own` has it, in a guild of Wolf, 1, who may do nothing, the master,
    /// 2, and Bear, 3, who may ask others in.
    fn members_page(own: &str) -> App {
        let mut app = hud_app();
        let buttons = BUTTONS.map(|(id, button)| match button {
            MemberButton::Sort(Order::Name) => (HEAD, id),
            MemberButton::Invite => (COMMAND, id),
            _ => ("BUTTON", id),
        });
        let others = [(LIST, 82), ("NAME_HEAD", NAME_HEAD)];
        let page: Vec<_> = buttons.into_iter().chain(others).collect();
        plant_tree(&mut app, PAGE_FILE, &page);
        plant_tree(&mut app, ROW_FILE, &[("NAME", ROW_NAME)]);
        let people = [
            ("Wolf", 60, 10, 0),
            ("Master", 40, 0, GuildPermissions::MASTER),
            ("Bear", 20, 500, GuildPermissions::JOIN),
        ];
        let mut data = record();
        let people = people.into_iter().zip(1..);
        data.members = people
            .map(
                |((name, level, guild_points, permissions), member_id)| GuildMember {
                    member_id,
                    level,
                    guild_points,
                    permissions,
                    ..member(name, name == "Master")
                },
            )
            .collect();
        app.world_mut().resource_mut::<GuildRoster>().data = Some(data);
        app.world_mut().resource_mut::<PlayerVitals>().name = own.into();
        let mut state = app.world_mut().resource_mut::<CommunityState>();
        state.open = true;
        state.page = CommunityPage::Guild;
        app.update();
        app
    }

    fn button(app: &mut App, which: MemberButton) -> Entity {
        let mut buttons = app.world_mut().query::<(Entity, &MemberButton)>();
        let mut buttons = buttons.iter(app.world());
        buttons.find(|(_, button)| **button == which).unwrap().0
    }

    fn press(app: &mut App, which: MemberButton) {
        let entity = button(app, which);
        app.world_mut().trigger(Activate { entity });
        app.update();
    }

    fn rows(app: &mut App) -> Vec<(Entity, u32)> {
        let world = app.world_mut();
        let mut lists = world.query_filtered::<&Children, With<MembersList>>();
        let rows = lists.single(world).unwrap();
        let row = |row| Some((row, world.get::<MemberRow>(row)?.0));
        rows.iter().filter_map(row).collect()
    }

    /// What stands on the controls of this name in `parent`. The planted page has each control
    /// once for each of its sections, and the text is on one of them.
    fn text_in(app: &mut App, parent: Entity, name: &'static str) -> String {
        let on_them = move |children: Query<&Children>,
                            names: Query<&Name>,
                            texts: Query<&Text>| {
            let parts = children.iter_descendants(parent);
            let named = parts.filter(|part| names.get(*part).is_ok_and(|it| it.as_str() == name));
            let on_them = named.flat_map(|control| children.iter_descendants(control));
            let texts = on_them.filter_map(|part| texts.get(part).ok());
            texts.map(|text| text.0.as_str()).collect::<String>()
        };
        app.world_mut().run_system_once(on_them).unwrap()
    }

    #[test]
    fn a_button_goes_on_from_the_names_to_the_nicknames_and_the_posts() {
        let mut app = members_page("Wolf");
        let mut roster = app.world_mut().resource_mut::<GuildRoster>();
        let wolf = &mut roster.data.as_mut().unwrap().members[0];
        wolf.nickname = "Smith".into();
        wolf.fortress_position = 32;
        app.update();
        for (head, name, has_tip) in [
            ("Member", "Wolf", false),
            ("Name", "Smith", false),
            ("Position", "Military engineer", true),
            ("Member", "Wolf", false),
        ] {
            let (row, _) = rows(&mut app)[1];
            assert_eq!(text_in(&mut app, row, "NAME"), name);
            assert_eq!(app.world().get::<TooltipSource>(row).is_some(), has_tip);
            let mut windows = app
                .world_mut()
                .query_filtered::<Entity, With<MembersHost>>();
            let window = windows.single(app.world()).unwrap();
            assert_eq!(text_in(&mut app, window, "NAME_HEAD"), head);
            press(&mut app, MemberButton::NextColumn);
        }
    }

    #[test]
    fn the_head_sorts_the_members() {
        let mut app = members_page("Wolf");
        let mut numbers = |order| {
            press(&mut app, MemberButton::Sort(order));
            let rows = rows(&mut app).into_iter();
            rows.map(|(_, member)| member).collect::<Vec<_>>()
        };
        assert_eq!(numbers(Order::Position), [2, 1, 3]);
        assert_eq!(numbers(Order::Name), [3, 2, 1]);
        assert_eq!(numbers(Order::Level), [1, 2, 3]);
        assert_eq!(numbers(Order::Points), [3, 1, 2]);
    }

    #[test]
    fn a_button_is_free_to_who_may_do_what_it_does() {
        let locked = |own| {
            let mut app = members_page(own);
            let buttons = [
                MemberButton::Invite,
                MemberButton::Rights,
                MemberButton::Expel,
                MemberButton::Post,
            ];
            buttons.map(|which| {
                let button = button(&mut app, which);
                app.world().get::<InteractionDisabled>(button).is_some()
            })
        };
        assert_eq!(locked("Master"), [false; 4]);
        assert_eq!(locked("Bear"), [false, false, true, true]);
        assert_eq!(locked("Wolf"), [true, false, true, true]);
    }

    #[test]
    fn a_master_gives_nicknames_in_a_guild_of_level_four() {
        let locked = |own, level| {
            let mut app = members_page(own);
            let mut roster = app.world_mut().resource_mut::<GuildRoster>();
            roster.data.as_mut().unwrap().level = level;
            app.update();
            let button = button(&mut app, MemberButton::Nickname);
            app.world().get::<InteractionDisabled>(button).is_some()
        };
        assert!(locked("Master", 3));
        assert!(!locked("Master", 4));
        assert!(locked("Bear", 4));
    }

    #[test]
    fn who_was_pressed_is_expelled_after_a_question() {
        let mut app = members_page("Master");
        let asked = |app: &App| match &app.world().resource::<PendingPetition>().0 {
            Some(Question::Guild(action)) => Some(action.clone()),
            _ => None,
        };
        press(&mut app, MemberButton::Expel);
        assert_eq!(asked(&app), None);
        let (bear, _) = rows(&mut app)[2];
        click(&mut app, bear);
        press(&mut app, MemberButton::Expel);
        assert_eq!(asked(&app), Some(GuildAction::Kick("Bear".into())));
    }

    #[test]
    fn who_was_pressed_is_given_a_post() {
        let mut app = members_page("Master");
        let opens = |app: &mut App| {
            press(app, MemberButton::Post);
            let mut boxes = app.world_mut().query::<&PostsBox>();
            boxes.iter(app.world()).count()
        };
        assert_eq!(opens(&mut app), 0);
        let (bear, _) = rows(&mut app)[2];
        click(&mut app, bear);
        assert_eq!(opens(&mut app), 1);
        assert_eq!(opens(&mut app), 1, "a second box over the first");
    }

    /// A player who is selected is asked, and what else is selected is not.
    #[test]
    fn join_asks_the_selected_player() {
        let mut app = members_page("Master");
        let mut asks = |kind| {
            let entity = button(&mut app, MemberButton::Invite);
            let world = app.world_mut();
            let selected = world.spawn((NetworkId(77), kind)).id();
            world.resource_mut::<SelectedEntity>().0 = Some(selected);
            world.resource_mut::<Messages<GuildAction>>().clear();
            world.trigger(Activate { entity });
            world.flush();
            let mut actions = world.resource_mut::<Messages<GuildAction>>();
            actions.drain().collect::<Vec<_>>()
        };
        assert_eq!(asks(RemoteEntity::Player), [GuildAction::Invite(77)]);
        assert_eq!(asks(RemoteEntity::Npc), []);
    }

    #[test]
    fn what_takes_the_place_of_the_members_hides_them() {
        let mut app = members_page("Master");
        let mut seen = |pane| {
            *app.world_mut().resource_mut::<GuildPane>() = pane;
            app.update();
            let mut hosts = app
                .world_mut()
                .query_filtered::<&Visibility, With<MembersHost>>();
            *hosts.single(app.world()).unwrap() != Visibility::Hidden
        };
        assert!(!seen(GuildPane::Notice));
        assert!(seen(GuildPane::Members));
        assert!(!seen(GuildPane::Rights(default())));
    }
}
