//! The characters in the world. One is asked for by its unique id, and by its id in the store,
//! which others know it by while it comes and goes: its guild, its friends, who writes it a
//! letter. Both are kept, so that neither question looks through every character. Who is not
//! in the game is kept too: every step goes through those who are.

use std::collections::btree_map::{BTreeMap, IterMut};
use std::collections::BTreeSet;
use std::ops::Deref;

use crate::world::Player;

#[derive(Default)]
pub(crate) struct Players {
    by_uid: BTreeMap<u32, Player>,
    /// The unique ids by the characters' ids in the store.
    uids: BTreeMap<u32, u32>,
    /// Those who are not in the game: their client loads a place, or their session is over.
    away: BTreeSet<u32>,
}

impl Players {
    /// The character is not in the game before [`Players::set_in_game`].
    pub fn insert(&mut self, uid: u32, player: Player) {
        self.uids.insert(player.character.id, uid);
        self.away.insert(uid);
        self.by_uid.insert(uid, player);
    }

    pub fn remove(&mut self, uid: &u32) -> Option<Player> {
        let player = self.by_uid.remove(uid)?;
        self.uids.remove(&player.character.id);
        self.away.remove(uid);
        Some(player)
    }

    pub fn set_in_game(&mut self, uid: u32, in_game: bool) {
        match in_game {
            true => self.away.remove(&uid),
            false => self.away.insert(uid),
        };
    }

    /// Those in the game, by unique id.
    pub fn in_game(&self) -> impl Iterator<Item = (u32, &Player)> {
        let all = self.by_uid.iter().map(|(uid, player)| (*uid, player));
        all.filter(move |(uid, _)| !self.away.contains(uid))
    }

    pub fn get_mut(&mut self, uid: &u32) -> Option<&mut Player> {
        self.by_uid.get_mut(uid)
    }

    pub fn iter_mut(&mut self) -> IterMut<'_, u32, Player> {
        self.by_uid.iter_mut()
    }

    /// The character with the id `character` in the store, with its unique id.
    pub fn of(&self, character: u32) -> Option<(u32, &Player)> {
        let uid = *self.uids.get(&character)?;
        Some((uid, self.by_uid.get(&uid)?))
    }
}

/// They are read like any map. Who comes and goes does so by [`Players::insert`] and
/// [`Players::remove`] alone, so that both ways lead to the same characters.
impl Deref for Players {
    type Target = BTreeMap<u32, Player>;

    fn deref(&self) -> &Self::Target {
        &self.by_uid
    }
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;

    use crate::features::testing::{arrive, character, depart, empty_shard, enter, loading, steps};
    use crate::refdata::RefData;
    use crate::tick::STEPS_PER_SECOND;
    use crate::world::World;

    /// By its id in the store, by its name and among all Hero is found while it is in the game,
    /// also in the five seconds that it stands there after its client is gone. It is not while
    /// its client loads a place, and has another unique id after that.
    #[test]
    fn a_character_is_found_as_long_as_it_is_in_the_game() {
        const HERO: u32 = 2;
        let cast = ["Kiro", "Hero"].map(|name| character(name, 969.0, 1419.0));
        let mut world = empty_shard(RefData::default(), |_| {}, cast.to_vec());
        let found = |world: &World| {
            let among_all = world.players().find(|(_, p)| p.character.id == HERO);
            let ways = [world.player_of(HERO), world.player_named("hERO"), among_all];
            ways.map(|found| found.map(|(uid, _)| uid))
        };
        enter(&mut world, "Kiro");
        let session = loading(&mut world, "Hero");
        assert_eq!(found(&world), [None; 3], "it logs in");
        world.receive(session, 0x3012, Bytes::new());
        let uid = world.uid(session).unwrap();
        assert_eq!(found(&world), [Some(uid); 3], "it is in the game");
        depart(&mut world, uid);
        assert_eq!(found(&world), [None; 3], "it teleports");
        let uid = arrive(&mut world, session);
        assert_eq!(found(&world), [Some(uid); 3], "it is there");
        world.hang_up(session);
        assert_eq!(found(&world), [Some(uid); 3], "its client is gone");
        steps(&mut world, 5 * STEPS_PER_SECOND);
        assert_eq!(found(&world), [None; 3], "it is gone too");
        let (_, uid) = enter(&mut world, "Hero");
        assert_eq!(found(&world), [Some(uid); 3], "it is back");
        assert!(world.player_named("Nobody").is_none());
    }
}
