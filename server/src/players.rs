//! The characters in the world. One is asked for by its unique id, and by its id in the store,
//! which others know it by while it comes and goes: its guild, its friends, who writes it a
//! letter. Whoever looks around asks for those in the game by their square. All three are kept,
//! so that none of these questions looks through every character.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};

use crate::boosts::Boosts;
use crate::sight::{self, Square};
use crate::store::{Character, Position};
use crate::walk::Walk;
use crate::world::{Player, SessionId};

#[derive(Default)]
pub(crate) struct Players {
    by_uid: BTreeMap<u32, Entry>,
    /// The unique ids by the characters' ids in the store.
    uids: BTreeMap<u32, u32>,
    /// Those in the game, after the squares that others see them in.
    by_square: BTreeSet<(Square, u32, SessionId)>,
}

struct Entry {
    player: Player,
    /// The square that others see it in, while it is in the game.
    seen_in: Option<Square>,
    /// [`Players::kept_boosts`], until the next [`Players::get_mut`].
    boosts: OnceCell<Boosts>,
}

impl Players {
    /// The character is not in the game before [`Players::set_in_game`].
    pub fn insert(&mut self, uid: u32, player: Player) {
        self.uids.insert(player.character.id, uid);
        let entry = Entry {
            player,
            seen_in: None,
            boosts: OnceCell::new(),
        };
        self.by_uid.insert(uid, entry);
    }

    pub fn remove(&mut self, uid: &u32) -> Option<Player> {
        self.set_in_game(*uid, false);
        let player = self.by_uid.remove(uid)?.player;
        self.uids.remove(&player.character.id);
        Some(player)
    }

    pub fn set_in_game(&mut self, uid: u32, in_game: bool) {
        let Some(Entry {
            player, seen_in, ..
        }) = self.by_uid.get_mut(&uid)
        else {
            return;
        };
        let to = in_game.then(|| sight::square(player.character.position));
        if let Some(from) = std::mem::replace(seen_in, to) {
            self.by_square.remove(&(from, uid, player.session));
        }
        if let Some(to) = to {
            self.by_square.insert((to, uid, player.session));
        }
    }

    /// The character is somewhere else. If it is in the game, it is seen there from now on.
    pub fn moved(&mut self, uid: u32) {
        if self.seen_in(uid).is_some() {
            self.set_in_game(uid, true);
        }
    }

    /// The square that others see the character in, if it is in the game.
    pub fn seen_in(&self, uid: u32) -> Option<Square> {
        self.by_uid.get(&uid)?.seen_in
    }

    /// Those in the game that are in `square`.
    pub fn in_square(&self, square: Square) -> impl Iterator<Item = (u32, SessionId)> + '_ {
        let [first, last] = [u32::MIN, u32::MAX].map(|id| (square, id, SessionId(id)));
        let here = self.by_square.range(first..=last);
        here.map(|(_, uid, session)| (*uid, *session))
    }

    /// Those in the game, each after its square and in the order of these.
    pub fn by_square(&self) -> impl Iterator<Item = (Square, u32)> + '_ {
        let all = self.by_square.iter();
        all.map(|(square, uid, _)| (*square, *uid))
    }

    /// Those in the game, by unique id.
    pub fn in_game(&self) -> impl Iterator<Item = (u32, &Player)> {
        let all = self.by_uid.iter();
        let seen = all.filter(|(_, entry)| entry.seen_in.is_some());
        seen.map(|(uid, entry)| (*uid, &entry.player))
    }

    pub fn iter(&self) -> impl Iterator<Item = (&u32, &Player)> {
        self.by_uid.iter().map(|(uid, entry)| (uid, &entry.player))
    }

    /// The walk of each and where it is.
    pub fn walks_mut(&mut self) -> impl Iterator<Item = (&u32, &mut Option<Walk>, &mut Position)> {
        let all = self.by_uid.iter_mut();
        all.map(|(uid, Entry { player, .. })| {
            (uid, &mut player.walk, &mut player.character.position)
        })
    }

    pub fn get(&self, uid: &u32) -> Option<&Player> {
        Some(&self.by_uid.get(uid)?.player)
    }

    /// Whatever of the character may change now, so what was kept of it is forgotten.
    pub fn get_mut(&mut self, uid: &u32) -> Option<&mut Player> {
        let entry = self.by_uid.get_mut(uid)?;
        entry.boosts.take();
        Some(&mut entry.player)
    }

    /// The HP and MP of the character, which nothing that is kept of it depends on.
    pub fn vitals_mut(&mut self, uid: &u32) -> Option<(&mut u32, &mut u32)> {
        let c = &mut self.by_uid.get_mut(uid)?.player.character;
        Some((&mut c.hp, &mut c.mp))
    }

    /// What `count` makes of the character. It is counted once and kept until the character
    /// changes, so it may look at nothing else, and not at its place, HP and MP either.
    pub fn kept_boosts(&self, uid: u32, count: impl Fn(&Character) -> Boosts) -> Option<Boosts> {
        let Entry { player, boosts, .. } = self.by_uid.get(&uid)?;
        let kept = *boosts.get_or_init(|| count(&player.character));
        debug_assert_eq!(kept, count(&player.character), "character {uid} changed");
        Some(kept)
    }

    /// The character with the id `character` in the store, with its unique id.
    pub fn of(&self, character: u32) -> Option<(u32, &Player)> {
        let uid = *self.uids.get(&character)?;
        Some((uid, self.get(&uid)?))
    }
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;

    use crate::features::testing::{arrive, character, depart, empty_shard, enter, loading, steps};
    use crate::refdata::RefData;
    use crate::sight;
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

    /// Whoever looks around finds a character in the game in the square where it is.
    #[test]
    fn a_character_is_found_in_its_square() {
        let cast = vec![character("Hero", 969.0, 1419.0)];
        let mut world = empty_shard(RefData::default(), |_| {}, cast);
        let places = [969.0, 1800.0].map(|x| character("", x, 1419.0).position);
        let found = |world: &World| {
            let squares = places.map(sight::square);
            squares.map(|square| world.players_in(square).collect::<Vec<_>>())
        };
        let session = loading(&mut world, "Hero");
        assert_eq!(found(&world), [vec![], vec![]], "it logs in");
        world.receive(session, 0x3012, Bytes::new());
        let uid = world.uid(session).unwrap();
        assert_eq!(
            found(&world),
            [vec![(uid, session)], vec![]],
            "it is in the game"
        );
        sight::put(&mut world, uid, places[1]);
        assert_eq!(found(&world), [vec![], vec![(uid, session)]], "it moved");
        depart(&mut world, uid);
        assert_eq!(found(&world), [vec![], vec![]], "it teleports");
    }
}
