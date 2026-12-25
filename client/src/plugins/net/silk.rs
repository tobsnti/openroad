//! Silk balance (`0x3153 SilkUpdate`).
//!
//! The server pushes the account's three silk counters at the login and as they
//! change. They are kept here for the item mall's "My information" pane, which
//! shows them in three statics (`resinfo/ifitemmallmyinfo.txt:158` silk, `:139`
//! gift, `:120` point). Nothing else tells of them, as in the original
//! [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use packets::agent::ingame::SilkUpdate;

/// The account's silk counters as last pushed, `None` before the first
/// `0x3153`. `None` rather than zeroes because zero is a real balance (40 of
/// the 239 captured frames carry it), and the pane has to tell "nothing pushed
/// yet" from "nothing left".
#[derive(Resource, Default, Debug, PartialEq)]
pub struct SilkBalance(pub Option<SilkCounters>);

/// The triple as the wire carries it (`packets::agent::ingame::SilkUpdate`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SilkCounters {
    pub own: u32,
    pub gift: u32,
    pub point: u32,
}

/// `0x3153`: keep the counters. Most pushes repeat the one before, and only a
/// new balance is a change.
pub fn on_silk_update(mut reader: MessageReader<SilkUpdate>, mut balance: ResMut<SilkBalance>) {
    for msg in reader.read() {
        balance.set_if_neq(SilkBalance(Some(SilkCounters {
            own: msg.own,
            gift: msg.gift,
            point: msg.point,
        })));
    }
}

/// Owns [`SilkBalance`]; part of the networking core so the balance exists
/// wherever `0x3153` can arrive — it lands with the login push, before a HUD.
pub struct SilkPlugin;

impl Plugin for SilkPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SilkBalance>()
            .add_systems(Update, on_silk_update);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `packet_dump/0x3153.log` body `f4cb9a3b50c3000000000000`, 16 of the 239
    /// captured frames.
    const CAPTURED: SilkUpdate = SilkUpdate {
        own: 1_000_000_500,
        gift: 50_000,
        point: 0,
    };

    #[test]
    fn the_pushed_balance_is_kept() {
        let mut app = App::new();
        app.add_message::<SilkUpdate>().add_plugins(SilkPlugin);
        app.world_mut().write_message(CAPTURED);
        app.update();
        assert_eq!(
            app.world().resource::<SilkBalance>().0,
            Some(SilkCounters {
                own: 1_000_000_500,
                gift: 50_000,
                point: 0,
            })
        );
    }
}
