use super::way::{point_at, spot, Next};
use super::*;
use crate::accounts::from_fixture;
use crate::scene::Scene;

const RULES: &str = r#"
markets = [2010, 2059]
fence = 2177
way = [[25000, 100, 0, 100], [25000, 900, 0, 100], [25005, 100, 0, 900], [25005, 100, 0, 100]]
ferry = [{ from = 1, men = [2119, 2120], lands = [9, 6] }]
load = 60
each = 0.5

[[side]]
prefix = "zug"
bots = 5
at = [25000, 200, 11, 400]
figure = [{ level = 20 }, { level = 30, gold = 7 }]

[[side]]
job = "thief"
prefix = "dieb"
bots = 2
at = [25000, 614, 0, 314]
figure = [{ level = 20 }]

[[side]]
job = "hunter"
prefix = "jagd"
bots = 1
at = [25000, 200, 0, 100]
figure = [{ level = 20 }]
"#;

pub(super) fn rules() -> Rules {
    toml::from_str(RULES).unwrap()
}

/// A world file with the bots of these rules.
pub(super) fn world() -> Value {
    let mut world = json!({"konto": {"name": "test", "passwort": "test"}});
    world.as_object_mut().unwrap().extend(rules().people());
    world
}

#[test]
fn the_world_has_as_many_as_the_scene_says_and_each_at_its_own_place() {
    assert_eq!(rules().crowd(), (8, "zug,dieb,jagd".to_owned()));
    let world = world();
    assert_eq!(from_fixture(&world, "zug,dieb,jagd").unwrap().len(), 8);
    let accounts = from_fixture(&world, "zug").unwrap();
    assert_eq!(accounts[4].user, "zug005");
    let places: Vec<(i32, i32)> = accounts
        .iter()
        .map(|account| account.place.unwrap())
        .map(|at| (at.x as i32, at.z as i32))
        .collect();
    assert_eq!(
        places[..4],
        [(186, 386), (200, 386), (214, 386), (186, 400)]
    );
    assert_eq!(world["charakter_zug002"]["level"], 30);
    assert_eq!(world["charakter_zug003"]["name"], "Zug003");
}

#[test]
fn a_way_goes_farther_than_the_next_region_only_with_a_ferry_and_thieves_need_a_fence() {
    Scene::parse(include_str!("../../szenen/karawane.toml")).unwrap();
    assert!(rules().check().is_ok());
    let on_foot = Rules {
        ferry: Vec::new(),
        ..rules()
    };
    assert!(on_foot.check().unwrap_err().contains("point 2 "));
    let no_fence = Rules {
        fence: None,
        ..rules()
    };
    assert!(no_fence.check().unwrap_err().contains("fence"));
}

#[test]
fn from_anywhere_a_way_goes_on_to_its_next_point_and_over_with_the_ferry() {
    let rules = rules();
    let next = |from: Point, to: Point| match rules.next(spot(from), spot(to), [0.0; 3]) {
        Next::To(place) => Ok(point_at(place)),
        Next::Over(_, side) => Err(side),
    };
    let (here, there) = ((25000, 100, 0, 200), (25005, 100, 0, 100));
    assert_eq!(next((25000, 500, 0, 400), there), Ok((25000, 900, 0, 100)));
    assert_eq!(next((25000, 870, 0, 110), there), Err(1));
    assert_eq!(next((25005, 100, 0, 500), there), Ok(there));
    assert_eq!(next((25005, 100, 0, 500), here), Ok((25005, 100, 0, 900)));
    assert_eq!(next((25005, 90, 0, 890), here), Err(0));
    assert_eq!(next((25000, 500, 0, 400), here), Ok(here));
}
