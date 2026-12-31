//! Who may do what in the guild: the table behind "Give authority".
//!
//! `ifguildgrantpower.txt` is the table and `ifguildgrantpowerslot.txt` a row of it,
//! both from the player's own files. It stands where the members do. The master ticks
//! the rights of the others here, and they can only read them. What was ticked waits in
//! [`GuildPane::Rights`]: "Confirm" sends the members whose rights are others now, in
//! one packet, and both buttons close the table [F OpenVSRO, e404152d5].
//!
//! The head of the right to speak to the union counts who has it. A box that would be one
//! too many stays empty.
//!
//! **Stated deviation (ADR 0009).** The count goes with what is ticked. The original counts
//! what was sent.

use std::collections::BTreeMap;

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::ScrollPosition;
use bevy::ui_widgets::{Activate, Button};

use packets::agent::guild::{GuildMember, GuildPermissions};
use sro_ui::tooltip::{Tooltip, TooltipSource};

use crate::assets::resinfo::interface_text::InterfaceTextAsset;
use crate::assets::FontAssets;
use crate::plugins::hud::community::guild::GuildPane;
use crate::plugins::hud::community::members::PAGE_FILE;
use crate::plugins::hud::community::page::{race_mark, spawn_row, spawn_tree, spawn_tree_list};
use crate::plugins::hud::layout::{section_with, HudLayouts};
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::net::guild::{GuildAction, GuildRoster};
use crate::plugins::textdata::Tables;

/// The trees of the table and of one row.
pub(super) const TABLE_FILE: &str = "ifguildgrantpower.txt";
pub(super) const ROW_FILE: &str = "ifguildgrantpowerslot.txt";

/// The place of the table in the tree of the page.
const TABLE: &str = "GDR_GUILD_GRANT_POWER";
const LIST: &str = "GDR_GUILD_GRANT_POWER_SCROLLMGR";

/// The tree has the word for a name over the right to speak to the union.
const UNION_HEAD: i32 = 14;
const ROW_RACE: i32 = 9;
const ROW_NAME: i32 = 10;

/// The boxes of a row by their `ID`, and the right that each is about.
const BOXES: [(i32, u32); 5] = [
    (11, GuildPermissions::JOIN),
    (12, GuildPermissions::KICK),
    (13, GuildPermissions::UNION_CHAT),
    (14, GuildPermissions::STORAGE),
    (15, GuildPermissions::NOTICE),
];

const TICK_ON_DDJ: &str = "media://interface/ifcommon/com_checkbutton02_on.ddj";
const TICK_OFF_DDJ: &str = "media://interface/ifcommon/com_checkbutton02_off.ddj";

/// So many of a guild may speak to its union, the master among them.
const UNION_SPEAKERS: usize = 12;
/// How many do, and how many may.
const SPEAKERS: (&str, &str) = (
    "UIIT_MSG_GUILD_UNION_CHAT_TOOLTIP",
    "Number of union chatting people %d/%d",
);

/// Where the table is while it is open.
#[derive(Component)]
pub struct RightsHost;

/// What scrolls; its children are the rows.
#[derive(Component)]
pub struct RightsList;

/// The box of one right of one member, for the master.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
struct RightBox {
    member: u32,
    right: u32,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
enum RightsButton {
    Confirm,
    Cancel,
}

/// The buttons by their `ID`.
const BUTTONS: [(i32, RightsButton); 2] = [(4, RightsButton::Confirm), (5, RightsButton::Cancel)];

/// The rights that the member has once `changes` are sent.
fn rights_of(member: &GuildMember, changes: &BTreeMap<u32, u32>) -> u32 {
    let changed = changes.get(&member.member_id);
    changed.copied().unwrap_or(member.permissions)
}

/// How many speak to the union once `changes` are sent. The master may do everything.
fn speakers(members: &[&GuildMember], changes: &BTreeMap<u32, u32>) -> usize {
    let right = GuildPermissions::UNION_CHAT;
    let speaks = |member: &GuildMember| rights_of(member, changes) & right != 0;
    let members = members.iter();
    members
        .filter(|member| member.is_master() || speaks(member))
        .count()
}

/// Give the member of that box its right, or take it.
fn turn(roster: &GuildRoster, changes: &mut BTreeMap<u32, u32>, ticked: RightBox) {
    let members = roster.members();
    let mut found = members.iter();
    let Some(member) = found.find(|member| member.member_id == ticked.member) else {
        return;
    };
    let rights = rights_of(member, changes) ^ ticked.right;
    let speaks = rights & ticked.right & GuildPermissions::UNION_CHAT != 0;
    if speaks && speakers(&members, changes) >= UNION_SPEAKERS {
        return;
    }
    if rights == member.permissions {
        changes.remove(&ticked.member);
    } else {
        changes.insert(ticked.member, rights);
    }
}

/// Make the table anew when what it shows has changed, and take it away when the page
/// shows something else in its place. The list stays where it was scrolled to.
pub fn update_guild_rights(
    (roster, pane, vitals): (Res<GuildRoster>, Res<GuildPane>, Res<PlayerVitals>),
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    hosts: Query<(Entity, Has<Children>), With<RightsHost>>,
    lists: Query<&ScrollPosition, With<RightsList>>,
    mut commands: Commands,
) {
    let Ok((host, drawn)) = hosts.single() else {
        return;
    };
    let GuildPane::Rights(changes) = &*pane else {
        if drawn {
            commands.entity(host).despawn_related::<Children>();
        }
        return;
    };
    if drawn && !roster.is_changed() && !pane.is_changed() {
        return;
    }
    let [Some(page_tree), Some(table_tree), Some(row_tree)] =
        [PAGE_FILE, TABLE_FILE, ROW_FILE].map(|file| layouts.get(file, &files))
    else {
        return;
    };
    let Some(back) = section_with(page_tree, TABLE) else {
        return;
    };

    let s = hud_scale();
    let ui_strings = &tables.ui_strings;
    let font = TextFont::from(fonts.two.clone());
    let scrolled = lists.iter().next().cloned().unwrap_or_default();
    commands.entity(host).despawn_related::<Children>();
    let place = spawn_tree(
        &mut commands,
        &asset_server,
        ui_strings,
        &font,
        back.structs.iter().filter(|part| part.name == TABLE),
        host,
        s,
    )
    .by_name[TABLE];
    // The first section lies under the other, and in each the first control on top.
    let sections = table_tree.0.iter().rev();
    let parts = spawn_tree(
        &mut commands,
        &asset_server,
        ui_strings,
        &font,
        sections.flat_map(|section| &section.structs),
        place,
        s,
    );
    if let Some(head) = parts.text_by_id.get(&UNION_HEAD) {
        let caption = ui_strings.get_or("UIIT_STT_GUILD_RESPECT_ALLY", "Union");
        commands
            .entity(*head)
            .insert(Text::new(caption.to_string()));
    }
    let mut members = roster.members();
    if let Some(head) = parts.by_id.get(&UNION_HEAD) {
        let count = ui_strings.get_or(SPEAKERS.0, SPEAKERS.1);
        let count = count.replacen("%d", &speakers(&members, changes).to_string(), 1);
        let count = count.replacen("%d", &UNION_SPEAKERS.to_string(), 1);
        let tip = TooltipSource(Tooltip::plain(count));
        commands.entity(*head).insert((tip, Pickable::default()));
    }
    for (id, button) in BUTTONS {
        if let Some(part) = parts.by_id.get(&id) {
            commands
                .entity(*part)
                .insert((button, Button, Hovered::default(), Pickable::default()))
                .observe(on_rights_button);
        }
    }

    let list = spawn_tree_list(&mut commands, &asset_server, (table_tree, LIST), place, s);
    let Some((list, width)) = list else {
        return;
    };
    commands.entity(list).insert((RightsList, scrolled));
    members.retain(|member| !member.is_master());
    members.sort_by(|one, other| one.name.cmp(&other.name));
    let own = roster.member(&vitals.name);
    let is_master = own.is_some_and(GuildMember::is_master);
    for (row, member) in members.into_iter().enumerate() {
        let row = spawn_row(&mut commands, &asset_server, (list, width), row, false, s).id();
        let cells = spawn_tree(
            &mut commands,
            &asset_server,
            ui_strings,
            &font,
            row_tree.0.iter().flat_map(|section| &section.structs),
            row,
            s,
        );
        if let Some(name) = cells.text_by_id.get(&ROW_NAME) {
            commands
                .entity(*name)
                .insert(Text::new(member.name.clone()));
        }
        if let Some(mark) = cells.by_id.get(&ROW_RACE) {
            let race = asset_server.load(race_mark(&tables, member.model_id));
            commands.entity(*mark).insert(ImageNode::new(race));
        }
        let rights = rights_of(member, changes);
        for (id, right) in BOXES {
            let Some(part) = cells.by_id.get(&id) else {
                continue;
            };
            let art = match rights & right != 0 {
                true => TICK_ON_DDJ,
                false => TICK_OFF_DDJ,
            };
            let mut part = commands.entity(*part);
            part.insert(ImageNode::new(asset_server.load(art)));
            if is_master {
                let ticked = RightBox {
                    member: member.member_id,
                    right,
                };
                part.insert((ticked, Button, Hovered::default(), Pickable::default()))
                    .observe(on_right_box);
            }
        }
    }
}

fn on_right_box(
    press: On<Activate>,
    boxes: Query<&RightBox>,
    roster: Res<GuildRoster>,
    mut pane: ResMut<GuildPane>,
) {
    if let (Ok(ticked), GuildPane::Rights(changes)) = (boxes.get(press.entity), &mut *pane) {
        turn(&roster, changes, *ticked);
    }
}

fn on_rights_button(
    press: On<Activate>,
    buttons: Query<&RightsButton>,
    mut pane: ResMut<GuildPane>,
    mut actions: MessageWriter<GuildAction>,
) {
    if let (Ok(RightsButton::Confirm), GuildPane::Rights(changes)) =
        (buttons.get(press.entity), &*pane)
    {
        if !changes.is_empty() {
            actions.write(GuildAction::Grant(changes.clone()));
        }
    }
    *pane = GuildPane::Members;
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::plugins::hud::community::guild::test::{member, record};
    use crate::plugins::hud::window_smoke::{hud_app, plant_tree};

    /// A guild of the master, 1, and one member for each of `rights`, from 2.
    fn guild(rights: &[u32]) -> GuildRoster {
        let mut roster = GuildRoster::default();
        let all = [GuildPermissions::MASTER]
            .into_iter()
            .chain(rights.iter().copied());
        let members = all.zip(1..).map(|(permissions, member_id)| GuildMember {
            member_id,
            permissions,
            ..member(&format!("Number{member_id}"), member_id == 1)
        });
        roster.data = Some(packets::agent::guild::GuildData {
            members: members.collect(),
            ..record()
        });
        roster
    }

    /// The table as the member of the number `own` has it, with two besides the master.
    fn table(own: u32) -> App {
        let mut app = hud_app();
        plant_tree(&mut app, PAGE_FILE, &[(TABLE, 150)]);
        let buttons = BUTTONS.map(|(id, _)| ("BUTTON", id));
        let others = [(LIST, 6), ("HEAD", UNION_HEAD)];
        let parts: Vec<_> = buttons.into_iter().chain(others).collect();
        plant_tree(&mut app, TABLE_FILE, &parts);
        plant_tree(&mut app, ROW_FILE, &BOXES.map(|(id, _)| ("BOX", id)));
        let world = app.world_mut();
        world.insert_resource(guild(&[GuildPermissions::JOIN, 0]));
        world.resource_mut::<PlayerVitals>().name = format!("Number{own}");
        *world.resource_mut::<GuildPane>() = GuildPane::Rights(default());
        app.update();
        app
    }

    fn press<T: Component + PartialEq>(app: &mut App, what: T) {
        let world = app.world_mut();
        let mut all = world.query::<(Entity, &T)>();
        let entity = all.iter(world).find(|(_, one)| **one == what).unwrap().0;
        world.trigger(Activate { entity });
        app.update();
    }

    fn sent(app: &mut App) -> Vec<GuildAction> {
        let mut actions = app.world_mut().resource_mut::<Messages<GuildAction>>();
        actions.drain().collect()
    }

    #[test]
    fn confirm_sends_whose_rights_are_others_now() {
        let mut app = table(1);
        let box_of = |member, right| RightBox { member, right };
        press(&mut app, box_of(2, GuildPermissions::KICK));
        press(&mut app, box_of(3, GuildPermissions::NOTICE));
        press(&mut app, box_of(3, GuildPermissions::NOTICE));
        press(&mut app, RightsButton::Confirm);
        let both = GuildPermissions::JOIN | GuildPermissions::KICK;
        assert_eq!(sent(&mut app), [GuildAction::Grant([(2, both)].into())]);
        assert_eq!(*app.world().resource::<GuildPane>(), GuildPane::Members);
        let mut hosts = app
            .world_mut()
            .query_filtered::<Has<Children>, With<RightsHost>>();
        assert!(!hosts.single(app.world()).unwrap());
    }

    #[test]
    fn cancel_and_a_table_without_a_change_send_nothing() {
        let mut app = table(1);
        press(&mut app, RightsButton::Confirm);
        assert_eq!(sent(&mut app), []);
        let mut app = table(1);
        let (member, right) = (2, GuildPermissions::KICK);
        press(&mut app, RightBox { member, right });
        press(&mut app, RightsButton::Cancel);
        assert_eq!(sent(&mut app), []);
    }

    #[test]
    fn the_head_counts_who_speaks_to_the_union() {
        let mut app = table(1);
        let right = GuildPermissions::UNION_CHAT;
        for (member, count) in [(2, 2), (3, 3), (2, 2)] {
            press(&mut app, RightBox { member, right });
            let count = SPEAKERS.1.replacen("%d", &count.to_string(), 1);
            let tip = TooltipSource(Tooltip::plain(count.replacen("%d", "12", 1)));
            let world = app.world_mut();
            let mut tips = world.query::<&TooltipSource>();
            assert!(tips.iter(world).any(|shown| *shown == tip), "{tip:?}");
        }
    }

    #[test]
    fn who_is_no_master_only_reads() {
        let boxes = |own| {
            let mut app = table(own);
            let world = app.world_mut();
            world.query::<&RightBox>().iter(world).count()
        };
        assert_eq!(boxes(1), 2 * BOXES.len());
        assert_eq!(boxes(2), 0);
    }

    #[test]
    fn a_thirteenth_does_not_speak_to_the_union() {
        let right = GuildPermissions::UNION_CHAT;
        let mut rights = [right; 12];
        rights[11] = 0;
        let roster = guild(&rights);
        let mut changes = BTreeMap::new();
        turn(&roster, &mut changes, RightBox { member: 13, right });
        assert_eq!(changes, [].into());
        turn(&roster, &mut changes, RightBox { member: 2, right });
        turn(&roster, &mut changes, RightBox { member: 13, right });
        assert_eq!(changes, [(2, 0), (13, right)].into());
    }
}
