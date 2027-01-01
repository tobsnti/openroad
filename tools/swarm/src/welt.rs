//! `swarm welt`: a world file with as many bots as a run needs.
//!
//! Idea: the server and the swarm read the same world file (`accounts.rs`), and
//! a suffixed entry names only what differs from `konto` and `charakter`. So a
//! world for ten thousand bots is one template character and, per bot, an
//! account name and where its character stands (`steht`). The bots stand in the
//! squares of the server's sight, `--per-square` to a square, the squares in a
//! block around the template's character: two to a square is a town spread out,
//! all in one square a crowd in which everyone sees everyone. Where the bots are not
//! to be alike, the template has a list `reihe`: the bots take its entries by turns,
//! each laid over the bot's own character.
//! With `--scene` they are those who have a job in it (`jobs.rs`) or cast its skills
//! (`skills.rs`).

use serde_json::{json, Map, Value};

use packets::region::{region_id, sector, REGION_SIZE};

use crate::accounts::{place, Place};
use crate::scene::{Rng, Scene};
use crate::skills;

/// The side of a square of the server's sight, in the game's units (`SIDE`,
/// `server/src/sight.rs`).
const SQUARE: i32 = 320;

pub struct Options {
    bots: usize,
    per_square: usize,
    template: Option<String>,
    /// The entries that the scene makes.
    people: Option<Vec<(String, Value)>>,
}

pub fn options(args: &[String]) -> Result<Options, String> {
    let (mut bots, mut per_square, mut template, mut scene) = (None, 2, None, None);
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let value = it.next().ok_or(format!("{flag} needs a value"))?;
        let number = || {
            value
                .parse::<usize>()
                .map_err(|_| format!("{flag}: {value} is no number"))
        };
        match flag.as_str() {
            "--bots" => bots = Some(number()?),
            "--per-square" => per_square = number()?,
            "--vorlage" => template = Some(value.clone()),
            "--scene" => {
                let text = std::fs::read_to_string(value).map_err(|e| format!("{value}: {e}"))?;
                let Scene { jobs, skills, .. } = Scene::parse(&text)?;
                scene = Some(match (jobs, skills) {
                    (_, Some(rules)) => (rules.crowd().0, rules.people(&skills::read()?)),
                    (Some(rules), _) => (rules.crowd().0, rules.people()),
                    _ => return Err(format!("{value} has no jobs and no skills")),
                });
            }
            _ => return Err(format!("unknown flag {flag}")),
        }
    }
    if per_square == 0 {
        return Err("--per-square is 1 or more".to_owned());
    }
    let (crowd, people) = scene.unzip();
    let bots = bots.or(crowd).ok_or("--bots N or --scene FILE is needed")?;
    Ok(Options {
        bots,
        per_square,
        template,
        people,
    })
}

/// The world: the template (`--vorlage`, else the bench's) and, laid over its
/// `konto` and `charakter`, the accounts `schwarm001`, … with the characters
/// `Bot001`, …, numbered with as many digits as `bots` has, three at least.
pub fn build(options: &Options) -> Result<Value, String> {
    let template = match &options.template {
        Some(path) => {
            let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
            serde_json::from_str::<Value>(&text).map_err(|e| format!("{path}: {e}"))?
        }
        None => bench_world(),
    };
    lay_out(template, options)
}

fn lay_out(mut world: Value, options: &Options) -> Result<Value, String> {
    let centre = place(&world["charakter"])
        .ok_or("the template's charakter has no steht: the bots stand around it")?;
    let entries = world
        .as_object_mut()
        .ok_or("the template is not a JSON object")?;
    let turns = match entries.remove("reihe") {
        Some(turns) => serde_json::from_value::<Vec<Map<String, Value>>>(turns)
            .map_err(|e| format!("reihe: {e}"))?,
        None => Vec::new(),
    };
    let mut turns = turns.into_iter().cycle();
    if let Some(people) = &options.people {
        entries.extend(people.iter().cloned());
        return Ok(world);
    }
    let width = options.bots.to_string().len().max(3);
    let spots = spots(centre, options.bots, options.per_square);
    for (n, (region, x, z)) in (1usize..).zip(spots) {
        let user = format!("schwarm{n:0width$}");
        let steht = json!({"region": region, "x": x, "y": centre.y, "z": z});
        let mut character = json!({"name": format!("Bot{n:0width$}"), "steht": steht});
        let own = turns.next().into_iter().flatten();
        own.for_each(|(key, value)| character[key] = value);
        entries.insert(format!("charakter_{user}"), character);
        entries.insert(format!("konto_{user}"), json!({ "name": user }));
    }
    Ok(world)
}

/// The bench's world as `server/tests/bench.rs` starts the server with it: the
/// account `test` with a character of model 1907 at level 10, standing where
/// `BENCH_START_POS` puts one, on Jangan's square.
fn bench_world() -> Value {
    json!({
        "konto": {"name": "test", "passwort": "test"},
        "charakter": {"name": "Gilgamesh", "ref": 1907, "level": 10, "exp": 0, "gold": 100,
            "hp": 1000, "mp": 1000, "str": 20, "int": 20, "statuspunkte": 0,
            "steht": {"region": 25000, "x": 969, "y": 0, "z": 1419}},
    })
}

/// Where each of `bots` stands: `per_square` to a square, the squares row by row
/// in a block around the square of `centre`, each bot at a spot of its square
/// that a generator of fixed seed draws, so that the same numbers give the same
/// world.
fn spots(centre: Place, bots: usize, per_square: usize) -> Vec<(u16, i32, i32)> {
    let side = (bots.div_ceil(per_square) as f64).sqrt().ceil() as usize;
    let (x, z) = square(centre);
    let first = |middle: i32| middle - (side / 2) as i32;
    let (x0, z0) = (first(x), first(z));
    let size = REGION_SIZE as i32;
    let mut rng = Rng::new(1);
    (0..bots)
        .map(|n| {
            let nth = n / per_square;
            let (row, column) = ((nth / side) as i32, (nth % side) as i32);
            let x = (x0 + column) * SQUARE + rng.between(0, SQUARE - 1);
            let z = (z0 + row) * SQUARE + rng.between(0, SQUARE - 1);
            let region = region_id((x / size) as u8, (z / size) as u8);
            (region, x % size, z % size)
        })
        .collect()
}

/// The column and the row of the square that `at` is in, counted over the whole
/// world.
fn square(at: Place) -> (i32, i32) {
    let (east, north) = sector(at.region);
    let size = REGION_SIZE as i32;
    let whole = |index: u8, v: f64| (i32::from(index) * size + v.round() as i32) / SQUARE;
    (whole(east, at.x), whole(north, at.z))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::from_fixture;

    fn world(bots: usize, per_square: usize) -> Value {
        let options = Options {
            bots,
            per_square,
            template: None,
            people: None,
        };
        build(&options).unwrap()
    }

    #[test]
    fn the_swarm_logs_in_as_every_bot_two_to_a_square() {
        let accounts = from_fixture(&world(5, 2), "schwarm").unwrap();
        let users: Vec<&str> = accounts.iter().map(|a| a.user.as_str()).collect();
        let named: Vec<String> = (1..=5).map(|n| format!("schwarm{n:03}")).collect();
        assert_eq!(users, named);
        assert_eq!(accounts[4].password, "test");
        let squares: Vec<(i32, i32)> = accounts.iter().map(|a| square(a.place.unwrap())).collect();
        assert_eq!(squares[0], squares[1]);
        assert_ne!(squares[1], squares[2]);
        assert_eq!(squares[2], squares[3]);
        assert!(world(1000, 2).get("konto_schwarm0001").is_some());
    }

    #[test]
    fn as_many_to_a_square_as_bots_stand_in_the_square_of_the_template_character() {
        let centre = square(place(&bench_world()["charakter"]).unwrap());
        let accounts = from_fixture(&world(50, 50), "schwarm").unwrap();
        assert!(accounts.iter().all(|a| square(a.place.unwrap()) == centre));
    }

    #[test]
    fn the_bots_take_the_entries_of_the_list_by_turns() {
        let mut template = bench_world();
        template["reihe"] = json!([{"level": 60, "steht": {"region": 1}}, {"level": 20}]);
        let options = Options {
            bots: 3,
            per_square: 2,
            template: None,
            people: None,
        };
        let world = lay_out(template, &options).unwrap();
        let level = |bot: &str| world[format!("charakter_schwarm{bot}")]["level"].clone();
        assert_eq!(["001", "002", "003"].map(level), [60, 20, 60]);
        assert_eq!(world["charakter_schwarm001"]["steht"]["region"], 1);
        assert_eq!(world["charakter_schwarm002"]["name"], "Bot002");
        assert_eq!(world["reihe"], Value::Null);
    }
}
