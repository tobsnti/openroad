//! The window where the leader of a party sees who of it can come into its part of the Forgotten
//! World, `res_ui/nifsummonpartyuserwnd.2dt`, and calls them one at a time
//! [F OpenVSRO, e404152d5].
//!
//! Idea: [`Callees`] is what the server said last and what the player has picked. The window is
//! built once, with all its rows, and [`show`] writes them anew when that changes.

use std::collections::HashMap;
use std::time::Duration;

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;
use packets::agent::party_call::{
    Callable, CallableMember, PartyCallListResponse, PartyCallRequest,
};
use sro_layout::tree::{IRect, LayoutNode};
use sro_ui::tooltip::{Tooltip, TooltipSource};

use crate::net::out::NetOut;
use crate::plugins::hud::consignment::ui::{add_lit_plates, button, enable, shown_if, LIT_PLATE};
use crate::plugins::hud::file_window::FileWindows;
use crate::plugins::hud::yes_no::UiText;
use crate::plugins::net::party::PartyRoster;
use crate::plugins::textdata::Tables;

const LAYOUT: &str = "media://res_ui/nifsummonpartyuserwnd.2dt";
/// What the frame of the window leaves of the 496 x 320 in the file.
const CONTENT_SIZE: (f32, f32) = (472.0, 268.0);
const TITLE: UiText = ("UIIT_PAG_PARTY_SUMMON", "Summon Party member");
const CALL: i32 = 7;
/// More than a party has members beside its leader, so the list needs no bar.
const ROWS: [i32; 8] = [13, 18, 23, 28, 33, 38, 43, 48];
// The controls of a row.
const NAME: i32 = 14;
const STATE: i32 = 15;
const LEVEL: i32 = 16;
const WAIT: i32 = 17;

/// How long a member cannot be called again.
const PAUSE: Duration = Duration::from_secs(20);

#[derive(Resource, Default)]
pub(super) struct Callees {
    /// `None` while the window is closed.
    listed: Option<Vec<CallableMember>>,
    picked: Option<usize>,
    /// When a member was called last, by its account.
    called: HashMap<u32, Duration>,
}

impl Callees {
    fn at(&self, place: usize) -> Option<&CallableMember> {
        self.listed.as_ref()?.get(place)
    }

    /// Whom the button calls now.
    fn callee(&self, now: Duration) -> Option<u32> {
        let CallableMember {
            member_id, state, ..
        } = self.at(self.picked?)?;
        let last = self.called.get(member_id);
        let rested = last.is_none_or(|last| now >= *last + PAUSE);
        (*state == Callable::Yes && rested).then_some(*member_id)
    }
}

#[derive(Component)]
pub(super) struct CallWindow;

#[derive(Component)]
pub(super) struct CallButton;

/// The text of the control with this number, in this row.
#[derive(Component)]
pub(super) struct Cell(usize, i32);

/// The state of who is in this row, which says why a member cannot come while the pointer is on it.
#[derive(Component)]
pub(super) struct Standing(usize);

/// The plate that lies over this row while it is picked.
#[derive(Component)]
pub(super) struct Lit(usize);

/// A refusal empties an open window, too.
pub(super) fn read_list(
    mut answers: MessageReader<PartyCallListResponse>,
    mut callees: ResMut<Callees>,
) {
    for answer in answers.read() {
        callees.picked = None;
        match answer {
            PartyCallListResponse::Members { members } => callees.listed = Some(members.clone()),
            PartyCallListResponse::Refused { .. } => {
                if let Some(listed) = &mut callees.listed {
                    listed.clear();
                }
            }
        }
    }
}

pub(super) fn sync_window(
    callees: Res<Callees>,
    windows: Query<Entity, With<CallWindow>>,
    mut files: FileWindows,
) {
    if callees.listed.is_none() {
        for window in &windows {
            files.commands.entity(window).despawn();
        }
        return;
    }
    if !windows.is_empty() {
        return;
    }
    let Some((window, parts)) = files.open(CallWindow, LAYOUT, CONTENT_SIZE, TITLE, close) else {
        return;
    };
    for part in &parts {
        let (control, _) = files.spawn(part, window);
        if part.id == CALL {
            let call_button = (CallButton, InteractionDisabled);
            files
                .commands
                .entity(control)
                .insert(call_button)
                .observe(call);
        }
        if let Some(place) = ROWS.iter().position(|row| *row == part.id) {
            spawn_row(&mut files, part, control, place);
        }
    }
}

/// What lies on a row, and what a click on it picks.
fn spawn_row(files: &mut FileWindows, row: &LayoutNode, control: Entity, place: usize) {
    let pick = move |_: On<Activate>, mut callees: ResMut<Callees>| {
        if callees.at(place).is_some() {
            callees.picked = Some(place);
        }
    };
    files
        .commands
        .entity(control)
        .insert(button())
        .observe(pick);
    // The row is a plate itself.
    let mut plates = vec![LayoutNode {
        rect: IRect {
            x: 0,
            y: 0,
            ..row.rect
        },
        children: Vec::new(),
        ..row.clone()
    }];
    add_lit_plates(&mut plates, row.id);
    let lit = plates.iter().filter(|plate| plate.id == LIT_PLATE);
    for part in lit.chain(&row.children) {
        let (part_control, text) = files.spawn(part, control);
        if let Some(text) = text {
            files.commands.entity(text).insert(Cell(place, part.id));
        }
        let mut part_control = files.commands.entity(part_control);
        match part.id {
            LIT_PLATE => {
                part_control.insert((Lit(place), Visibility::Hidden));
            }
            STATE => {
                let hovered = (Hovered::default(), Pickable::default());
                part_control.insert((Standing(place), hovered));
            }
            _ => {}
        }
    }
}

fn close(_: On<Activate>, mut callees: ResMut<Callees>) {
    callees.listed = None;
}

/// The window stays, for the next one to be called.
fn call(_: On<Activate>, time: Res<Time>, mut callees: ResMut<Callees>, out: NetOut) {
    let now = time.elapsed();
    if let Some(member_id) = callees.callee(now) {
        callees.called.insert(member_id, now);
        out.send(PartyCallRequest { member_id });
    }
}

pub(super) fn forget(mut callees: ResMut<Callees>) {
    *callees = default();
}

fn state_words(state: Callable) -> (UiText, Color) {
    match state {
        Callable::IsHere => (
            ("UIIT_STT_FORT_SMITH_COMPLETE", "Completed"),
            Color::srgb_u8(0x80, 0xDA, 0x11),
        ),
        Callable::Yes => (
            ("UIIT_CTL_PARTY_SUMMON_POSSILBE", "Possible"),
            Color::srgb_u8(0x02, 0xDA, 0x11),
        ),
        Callable::No => (
            ("UIIT_CTL_PARTY_SUMMON_IMPOSSILBE", "Impossible"),
            Color::srgb_u8(0xD4, 0x00, 0x00),
        ),
    }
}

/// Writes what the rows say.
#[allow(clippy::too_many_arguments)]
pub(super) fn show(
    callees: Res<Callees>,
    party: Res<PartyRoster>,
    tables: Res<Tables>,
    windows: Query<(), Added<CallWindow>>,
    mut cells: Query<(&Cell, &mut Text, &mut TextColor)>,
    states: Query<(Entity, &Standing)>,
    mut plates: Query<(&Lit, &mut Visibility)>,
    mut commands: Commands,
) {
    if !callees.is_changed() && windows.is_empty() {
        return;
    }
    let words = |(key, english): UiText| tables.ui_strings.get_or(key, english).trim().to_owned();
    for (Cell(place, column), mut text, mut color) in &mut cells {
        let Some(member) = callees.at(*place) else {
            text.0.clear();
            continue;
        };
        text.0 = match *column {
            NAME => {
                let known = party.member(member.member_id);
                known
                    .and_then(|known| known.name.clone())
                    .unwrap_or_default()
            }
            STATE => {
                let (state, painted) = state_words(member.state);
                color.0 = painted;
                words(state)
            }
            LEVEL => member.level.to_string(),
            WAIT => format!(
                "{} {}",
                member.minutes,
                words(("UIIT_STT_MINUTE", "Minutes"))
            ),
            _ => continue,
        };
    }
    for (state, Standing(place)) in &states {
        let member = callees.at(*place);
        if member.is_some_and(|member| member.state == Callable::No) {
            let why = words((
                "UIIT_STT_PARTY_SUMMON_IMPOSSILBE",
                "The target character cannot be summoned.",
            ));
            let why = TooltipSource(Tooltip::plain(why));
            commands.entity(state).insert(why);
        } else {
            commands.entity(state).remove::<TooltipSource>();
        }
    }
    for (Lit(place), mut visibility) in &mut plates {
        visibility.set_if_neq(shown_if(callees.picked == Some(*place)));
    }
}

/// The button is lit while the picked member can be called.
pub(super) fn enable_call(
    callees: Res<Callees>,
    time: Res<Time>,
    call_buttons: Query<(Entity, Has<InteractionDisabled>), With<CallButton>>,
    mut commands: Commands,
) {
    let enabled = callees.callee(time.elapsed()).is_some();
    for (call_button, disabled) in &call_buttons {
        if disabled == enabled {
            enable(&mut commands, call_button, enabled);
        }
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::party::PartyMemberCore;

    use super::*;
    use crate::assets::twodt::testing::{record, window as twodt_file};
    use crate::assets::twodt::{Jmxv2dtType, TwoDtAsset};
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::hud::message_box::testing::box_app;

    /// The number of the window in the file.
    const WINDOW: u32 = 214;

    /// The window with the controls of the file that matter here, for the leader of a party with
    /// Bela, whose account is 22, and Cyd, whose account is 23.
    fn at_the_npc() -> App {
        use Jmxv2dtType::*;

        let mut app = box_app();
        let named = |member_id: u32, name: &str| PartyMemberCore {
            member_id: Some(member_id),
            name: Some(name.to_owned()),
            ..default()
        };
        let party = PartyRoster {
            members: vec![named(22, "Bela"), named(23, "Cyd")],
            ..default()
        };
        app.init_asset::<TwoDtAsset>()
            .insert_resource(party)
            .init_resource::<Callees>()
            .init_resource::<Time>()
            .add_message::<PartyCallListResponse>()
            .add_systems(Update, (read_list, sync_window, show, enable_call).chain());
        let (connection, _peer) = SilkroadConnection::loopback();
        app.world_mut().spawn((connection, AgentConnection));
        let member = |member_id, state, level, minutes| CallableMember {
            member_id,
            state,
            level,
            minutes,
        };
        listed(
            &mut app,
            PartyCallListResponse::Members {
                members: vec![
                    member(22, Callable::Yes, 80, 0),
                    member(23, Callable::No, 70, 45),
                ],
            },
        );

        let part = |kind, id: i32, parent: u32, outer: u32| {
            let mut bytes = record(kind, id as u32, parent, [0, 0, 100, 20], "");
            bytes[844..848].copy_from_slice(&outer.to_le_bytes());
            bytes
        };
        let mut file = vec![
            record(CNIFMainFrame, WINDOW, 0, [0, 0, 496, 320], ""),
            part(CNIFButton, CALL, WINDOW, 0),
        ];
        for row in ROWS {
            file.push(part(CNIFBarWnd, row, WINDOW, 0));
            for column in [NAME, STATE, LEVEL, WAIT] {
                file.push(part(CNIFStatic, column, row as u32, WINDOW));
            }
        }
        let server = app.world().resource::<AssetServer>();
        let handle = server.get_handle::<TwoDtAsset>(LAYOUT);
        let handle = handle.expect("the window asks for its file");
        let mut files = app.world_mut().resource_mut::<Assets<TwoDtAsset>>();
        let file = twodt_file(&file);
        files.insert(&handle, file).expect("the handle is alive");
        app.update();
        app
    }

    fn listed(app: &mut App, answer: PartyCallListResponse) {
        app.world_mut().write_message(answer);
        app.update();
    }

    fn words(app: &mut App, place: usize) -> Vec<String> {
        let mut cells = app.world_mut().query::<(&Cell, &Text)>();
        let cells = cells.iter(app.world());
        let mut row: Vec<_> = cells.filter(|(cell, _)| cell.0 == place).collect();
        row.sort_by_key(|(cell, _)| cell.1);
        row.into_iter().map(|(_, text)| text.0.clone()).collect()
    }

    fn pick(app: &mut App, place: usize) {
        let mut plates = app.world_mut().query::<(&Lit, &ChildOf)>();
        let mut plates = plates.iter(app.world());
        let (_, row) = plates.find(|(lit, _)| lit.0 == place).expect("the row");
        let entity = row.parent();
        app.world_mut().trigger(Activate { entity });
        app.update();
    }

    /// The button of the window, while it can be clicked.
    fn lit_button(app: &mut App) -> Option<Entity> {
        let mut buttons = app
            .world_mut()
            .query::<(Entity, &CallButton, Has<InteractionDisabled>)>();
        let (entity, _, disabled) = buttons.single(app.world()).expect("the button");
        (!disabled).then_some(entity)
    }

    #[test]
    fn the_leader_sees_who_can_come() {
        let mut app = at_the_npc();
        assert_eq!(words(&mut app, 0), ["Bela", "Possible", "80", "0 Minutes"]);
        assert_eq!(
            words(&mut app, 1),
            ["Cyd", "Impossible", "70", "45 Minutes"]
        );
        assert_eq!(words(&mut app, 2), [""; 4]);
        let mut reasons = app.world_mut().query::<(&Standing, &TooltipSource)>();
        let reasons: Vec<usize> = reasons
            .iter(app.world())
            .map(|(state, _)| state.0)
            .collect();
        assert_eq!(reasons, [1], "only who cannot come has a reason");

        listed(&mut app, PartyCallListResponse::Refused { code: 0x1C33 });
        assert_eq!(words(&mut app, 0), [""; 4]);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. The account.
    #[test]
    fn who_can_come_is_called_once_in_twenty_seconds() {
        let mut app = at_the_npc();
        assert_eq!(lit_button(&mut app), None, "nobody is picked");
        pick(&mut app, 1);
        assert_eq!(lit_button(&mut app), None, "Cyd cannot come");
        pick(&mut app, 0);
        let entity = lit_button(&mut app).expect("Bela can come");
        for _ in 0..2 {
            app.world_mut().trigger(Activate { entity });
        }
        app.update();
        let mut connections = app.world_mut().query::<&SilkroadConnection>();
        let sent = connections.single(app.world()).unwrap().queued();
        assert_eq!(sent, [(0x751A, vec![22, 0, 0, 0])]);
        assert_eq!(lit_button(&mut app), None, "Bela has just been called");
        app.world_mut().resource_mut::<Time>().advance_by(PAUSE);
        app.update();
        assert_eq!(lit_button(&mut app), Some(entity));
    }
}
