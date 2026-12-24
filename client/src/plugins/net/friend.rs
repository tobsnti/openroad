//! The friends as the server lists them at every entry into the world (0x3305),
//! kept for the community window's friend page, as [`super::party`] keeps
//! 0x3065.
//!
//! What changes in between (0x3B07) is decoded, and nothing here reads it yet
//! (`unread.rs`): a friend won or lost shows after the next 0x3305.

use bevy::prelude::*;

use packets::agent::friend::{FriendEntry, FriendListInfo};

/// The friend roster as the server last pushed it (0x3305). Empty until the
/// push arrives, and of a character without friends after it too.
#[derive(Resource, Default, Debug)]
pub struct FriendRoster {
    pub friends: Vec<FriendEntry>,
}

impl FriendRoster {
    /// 0x3305 is a full list, not a delta: it replaces whatever we had.
    pub fn apply_list(&mut self, list: &FriendListInfo) {
        self.friends = list.friends.clone();
    }

    /// How many entries the roster holds; the page's count readout shows this.
    pub fn len(&self) -> usize {
        self.friends.len()
    }

    pub fn is_empty(&self) -> bool {
        self.friends.is_empty()
    }
}

pub fn on_friend_list_info(
    mut reader: MessageReader<FriendListInfo>,
    mut roster: ResMut<FriendRoster>,
) {
    for list in reader.read() {
        // A list with someone in it is what no capture has yet.
        info!(
            "friend: 0x3305 roster push, {} entr{}",
            list.friends.len(),
            if list.friends.len() == 1 { "y" } else { "ies" }
        );
        roster.apply_list(list);
    }
}

/// Owns [`FriendRoster`]; part of the networking core so the roster exists
/// wherever 0x3305 can arrive — including the headless netcheck harness, which
/// has no HUD at all.
pub struct FriendPlugin;

impl Plugin for FriendPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FriendRoster>()
            .add_systems(Update, on_friend_list_info);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;

    /// The one shape this tree actually owns: an empty roster, the single byte
    /// `00`. It must decode and it must leave the resource empty — including
    /// when a previous push had left something in it.
    #[test]
    fn the_captured_empty_roster_leaves_the_list_empty() {
        let body = Bytes::from_static(&[0x00]);
        let list: FriendListInfo = body.try_into().unwrap();
        let mut roster = FriendRoster {
            friends: vec![entry(1, "Stale")],
        };
        roster.apply_list(&list);
        assert!(roster.is_empty());
    }

    /// A push replaces, it does not merge — 0x3305 is the full list. This is
    /// the opposite of the party roster next door, which *must* merge because
    /// its records are partial; getting the two the wrong way round would
    /// blank a friend list on every push or keep a deleted friend forever.
    #[test]
    fn a_second_push_replaces_the_roster() {
        let mut roster = FriendRoster::default();
        roster.apply_list(&FriendListInfo {
            friends: vec![entry(1, "Alpha"), entry(2, "Beta")],
        });
        assert_eq!(roster.len(), 2);
        roster.apply_list(&FriendListInfo {
            friends: vec![entry(3, "Gamma")],
        });
        assert_eq!(names(&roster), vec!["Gamma".to_string()]);
    }

    /// Wire order is list order: the page renders row `n` from entry `n`, so a
    /// silent reorder here would be a silent reorder on screen.
    #[test]
    fn entries_keep_their_wire_order() {
        let mut roster = FriendRoster::default();
        roster.apply_list(&FriendListInfo {
            friends: vec![entry(7, "Cho"), entry(8, "Ann"), entry(9, "Bex")],
        });
        assert_eq!(
            names(&roster),
            vec!["Cho".to_string(), "Ann".to_string(), "Bex".to_string()]
        );
    }

    fn names(roster: &FriendRoster) -> Vec<String> {
        roster.friends.iter().map(|f| f.name.clone()).collect()
    }

    fn entry(char_id: u32, name: &str) -> FriendEntry {
        FriendEntry {
            char_id,
            name: name.to_string(),
            char_model: 1907,
            is_offline: false,
        }
    }
}
