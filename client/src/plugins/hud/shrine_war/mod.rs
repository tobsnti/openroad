//! The war of the job guilds for the shrines of Egypt, as the player meets it: a window that shows
//! how both sides stand at the two shrines, the sign that asks for it, what the gates of the
//! temples tell of the players there, and the line that tells a character what a quest of the war
//! earned it `[F OpenVSRO, e404152d5]`.
//!
//! Idea: whatever the server says is written to one resource, [`ShrineWar`], and the window
//! ([`window`]) and the sign ([`sign`]) only show that. So the numbers of an answer, of a poll and
//! of a notice come to the same place, and neither reads a packet itself.
//!
//! The server answers with how both sides stand when the player asks, at an NPC of the guilds or at
//! the sign, and that opens the window. While it is open it asks for the points every ten seconds.
//! What the gates tell is no part of that. It is kept in [`GateUsers`], which the window of the NPC
//! reads.

mod gate;
mod sign;
mod window;

#[cfg(test)]
mod tests;

use std::time::Duration;

use bevy::prelude::*;
use packets::agent::ingame::{CharacterPointsUpdate, NoticeUpdate, ShrineTimes};
use packets::agent::shrine::{
    shrine_error, ShrinePoints, ShrinePointsRequest, ShrinePointsResponse, ShrineSignUpdate,
    ShrineStand, ShrineWarResponse,
};

use crate::net::out::NetOut;
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::system_message::lines;
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

pub(in crate::plugins::hud) use gate::{told_ahead, GateUsers};

/// How often the open window asks for the points.
const POINTS_EVERY: Duration = Duration::from_secs(10);

/// The title of the window, and the line of the menu of a master that asks for it
/// [F OpenVSRO, e404152d5].
pub(in crate::plugins::hud) const TITLE: (&str, &str) =
    ("UIIT_PAG_EGYPT_SHRINE_REPUTATION", "Temple area Point");

/// The code names of the masters of the guilds that have that line in their menu, for the traders,
/// the hunters and the thieves [F OpenVSRO, e404152d5].
const MASTERS: [&str; 3] = [
    "NPC_SD_M_AREA_MERCHANT",
    "NPC_SD_M_AREA_HUNTER",
    "NPC_SD_T_AREA_THIEF",
];

/// The text of message 7206 of the original's category 13: only members of the side may ask.
const OTHER_SIDE_TEXT: u16 = 0x1C26;

/// How both sides stand at the two shrines of the window, the shrine of Anubis first. A shrine that
/// the server has not told of has no entry, and its plate keeps what it said.
#[derive(Resource, Default)]
pub struct ShrineWar {
    shrines: [Option<ShrineStand>; 2],
    open: bool,
    /// Whether the server shows the sign.
    sign: bool,
}

/// Whether the NPC of this code name has the line in its menu. It hangs on the code name, and on
/// nothing that the server offers.
pub(in crate::plugins::hud) fn is_asked_at(code_name: Option<&str>) -> bool {
    code_name.is_some_and(|code_name| MASTERS.contains(&code_name))
}

pub struct ShrineWarPlugin;

impl Plugin for ShrineWarPlugin {
    fn build(&self, app: &mut App) {
        let told = (
            on_stand,
            on_points,
            on_notice,
            on_sign,
            ask_for_points,
            sign::sync_sign,
            window::sync_window,
            window::show,
        );
        app.init_resource::<ShrineWar>()
            .init_resource::<GateUsers>()
            .add_systems(Update, told.chain().run_if(super::hud_scenes))
            .add_systems(
                Update,
                (gate::on_gate_answer, on_war_points).run_if(super::hud_scenes),
            )
            .add_systems(OnExit(SceneState::GameWorld), forget);
    }
}

/// 0xB4DF: how both sides stand, which opens the window; or why the player may not ask.
fn on_stand(
    mut answers: MessageReader<ShrineWarResponse>,
    mut war: ResMut<ShrineWar>,
    mut refusals: MessageWriter<Refusal>,
) {
    for answer in answers.read() {
        match answer {
            ShrineWarResponse::Stand { anubis, haroeris } => {
                war.shrines = [Some(*anubis), Some(*haroeris)];
                war.open = true;
            }
            ShrineWarResponse::Refused {
                code: shrine_error::OTHER_SIDE,
            } => {
                refusals.write(Refusal::Interaction(OTHER_SIDE_TEXT));
            }
            ShrineWarResponse::Refused { .. } => {}
        }
    }
}

/// 0xB4E0: the points as they are now. A shrine without an entry takes none.
fn on_points(mut answers: MessageReader<ShrinePointsResponse>, mut war: ResMut<ShrineWar>) {
    for answer in answers.read() {
        let points = [answer.anubis, answer.haroeris];
        for (stand, points) in war.shrines.iter_mut().zip(points) {
            if let Some(stand) = stand {
                stand.points = points;
            }
        }
    }
}

/// 0x300C: whom a shrine is open for, and since when it counts for that side and when it opens.
/// Only the first two shrines are in the window. One that the window has not been told of yet
/// starts from zeros.
fn on_notice(mut notices: MessageReader<NoticeUpdate>, mut war: ResMut<ShrineWar>) {
    for notice in notices.read() {
        let (shrine, side, times) = match notice {
            NoticeUpdate::ShrineOpens {
                shrine,
                side,
                times,
            } => (shrine, side, *times),
            NoticeUpdate::ShrineSide { shrine, side } => (shrine, side, None),
            _ => continue,
        };
        let Some(entry) = war.shrines.get_mut(usize::from(*shrine)) else {
            continue;
        };
        let stand = entry.get_or_insert_with(blank);
        stand.side = *side;
        if let Some(times) = times {
            stand.times = times;
        }
    }
}

fn blank() -> ShrineStand {
    let times = ShrineTimes {
        since: [0; 4],
        opens: [0; 4],
    };
    let points = ShrinePoints::default();
    ShrineStand {
        side: 0,
        times,
        points,
    }
}

/// 0x34E1: whether the sign shows. When it goes, what the window knew goes with it. The next answer
/// fills it again.
fn on_sign(mut signs: MessageReader<ShrineSignUpdate>, mut war: ResMut<ShrineWar>) {
    for sign in signs.read() {
        war.sign = sign.shown;
        if !sign.shown {
            war.shrines = [None; 2];
        }
    }
}

/// 0x304E, kind 16: what a quest of the war earned the character, told as a line without a class
/// [F OpenVSRO, e404152d5].
fn on_war_points(
    mut updates: MessageReader<CharacterPointsUpdate>,
    tables: Res<Tables>,
    mut log: ResMut<SystemMessageLog>,
) {
    for update in updates.read() {
        if let CharacterPointsUpdate::Kind16 { value } = update {
            log.tell(lines::war_points_gained(*value, &tables.ui_strings));
        }
    }
}

/// An open window asks for the points every ten seconds, counted from when it opened.
fn ask_for_points(
    war: Res<ShrineWar>,
    time: Res<Time<Real>>,
    mut waited: Local<Duration>,
    out: NetOut,
) {
    if !war.open {
        *waited = Duration::ZERO;
        return;
    }
    *waited += time.delta();
    if *waited >= POINTS_EVERY {
        *waited = Duration::ZERO;
        out.send(ShrinePointsRequest);
    }
}

fn forget(mut war: ResMut<ShrineWar>, mut gates: ResMut<GateUsers>) {
    *war = ShrineWar::default();
    *gates = GateUsers::default();
}
