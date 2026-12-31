//! The skills of a devil's spirit. The player has them while it is worn and awake, and takes them
//! to the quickslots from the strip under the costumes
//! `[F OpenVSRO, e404152d5: CIFEquipSkillSlotWnd]`.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use packets::agent::character_data::ItemTypeData;

use crate::assets::textdata::skilldata::SkillDataRow;
use crate::plugins::hud::cooldown::clock;
use crate::plugins::hud::inventory::avatar::{self, CostumeKind};
use crate::plugins::hud::inventory::model::InventoryState;
use crate::plugins::hud::slot::{over_slot, stretched};
use crate::plugins::hud::underbar::carry::Carry;
use crate::plugins::hud::underbar::model::SlotAction;
use crate::plugins::net::inventory::{awake_for, Inventory};
use crate::plugins::player::Player;
use crate::plugins::skills::book::{LearnedSkill, SkillBook};
use crate::plugins::textdata::Tables;

/// The strip lies on the equipment panel at `0,240` (`ifequipment.txt`), the first of its places
/// on it at `11,4` and the others beside that (`ifequipskillslotwnd.txt`).
const FIRST: (f32, f32) = (11.0, 244.0);
const STEP: f32 = 41.0;
const PLACES: u8 = 4;
const SIZE: f32 = 32.0;

const FRAME: &str = "media://interface/pet/pt_block02.ddj";
const FRAME_CORNER: f32 = -2.0;
const FRAME_SIZE: f32 = 40.0;

/// A place of the strip, and the skill that lies there.
#[derive(Component)]
pub struct SpiritSkill {
    place: u8,
    pub skill: Option<u32>,
}

#[derive(Component)]
pub(super) struct Picture;

/// The strip on the equipment `panel`, at the scale `s`.
pub fn spawn_strip(panel: &mut ChildSpawnerCommands, asset_server: &AssetServer, s: f32) {
    let square = |x: f32, y: f32, side: f32| Node {
        position_type: PositionType::Absolute,
        left: px(x * s),
        top: px(y * s),
        width: px(side * s),
        height: px(side * s),
        ..default()
    };
    let frame = ImageNode {
        image: asset_server.load(FRAME),
        ..stretched()
    };
    for place in 0..PLACES {
        let x = FIRST.0 + STEP * f32::from(place);
        panel
            .spawn((
                SpiritSkill { place, skill: None },
                Hovered::default(),
                square(x, FIRST.1, SIZE),
                Visibility::Hidden,
            ))
            .observe(on_press)
            .with_children(|cell| {
                let around = square(FRAME_CORNER, FRAME_CORNER, FRAME_SIZE);
                cell.spawn((around, frame.clone(), Pickable::IGNORE));
                cell.spawn((Picture, over_slot(), stretched(), Pickable::IGNORE));
                cell.spawn(clock(asset_server));
            });
    }
}

/// The skills that the player has from a spirit, each with its place on the strip.
fn given<'a>(inventory: &Inventory, tables: &'a Tables) -> Vec<(u8, u32, &'a SkillDataRow)> {
    let spirit = avatar::worn(inventory, &tables.item_data, CostumeKind::DevilSpirit);
    let Some(spirit) = spirit.filter(|spirit| awake_for(spirit) > Some(0)) else {
        return Vec::new();
    };
    let plus = match &spirit.data {
        ItemTypeData::Equipment(equipment) => equipment.opt_level,
        _ => 0,
    };
    let gifts = tables.opt_levels.of(spirit.ref_id, plus);
    let skills = gifts.into_iter().flat_map(|gifts| &gifts.skills);
    let skills = skills.filter_map(|&skill| {
        let row = tables.skill_data.get(&(skill as i32))?;
        row.is_castable().then_some((skill, row))
    });
    let with_places = (0..).zip(skills);
    let with_places =
        with_places.map(|(next, (skill, row))| (row.ui_row().unwrap_or(next), skill, row));
    with_places.collect()
}

/// Puts the skills into the player's book, and takes them out again with the spirit or its time.
/// The quickslots follow the book.
pub(super) fn lend(
    bags: Query<Ref<Inventory>, With<Player>>,
    tables: Res<Tables>,
    mut book: ResMut<SkillBook>,
    mut lent: Local<Vec<i32>>,
) {
    let Ok(bag) = bags.single() else {
        return;
    };
    if !bag.is_changed() && !book.is_changed() {
        return;
    }
    let given: Vec<_> = given(&bag, &tables)
        .into_iter()
        .map(|(_, skill, row)| {
            let skill = LearnedSkill {
                skill_id: skill as i32,
                level: row.basic_level(),
            };
            (row.group_id(), skill)
        })
        .collect();
    let mut taken = std::mem::replace(&mut *lent, given.iter().map(|(group, _)| *group).collect());
    taken.retain(|group| !lent.contains(group) && book.learned.contains_key(group));
    for group in taken {
        book.learned.remove(&group);
    }
    for (group, skill) in given {
        if book.learned.get(&group) != Some(&skill) {
            book.learned.insert(group, skill);
        }
    }
}

/// Lays the skills out, while the costumes show.
pub(super) fn show(
    state: Res<InventoryState>,
    bags: Query<Ref<Inventory>, With<Player>>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut places: Query<(&mut SpiritSkill, &mut Visibility, &Children)>,
    mut pictures: Query<&mut ImageNode, With<Picture>>,
) {
    let Ok(bag) = bags.single() else {
        return;
    };
    if !state.is_changed() && !bag.is_changed() {
        return;
    }
    let mut given = given(&bag, &tables);
    given.retain(|_| state.avatar_view);
    for (mut cell, mut visibility, children) in &mut places {
        let here = given.iter().find(|(place, ..)| *place == cell.place);
        cell.skill = here.map(|(_, skill, _)| *skill);
        *visibility = match here {
            Some(_) => Visibility::Inherited,
            None => Visibility::Hidden,
        };
        let Some(icon) = here.and_then(|(.., row)| row.icon_path()) else {
            continue;
        };
        let mut pictures = pictures.iter_many_mut(children);
        if let Some(Ok(mut picture)) = pictures.fetch_next() {
            picture.image = asset_server.load(icon);
        }
    }
}

/// A left press takes the skill to the pointer, as in the window of the skills.
fn on_press(mut press: On<PointerPress>, places: Query<&SpiritSkill>, mut carry: Carry) {
    press.propagate(false);
    let skill = places.get(press.entity).ok().and_then(|place| place.skill);
    if let Some(ref_id) = skill.filter(|_| press.button == PointerButton::Primary) {
        carry.lift(SlotAction::Skill { ref_id }, None, press.pointer.position);
    }
}

#[cfg(test)]
mod tests {
    use sro_textdata::optlevel::OptLevelTable;

    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::skilldata::SkillData;
    use crate::assets::textdata::test_row;
    use crate::features::devil_spirit::DEVIL_SPIRIT;
    use crate::plugins::net::inventory::test::equipment;
    use crate::plugins::textdata::{ClientItemData, ClientSkillData};

    const GROUPS: [i32; 2] = [882, 883];

    /// The red spirit of the mall on +10 `[V PK2]`, which here is item 1.
    fn tables() -> Tables {
        let (t1, t2, t3, t4) = DEVIL_SPIRIT;
        let mut spirit = vec![String::from("0"); 161];
        for (column, id) in (9..).zip([t1, t2, t3, t4]) {
            spirit[column] = id.to_string();
        }
        let skill = |(id, group, activity, place): (i32, i32, &str, &str)| {
            let mut row = vec![String::from("0"); 119];
            (row[1], row[2]) = (id.to_string(), group.to_string());
            (row[8], row[60]) = (activity.into(), place.into());
            (id, test_row(row))
        };
        let skills = [
            (31_144, GROUPS[0], "2", "0"),
            (31_152, GROUPS[1], "1", "1"),
            (31_160, 890, "0", "255"),
        ];
        let gives = "11\t31144\n11\t31152\n11\t31160\n";
        Tables {
            opt_levels: OptLevelTable::parse(["1\t11\t1\t10\n", "", gives]).unwrap(),
            item_data: ClientItemData::from_data(ItemData([(1, test_row(spirit))].into())),
            skill_data: ClientSkillData::from_data(SkillData(skills.map(skill).into())),
            ..default()
        }
    }

    #[test]
    fn the_player_has_the_skills_of_a_spirit_while_it_is_worn_and_awake() {
        let mut bag = Inventory {
            avatar_slots: vec![None; 5],
            ..default()
        };
        let mut spirit = equipment(4, 0);
        let ItemTypeData::Equipment(of_spirit) = &mut spirit.data else {
            unreachable!()
        };
        of_spirit.opt_level = 10;
        bag.avatar_slots[4] = Some(spirit);
        let smash = LearnedSkill {
            skill_id: 3,
            level: 1,
        };
        let mut app = App::new();
        app.insert_resource(tables())
            .insert_resource(SkillBook {
                learned: [(2, smash)].into(),
                ..default()
            })
            .add_systems(Update, lend);
        let player = app.world_mut().spawn((Player, bag)).id();

        for (awake, groups) in [
            (None, vec![2]),
            (Some(60), vec![2, GROUPS[0], GROUPS[1]]),
            (Some(0), vec![2]),
        ] {
            if let Some(seconds) = awake {
                let mut bags = app.world_mut().get_mut::<Inventory>(player).unwrap();
                bags.set_awake(4, seconds);
            }
            app.update();
            let mut book: Vec<_> = app.world().resource::<SkillBook>().learned.keys().collect();
            book.sort();
            assert_eq!(
                book,
                groups.iter().collect::<Vec<_>>(),
                "awake for {awake:?}"
            );
        }
    }

    #[test]
    fn a_skill_lies_at_the_place_its_row_names() {
        let mut bag = Inventory {
            avatar_slots: vec![Some(equipment(4, 0))],
            ..default()
        };
        let Some(ItemTypeData::Equipment(of_spirit)) =
            bag.avatar_slots[0].as_mut().map(|item| &mut item.data)
        else {
            unreachable!()
        };
        of_spirit.opt_level = 10;
        bag.set_awake(0, 60);
        let tables = tables();
        let places = given(&bag, &tables).into_iter();
        let places: Vec<_> = places.map(|(place, skill, _)| (place, skill)).collect();
        assert_eq!(places, [(0, 31_144), (1, 31_152)]);
    }
}
