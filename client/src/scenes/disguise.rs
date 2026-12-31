//! Who looks like somebody else: a rogue like the monster whose essence it drank or like another
//! character, a warlock like somebody whom this client makes up.
//!
//! Idea: the character's own body, with all that hangs on it, is put away and not thrown away. It
//! moves into a closet, a child of the character in which nothing looks for a body, and the other
//! one comes as any body does. To end it, the other one is thrown away and the own one comes
//! back. Only the looks change: the name, the side, the place and what a click does stay with
//! the character.
//!
//! The server tells as whom a character goes about, but not when that ends. The original goes by
//! the end of the buff, and so does this [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use packets::agent::disguise::{DisguiseStarted, Figure, Mask};
use packets::agent::prelude::{EntityEquip, EntityUnequip};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

use super::{in_playable_world, soldier};
use crate::assets::textdata::skilldata::Masks;
use crate::commands::AnimationLibrary;
use crate::plugins::dynamic_resource_loader::{
    hang_models, load_creature, Armed, HeldWeapon, PendingItemAttachment, PreferredAnimationGroup,
    UnloadedCompound, UnloadedResource,
};
use crate::plugins::error_text::Shown;
use crate::plugins::hud::inventory::model::{on_entity_equip, on_entity_unequip};
use crate::plugins::net::entities::{NetworkEntities, NetworkId};
use crate::plugins::net::news::{News, NewsTeller, Row};
use crate::plugins::player::body_shape::BodyShape;
use crate::plugins::player::shapes::Turning;
use crate::plugins::player::{start_clips_anew, Player};
use crate::plugins::skills::status::{ActiveBuffs, BuffInstance};
use crate::plugins::textdata::Tables;

/// As whom this character goes about.
#[derive(Component)]
pub(crate) struct GoesAs {
    mask: Mask,
    /// The buff with which it ends, once that is known.
    buff: Option<u32>,
}

impl GoesAs {
    pub(crate) fn new(mask: Mask) -> Self {
        Self { mask, buff: None }
    }
}

/// This character looks like somebody else now.
#[derive(Component)]
pub(crate) struct Masked {
    looks_like: Mask,
    closet: Entity,
    stance: Option<PreferredAnimationGroup>,
    held: Option<HeldWeapon>,
    shape: Option<BodyShape>,
    /// What it put on and took off since. That is seen once it has its own looks again.
    later: Vec<Change>,
}

enum Change {
    On(EntityEquip),
    Off(EntityUnequip),
}

/// The player is told of its own new looks.
const CHANGED: Row = Row(
    Shown::Line,
    "UIIT_MSG_CHAR_SKIN_CHANGE_SUCCESS",
    "Your external shape has been successfully changed.",
);

pub(super) fn plugin(app: &mut App) {
    let looks = (hear, follow_buffs, hold_changes, change_looks, close).chain();
    app.add_message::<DisguiseStarted>().add_systems(
        Update,
        looks
            .after(on_entity_equip)
            .after(on_entity_unequip)
            .run_if(in_playable_world),
    );
}

/// 0x3207.
fn hear(
    mut started: MessageReader<DisguiseStarted>,
    net: Res<NetworkEntities>,
    player: Query<(), With<Player>>,
    mut news: NewsTeller,
    mut commands: Commands,
) {
    for DisguiseStarted { unique_id, mask } in started.read() {
        let Some(character) = net.get(*unique_id) else {
            continue;
        };
        let goes_as = GoesAs::new(mask.clone());
        commands.entity(character).try_insert(goes_as);
        if player.contains(character) {
            news.tell(News(CHANGED, Vec::new()));
        }
    }
}

/// The looks end with their buff. That of a warlock is all that is told of its looks.
#[allow(clippy::type_complexity)]
fn follow_buffs(
    mut characters: Query<
        (Entity, &ActiveBuffs, Option<&mut GoesAs>),
        Or<(Changed<ActiveBuffs>, Changed<GoesAs>)>,
    >,
    player: Query<&NetworkId, With<Player>>,
    tables: Res<Tables>,
    mut commands: Commands,
) {
    let masks = |buff: &BuffInstance| {
        let skill = tables.skill_data.get(&(buff.skill_id? as i32))?;
        Some((buff.instance_id?, skill.masks()?))
    };
    for (character, buffs, goes_as) in &mut characters {
        let known = goes_as.as_ref().map(|it| it.buff);
        match buffs.0.iter().rev().find_map(masks) {
            Some((buff, _)) if known == Some(Some(buff)) => {}
            Some((buff, Masks::Anybody(most))) => {
                let viewer = player.single().map_or(0, |uid| uid.0);
                let seed = u64::from(viewer) << 32 | u64::from(buff);
                if let Some(mask) = somebody(&tables, seed, most) {
                    let buff = Some(buff);
                    commands.entity(character).try_insert(GoesAs { mask, buff });
                }
            }
            Some((buff, _)) => {
                if let Some(mut goes_as) = goes_as {
                    goes_as.buff = Some(buff);
                }
            }
            None if matches!(known, Some(Some(_))) => {
                commands.entity(character).try_remove::<GoesAs>();
            }
            None => {}
        }
    }
}

/// Whom this client sees in a warlock: somebody of either people, with a weapon and armour for a
/// level below `most` [F OpenVSRO, e404152d5]. The same `seed` gives the same one, so that a
/// warlock that comes back into view did not change.
fn somebody(tables: &Tables, seed: u64, most: u8) -> Option<Mask> {
    let mut random = StdRng::seed_from_u64(seed);
    let europe = random.random_range(0..2);
    let bodies = tables.character_data.data()?.iter();
    let mut bodies: Vec<_> = bodies
        .filter(|(_, row)| row.type_ids() == Some((1, 1, 0, 0)) && row.country() == Some(europe))
        .collect();
    bodies.sort_unstable_by_key(|(id, _)| **id);
    let (id, body) = *bodies.get(random.random_range(0..bodies.len().max(1)))?;
    let weapon = random.random_range(if europe == 1 { 7..=15 } else { 2..=6 });
    let armour = ["CLOTHES", "LIGHT", "HEAVY"][random.random_range(0..3)];
    let level = random.random_range(0..u32::from(most.max(1))).max(1);
    let hat = random.random();
    Some(Mask {
        ref_id: *id as u32,
        figure: Some(Figure {
            scale: BodyShape::default().0,
            items: soldier::gear(tables, body, (weapon, armour), level, hat),
        }),
    })
}

fn hold_changes(
    mut put_on: MessageReader<EntityEquip>,
    mut took_off: MessageReader<EntityUnequip>,
    net: Res<NetworkEntities>,
    mut masked: Query<&mut Masked>,
) {
    let took_off = took_off
        .read()
        .map(|it| (it.unique_id, Change::Off(it.clone())));
    let put_on = put_on
        .read()
        .map(|it| (it.unique_id, Change::On(it.clone())));
    for (uid, change) in took_off.chain(put_on) {
        let Some(character) = net.get(uid) else {
            continue;
        };
        if let Ok(mut masked) = masked.get_mut(character) {
            masked.later.push(change);
        }
    }
}

#[allow(clippy::type_complexity)]
fn change_looks(
    characters: Query<
        (Entity, Option<&GoesAs>, Option<&Masked>, &Children),
        Or<(With<GoesAs>, With<Masked>)>,
    >,
    bodies: Query<(), With<AnimationLibrary>>,
    tables: Res<Tables>,
    mut commands: Commands,
) {
    let models = &tables.character_data;
    for (character, goes_as, masked, children) in &characters {
        let mask = goes_as.map(|it| &it.mask);
        match (masked, mask) {
            (Some(masked), mask) if Some(&masked.looks_like) != mask => {
                commands.entity(character).queue_silenced(unmask);
            }
            (None, Some(mask)) if children.iter().any(|it| bodies.contains(it)) => {
                let row = models.get(&(mask.ref_id as i32));
                let Some(model) = row.and_then(|row| models.model_path(row)) else {
                    continue;
                };
                let mask = mask.clone();
                let put_on = move |character: EntityWorldMut| put_on(character, mask, model);
                commands.entity(character).queue_silenced(put_on);
            }
            _ => {}
        }
    }
}

/// The bodies that are children of `of`, and what is still to hang on them.
fn looks(world: &World, of: Entity) -> Vec<Entity> {
    let children = world.get::<Children>(of).into_iter();
    let children = children.flat_map(|children| children.iter());
    let is_of_them = |it: &Entity| {
        world.get::<AnimationLibrary>(*it).is_some()
            || world.get::<PendingItemAttachment>(*it).is_some()
    };
    children.filter(is_of_them).collect()
}

/// The character's own body goes into the closet, and that of `mask` is to come.
fn put_on(mut character: EntityWorldMut, mask: Mask, model: String) {
    // Who comes into view as somebody else is not seen as itself before.
    let seen = match character.contains::<Turning>() {
        true => Visibility::Hidden,
        false => Visibility::Inherited,
    };
    let (stance, held, shape) = (character.take(), character.take(), character.take());
    let id = character.id();
    let world = character.into_world_mut();
    let closet = (
        Name::new("own looks"),
        Transform::default(),
        seen,
        ChildOf(id),
    );
    let closet = world.spawn(closet).id();
    for part in looks(world, id) {
        world.entity_mut(part).insert(ChildOf(closet));
    }
    let asset_server = world.resource::<AssetServer>().clone();
    world.resource_scope(|world, tables: Mut<Tables>| {
        let mut commands = world.commands();
        load_creature(&mut commands.entity(id), &asset_server, model);
        dress(&mut commands, &asset_server, &tables, id, &mask);
    });
    world.flush();
    world.entity_mut(id).insert(Masked {
        looks_like: mask,
        closet,
        stance,
        held,
        shape,
        later: Vec::new(),
    });
}

/// The body that comes for `character` is out of sight until it can move, and wears what `mask`
/// says.
fn dress(
    commands: &mut Commands,
    asset_server: &AssetServer,
    tables: &Tables,
    character: Entity,
    mask: &Mask,
) {
    let mut body = commands.entity(character);
    let Some(Figure { scale, items }) = &mask.figure else {
        let bare = PreferredAnimationGroup("default".to_string());
        body.insert((Turning, bare, BodyShape::default()));
        return;
    };
    let stance = PreferredAnimationGroup("sword".to_string());
    body.insert((Turning, stance, BodyShape(*scale)));
    for item in items {
        let Some(item) = tables.item_data.get(&(*item as i32)) else {
            continue;
        };
        if let Some(armed) = Armed::with(item) {
            commands.entity(character).insert(armed);
        }
        hang_models(commands, asset_server, tables, character, item);
    }
}

/// The own body is seen until the other one can move.
fn close(masked: Query<&Masked, Without<Turning>>, mut closets: Query<&mut Visibility>) {
    for masked in &masked {
        if let Ok(mut closet) = closets.get_mut(masked.closet) {
            closet.set_if_neq(Visibility::Hidden);
        }
    }
}

/// The body that came goes, and the character has its own looks again.
fn unmask(mut character: EntityWorldMut) {
    let Some(masked) = character.take::<Masked>() else {
        return;
    };
    character.remove::<(UnloadedResource, UnloadedCompound, Turning)>();
    character.remove::<(PreferredAnimationGroup, HeldWeapon, BodyShape)>();
    if let Some(stance) = masked.stance {
        character.insert(stance);
    }
    if let Some(held) = masked.held {
        character.insert(held);
    }
    if let Some(shape) = masked.shape {
        character.insert(shape);
    }
    let id = character.id();
    let world = character.into_world_mut();
    for part in looks(world, id) {
        world.despawn(part);
    }
    for part in looks(world, masked.closet) {
        let mut part = world.entity_mut(part);
        part.insert((ChildOf(id), Visibility::Inherited));
        start_clips_anew(&mut part);
    }
    world.despawn(masked.closet);
    for change in masked.later {
        match change {
            Change::On(put_on) => {
                world.write_message(put_on);
            }
            Change::Off(took_off) => {
                world.write_message(took_off);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::asset::AssetPlugin;

    use super::*;
    use crate::assets::bsr::resource::SroResource;
    use crate::assets::textdata::characterdata::CharacterData;
    use crate::assets::textdata::{test_row, test_skill};
    use crate::plugins::textdata::{ClientCharacterData, ClientSkillData};

    const ROGUE: u32 = 7;
    const BUFF: u32 = 40;
    /// The skill of an essence, and that of a warlock.
    const ESSENCE: u32 = 1;
    const ILLUSION: u32 = 2;
    const WOLF: u32 = 100;
    /// Two of the bodies that a player can have, of each people.
    const PEOPLES: [[u32; 2]; 2] = [[11, 12], [21, 22]];

    fn tables() -> Tables {
        let character = |id: u32, kind: [u32; 3], country: usize, model: &str| {
            let mut fields = vec!["0".to_string(); 105];
            let [family, sort, race] = kind;
            for (field, number) in [(1, id), (9, 1), (10, family), (11, sort), (12, race)] {
                fields[field] = number.to_string();
            }
            fields[14] = country.to_string();
            fields[52] = model.to_string();
            (id as i32, test_row(fields))
        };
        let wolf = [character(WOLF, [2, 1, 1], 0, "wolf.bsr")];
        let people = [0, 1].map(|country| {
            PEOPLES[country].map(|id| character(id, [1, 0, 0], country, "somebody.bsr"))
        });
        let rows = wolf.into_iter().chain(people.into_iter().flatten());
        let skills = [(ESSENCE, "msch 1 0"), (ILLUSION, "msch 3 80")];
        let skills = skills.map(|(id, params)| (id as i32, test_skill(id as i32, params)));
        Tables {
            character_data: ClientCharacterData::from_table(CharacterData(rows.collect())),
            skill_data: ClientSkillData::from_rows(skills),
            ..default()
        }
    }

    /// A character with a sword in its hand, and its own body.
    fn rogue() -> (App, Entity, Entity) {
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<SroResource>()
            .init_resource::<NetworkEntities>()
            .insert_resource(tables())
            .add_message::<DisguiseStarted>()
            .add_message::<EntityEquip>()
            .add_message::<EntityUnequip>()
            .add_systems(
                Update,
                (hear, follow_buffs, hold_changes, change_looks, close).chain(),
            );
        let rogue = (
            NetworkId(ROGUE),
            ActiveBuffs::default(),
            PreferredAnimationGroup("sword".to_string()),
        );
        let rogue = app.world_mut().spawn(rogue).id();
        let body = AnimationLibrary { entries: vec![] };
        let body = app.world_mut().spawn((body, ChildOf(rogue))).id();
        (app, rogue, body)
    }

    /// The character has these buffs from here, each of its own skill.
    fn has(app: &mut App, rogue: Entity, buffs: &[(u32, u32)]) {
        let buffs = buffs.iter().map(|(instance, skill)| BuffInstance {
            codename: String::new(),
            timer: Timer::from_seconds(900.0, TimerMode::Once),
            loop_effects: Vec::new(),
            icon: None,
            instance_id: Some(*instance),
            skill_id: Some(*skill),
            partner: None,
        });
        let buffs = ActiveBuffs(buffs.collect());
        app.world_mut().entity_mut(rogue).insert(buffs);
        app.update();
        app.update();
    }

    fn becomes_a_wolf(app: &mut App) {
        app.world_mut().write_message(DisguiseStarted {
            unique_id: ROGUE,
            mask: Mask {
                ref_id: WOLF,
                figure: None,
            },
        });
        app.update();
    }

    /// The model that is to come for the character, and how it moves.
    fn comes(app: &App, rogue: Entity) -> (Option<String>, &str) {
        let rogue = app.world().entity(rogue);
        let model = rogue.get::<UnloadedResource>();
        let model = model.and_then(|model| Some(model.0.path()?.path().display().to_string()));
        let stance = rogue.get::<PreferredAnimationGroup>();
        (model, stance.map_or("", |stance| &stance.0))
    }

    fn parent(app: &App, body: Entity) -> Entity {
        app.world().get::<ChildOf>(body).unwrap().parent()
    }

    #[test]
    fn who_drank_an_essence_looks_like_the_monster_until_that_is_over() {
        let (mut app, rogue, body) = rogue();
        has(&mut app, rogue, &[(BUFF, ESSENCE)]);
        assert_eq!(comes(&app, rogue), (None, "sword"));
        becomes_a_wolf(&mut app);
        let wolf = Some("res/wolf.bsr".to_string());
        assert_eq!(comes(&app, rogue), (wolf, "default"));
        assert_ne!(parent(&app, body), rogue);

        // The buff that is over ends the looks, and no other does.
        has(&mut app, rogue, &[(BUFF, ESSENCE)]);
        assert_ne!(parent(&app, body), rogue);
        has(&mut app, rogue, &[]);
        assert_eq!(comes(&app, rogue), (None, "sword"));
        assert_eq!(parent(&app, body), rogue);
    }

    #[test]
    fn what_a_wolf_puts_on_is_seen_once_it_is_none() {
        let (mut app, rogue, _) = rogue();
        has(&mut app, rogue, &[(BUFF, ESSENCE)]);
        becomes_a_wolf(&mut app);
        let bow = EntityEquip {
            unique_id: ROGUE,
            slot: 6,
            ref_id: 1,
            opt_level: None,
        };
        app.world_mut().write_message(bow);
        app.update();
        let told = |app: &mut App| {
            let mut told = app.world_mut().resource_mut::<Messages<EntityEquip>>();
            Vec::from_iter(told.drain().map(|put_on| put_on.slot))
        };
        assert_eq!(told(&mut app), [6]);
        has(&mut app, rogue, &[]);
        assert_eq!(told(&mut app), [6]);
    }

    /// The server does not tell as whom a warlock goes about.
    #[test]
    fn a_warlock_looks_like_the_same_somebody_as_long_as_that_goes_on() {
        let (mut app, rogue, body) = rogue();
        has(&mut app, rogue, &[(BUFF, ILLUSION)]);
        let somebody = |app: &App| app.world().get::<GoesAs>(rogue).map(|it| it.mask.clone());
        let seen = somebody(&app).expect("whom this client makes up");
        assert!(PEOPLES.concat().contains(&seen.ref_id));
        assert_ne!(parent(&app, body), rogue);
        has(
            &mut app,
            rogue,
            &[(BUFF, ILLUSION), (BUFF + 1, ESSENCE + 90)],
        );
        assert_eq!(somebody(&app), Some(seen));
        has(&mut app, rogue, &[]);
        assert_eq!(somebody(&app), None);
        assert_eq!(parent(&app, body), rogue);
    }

    #[test]
    fn a_warlock_may_look_like_anybody_of_either_people() {
        let tables = tables();
        let ids = (0..99).map(|seed| somebody(&tables, seed, 80).unwrap().ref_id);
        let mut ids = Vec::from_iter(ids);
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids, PEOPLES.concat());
    }
}
