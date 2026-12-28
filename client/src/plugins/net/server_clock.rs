//! What time it is at the server.
//!
//! Idea: the server says so with the character (0x3013) and every ten minutes (0x34BE), and the
//! clock runs on in between [F OpenVSRO, e404152d5]. It is that of the place where the server is: a
//! captured one was seven hours behind UTC [V capture, peer vSRO]. The dates in its tables are meant
//! by the same clock, so what is on sale for a while goes by this one and not by the computer's.

use std::time::Duration;

use bevy::prelude::*;
use packets::agent::ingame::ServerTime;

use super::character_info::CharacterInfo;
use crate::plugins::player::Player;

pub struct ServerClockPlugin;

impl Plugin for ServerClockPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ServerClock>()
            .add_systems(Update, run_clock);
    }
}

/// The time since 1970.
#[derive(Resource, Default)]
pub struct ServerClock(Duration);

impl ServerClock {
    /// In seconds since 1970.
    pub fn now(&self) -> u64 {
        self.0.as_secs()
    }
}

fn run_clock(
    time: Res<Time<Real>>,
    entries: Query<&CharacterInfo, (With<Player>, Added<CharacterInfo>)>,
    mut told: MessageReader<ServerTime>,
    mut clock: ResMut<ServerClock>,
) {
    clock.0 += time.delta();
    let entry = entries.iter().filter_map(|info| info.stats);
    let entry = entry.map(|stats| stats.server_time);
    if let Some(now) = entry.chain(told.read().copied()).last() {
        clock.0 = Duration::from_secs(now.unix_seconds());
    }
}

#[cfg(test)]
mod tests {
    use bevy::time::TimeUpdateStrategy;

    use super::*;

    #[test]
    fn the_clock_runs_on_from_what_the_server_said() {
        // 2026-08-10 11:29:22 [V capture, peer vSRO]
        const WIRE: [u8; 4] = [0x1A, 0xAA, 0xD5, 0x59];
        const SAID: u64 = 1_786_361_362;
        const PASSES: u64 = 90;
        let pass = TimeUpdateStrategy::ManualDuration(Duration::from_secs(PASSES));
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, ServerClockPlugin))
            .insert_resource(pass)
            .add_message::<ServerTime>();
        let packed = u32::from_le_bytes(WIRE);
        app.world_mut().write_message(ServerTime { packed });
        let now = [(); 3].map(|()| {
            app.update();
            app.world().resource::<ServerClock>().now()
        });
        assert_eq!(now, [SAID, SAID + PASSES, SAID + 2 * PASSES]);
    }
}
