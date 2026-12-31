//! The two boxes in which a guild gets another master, both opened at an NPC for guilds: the
//! master hands the guild over, or the members elect one of them
//! `[F OpenVSRO, e404152d5: CIFGuildMasterLeave, CIFGuildMasterElection]`.
//!
//! Each has a file of its own. **Stated deviations (ADR 0009).** A click anywhere in a row ticks
//! it. And the time that is left runs by itself, where the original shows the last one that the
//! server told it.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, Button};

use packets::agent::guild::GuildMember;
use packets::agent::guild_leadership::GuildElectionRoster;

use crate::assets::resinfo::interface_text::Value;
use crate::plugins::hud::community::page::{spawn_list_on, ROW_HEIGHT, ROW_PITCH};
use crate::plugins::hud::layout::{control_rect, LayoutEntities};
use crate::plugins::hud::message_box::MessageBoxes;
use crate::plugins::hud::modal_dialog::{plate_node, Area};
use crate::plugins::hud::npc_dialog::model::NpcDialogState;
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::net::entities::NetworkId;
use crate::plugins::net::guild::{GuildAction, GuildRoster};
use crate::scenes::SceneState;

/// What sets the two boxes apart.
struct Look {
    name: &'static str,
    file: &'static str,
    size: (f32, f32),
    title: (&'static str, &'static str),
    /// Where a row has its parts.
    tick: Area,
    member: Area,
    votes: Option<Area>,
}

const HAND_OVER: Look = Look {
    name: "Guild Hand Over",
    file: "media://resinfo/ifguildmasterleave.txt",
    size: (249.0, 315.0),
    title: ("UIIT_STT_MLEAVE_WINDOWS", "Leader transfer window"),
    tick: (15.0, 7.0, 12.0, 12.0),
    member: (55.0, 8.0, 135.0, 14.0),
    votes: None,
};
const ELECTION: Look = Look {
    name: "Guild Election",
    file: "media://resinfo/ifguildmasterelection.txt",
    size: (274.0, 315.0),
    title: (
        "UIIT_CTL_MRELEASE_PROGRESSWINDOW",
        "Participated in selection of leader",
    ),
    tick: (14.0, 7.0, 12.0, 12.0),
    member: (43.0, 8.0, 127.0, 15.0),
    votes: Some((174.0, 8.0, 35.0, 15.0)),
};

// The controls, by their `ID`. Every box draws a ground of its own.
const GROUND: i32 = 1;
const OK: i32 = 11;
const CANCEL: i32 = 12;
const TIME_LEFT: i32 = 14;
const LIST: i32 = 41;

const TICK_ON_DDJ: &str = "media://interface/ifcommon/com_checkbutton02_on.ddj";
const TICK_OFF_DDJ: &str = "media://interface/ifcommon/com_checkbutton02_off.ddj";

/// Which of the boxes is open.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MasterBox {
    #[default]
    Closed,
    HandOver,
    Election,
}

#[derive(Component)]
pub struct MasterBoxRoot;

/// The list of who can be the master, with the number of the member that is ticked.
#[derive(Component, Default)]
pub struct Candidates {
    picked: Option<u32>,
}

/// The row of the member with this number.
#[derive(Component)]
struct Row(u32);

/// The tick in it.
#[derive(Component)]
pub struct Tick(u32);

/// The button that is locked until there is a tick.
#[derive(Component)]
pub struct Confirms;

/// What the box of the election tells anew.
#[derive(Component)]
pub enum Told {
    /// The votes for the member with this number.
    Votes(u32),
    /// The whole minutes that are left, and the word behind them.
    Minutes(String),
}

/// 0xB106 opens the box of the election.
pub fn on_candidates(
    mut lists: MessageReader<GuildElectionRoster>,
    mut master_box: ResMut<MasterBox>,
) {
    if lists.read().any(|list| list.error_code.is_none()) {
        master_box.set_if_neq(MasterBox::Election);
    }
}

/// Both go with the menu of the NPC, and that of the election with it. The box that showed
/// something else goes too. The systems that draw it come behind, one for each file.
pub fn clear_master_box(
    dialog: Res<NpcDialogState>,
    roster: Res<GuildRoster>,
    drawn: Query<Entity, With<MasterBoxRoot>>,
    mut master_box: ResMut<MasterBox>,
    mut commands: Commands,
) {
    let over = *master_box == MasterBox::Election && roster.election.is_none();
    if over || dialog.npc().is_none() {
        master_box.set_if_neq(MasterBox::Closed);
    }
    if master_box.is_changed() {
        for old in &drawn {
            commands.entity(old).despawn();
        }
    }
}

/// The box with a row for each of these members.
fn draw(boxes: &mut MessageBoxes, look: &Look, members: &[&GuildMember]) -> Option<LayoutEntities> {
    let mut controls = boxes.controls_in(look.file, "Create", &[OK, CANCEL])?;
    controls.extend(boxes.controls_in(look.file, "ListWnd", &[LIST])?);
    let id = Value::Integer(LIST);
    let list = controls
        .iter()
        .find(|control| control.entries.get("ID") == Some(&id));
    let place = control_rect(list?);
    let gone_with = DespawnOnExit(SceneState::GameWorld);
    let root = (MasterBoxRoot, gone_with, Name::from(look.name));
    let asked = boxes.open(root, look.size, look.title)?;
    let drawn = boxes.draw(&asked, 0.0, &controls, |id| id != GROUND);

    let [ok, cancel] = [OK, CANCEL].map(|id| drawn.by_id[&id]);
    let button = || (Button, Hovered::default(), Pickable::default());
    let commands = &mut boxes.commands;
    commands
        .entity(ok)
        .insert((Confirms, InteractionDisabled, button()))
        .observe(on_confirm);
    commands.entity(cancel).insert(button()).observe(on_cancel);
    let (server, s) = (&boxes.asset_server, hud_scale());
    let (list, width) = spawn_list_on(commands, server, place, asked.plate, s);
    commands.entity(list).insert(Candidates::default());
    boxes.answers(&asked, None::<Entity>, cancel);

    for (place, member) in members.iter().enumerate() {
        let id = member.member_id;
        let area = (0.0, 1.0 + ROW_PITCH * place as f32, width, ROW_HEIGHT);
        let row = (Row(id), plate_node(area), button(), ChildOf(list));
        let row = boxes.commands.spawn(row).observe(on_row).id();
        let tick = (plate_node(look.tick), Pickable::IGNORE, ChildOf(row));
        boxes.commands.spawn((Tick(id), tick));
        let centre = JustifyContent::Center;
        cell(boxes, row, look.member, centre, &member.name);
        if let Some(area) = look.votes {
            let votes = cell(boxes, row, area, JustifyContent::FlexEnd, "");
            boxes.commands.entity(votes).insert(Told::Votes(id));
        }
    }
    Some(drawn)
}

/// One line in the middle of its area.
fn cell(
    boxes: &mut MessageBoxes,
    row: Entity,
    area: Area,
    justify_content: JustifyContent,
    words: &str,
) -> Entity {
    let node = Node {
        justify_content,
        align_items: AlignItems::Center,
        ..plate_node(area)
    };
    let line = boxes.line(words.into());
    let cell = boxes.commands.spawn((node, Pickable::IGNORE, ChildOf(row)));
    let cell = cell.id();
    let line = (line, Pickable::IGNORE, ChildOf(cell));
    boxes.commands.spawn(line).id()
}

pub fn draw_hand_over(
    master_box: Res<MasterBox>,
    open: Query<(), With<MasterBoxRoot>>,
    roster: Res<GuildRoster>,
    mut boxes: MessageBoxes,
) {
    if *master_box != MasterBox::HandOver || !open.is_empty() {
        return;
    }
    let mut members = roster.members();
    members.retain(|member| !member.is_master());
    members.sort_by_key(|member| member.member_id);
    draw(&mut boxes, &HAND_OVER, &members);
}

pub fn draw_election(
    master_box: Res<MasterBox>,
    open: Query<(), With<MasterBoxRoot>>,
    roster: Res<GuildRoster>,
    mut boxes: MessageBoxes,
) {
    let Some(election) = &roster.election else {
        return;
    };
    let listed = !election.candidates.is_empty();
    if *master_box != MasterBox::Election || !open.is_empty() || !listed {
        return;
    }
    let members = roster.members();
    let mut candidates = Vec::new();
    for candidate in &election.candidates {
        let is_it = |member: &&&GuildMember| member.member_id == candidate.member_id;
        candidates.extend(members.iter().find(is_it).copied());
    }
    let Some(drawn) = draw(&mut boxes, &ELECTION, &candidates) else {
        return;
    };
    if let Some(&left) = drawn.text_by_id.get(&TIME_LEFT) {
        let unit = boxes.word(("PARAM_MINUTE", "Minute"));
        boxes.commands.entity(left).insert(Told::Minutes(unit));
    }
}

/// One member is ticked at most. A second click takes the tick away.
fn on_row(click: On<Activate>, rows: Query<&Row>, mut lists: Query<&mut Candidates>) {
    if let (Ok(Row(member)), Ok(mut list)) = (rows.get(click.entity), lists.single_mut()) {
        let ticked = list.picked == Some(*member);
        list.picked = (!ticked).then_some(*member);
    }
}

pub fn show_tick(
    lists: Query<&Candidates, Changed<Candidates>>,
    ticks: Query<(Entity, &Tick)>,
    buttons: Query<Entity, With<Confirms>>,
    mut boxes: MessageBoxes,
) {
    for list in &lists {
        for (tick, Tick(member)) in &ticks {
            let art = match list.picked == Some(*member) {
                true => TICK_ON_DDJ,
                false => TICK_OFF_DDJ,
            };
            boxes.picture(tick, art.into());
        }
        for button in &buttons {
            let mut button = boxes.commands.entity(button);
            if list.picked.is_some() {
                button.remove::<InteractionDisabled>();
            } else {
                button.insert(InteractionDisabled);
            }
        }
    }
}

pub fn show_election(
    roster: Res<GuildRoster>,
    time: Res<Time>,
    mut texts: Query<(&mut Text, &Told)>,
) {
    let Some(election) = &roster.election else {
        return;
    };
    for (mut text, told) in &mut texts {
        let now = match told {
            Told::Votes(member) => {
                let mut candidates = election.candidates.iter();
                let candidate = candidates.find(|candidate| candidate.member_id == *member);
                candidate.map_or(0, |candidate| candidate.votes).to_string()
            }
            Told::Minutes(unit) => {
                let left = election.ends.saturating_sub(time.elapsed());
                format!("{}{unit}", left.as_secs() / 60)
            }
        };
        text.set_if_neq(Text(now));
    }
}

/// The master is asked once more whether it means the one it ticked. A vote goes out at once:
/// the server is told the place in its own list.
#[allow(clippy::too_many_arguments)]
fn on_confirm(
    _: On<Activate>,
    lists: Query<&Candidates>,
    dialog: Res<NpcDialogState>,
    ids: Query<&NetworkId>,
    roster: Res<GuildRoster>,
    mut master_box: ResMut<MasterBox>,
    mut pending: ResMut<PendingPetition>,
    mut actions: MessageWriter<GuildAction>,
) {
    let picked = lists.single().ok().and_then(|list| list.picked);
    let npc = dialog.npc().and_then(|npc| ids.get(npc).ok());
    let (Some(member_id), Some(&NetworkId(npc))) = (picked, npc) else {
        return;
    };
    match std::mem::take(&mut *master_box) {
        MasterBox::Closed => {}
        MasterBox::HandOver => {
            let hand_over = GuildAction::HandOver { npc, member_id };
            pending.0 = Some(Question::Guild(hand_over));
        }
        MasterBox::Election => {
            let Some(election) = &roster.election else {
                return;
            };
            let mut candidates = election.candidates.iter();
            let place = candidates.position(|candidate| candidate.member_id == member_id);
            if let Some(place) = place {
                actions.write(GuildAction::Vote {
                    npc,
                    election_id: election.election_id,
                    choice: place as u8,
                });
            }
        }
    }
}

fn on_cancel(_: On<Activate>, mut master_box: ResMut<MasterBox>) {
    *master_box = MasterBox::Closed;
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::guild_leadership::GuildElectionEntry;

    use super::*;
    use crate::plugins::hud::npc_dialog::model::DialogPage;
    use crate::plugins::net::guild::election::Election;

    /// This box at the NPC 77. The members 3 and 2 can be elected, in this order.
    fn at_npc(open: MasterBox) -> World {
        let mut world = World::new();
        let npc = world.spawn(NetworkId(77)).id();
        world.insert_resource(NpcDialogState::Open {
            npc,
            page: DialogPage::Options,
            offers: Vec::new(),
        });
        let candidates = [(3, 1), (2, 4)];
        let candidates =
            candidates.map(|(member_id, votes)| GuildElectionEntry { member_id, votes });
        let mut roster = GuildRoster::default();
        roster.election = Some(Election {
            election_id: 7,
            ends: Duration::from_secs(599),
            candidates: candidates.into(),
        });
        world.insert_resource(roster);
        world.insert_resource(open);
        world.init_resource::<PendingPetition>();
        world.init_resource::<Messages<GuildAction>>();
        world.spawn(Candidates::default());
        world
    }

    /// Clicks the row of `member`, and says who is ticked then.
    fn tick(world: &mut World, member: u32) -> Option<u32> {
        let entity = world.spawn(Row(member)).observe(on_row).id();
        world.trigger(Activate { entity });
        let mut lists = world.query::<&Candidates>();
        lists.single(world).unwrap().picked
    }

    /// Clicks OK, and says what goes to the server.
    fn confirm(world: &mut World) -> Vec<GuildAction> {
        let entity = world.spawn_empty().observe(on_confirm).id();
        world.trigger(Activate { entity });
        let mut sent = world.resource_mut::<Messages<GuildAction>>();
        sent.drain().collect()
    }

    #[test]
    fn one_member_is_ticked_at_most() {
        let mut world = at_npc(MasterBox::HandOver);
        let ticked = [2, 3, 3].map(|member| tick(&mut world, member));
        assert_eq!(ticked, [Some(2), Some(3), None]);
        assert_eq!(confirm(&mut world), []);
        assert_eq!(*world.resource::<MasterBox>(), MasterBox::HandOver);
    }

    #[test]
    fn a_vote_is_the_place_in_the_list_of_the_server() {
        let mut world = at_npc(MasterBox::Election);
        tick(&mut world, 2);
        let vote = GuildAction::Vote {
            npc: 77,
            election_id: 7,
            choice: 1,
        };
        assert_eq!(confirm(&mut world), [vote]);
        assert_eq!(*world.resource::<MasterBox>(), MasterBox::Closed);
    }

    #[test]
    fn a_master_is_asked_once_more() {
        let mut world = at_npc(MasterBox::HandOver);
        tick(&mut world, 2);
        assert_eq!(confirm(&mut world), []);
        assert_eq!(*world.resource::<MasterBox>(), MasterBox::Closed);
        let hand_over = GuildAction::HandOver {
            npc: 77,
            member_id: 2,
        };
        let asked = world.resource::<PendingPetition>().0.clone();
        assert!(matches!(asked, Some(Question::Guild(action)) if action == hand_over));
    }

    #[test]
    fn a_box_goes_with_the_talk_and_with_the_election() {
        for (open, election, talk) in [
            (MasterBox::HandOver, true, false),
            (MasterBox::Election, true, false),
            (MasterBox::Election, false, true),
        ] {
            let mut world = at_npc(open);
            let mut clears = Schedule::default();
            clears.add_systems(clear_master_box);
            clears.run(&mut world);
            let root = world.spawn(MasterBoxRoot).id();
            clears.run(&mut world);
            assert!(world.get_entity(root).is_ok());

            if !election {
                world.resource_mut::<GuildRoster>().election = None;
            }
            if !talk {
                world.insert_resource(NpcDialogState::Closed);
            }
            clears.run(&mut world);
            assert!(world.get_entity(root).is_err());
            assert_eq!(*world.resource::<MasterBox>(), MasterBox::Closed);
        }
    }

    #[test]
    fn the_votes_and_the_whole_minutes_are_told_anew() {
        let mut world = at_npc(MasterBox::Election);
        world.init_resource::<Time>();
        let told = [Told::Votes(2), Told::Minutes(" min".into())];
        let texts = told.map(|told| world.spawn((Text::default(), told)).id());
        world.run_system_once(show_election).unwrap();
        let read = texts.map(|text| world.get::<Text>(text).unwrap().0.clone());
        assert_eq!(read, ["4", "9 min"]);
    }
}
