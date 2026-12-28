//! What is seen of the pieces a character wears: a costume lies over the armour, and a cape or
//! the suit of a job over the costume.
//!
//! The original has this in `charactervisualchange.txt`. A row names the places of the body
//! that a piece takes (`Slot`) and its turn (`Priority`: suits 10, capes 60, costumes from
//! 70, armour 250). A piece whose place is taken when its turn comes does not appear.
//! [`Worn::hides`] is what comes of these rows.

use bevy::prelude::*;

use crate::assets::bsr::resource::SroResource;
use crate::commands::{MeshIndexMap, SpawnedFromResource};

/// The `attach_method` of a piece that takes the place of the body's own parts. Others lie on
/// the bare skin, as bracers do.
const REPLACES: u32 = 1;

/// What a piece is to the others on the same body.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Worn {
    /// A weapon or a shield. Nothing lies over it.
    #[default]
    Held,
    Helmet,
    /// Any armour but the helmet.
    Armour,
    Hat,
    Dress,
    /// Wings and the like.
    Attachment,
    Flag,
    /// A cape of the free battle, or a suit that leaves the armour in sight, as a trader's.
    Cape,
    /// A suit from head to foot, as a thief's.
    Suit,
}

impl Worn {
    pub fn of(type_ids: Option<(u32, u32, u32, u32)>) -> Self {
        match type_ids {
            Some((3, 1, 1..=3 | 9..=11, 1)) => Self::Helmet,
            Some((3, 1, 1..=3 | 9..=11, _)) => Self::Armour,
            Some((3, 1, 7, 2 | 6 | 7)) => Self::Suit,
            Some((3, 1, 7, _)) => Self::Cape,
            Some((3, 1, 13, 1)) => Self::Hat,
            Some((3, 1, 13, 2)) => Self::Dress,
            Some((3, 1, 13, 3)) => Self::Attachment,
            Some((3, 1, 13, 4)) => Self::Flag,
            _ => Self::Held,
        }
    }

    /// Whether `other` does not appear where this one does.
    fn hides(self, other: Self) -> bool {
        match self {
            Self::Suit => other != Self::Held && other != Self::Suit,
            Self::Cape => {
                let costumes = [Self::Hat, Self::Dress, Self::Attachment, Self::Flag];
                costumes.contains(&other)
            }
            Self::Hat => other == Self::Helmet,
            Self::Dress => other == Self::Armour,
            Self::Attachment => other == Self::Flag,
            Self::Held | Self::Helmet | Self::Armour | Self::Flag => false,
        }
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
struct Outfit(Vec<Piece>);

impl Outfit {
    fn piece(&self, model: AssetId<SroResource>) -> Worn {
        let piece = self.0.iter().find(|piece| piece.model == model);
        piece.map_or(Worn::Held, |piece| piece.worn)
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

/// `model` has been hung on the `body`.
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
    show(world, body);
}

/// `model` is gone from the `body`.
pub(super) fn take_off(world: &mut World, body: Entity, model: AssetId<SroResource>) {
    if let Some(mut outfit) = world.get_mut::<Outfit>(body) {
        outfit.0.retain(|piece| piece.model != model);
    }
    show(world, body);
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
        if piece != Worn::Held {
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
        assert_eq!(seen(&[Held, Helmet, Armour, Dress]), [Held, Helmet, Dress]);
        assert_eq!(seen(&[Held, Helmet, Armour, Hat]), [Held, Armour, Hat]);
        assert_eq!(seen(&[Dress, Attachment, Flag]), [Dress, Attachment]);
        assert_eq!(
            seen(&[Helmet, Armour, Hat, Dress, Cape]),
            [Helmet, Armour, Cape]
        );
        assert_eq!(seen(&[Held, Helmet, Armour, Dress, Suit]), [Held, Suit]);
    }

    #[test]
    fn who_wears_a_cape_over_the_wings_does_not_fly() {
        let piece = |worn, clips: Option<&str>| Piece {
            model: AssetId::default(),
            worn,
            clips: clips.map(|set| CostumeClips(set.into())),
        };
        let mut outfit = Outfit(vec![
            piece(Worn::Armour, None),
            piece(Worn::Dress, Some("avatar_wing")),
        ]);
        let flying = CostumeClips("avatar_wing".into());
        assert_eq!(outfit.clips(), Some(&flying));
        outfit.0.push(piece(Worn::Cape, None));
        assert_eq!(outfit.clips(), None);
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
            hanging
        };
        let seen = |world: &World, parts: [Entity; 3]| {
            parts.map(|part| world.get::<Visibility>(part) == Some(&Visibility::Inherited))
        };

        let armour = hang(&mut world, &mail, Worn::Armour);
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
