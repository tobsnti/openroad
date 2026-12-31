//! What is seen of the pieces a character wears: a costume lies over the armour, the look of a
//! devil over both, and a cape or the suit of a job over all of them.
//!
//! The original has this in `charactervisualchange.txt`. A row names the places of the body
//! that a piece takes (`Slot`) and its turn (`Priority`: suits 10, the dress of a side 40, capes
//! 60, costumes from 70, armour 250). A piece whose place is taken when its turn comes does not appear.
//! [`Worn::hides`] is what comes of these rows.

use bevy::prelude::*;

use crate::assets::bsr::resource::SroResource;
use crate::commands::{MeshIndexMap, SpawnedFromResource};
use crate::plugins::dynamic_resource_loader::PendingItemAttachment;

/// The `attach_method` of a piece that takes the place of the body's own parts. Others lie on
/// the bare skin, as bracers do.
const REPLACES: u32 = 1;

/// What a piece is to the others on the same body, which wears one item of each kind.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Worn {
    /// No item to wear, or none that is seen, as a ring.
    #[default]
    Other,
    /// Nothing lies over it, nor over a shield.
    Weapon,
    /// A shield, or the arrows in its slot.
    Shield,
    Helmet,
    /// Any armour but the helmet, by the last number of its type: the shoulders are 2.
    Armour(u32),
    Hat,
    Dress,
    /// Wings and the like.
    Attachment,
    Flag,
    /// The look of a devil, which a skill gives its wearer from head to foot. Its turn is that of
    /// a cape, and of these two the original shows the one that was there first. Here it is always
    /// the cape.
    Devil,
    /// A cape of the free battle, or a suit that leaves the armour in sight, as a trader's.
    Cape,
    /// The dress of a side in a fortress war, by the material set that is its colour.
    Side(u32),
    /// A suit from head to foot, as a thief's.
    Suit,
}

impl Worn {
    pub fn of(type_ids: Option<(u32, u32, u32, u32)>) -> Self {
        match type_ids {
            Some((3, 1, 6, _)) => Self::Weapon,
            Some((3, 1, 4, _) | (3, 3, 4, _)) => Self::Shield,
            Some((3, 1, 1..=3 | 9..=11, 1)) => Self::Helmet,
            Some((3, 1, 1..=3 | 9..=11, part)) => Self::Armour(part),
            Some((3, 1, 7, 2 | 6 | 7)) => Self::Suit,
            Some((3, 1, 7, _)) => Self::Cape,
            Some((3, 1, 13, 1)) => Self::Hat,
            Some((3, 1, 13, 2)) => Self::Dress,
            Some((3, 1, 13, 3)) => Self::Attachment,
            Some((3, 1, 13, 4)) => Self::Flag,
            _ => Self::Other,
        }
    }

    /// Whether `other` does not appear where this one does.
    fn hides(self, other: Self) -> bool {
        match self {
            Self::Suit => other != Self::Suit && !other.is_never_covered(),
            Self::Devil => {
                let looks = [
                    Self::Helmet,
                    Self::Hat,
                    Self::Dress,
                    Self::Attachment,
                    Self::Flag,
                ];
                looks.contains(&other) || matches!(other, Self::Armour(_))
            }
            Self::Side(_) => {
                !matches!(other, Self::Side(_) | Self::Suit) && !other.is_never_covered()
            }
            Self::Cape => {
                let looks = [
                    Self::Hat,
                    Self::Dress,
                    Self::Attachment,
                    Self::Flag,
                    Self::Devil,
                ];
                looks.contains(&other)
            }
            Self::Hat => other == Self::Helmet,
            Self::Dress => matches!(other, Self::Armour(_)),
            Self::Attachment => other == Self::Flag,
            _ => false,
        }
    }

    /// Which of the material sets of its model it has.
    pub(super) fn material_set(self) -> u32 {
        match self {
            Self::Side(number) => number,
            _ => 0,
        }
    }

    fn is_never_covered(self) -> bool {
        matches!(self, Self::Other | Self::Weapon | Self::Shield)
    }
}

/// A clip set its wearer moves with, on a piece that brings one and on the body where that piece
/// is seen. With wings on the back it is `avatar_wing`: one flies who would run [F OpenVSRO,
/// e404152d5: CCObjCharacter::AddVisualMask].
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct CostumeClips(pub String);

struct Piece {
    /// It is never one piece here and another there.
    model: AssetId<SroResource>,
    worn: Worn,
    clips: Option<CostumeClips>,
}

/// The pieces on a body.
#[derive(Component, Default)]
pub(crate) struct Outfit(Vec<Piece>);

impl Outfit {
    fn piece(&self, model: AssetId<SroResource>) -> Worn {
        let piece = self.0.iter().find(|piece| piece.model == model);
        piece.map_or(Worn::Other, |piece| piece.worn)
    }

    fn shows(&self, piece: Worn) -> bool {
        let mut others = self.0.iter().map(|other| other.worn);
        !others.any(|other| other.hides(piece) && self.shows(other))
    }

    /// What the pieces that are seen have it move with.
    fn clips(&self) -> Option<&CostumeClips> {
        let mut seen = self.0.iter().filter(|piece| self.shows(piece.worn));
        seen.find_map(|piece| piece.clips.as_ref())
    }
}

/// `model` has been hung on the `body`. What it covers goes a frame later ([`change_clothes`]).
pub(super) fn put_on(
    world: &mut World,
    body: Entity,
    model: AssetId<SroResource>,
    worn: Worn,
    clips: Option<CostumeClips>,
) {
    let Ok(mut wearer) = world.get_entity_mut(body) else {
        return;
    };
    let mut outfit = wearer.entry::<Outfit>().or_default();
    outfit.get_mut().0.push(Piece { model, worn, clips });
}

/// `model` is gone from the `body`.
pub(super) fn take_off(world: &mut World, body: Entity, model: AssetId<SroResource>) {
    if let Some(mut outfit) = world.get_mut::<Outfit>(body) {
        outfit.0.retain(|piece| piece.model != model);
    }
    show(world, body);
}

/// A piece whose place another one takes. It stays until that one hangs on the body.
#[derive(Component)]
pub(crate) struct Leaving {
    character: Entity,
    body: Entity,
    worn: Worn,
}

/// What the new pieces cover goes, and a [`Leaving`] one once none of its kind waits for its
/// model. A piece is drawn a frame after it was hung on, so this has to run before
/// `attach_pending_items`. Else the wearer stands there without legs for that frame.
pub(crate) fn change_clothes(
    changed: Query<Entity, Changed<Outfit>>,
    leaving: Query<(Entity, &Leaving)>,
    pending: Query<(&PendingItemAttachment, &Worn, &ChildOf)>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for body in &changed {
        commands.queue(move |world: &mut World| show(world, body));
    }
    for (piece, old) in &leaving {
        let waits = pending.iter().any(|(item, worn, on)| {
            let model = asset_server.recursive_dependency_load_state(&item.0);
            *worn == old.worn && on.parent() == old.character && !model.is_failed()
        });
        if !waits {
            let body = old.body;
            commands.queue(move |world: &mut World| take_away(world, body, piece));
        }
    }
}

/// Only this `piece` goes from the `body`: the new one may be of the same model.
fn take_away(world: &mut World, body: Entity, piece: Entity) {
    let Some(model) = world.get::<SpawnedFromResource>(piece) else {
        return;
    };
    let model = model.0.id();
    world.despawn(piece);
    if let Some(mut outfit) = world.get_mut::<Outfit>(body) {
        if let Some(place) = outfit.0.iter().position(|piece| piece.model == model) {
            outfit.0.remove(place);
        }
    }
    show(world, body);
}

/// The item that a character wears as `worn` goes, one that still loads as well. Clothes stay
/// until the new ones are there ([`Leaving`]), a weapon does not: its glow is hung on the first
/// piece of its model. Of a swap the wire tells only what is put on: two equips into slot 1 at
/// 22:15:10 and 22:15:25 in `packet_dump/0x3038.log`, and nothing between them in `0x3039.log`.
pub struct MakeRoom {
    pub character: Entity,
    pub worn: Worn,
}

impl Command for MakeRoom {
    type Out = ();

    fn apply(self, world: &mut World) {
        if self.worn == Worn::Other {
            return;
        }
        let parts = world.get::<Children>(self.character);
        let parts: Vec<Entity> = parts.into_iter().flatten().copied().collect();
        for part in parts {
            if world.get::<Worn>(part) == Some(&self.worn) {
                world.despawn(part);
                continue;
            }
            let Some(outfit) = world.get::<Outfit>(part) else {
                continue;
            };
            let mut old = hanging_on(world, part);
            old.retain(|(_, model)| outfit.piece(*model) == self.worn);
            for (piece, _) in old {
                if self.worn.is_never_covered() {
                    take_away(world, part, piece);
                    continue;
                }
                world.entity_mut(piece).insert(Leaving {
                    character: self.character,
                    body: part,
                    worn: self.worn,
                });
            }
        }
    }
}

/// Shows each piece that nothing lies over, and the body's own parts (hair, bare chest)
/// where no such piece replaces them. The clips of what is seen go to the body. All anew each
/// time, for what goes uncovers others.
fn show(world: &mut World, body: Entity) {
    let Some(outfit) = world.get::<Outfit>(body) else {
        return;
    };
    let clips = outfit.clips().cloned();
    let models = world.resource::<Assets<SroResource>>();
    let places = |model: AssetId<SroResource>| models.get(model)?.attach_info.as_ref();

    let mut shown = Vec::new();
    let mut replaced = Vec::new();
    for (entity, model) in hanging_on(world, body) {
        let piece = outfit.piece(model);
        let shows = outfit.shows(piece);
        // What is held disappears in the saddle, and only `cos::riding` knows of that.
        if !piece.is_never_covered() {
            shown.push((entity, shows));
        }
        if let Some(info) = places(model).filter(|info| shows && info.attach_method == REPLACES) {
            replaced.extend(info.slots.iter().map(|(place, _)| *place));
        }
    }
    let own = world.get::<SpawnedFromResource>(body);
    let own = own.and_then(|model| places(model.0.id()));
    if let (Some(own), Some(meshes)) = (own, world.get::<MeshIndexMap>(body)) {
        for (place, mesh) in &own.slots {
            let mesh = meshes.0.get(mesh);
            shown.extend(mesh.map(|mesh| (*mesh, !replaced.contains(place))));
        }
    }

    for (entity, shows) in shown {
        let visibility = if shows {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        world.entity_mut(entity).insert(visibility);
    }
    let mut wearer = world.entity_mut(body);
    match clips {
        Some(clips) => wearer.insert(clips),
        None => wearer.remove::<CostumeClips>(),
    };
}

/// What hangs on the body and its model: clothes on the body itself, weapons and the paper
/// wards of a garment on one of its bones.
fn hanging_on(world: &World, body: Entity) -> Vec<(Entity, AssetId<SroResource>)> {
    let mut hanging = Vec::new();
    let mut open = vec![body];
    while let Some(part) = open.pop() {
        for child in world.get::<Children>(part).into_iter().flatten() {
            match world.get::<SpawnedFromResource>(*child) {
                Some(model) => hanging.push((*child, model.0.id())),
                None => open.push(*child),
            }
        }
    }
    hanging
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::bsr::bsr::ResAttachInfo;

    const MAIL: Worn = Worn::Armour(3);

    #[test]
    fn a_costume_lies_over_the_armour_and_a_cape_over_the_costume() {
        use Worn::*;
        let seen = |worn: &[Worn]| -> Vec<Worn> {
            let piece = |worn: &Worn| Piece {
                model: AssetId::default(),
                worn: *worn,
                clips: None,
            };
            let outfit = Outfit(worn.iter().map(piece).collect());
            let shows = |piece: &Worn| outfit.shows(*piece);
            worn.iter().copied().filter(shows).collect()
        };
        assert_eq!(
            seen(&[Weapon, Helmet, MAIL, Dress]),
            [Weapon, Helmet, Dress]
        );
        assert_eq!(seen(&[Shield, Helmet, MAIL, Hat]), [Shield, MAIL, Hat]);
        assert_eq!(seen(&[Dress, Attachment, Flag]), [Dress, Attachment]);
        assert_eq!(seen(&[Shield, Helmet, MAIL, Hat, Devil]), [Shield, Devil]);
        assert_eq!(seen(&[MAIL, Devil, Cape]), [MAIL, Cape]);
        assert_eq!(
            seen(&[Helmet, MAIL, Hat, Dress, Cape]),
            [Helmet, MAIL, Cape]
        );
        assert_eq!(seen(&[Weapon, Helmet, MAIL, Dress, Suit]), [Weapon, Suit]);
        assert_eq!(seen(&[Shield, Hat, MAIL, Cape, Side(3)]), [Shield, Side(3)]);
        assert_eq!(seen(&[Side(3), Suit]), [Suit]);
    }

    #[test]
    fn who_wears_a_cape_over_the_wings_does_not_fly() {
        let piece = |worn, clips: Option<&str>| Piece {
            model: AssetId::default(),
            worn,
            clips: clips.map(|set| CostumeClips(set.into())),
        };
        let mut outfit = Outfit(vec![
            piece(MAIL, None),
            piece(Worn::Dress, Some("avatar_wing")),
        ]);
        let flying = CostumeClips("avatar_wing".into());
        assert_eq!(outfit.clips(), Some(&flying));
        outfit.0.push(piece(Worn::Cape, None));
        assert_eq!(outfit.clips(), None);
    }

    /// As another player takes a bow for sword and shield, and arrows for it.
    #[test]
    fn an_item_takes_the_place_of_one_of_its_kind_alone() {
        let mut world = World::new();
        world.init_resource::<Assets<SroResource>>();
        let character = world.spawn_empty().id();
        let body = world.spawn(ChildOf(character)).id();
        let hang = |world: &mut World, worn| {
            let mut models = world.resource_mut::<Assets<SroResource>>();
            let model = models.add(SroResource::default());
            put_on(world, body, model.id(), worn, None);
            world
                .spawn((SpawnedFromResource(model), ChildOf(body)))
                .id()
        };
        let hanging = [Worn::Weapon, Worn::Shield, MAIL, Worn::Armour(6)];
        let hanging = hanging.map(|worn| hang(&mut world, worn));
        let loading = [Worn::Weapon, MAIL].map(|worn| world.spawn((worn, ChildOf(character))).id());
        let mut left_by = |type_ids| {
            let worn = Worn::of(Some(type_ids));
            MakeRoom { character, worn }.apply(&mut world);
            let pieces = hanging.iter().chain(&loading);
            let left = pieces.map(|piece| world.get_entity(*piece).is_ok());
            left.collect::<Vec<_>>()
        };

        let ring = (3, 1, 5, 3);
        assert_eq!(left_by(ring), [true; 6]);
        let bow = (3, 1, 6, 6);
        assert_eq!(left_by(bow), [false, true, true, true, false, true]);
        let arrows = (3, 3, 4, 1);
        assert_eq!(left_by(arrows), [false, false, true, true, false, true]);
    }

    /// The new mail is of the same model, as one of +5 for one of +0.
    #[test]
    fn clothes_stay_until_the_new_ones_hang() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<SroResource>()
            .add_systems(Update, change_clothes);
        let world = app.world_mut();
        let mut models = world.resource_mut::<Assets<SroResource>>();
        let mail = models.add(SroResource::default());
        let character = world.spawn_empty().id();
        let body = world.spawn(ChildOf(character)).id();
        let hang = |world: &mut World| {
            put_on(world, body, mail.id(), MAIL, None);
            let piece = (SpawnedFromResource(mail.clone()), ChildOf(body));
            world.spawn(piece).id()
        };

        let old = hang(world);
        let worn = MAIL;
        MakeRoom { character, worn }.apply(world);
        let loading = PendingItemAttachment(mail.clone());
        let loading = world.spawn((loading, MAIL, ChildOf(character))).id();
        app.update();
        assert!(app.world().get_entity(old).is_ok());

        let world = app.world_mut();
        world.despawn(loading);
        let new = hang(world);
        app.update();
        let hanging = hanging_on(app.world(), body);
        assert_eq!(hanging, [(new, mail.id())]);
        let outfit = app.world().get::<Outfit>(body);
        assert_eq!(outfit.map(|outfit| outfit.0.len()), Some(1));
    }

    /// Hair is place 0 of the body and the bare chest place 2.
    #[test]
    fn a_dress_that_goes_uncovers_the_armour() {
        let mut models = Assets::<SroResource>::default();
        let mut model = |slots: &[(u32, u32)]| {
            let attach_info = ResAttachInfo {
                is_item: true,
                attach_kind: 1,
                attach_method: REPLACES,
                slots: slots.to_vec(),
            };
            let attach_info = Some(attach_info);
            models.add(SroResource {
                attach_info,
                ..default()
            })
        };
        let (naked, mail, silk) = (model(&[(0, 0), (2, 1)]), model(&[(2, 0)]), model(&[(2, 0)]));
        let mut world = World::new();
        world.insert_resource(models);
        let hair = world.spawn(Visibility::default()).id();
        let chest = world.spawn(Visibility::default()).id();
        let meshes = MeshIndexMap([(0, hair), (1, chest)].into_iter().collect());
        let body = world.spawn((SpawnedFromResource(naked), meshes)).id();
        let hang = |world: &mut World, model: &Handle<SroResource>, piece| {
            let hanging = SpawnedFromResource(model.clone());
            let hanging = world.spawn((hanging, Visibility::default(), ChildOf(body)));
            let hanging = hanging.id();
            let clips = (piece == Worn::Dress).then(|| CostumeClips("avatar_wing".into()));
            put_on(world, body, model.id(), piece, clips);
            show(world, body);
            hanging
        };
        let seen = |world: &World, parts: [Entity; 3]| {
            parts.map(|part| world.get::<Visibility>(part) == Some(&Visibility::Inherited))
        };

        let armour = hang(&mut world, &mail, MAIL);
        assert_eq!(seen(&world, [hair, chest, armour]), [true, false, true]);
        let dress = hang(&mut world, &silk, Worn::Dress);
        assert_eq!(seen(&world, [chest, armour, dress]), [false, false, true]);
        let flies = |world: &World| world.entity(body).contains::<CostumeClips>();
        assert!(flies(&world));
        world.despawn(dress);
        take_off(&mut world, body, silk.id());
        assert!(!flies(&world));
        assert_eq!(seen(&world, [hair, chest, armour]), [true, false, true]);
        world.despawn(armour);
        take_off(&mut world, body, mail.id());
        assert_eq!(world.get::<Visibility>(chest), Some(&Visibility::Inherited));
    }
}
