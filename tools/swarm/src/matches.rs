//! What a bot does in a match of two teams, of the Battle Arena or of Capture the Flag.
//!
//! Idea: the server's admin socket says every second who fights in which match and what stands
//! there, for any number of matches ([`Matches::watch`]). From that alone each bot knows what to
//! do next ([`Matches::does`]), so no team needs a leader: to every flag that a team wants goes
//! the one who is nearest to it, who carries a flag takes it to a flagpole of the team, and the
//! others go where the teams meet and strike whom they find. The server walks a character
//! straight on only, so `ways.toml` has points for each map between which the way is free
//! ([`Map`]).

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use packets::agent::ingame::MovementRequest;
use packets::region::{is_dungeon, region_id, REGION_SIZE};
use serde::Deserialize;
use serde_json::Value;

use crate::fight::place;

/// A place in the game's units, across regions: east, up and north.
pub type At = [f64; 3];

/// How near a foe has to be for a bot to strike it, and how much higher or lower it may be:
/// the maps have walls between what is above and what is below.
pub const NEAR: f64 = 100.0;
pub const LEVEL: f64 = 40.0;
/// How near to a place a bot is there. The server lets it touch a flag from here.
pub const REACHED: f64 = 15.0;
/// How many times in a row a bot sets out from one place before it tries another way.
const TRIES: usize = 2;

/// What a bot does next.
#[derive(Debug, PartialEq)]
pub enum Does {
    /// It strikes one of these, each by its unique id and with how far it is.
    Strikes(Vec<(u32, f64)>),
    /// It clicks on the flagpole, the flag or the key with this unique id.
    Clicks(u32),
    Goes(MovementRequest),
}

/// The matches that are on, as the server told them last, by their numbers.
pub struct Matches {
    maps: Vec<Map>,
    on: Mutex<HashMap<u32, Match>>,
}

#[derive(Default)]
struct Match {
    /// Those that live.
    players: Vec<Player>,
    things: Vec<(u32, Thing, At)>,
    /// Those that live.
    monsters: Vec<(u32, At)>,
}

struct Player {
    uid: u32,
    team: u32,
    carries: bool,
    at: At,
}

/// What stands or lies in a match.
#[derive(Clone, Copy, PartialEq)]
enum Thing {
    /// Whose flagpole it is, and whether a flag is on it.
    Pole(Option<u32>, bool),
    Flag,
    Key,
}

impl Thing {
    /// By the models `NPC_BATTLE_ARENA_FLAGWAR_*` and `NPC_EVENT_FLAGWAR_*`.
    fn of(model: u32) -> Option<Thing> {
        Some(match model {
            26_842 | 23_924 => Thing::Pole(Some(0), false),
            26_843 | 23_925 => Thing::Pole(Some(0), true),
            26_840 | 23_922 => Thing::Pole(Some(1), false),
            26_841 | 23_923 => Thing::Pole(Some(1), true),
            26_844 | 23_926 => Thing::Pole(None, false),
            26_845 | 23_927 => Thing::Pole(None, true),
            26_846 | 23_928 => Thing::Flag,
            23_921 => Thing::Key,
            _ => return None,
        })
    }
}

/// A player, an NPC or a monster in an answer of the admin socket.
#[derive(Deserialize)]
struct Row {
    uid: u32,
    #[serde(rename = "ref", default)]
    model: u32,
    region: u16,
    x: f64,
    y: f64,
    z: f64,
    #[serde(default)]
    hp: u64,
    /// The numbers of the match in which a player fights and of its team there, and whether it
    /// carries a flag.
    #[serde(rename = "match", default)]
    fights: Option<[u32; 3]>,
    /// The number of the match in which an NPC or a monster is.
    #[serde(default)]
    layer: u32,
}

impl Row {
    fn at(&self) -> At {
        let [x, z] = place(self.region, self.x, self.z);
        [x, self.y, z]
    }
}

/// How a bot gets on with its way.
#[derive(Default)]
pub struct Walk {
    /// Where it set out from last, and how many times in a row that was the same place.
    from: Option<At>,
    tries: usize,
    /// Where it goes first, since something was in its way.
    around: Option<At>,
}

impl Matches {
    pub fn new() -> Matches {
        #[derive(Deserialize)]
        struct Ways {
            map: Vec<Map>,
        }
        let ways: Ways = toml::from_str(include_str!("ways.toml")).expect("ways.toml is right");
        Matches {
            maps: ways.map,
            on: Mutex::default(),
        }
    }

    fn on(&self) -> MutexGuard<'_, HashMap<u32, Match>> {
        self.on.lock().expect("the matches")
    }

    /// The map of the match `number`.
    fn map(&self, number: u32) -> Option<&Map> {
        self.maps.iter().find(|map| map.world == number & 0xFFFF)
    }

    /// Asks the admin socket what goes on in the matches.
    pub fn watch(&self, ask: impl Fn(&str) -> Result<Value, String>) -> Result<(), String> {
        let rows = |what: &str| {
            let rows = ask(what)?[what].take();
            serde_json::from_value::<Vec<Row>>(rows).map_err(|e| format!("{what}: {e}"))
        };
        let mut on = HashMap::<u32, Match>::new();
        for row in rows("players")?.iter().filter(|row| row.hp > 0) {
            if let Some([number, team, carries]) = row.fights {
                on.entry(number).or_default().players.push(Player {
                    uid: row.uid,
                    team,
                    carries: carries != 0,
                    at: row.at(),
                });
            }
        }
        if !on.is_empty() {
            for row in rows("npcs")? {
                if let Some((its, thing)) = on.get_mut(&row.layer).zip(Thing::of(row.model)) {
                    its.things.push((row.uid, thing, row.at()));
                }
            }
        }
        let monsters = |number: &u32| self.map(*number).is_some_and(|map| map.monsters);
        if on.keys().any(monsters) {
            for row in rows("mobs")?.iter().filter(|row| row.hp > 0) {
                if let Some(its) = on.get_mut(&row.layer) {
                    its.monsters.push((row.uid, row.at()));
                }
            }
        }
        on.values_mut()
            .for_each(|its| its.things.sort_by_key(|(uid, ..)| *uid));
        *self.on() = on;
        Ok(())
    }

    /// What the player `uid` does next, if it lives and is in a match. While the gate of its team
    /// is `shut` that looks for the key.
    pub fn does(&self, uid: u32, shut: bool, walk: &mut Walk) -> Option<Does> {
        let on = self.on();
        let mut found = on.iter().filter_map(|(number, its)| {
            let own = its.players.iter().find(|player| player.uid == uid)?;
            Some((self.map(*number)?, its, own))
        });
        let (map, its, own) = found.next()?;
        its.does(map, own, shut, walk)
    }
}

impl Match {
    fn does(&self, map: &Map, own: &Player, shut: bool, walk: &mut Walk) -> Option<Does> {
        let far = |from: At, to: At| map.way(from, to).0;
        if own.carries {
            let empty = Thing::Pole(Some(own.team), false);
            let poles = self.things.iter().filter(|(_, thing, _)| *thing == empty);
            let (uid, _, at) = nearest(poles, |(.., at)| far(own.at, *at))?;
            return Some(map.leads(walk, own.at, *at, Does::Clicks(*uid)));
        }
        // To each thing goes the one who is nearest to it and goes to none yet.
        let mates = self.players.iter().filter(|player| player.team == own.team);
        let mut mates: Vec<&Player> = mates.filter(|player| !player.carries).collect();
        for (uid, at) in self.wanted(map, own.team, shut) {
            let Some(goes) = nearest(mates.iter(), |mate| far(mate.at, at)).map(|mate| mate.uid)
            else {
                break;
            };
            if goes == own.uid {
                return Some(map.leads(walk, own.at, at, Does::Clicks(uid)));
            }
            mates.retain(|mate| mate.uid != goes);
        }
        let foes = self.players.iter().filter(|player| player.team != own.team);
        let foes = foes.map(|player| (player.uid, player.at));
        let foes = foes.chain(self.monsters.iter().copied());
        let foes = foes.filter(|(_, at)| (at[1] - own.at[1]).abs() <= LEVEL);
        let foes = foes.map(|(uid, at)| (uid, apart(at, own.at)));
        let foes: Vec<(u32, f64)> = foes.filter(|(_, far)| *far <= NEAR).collect();
        if !foes.is_empty() {
            *walk = Walk::default();
            return Some(Does::Strikes(foes));
        }
        let monsters = self
            .monsters
            .iter()
            .filter(|(_, at)| map.is_of(own.team, *at));
        let monster = nearest(monsters.filter(|_| shut), |(_, at)| far(own.at, *at));
        if let Some((uid, at)) = monster {
            let strikes = Does::Strikes(vec![(*uid, apart(*at, own.at))]);
            return Some(map.leads(walk, own.at, *at, strikes));
        }
        let meets = map.at(Map::MEETS);
        let there = apart(own.at, meets) <= REACHED;
        (!there).then(|| map.leads(walk, own.at, meets, Does::Goes(map.request(meets))))
    }

    /// What the `team` wants to have: the key to its gate, or the flags that are not on its
    /// flagpoles, if one of these is empty.
    fn wanted(&self, map: &Map, team: u32, shut: bool) -> Vec<(u32, At)> {
        let is_empty = |(_, thing, _): &(u32, Thing, At)| *thing == Thing::Pole(Some(team), false);
        let has_place = self.things.iter().any(is_empty);
        let wants = |thing: Thing, at: At| match thing {
            Thing::Key => shut && map.is_of(team, at),
            Thing::Flag => !shut && has_place,
            Thing::Pole(whose, flies) => !shut && has_place && flies && whose != Some(team),
        };
        let things = self
            .things
            .iter()
            .filter(|(_, thing, at)| wants(*thing, *at));
        things.map(|(uid, _, at)| (*uid, *at)).collect()
    }
}

/// One of the `[[map]]` in `ways.toml`, or the ways of a fortress.
#[derive(Clone, Debug, Deserialize)]
pub struct Map {
    /// By its number in the server's `gameworlddata.txt`.
    #[serde(default)]
    world: u32,
    /// Whether monsters are there.
    #[serde(default)]
    monsters: bool,
    /// Each a region and x, y and z in it: first where the two teams come in, then where they
    /// meet, then the others.
    pub points: Vec<(u16, f64, f64, f64)>,
    /// Between which two points the straight way is free.
    pub links: Vec<[usize; 2]>,
}

impl Map {
    const MEETS: usize = 2;

    pub fn at(&self, point: usize) -> At {
        let (region, x, y, z) = self.points[point];
        let [x, z] = place(region, x, z);
        [x, y, z]
    }

    /// Whether `at` is on the side where the `team` comes in.
    fn is_of(&self, team: u32, at: At) -> bool {
        let own = team as usize;
        apart(self.at(own), at) < apart(self.at(1 - own), at)
    }

    /// How far `place` is from the nearest link.
    pub fn off(&self, place: At) -> f64 {
        let links = self.links.iter();
        let off = links.map(|[a, b]| apart(foot(self.at(*a), self.at(*b), place), place));
        off.fold(f64::MAX, f64::min)
    }

    /// The way from `from` to `to`: how long it is, and where it goes first.
    fn way(&self, from: At, to: At) -> (f64, At) {
        let mut places: Vec<At> = (0..self.points.len()).map(|point| self.at(point)).collect();
        let mut links = self.links.clone();
        let link = |places: &[At], links: &[[usize; 2]], at: At| {
            let off = |[a, b]: &[usize; 2]| apart(foot(places[*a], places[*b], at), at);
            nearest(links.iter().copied(), off).expect("a map has links")
        };
        // Where it ends is a point too, linked to the nearest place on a link.
        let [a, b] = link(&places, &links, to);
        let [turn, end] = [places.len(), places.len() + 1];
        places.extend([foot(places[a], places[b], to), to]);
        links.extend([[a, turn], [turn, b], [turn, end]]);
        let mut far = vec![f64::MAX; places.len()];
        far[end] = 0.0;
        for _ in &places {
            for &[a, b] in &links {
                let long = apart(places[a], places[b]);
                (far[a], far[b]) = (far[a].min(far[b] + long), far[b].min(far[a] + long));
            }
        }
        let over = |at: At| {
            let (places, far) = (&places, &far);
            move |point: &usize| apart(at, places[*point]) + far[*point]
        };
        let ends = link(&places, &links, from);
        let first = nearest(ends.into_iter(), over(from)).expect("a link has ends");
        let long = over(from)(&first);
        if first == end || apart(from, places[first]) > REACHED {
            return (long, places[first]);
        }
        let on = links.iter().filter(|link| link.contains(&first)).flatten();
        let others = on.copied().filter(|point| *point != first);
        let next = nearest(others, over(places[first])).expect("a point has links");
        (long, places[next])
    }

    /// What who is at `from` does to get to `to`, where it does `then`. The server walks it the
    /// last, straight part of the way for that.
    pub fn leads(&self, walk: &mut Walk, from: At, to: At, then: Does) -> Does {
        if apart(from, to) <= REACHED {
            *walk = Walk::default();
            return then;
        }
        let (_, next) = self.way(from, to);
        let stood = walk
            .from
            .replace(from)
            .is_some_and(|was| apart(was, from) < 1.0);
        walk.tries = if stood { walk.tries + 1 } else { 0 };
        if walk.tries >= TRIES {
            // Something is in the way: it goes to one after another of the points around it.
            let points = (0..self.points.len()).map(|point| self.at(point));
            let others = points.filter(|at| *at != next && apart(*at, from) > REACHED);
            let mut others: Vec<At> = others.collect();
            others.sort_by(|a, b| apart(*a, from).total_cmp(&apart(*b, from)));
            walk.around = Some(others[(walk.tries - TRIES) % others.len()]);
        }
        walk.around = walk.around.filter(|at| apart(*at, from) > REACHED);
        let next = walk.around.unwrap_or(next);
        if next == to {
            then
        } else {
            Does::Goes(self.request(next))
        }
    }

    pub fn request(&self, [x, y, z]: At) -> MovementRequest {
        let size = f64::from(REGION_SIZE);
        let (inside, ..) = self.points[0];
        let region = if is_dungeon(inside) {
            inside
        } else {
            region_id((x / size) as u8, (z / size) as u8)
        };
        let [east, north] = place(region, 0.0, 0.0);
        MovementRequest::ToLocation {
            region,
            x: (x - east).round() as i32,
            y: y.round() as i32,
            z: (z - north).round() as i32,
        }
    }
}

/// How far it is from `a` to `b` on the ground.
pub fn apart(a: At, b: At) -> f64 {
    (a[0] - b[0]).hypot(a[2] - b[2])
}

/// The place on the straight way from `a` to `b` that is nearest to `at`.
pub fn foot(a: At, b: At, at: At) -> At {
    let way = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let long = way[0].powi(2) + way[2].powi(2);
    let part = ((at[0] - a[0]) * way[0] + (at[2] - a[2]) * way[2]) / long.max(1.0);
    let part = part.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| a[i] + part * way[i])
}

/// The one of `all` that is least `far`.
pub fn nearest<T>(all: impl Iterator<Item = T>, far: impl Fn(&T) -> f64) -> Option<T> {
    all.min_by(|a, b| far(a).total_cmp(&far(b)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(world: u32) -> Map {
        let mut maps = Matches::new().maps.into_iter();
        maps.find(|map| map.world == world).unwrap()
    }

    fn player(uid: u32, team: u32, at: At) -> Player {
        let carries = false;
        Player {
            uid,
            team,
            carries,
            at,
        }
    }

    /// What the player `uid` does at first.
    fn does(map: &Map, its: &Match, uid: u32, shut: bool) -> Option<Does> {
        let own = its.players.iter().find(|player| player.uid == uid);
        its.does(map, own.unwrap(), shut, &mut Walk::default())
    }

    fn goes(does: Option<Does>) -> bool {
        matches!(does, Some(Does::Goes(_)))
    }

    #[test]
    fn who_is_led_gets_from_every_point_of_a_map_to_every_other_from_link_to_link() {
        for map in Matches::new().maps {
            let points = || 0..map.points.len();
            for (from, to) in points().flat_map(|from| points().map(move |to| (from, to))) {
                let (mut at, mut walk, mut steps) = (from, Walk::default(), points());
                while let Does::Goes(step) =
                    map.leads(&mut walk, map.at(at), map.at(to), Does::Clicks(1))
                {
                    let next = points().find(|point| map.request(map.at(*point)) == step);
                    let next = next.expect("it goes to a point");
                    let is_there =
                        map.links.contains(&[at, next]) || map.links.contains(&[next, at]);
                    let way = format!("{} from {from} to {to}: {at} to {next}", map.world);
                    assert!(is_there && steps.next().is_some(), "{way}");
                    at = next;
                }
            }
        }
    }

    #[test]
    fn who_does_not_get_on_goes_around() {
        let map = map(45);
        let [gate, meets] = [0, Map::MEETS].map(|point| map.at(point));
        let mut walk = Walk::default();
        let mut step = |at| map.leads(&mut walk, at, meets, Does::Clicks(1));
        let way = step(gate);
        assert_eq!(step(gate), way);
        let around = step(gate);
        assert_ne!(around, way);
        let [x, y, z] = gate;
        assert_eq!(step([x + 20.0, y, z]), around, "until it is there");
    }

    #[test]
    fn who_meets_a_foe_strikes_it_and_else_goes_where_the_teams_meet() {
        let map = map(45);
        let [gate, meets] = [0, Map::MEETS].map(|point| map.at(point));
        let mut its = Match {
            players: vec![player(1, 0, gate), player(2, 1, meets), player(3, 0, meets)],
            ..Match::default()
        };
        assert!(goes(does(&map, &its, 1, false)));
        let strikes = Some(Does::Strikes(vec![(3, 0.0)]));
        assert_eq!(does(&map, &its, 2, false), strikes);
        its.players[1].at[1] += 50.0;
        assert_eq!(does(&map, &its, 3, false), None, "the foe is on a wall");
    }

    #[test]
    fn one_goes_to_each_flag_and_takes_it_to_a_flagpole_of_the_team() {
        let map = map(45);
        let [gate, meets] = [0, Map::MEETS].map(|point| map.at(point));
        let mut its = Match {
            players: vec![player(1, 0, gate), player(2, 0, meets), player(3, 0, meets)],
            things: vec![
                (10, Thing::Pole(Some(0), false), gate),
                (11, Thing::Pole(None, true), meets),
                (12, Thing::Flag, gate),
            ],
            ..Match::default()
        };
        assert_eq!(does(&map, &its, 1, false), Some(Does::Clicks(12)));
        assert_eq!(does(&map, &its, 2, false), Some(Does::Clicks(11)));
        assert_eq!(does(&map, &its, 3, false), None, "there is no third flag");

        its.players[1].carries = true;
        assert!(goes(does(&map, &its, 2, false)));
        its.players[1].at = gate;
        assert_eq!(does(&map, &its, 2, false), Some(Does::Clicks(10)));

        its.things[0].1 = Thing::Pole(Some(0), true);
        assert!(goes(does(&map, &its, 1, false)), "no flagpole is empty");
    }

    #[test]
    fn behind_a_shut_gate_a_team_looks_for_the_key_that_its_monsters_have() {
        let map = map(29);
        let [flagpole, near, lair, far_lair] = [9, 6, 7, 13].map(|point| map.at(point));
        let mut its = Match {
            players: vec![player(1, 0, flagpole)],
            things: vec![(10, Thing::Key, far_lair)],
            monsters: vec![(20, far_lair), (21, lair)],
        };
        let way = Some(Does::Goes(map.request(near)));
        assert_eq!(does(&map, &its, 1, true), way);
        its.players[0].at = lair;
        let strikes = Some(Does::Strikes(vec![(21, 0.0)]));
        assert_eq!(does(&map, &its, 1, true), strikes);
        its.things.push((11, Thing::Key, lair));
        assert_eq!(does(&map, &its, 1, true), Some(Does::Clicks(11)));
        its.monsters.clear();
        assert!(goes(does(&map, &its, 1, false)), "the gate is open");
    }
}
