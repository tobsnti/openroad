//! A grab pet that is switched on gets what lies around it on its own.
//!
//! Idea: it is the client that looks for the next item and sends the pet for it, as the
//! original's does [F OpenVSRO, e404152d5]; the server says whether the pet gets it. What
//! became of an item is kept on the item, so it is forgotten with it.

use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use packets::agent::ingame::DropUnlocked;
use packets::agent::pet::{CosKind, PetActionResponse, PickPetSettings, PET_ACTION_ITEM_PICKUP};

use super::pet::PetCommand;
use crate::plugins::hud::cos::state::CosState;
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::entities::{Loot, NetworkEntities, NetworkId};
use crate::plugins::net::party::PartyRoster;
use crate::plugins::player::Player;
use crate::plugins::textdata::{ClientItemData, Tables};

/// How far from a pet it looks.
const RANGE: f32 = 500.0;

/// What the server says of a pet that is about something else.
const BUSY: u16 = 0x189C;

/// After how long a pet that was busy is sent again. The original's client never sends one
/// for that item again: it cuts the code down to a byte, which it then does not know.
const ASK_AGAIN: Duration = Duration::from_millis(500);

/// What became of an item that a pet was sent for, as long as it lies there.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub enum Errand {
    /// The pet with this unique id is after it.
    Sent(u32),
    /// That pet was busy, and is sent again at this time of the app.
    Again(u32, Duration),
    /// No pet gets it.
    Refused,
}

impl Errand {
    /// Whether the pet `pet` can go for nothing else because of it.
    fn occupies(self, pet: u32, now: Duration) -> bool {
        match self {
            Errand::Sent(sent) => sent == pet,
            Errand::Again(sent, at) => sent == pet && now < at,
            Errand::Refused => false,
        }
    }

    /// Whether one of `pets` can be sent for the item again.
    fn is_over(self, pets: &CosState, now: Duration) -> bool {
        match self {
            Errand::Sent(pet) => pets.get(pet).is_none(),
            Errand::Again(_, at) => at <= now,
            Errand::Refused => false,
        }
    }
}

/// For whom an item may be kept that the player gets all the same.
#[derive(SystemParam)]
pub struct OwnLoot<'w, 's> {
    roster: Res<'w, PartyRoster>,
    player: Query<'w, 's, &'static CharacterInfo, With<Player>>,
}

impl OwnLoot<'_, '_> {
    /// The JIDs of the player and of those in its party.
    pub fn jids(&self) -> Vec<u32> {
        let player = self.player.single().ok();
        let extras = player.and_then(|info| info.extras.as_ref());
        let members = self.roster.members.iter();
        let members = members.filter_map(|member| member.member_id);
        members.chain(extras.map(|extras| extras.jid)).collect()
    }
}

/// Whether a pet with `settings` goes for `loot` where the player and those in its party
/// are `own`. What is kept for nobody it takes only if it takes everything.
fn wants(settings: PickPetSettings, loot: &Loot, items: &ClientItemData, own: &[u32]) -> bool {
    let row = items.get(&(loot.ref_id as i32));
    let kind = if row.is_some_and(|row| row.is_gold()) {
        settings.grabs_gold()
    } else if row.is_some_and(|row| row.is_equipment()) {
        settings.grabs_equipment()
    } else {
        settings.grabs_other_items()
    };
    let is_own = loot.kept_for.is_some_and(|jid| own.contains(&jid));
    kind && (is_own || settings.grabs_all_items())
}

/// Each pet that is switched on and free is sent for the item nearest to it.
#[allow(clippy::too_many_arguments)]
pub fn send_for_loot(
    pets: Res<CosState>,
    tables: Res<Tables>,
    own: OwnLoot,
    index: Res<NetworkEntities>,
    time: Res<Time>,
    places: Query<&Transform>,
    items: Query<(Entity, &NetworkId, &Loot, &Transform, Option<&Errand>)>,
    mut orders: MessageWriter<PetCommand>,
    mut commands: Commands,
) {
    let now = time.elapsed();
    let own = own.jids();
    for pet in pets.cos.iter().filter(|pet| pet.kind == CosKind::GrabPet) {
        let settings = PickPetSettings(pet.settings());
        let mut errands = items.iter().filter_map(|(.., errand)| errand);
        if !settings.is_enabled() || errands.any(|errand| errand.occupies(pet.unique_id, now)) {
            continue;
        }
        let place = index
            .get(pet.unique_id)
            .and_then(|pet| places.get(pet).ok());
        let Some(place) = place else {
            continue;
        };
        let free = items.iter().filter(|(_, _, loot, _, errand)| {
            errand.is_none_or(|errand| errand.is_over(&pets, now))
                && wants(settings, loot, &tables.item_data, &own)
        });
        let far = |at: &Transform| at.translation.distance(place.translation);
        let near = free.map(|(item, id, _, at, _)| (far(at), item, id.0));
        let near = near.filter(|(far, ..)| *far < RANGE);
        let Some((_, item, id)) = near.min_by(|(a, ..), (b, ..)| a.total_cmp(b)) else {
            continue;
        };
        commands
            .entity(item)
            .try_insert(Errand::Sent(pet.unique_id));
        orders.write(PetCommand::Pick {
            unique_id: pet.unique_id,
            item_unique_id: id,
        });
    }
}

/// 0xB0C5 — a pet does not get the item it was sent for, or it did, and then the item is
/// gone.
pub fn on_refused_loot(
    mut answers: MessageReader<PetActionResponse>,
    index: Res<NetworkEntities>,
    time: Res<Time>,
    mut commands: Commands,
) {
    for answer in answers.read() {
        let (Some(code), PET_ACTION_ITEM_PICKUP) = (answer.error_code, answer.action) else {
            continue;
        };
        let Some(item) = answer.item_gid.and_then(|item| index.get(item)) else {
            continue;
        };
        commands.entity(item).try_insert(match code {
            BUSY => Errand::Again(answer.unique_id, time.elapsed() + ASK_AGAIN),
            _ => Errand::Refused,
        });
    }
}

/// 0x304D: an item is kept for nobody any longer, so a pet that takes everything may be sent for
/// it again [F OpenVSRO, e404152d5].
pub fn on_unlocked_loot(
    mut unlocked: MessageReader<DropUnlocked>,
    index: Res<NetworkEntities>,
    mut items: Query<(&mut Loot, Option<&Errand>)>,
    mut commands: Commands,
) {
    for DropUnlocked { unique_id } in unlocked.read() {
        let Some(item) = index.get(*unique_id) else {
            continue;
        };
        let Ok((mut loot, errand)) = items.get_mut(item) else {
            continue;
        };
        loot.kept_for = None;
        if errand == Some(&Errand::Refused) {
            commands.entity(item).try_remove::<Errand>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use packets::agent::party::PartyMemberCore;

    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::test_row;
    use crate::plugins::cos::pet::test::pet;

    const GOLD: u32 = 1;
    const POTION: u32 = 4;
    const BLADE: u32 = 65;
    /// The JIDs of the player, of one in its party and of somebody else.
    const OWN: u32 = 1;
    const MEMBER: u32 = 2;
    const OTHER: u32 = 3;

    fn items() -> ClientItemData {
        let row = |code: &str, type_id_2: &str| {
            let mut columns = vec![String::from("0"); 161];
            columns[2] = code.into();
            (columns[9], columns[10]) = ("3".into(), type_id_2.into());
            test_row(columns)
        };
        ClientItemData::from_data(ItemData(
            [
                (GOLD as i32, row("ITEM_ETC_GOLD_01", "3")),
                (POTION as i32, row("ITEM_ETC_HP_POTION_01", "3")),
                (BLADE as i32, row("ITEM_CH_BLADE_01_A", "1")),
            ]
            .into(),
        ))
    }

    /// Which kinds and whose a pet goes for is up to its settings.
    #[test]
    fn a_pet_goes_for_what_it_is_set_to() {
        let items = items();
        let goes_for = |settings: u32| {
            let own = [OWN, MEMBER];
            let mut wanted = Vec::new();
            for kept_for in [Some(OWN), Some(MEMBER), Some(OTHER), None] {
                for ref_id in [GOLD, POTION, BLADE] {
                    let loot = Loot { ref_id, kept_for };
                    if wants(PickPetSettings(settings), &loot, &items, &own) {
                        wanted.push((kept_for, ref_id));
                    }
                }
            }
            wanted
        };
        let own = |ref_id| vec![(Some(OWN), ref_id), (Some(MEMBER), ref_id)];
        assert_eq!(goes_for(PickPetSettings::GOLD), own(GOLD));
        assert_eq!(goes_for(PickPetSettings::EQUIPMENT), own(BLADE));
        assert_eq!(goes_for(PickPetSettings::OTHER_ITEMS), own(POTION));
        let all = PickPetSettings::GRAB_ALL_ITEMS | PickPetSettings::OTHER_ITEMS;
        assert_eq!(goes_for(all).len(), 4);
    }

    /// A pet with the settings `settings` at the origin, and potions of a member of the
    /// party `far` away from it, by their unique ids.
    fn world(settings: u32, far: &[(u32, f32)]) -> App {
        let mut app = App::new();
        app.add_message::<PetCommand>()
            .add_message::<PetActionResponse>()
            .add_message::<DropUnlocked>()
            .init_resource::<NetworkEntities>()
            .init_resource::<Time>()
            .insert_resource(CosState {
                cos: vec![pet(CosKind::GrabPet, settings)],
            })
            .insert_resource(PartyRoster {
                members: vec![PartyMemberCore {
                    member_id: Some(MEMBER),
                    ..default()
                }],
                ..default()
            })
            .insert_resource(Tables {
                item_data: items(),
                ..default()
            })
            .add_systems(
                Update,
                (on_refused_loot, on_unlocked_loot, send_for_loot).chain(),
            );
        app.world_mut().spawn((NetworkId(11), Transform::default()));
        for (id, far) in far {
            let loot = Loot {
                ref_id: POTION,
                kept_for: Some(MEMBER),
            };
            let place = Transform::from_xyz(*far, 0.0, 0.0);
            app.world_mut().spawn((NetworkId(*id), loot, place));
        }
        app
    }

    /// The items that pets are sent for in the next frame.
    fn sent(app: &mut App) -> Vec<u32> {
        app.update();
        let mut orders = app.world_mut().resource_mut::<Messages<PetCommand>>();
        let items = orders.drain().map(|order| match order {
            PetCommand::Pick { item_unique_id, .. } => item_unique_id,
            other => panic!("{other:?}"),
        });
        items.collect()
    }

    fn refuse(app: &mut App, item: u32, code: u16) {
        app.world_mut().write_message(PetActionResponse {
            result: 2,
            action: PET_ACTION_ITEM_PICKUP,
            error_code: Some(code),
            unique_id: 11,
            item_gid: Some(item),
        });
    }

    #[test]
    fn a_pet_goes_for_one_item_after_the_other_from_near_to_far() {
        let settings = PickPetSettings::ENABLED | PickPetSettings::OTHER_ITEMS;
        let far = [(21, 400.0), (22, 30.0), (23, 501.0)];
        assert!(sent(&mut world(PickPetSettings::OTHER_ITEMS, &far)).is_empty());

        let mut app = world(settings, &far);
        assert_eq!(sent(&mut app), [22]);
        assert!(sent(&mut app).is_empty());
        let index = app.world().resource::<NetworkEntities>();
        let taken = index.get(22).unwrap();
        app.world_mut().despawn(taken);
        assert_eq!(sent(&mut app), [21]);
        refuse(&mut app, 21, 0x1812);
        assert!(sent(&mut app).is_empty());
    }

    /// An item is tried again once the pet that was sent for it was busy, or is away.
    #[test]
    fn a_pet_that_was_busy_is_sent_again() {
        let settings = PickPetSettings::ENABLED | PickPetSettings::OTHER_ITEMS;
        let mut app = world(settings, &[(21, 30.0)]);
        assert_eq!(sent(&mut app), [21]);
        refuse(&mut app, 21, BUSY);
        assert!(sent(&mut app).is_empty());
        app.world_mut().resource_mut::<Time>().advance_by(ASK_AGAIN);
        assert_eq!(sent(&mut app), [21]);

        app.world_mut().resource_mut::<CosState>().cos[0].unique_id = 12;
        app.world_mut().spawn((NetworkId(12), Transform::default()));
        assert_eq!(sent(&mut app), [21]);
    }
    /// While it is another's, the server refuses the potion.
    #[test]
    fn a_pet_gets_what_was_refused_once_it_is_nobodys() {
        let everything = PickPetSettings::OTHER_ITEMS | PickPetSettings::GRAB_ALL_ITEMS;
        let mut app = world(PickPetSettings::ENABLED | everything, &[(21, 30.0)]);
        assert_eq!(sent(&mut app), [21]);
        refuse(&mut app, 21, 0x1812);
        assert!(sent(&mut app).is_empty());
        app.world_mut()
            .write_message(DropUnlocked { unique_id: 21 });
        assert_eq!(sent(&mut app), [21]);
    }
}
