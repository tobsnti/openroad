//! The places where an item of a fortress war can build: each shows faintly what would stand
//! there, and the player clicks one of them.
//!
//! Idea: the use of such an item sends nothing yet. It sets up an [`Offer`] on every free place
//! in its reach ([`FreePlaces`]), which is the model of the structure and no entity of the
//! server. The one under the pointer keeps the hands busy, so a click on it is a choice, and
//! neither a step nor a stroke at what is behind. The chosen one alone stays while a gauge runs,
//! and then the item is used there. A click beside them, Escape or the use of another item takes
//! them away [F OpenVSRO, e404152d5].

use std::time::Duration;

use bevy::camera::primitives::Aabb;
use bevy::ecs::system::SystemParam;
use bevy::picking::hover::HoverMap;
use bevy::picking::mesh_picking::ray_cast::ray_aabb_intersection_3d;
use bevy::prelude::*;
use bevy::shape::Aabb3d;
use packets::agent::prelude::ItemUseRequest;

use super::barricade::Battle;
use crate::assets::textdata::characterdata::StructureKind;
use crate::assets::textdata::itemdata::ItemDataRow;
use crate::assets::textdata::siegeplaces::BuildPlace;
use crate::plugins::cursor::interactions::entity_select::{merged_subtree_bounds, HitProxyVolume};
use crate::plugins::cursor::{pointer_over_ui, GameCursorCamera};
use crate::plugins::dynamic_resource_loader::{MirroredResource, UnloadedResource};
use crate::plugins::error_text::Refusal;
use crate::plugins::gm::{set_ghosted, GhostMaterials};
use crate::plugins::hud::cast_gauge::{CastGauge, CastKind};
use crate::plugins::hud::focus::{EscConsumed, FocusKeys};
use crate::plugins::hud::underbar::cast::{pack_type_id, ItemUses, UseItemRequest};
use crate::plugins::map::terrain::Terrain;
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::placing::{builds, FreePlaces};
use crate::plugins::player::Player;
use crate::plugins::textdata::{item_name, Tables};
use crate::util::mesh::mirrored;

/// The type ids of these items.
pub const BUILDER: (u32, u32, u32, u32) = (3, 3, 3, 8);

/// How long the building takes [F OpenVSRO, e404152d5].
const BUILDING: Duration = Duration::from_secs(5);

// What such an item is refused with, in the order in which the original asks
// [F OpenVSRO, e404152d5]: outside a fortress or its war, a command post by the defenders, a
// barricade by the others, a post that may not, and where no place is free.
const NO_FORTRESS: Refusal = Refusal::ItemOperation(0x18E1);
const NO_WAR: Refusal = Refusal::ItemOperation(0x18E2);
const DEFENDS: Refusal = Refusal::ItemOperation(0x18E3);
const ATTACKS: Refusal = Refusal::ItemOperation(0x18E4);
const NO_RIGHT: Refusal = Refusal::ItemOperation(0x18E0);
const NO_PLACE: Refusal = Refusal::ItemOperation(0x18D8);

/// The player uses an item that builds, and is to say where.
#[derive(Event)]
pub struct ShowPlaces(pub UseItemRequest);

/// A place where the item can build.
#[derive(Component)]
pub(super) struct Offer {
    used: UseItemRequest,
    place: BuildPlace,
}

/// On the offer that the pointer is on, since this time.
#[derive(Component)]
pub(super) struct PointedAt(Duration);

/// On the offer that is built at.
#[derive(Component)]
pub(super) struct Chosen;

/// All offers, and the gauge of the chosen one.
#[derive(SystemParam)]
pub(super) struct Offers<'w, 's> {
    all: Query<'w, 's, (Entity, &'static Offer, Has<Chosen>)>,
    gauges: CastGauge<'w, 's>,
    commands: Commands<'w, 's>,
}

impl Offers<'_, '_> {
    fn chosen(&self) -> Option<&Offer> {
        let mut all = self.all.iter();
        all.find_map(|(_, offer, is_chosen)| is_chosen.then_some(offer))
    }

    /// Takes all away but `kept`.
    fn clear(&mut self, kept: Option<Entity>) {
        for (offer, ..) in self.all.iter().filter(|(offer, ..)| Some(*offer) != kept) {
            self.commands.entity(offer).despawn();
        }
    }
}

impl Battle<'_, '_> {
    /// Whether the player may build a structure of this kind here, and what it is refused with.
    fn may_build(&self, kind: StructureKind, item: &ItemDataRow) -> Result<(), Refusal> {
        let fortress_id = self.place.fortress().ok_or(NO_FORTRESS)?;
        if !self.war.on {
            return Err(NO_WAR);
        }
        let guild = self.roster.data.as_ref().ok_or(NO_RIGHT)?;
        if kind == StructureKind::CommandPost {
            // Who holds a fortress, be it another one, attacks none.
            let holds = self.holders.held_by(&guild.name).is_some();
            if holds || self.war.is_defended_by(guild.guild_id) {
                return Err(DEFENDS);
            }
        } else if self.holders.of(fortress_id).map(|holder| &holder.guild) != Some(&guild.name) {
            return Err(ATTACKS);
        }
        // The item has the posts whose members build with it, a bit for each.
        let own = self.roster.member(&self.vitals.name);
        let post = own.map_or(0, |own| own.fortress_position);
        let posts = item.param(5).unwrap_or(0);
        (posts & i64::from(post) != 0).then_some(()).ok_or(NO_RIGHT)
    }
}

pub(super) fn offer(
    asked: On<ShowPlaces>,
    tables: Res<Tables>,
    battle: Battle,
    places: FreePlaces,
    mut refusals: MessageWriter<Refusal>,
    mut commands: Commands,
) {
    let used = asked.0;
    let row = tables.item_data.get(&(used.ref_id as i32));
    let Some((item, kind)) = row.and_then(|row| Some((row, builds(&tables, row)?))) else {
        return;
    };
    let free = battle.may_build(kind, item).and_then(|()| {
        let free = places.for_item(&tables, item);
        (!free.is_empty()).then_some(free).ok_or(NO_PLACE)
    });
    match free {
        Ok(free) => {
            for place in free {
                let place = place.clone();
                commands.spawn((Name::new("Build offer"), Offer { used, place }));
            }
        }
        Err(why) => {
            refusals.write(why);
        }
    }
}

/// Escape takes the offers away, and so does the use of another item before one is chosen.
pub(super) fn dismiss(
    mut uses: MessageReader<UseItemRequest>,
    keys: FocusKeys,
    mut escape: ResMut<EscConsumed>,
    mut offers: Offers,
) {
    let is_used = uses.read().count() > 0;
    if offers.all.is_empty() {
        return;
    }
    if (is_used && offers.chosen().is_none()) || (keys.esc() && escape.claim()) {
        offers.clear(None);
    }
}

/// Puts on each offered place what it would show.
pub(super) fn show(
    offers: Query<(Entity, &Offer), Added<Offer>>,
    regions: Query<(Entity, &Terrain)>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (offer, Offer { place, .. }) in &offers {
        let id = tables.character_index.id(&place.shows);
        let structure = id.and_then(|id| tables.character_data.get(&id));
        let model = structure.and_then(|row| tables.character_data.model_path(row));
        let mut regions = regions.iter();
        let region = regions.find(|(_, terrain)| terrain.0 .0 == place.region);
        let (Some(model), Some((region, _))) = (model, region) else {
            continue;
        };
        let [x, height, z] = place.at;
        let turn = Quat::from_rotation_y(place.yaw);
        commands.entity(offer).insert((
            mirrored(Transform::from_xyz(-x, height, z).with_rotation(turn)),
            Visibility::default(),
            UnloadedResource(asset_server.load(model)),
            MirroredResource,
            ChildOf(region),
        ));
    }
}

/// What tells which offer the pointer is on.
#[derive(SystemParam)]
pub(super) struct Pointer<'w, 's> {
    cameras: Query<'w, 's, &'static GameCursorCamera>,
    hovered: Res<'w, HoverMap>,
    nodes: Query<'w, 's, (), With<Node>>,
    children: Query<'w, 's, &'static Children>,
    volumes: Query<'w, 's, (), With<HitProxyVolume>>,
    bounds: Query<'w, 's, (&'static Aabb, &'static GlobalTransform)>,
}

impl Pointer<'_, '_> {
    fn is_over_ui(&self) -> bool {
        pointer_over_ui(Res::clone(&self.hovered), self.nodes)
    }

    /// How far away the pointer meets the box around an offer. `None` beside it, and until its
    /// model is there.
    fn meets(&self, offer: Entity, at: &GlobalTransform) -> Option<f32> {
        let ray = self.cameras.iter().find_map(|camera| camera.cursor_ray)?;
        let (children, volumes) = (&self.children, &self.volumes);
        let (meshes, min, max) = merged_subtree_bounds(offer, at, children, volumes, &self.bounds);
        let bounds = Aabb3d {
            min: min.into(),
            max: max.into(),
        };
        let distance = ray_aabb_intersection_3d(ray, &bounds, &at.affine());
        distance.filter(|_| meshes > 0)
    }
}

/// A click chooses the offer under the pointer. One beside them takes all of them away, and does
/// what it does.
pub(super) fn choose(
    buttons: Res<ButtonInput<MouseButton>>,
    pointer: Pointer,
    pointed_at: Query<(Entity, &Offer), With<PointedAt>>,
    tables: Res<Tables>,
    mut offers: Offers,
) {
    let is_click = buttons.just_pressed(MouseButton::Left) && !pointer.is_over_ui();
    if !is_click || offers.chosen().is_some() {
        return;
    }
    let chosen = pointed_at.single().ok();
    offers.clear(chosen.map(|(offer, _)| offer));
    if let Some((chosen, offer)) = chosen {
        offers.commands.entity(chosen).insert(Chosen);
        let name = item_name(&tables.item_data, &tables.text_names, offer.used.ref_id);
        offers.gauges.start(CastKind::Building, name, BUILDING);
    }
}

/// Uses the item at the chosen place once the gauge is full. Whatever stops the gauge before
/// that stops the building, and the other way round.
pub(super) fn build(mut offers: Offers, bags: Query<&Inventory, With<Player>>, mut uses: ItemUses) {
    let is_full = offers.gauges.is_full(CastKind::Building);
    let Some(offer) = offers.chosen() else {
        offers.gauges.stop(|kind| kind == CastKind::Building);
        return;
    };
    if is_full == Some(false) {
        return;
    }
    let item = bags.single().ok().and_then(|bag| offer.used.item(bag));
    if let Some(item) = item.filter(|_| is_full.is_some()) {
        let (t1, t2, t3, t4) = BUILDER;
        let request = ItemUseRequest::WithPlace {
            slot: item.slot,
            type_id: pack_type_id(t1, t2, t3, t4),
            fortress: offer.place.fortress_id,
            place: offer.place.id,
        };
        uses.send(item.ref_id, request);
    }
    offers.clear(None);
}

/// Marks the offer that the pointer is on, the nearest of them, until one is chosen.
pub(super) fn aim(
    pointer: Pointer,
    offers: Query<(Entity, &GlobalTransform, Has<PointedAt>), With<Offer>>,
    chosen: Query<(), With<Chosen>>,
    time: Res<Time>,
    mut commands: Commands,
) {
    if !chosen.is_empty() {
        return;
    }
    let met = offers.iter().filter(|_| !pointer.is_over_ui());
    let met = met.filter_map(|(offer, at, _)| Some((offer, pointer.meets(offer, at)?)));
    let nearest = met.min_by(|(_, one), (_, other)| one.total_cmp(other));
    for (offer, _, was_pointed_at) in &offers {
        let is_pointed_at = nearest.is_some_and(|(nearest, _)| nearest == offer);
        match (was_pointed_at, is_pointed_at) {
            (false, true) => commands.entity(offer).insert(PointedAt(time.elapsed())),
            (true, false) => commands.entity(offer).remove::<PointedAt>(),
            _ => continue,
        };
    }
}

pub(super) fn pulse(
    offers: Query<(Entity, Option<&PointedAt>), With<Offer>>,
    time: Res<Time>,
    mut materials: GhostMaterials,
    mut commands: Commands,
) {
    for (offer, pointed_at) in &offers {
        let opacity = opacity(pointed_at.map(|since| time.elapsed() - since.0));
        set_ghosted(&mut materials, &mut commands, offer, Some(opacity));
    }
}

/// How opaque an offer is. The pointer makes it pulse, here for so long already
/// [F OpenVSRO, e404152d5].
fn opacity(pointed_at: Option<Duration>) -> f32 {
    let step = |time: Duration| (time.as_millis() / 20 % 30) as u8;
    f32::from(pointed_at.map_or(120, |time| 140 + 2 * step(time))) / 255.0
}

#[cfg(test)]
mod tests {
    use std::net::TcpStream;

    use bevy::ecs::system::RunSystemOnce;
    use bevy::input::mouse::MouseButtonInput;
    use bevy::input::ButtonState;
    use bevy::time::TimeUpdateStrategy;

    use super::*;
    use crate::assets::bmt::rim::SroRimMaterial;
    use crate::assets::bmt::sheen::SroSheenMaterial;
    use crate::assets::bmt::uv_scroll::SroUvScrollMaterial;
    use crate::assets::textdata::characterdata::CharacterData;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::siegeplaces::FortressPlaces;
    use crate::assets::textdata::test_row;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::hud::cast_gauge::Cast;
    use crate::plugins::hud::community::guild::test::{member, record};
    use crate::plugins::hud::player_mini_info::PlayerVitals;
    use crate::plugins::hud::store::ui::testing::stack;
    use crate::plugins::hud::window_smoke::{hud_app, key, reached};
    use crate::plugins::map::terrain::TerrainId;
    use crate::plugins::net::guild::GuildRoster;
    use crate::plugins::net::siege::{FortressHolders, FortressWar};
    use crate::plugins::player::structure::SiegeStructure;
    use crate::plugins::textdata::{ClientCharacterData, ClientCharacterIndex, ClientItemData};
    use crate::plugins::world_origin::WorldOrigin;
    use crate::scenes::game_scene::to_server_position;

    /// The item for a barricade, and the one for a command post.
    const BARRICADE: u32 = 10_591;
    const COMMAND_POST: u32 = 10_590;
    /// What is not in the bag.
    const POTION: u32 = 4;

    /// In the war, the player is the master of the guild that holds the fortress 1, and has both
    /// items. A barricade can stand on the places 42, 43 and 44, the last out of reach, and a
    /// command post on 45.
    fn hud() -> (App, TcpStream) {
        let mut app = hud_app();
        // No frame of the game is longer.
        let quarter = TimeUpdateStrategy::ManualDuration(Duration::from_millis(250));
        app.insert_resource(quarter)
            .init_asset::<StandardMaterial>()
            .init_asset::<SroRimMaterial>()
            .init_asset::<SroSheenMaterial>()
            .init_asset::<SroUvScrollMaterial>();
        let mut own = member("Master", true);
        own.fortress_position = 1;
        let mut guild = record();
        guild.members = vec![own];
        app.insert_resource(FortressHolders::with(1, &guild.name, "Master"));

        let row = |length: usize, columns: &[(usize, &str)]| {
            let mut row = vec![String::from("0"); length];
            for (column, value) in columns {
                row[*column] = value.to_string();
            }
            row
        };
        let builder = [
            (9, "3"),
            (10, "3"),
            (11, "3"),
            (12, "8"),
            (94, "200"),
            (126, "3"),
        ];
        let structure = [(9, "1"), (10, "2"), (11, "5"), (52, "structure\\wall.bsr")];
        let (region, x, _, z) = to_server_position(Vec3::ZERO, &WorldOrigin::default(), None);
        let mut places = FortressPlaces::default().with_region(region, 1);
        let (mut items, mut structures, mut ids) = (vec![], vec![], vec![]);
        for (item, kind, shows, tid, stand) in [
            (
                BARRICADE,
                StructureKind::Barricade,
                "WALL",
                "6",
                &[(42, 10.0), (43, 20.0), (44, 300.0)][..],
            ),
            (
                COMMAND_POST,
                StructureKind::CommandPost,
                "TENT",
                "5",
                &[(45, 10.0)],
            ),
        ] {
            let item = item as i32;
            items.push((
                item,
                test_row(row(161, &[&builder[..], &[(119, shows)]].concat())),
            ));
            structures.push((
                item,
                test_row(row(105, &[&structure[..], &[(12, tid)]].concat())),
            ));
            ids.push((shows.to_owned(), item));
            for (id, away) in stand {
                places = places.with(BuildPlace {
                    id: *id,
                    fortress_id: 1,
                    kind,
                    shows: shows.to_owned(),
                    region,
                    at: [x + away, 7.0, z],
                    yaw: 0.0,
                });
            }
        }
        let world = app.world_mut();
        let mut tables = world.resource_mut::<Tables>();
        tables.fortress_places = places;
        tables.item_data = ClientItemData::from_data(ItemData(items.into_iter().collect()));
        let structures = CharacterData(structures.into_iter().collect());
        tables.character_data = ClientCharacterData::from_table(structures);
        tables.character_index = ClientCharacterIndex::from_pairs(ids);

        world.resource_mut::<GuildRoster>().data = Some(guild);
        world.resource_mut::<PlayerVitals>().name = "Master".to_owned();
        world.resource_mut::<FortressWar>().on = true;
        let mut bag = Inventory {
            slots: vec![None; 45],
            ..default()
        };
        bag.slots[13] = Some(stack(BARRICADE, 1));
        bag.slots[14] = Some(stack(COMMAND_POST, 1));
        world.spawn((Player, Transform::default(), bag));
        world.spawn(Terrain(TerrainId(region)));
        let (connection, server) = SilkroadConnection::loopback();
        world.spawn((connection, AgentConnection));
        (app, server)
    }

    fn use_item(app: &mut App, ref_id: u32) {
        app.world_mut().write_message(UseItemRequest {
            ref_id,
            slot: None,
            target_slot: None,
        });
        app.update();
    }

    /// The item for a barricade is used, and what it shows is loaded: a box around each place,
    /// that of 42 before that of 43. The pointer is on both.
    fn offering() -> (App, TcpStream) {
        let (mut app, server) = hud();
        use_item(&mut app, BARRICADE);
        let world = app.world_mut();
        world.spawn(GameCursorCamera {
            cursor_ray: Some(Ray3d::new(Vec3::ZERO, Dir3::Z)),
        });
        let mut offers = world.query::<(Entity, &Offer)>();
        let offers: Vec<_> = offers
            .iter(world)
            .map(|(offer, at)| (offer, at.place.id))
            .collect();
        for (offer, place) in offers {
            let at = GlobalTransform::from_xyz(0.0, 0.0, place as f32);
            let bounds = Aabb::from_min_max(Vec3::NEG_ONE, Vec3::ONE);
            world.entity_mut(offer).insert(at).with_child((bounds, at));
        }
        app.update();
        (app, server)
    }

    fn click(app: &mut App) {
        app.world_mut().write_message(MouseButtonInput {
            button: MouseButton::Left,
            state: ButtonState::Pressed,
            window: Entity::PLACEHOLDER,
        });
        app.update();
    }

    fn offered(app: &mut App) -> Vec<u32> {
        let world = app.world_mut();
        let mut offers = world.query::<&Offer>();
        let mut places: Vec<_> = offers.iter(world).map(|offer| offer.place.id).collect();
        places.sort();
        places
    }

    /// The uses of items that have reached the server.
    fn sent(server: &mut TcpStream) -> Vec<Vec<u8>> {
        reached(server, 0x704C)
    }

    #[test]
    fn the_free_places_in_reach_show_what_would_stand_there() {
        let (mut app, mut server) = hud();
        let taken = SiegeStructure::new(43, 0, StructureKind::Barricade);
        let taken = app.world_mut().spawn(taken).id();
        use_item(&mut app, BARRICADE);
        assert_eq!(offered(&mut app), [42]);
        app.world_mut().despawn(taken);
        use_item(&mut app, BARRICADE);
        app.update();
        assert_eq!(offered(&mut app), [42, 43]);
        assert!(sent(&mut server).is_empty());

        let world = app.world_mut();
        let mut shown = world.query::<(&Offer, &UnloadedResource, &Transform, &ChildOf)>();
        for (offer, model, at, region) in shown.iter(world) {
            let path = model.0.path().expect("a path").to_string();
            assert_eq!(path, "data://res/structure/wall.bsr");
            let [x, height, z] = offer.place.at;
            assert_eq!(at.translation, Vec3::new(-x, height, z));
            assert_eq!(
                world.get::<Terrain>(region.parent()).unwrap().0 .0,
                offer.place.region
            );
        }
        assert_eq!(shown.iter(world).count(), 2);
    }

    #[test]
    fn who_cannot_build_is_told_why() {
        let refusal = |item, change: fn(&mut World)| {
            let (mut app, _server) = hud();
            change(app.world_mut());
            use_item(&mut app, item);
            assert!(offered(&mut app).is_empty());
            let mut refusals = app.world_mut().resource_mut::<Messages<Refusal>>();
            let refusals: Vec<_> = refusals.drain().collect();
            refusals
        };
        let elsewhere = |world: &mut World| {
            world.resource_mut::<Tables>().fortress_places = FortressPlaces::default();
        };
        assert_eq!(refusal(BARRICADE, elsewhere), [NO_FORTRESS]);
        let peace = |world: &mut World| world.resource_mut::<FortressWar>().on = false;
        assert_eq!(refusal(BARRICADE, peace), [NO_WAR]);
        let holds = |_: &mut World| ();
        assert_eq!(refusal(COMMAND_POST, holds), [DEFENDS]);
        let defends = |world: &mut World| {
            let war = world.remove_resource::<FortressWar>().unwrap();
            world.insert_resource(war.with_defenders([record().guild_id]));
            world.insert_resource(FortressHolders::with(1, "Others", "Other"));
        };
        assert_eq!(refusal(COMMAND_POST, defends), [DEFENDS]);
        let attacks = |world: &mut World| {
            world.insert_resource(FortressHolders::with(1, "Others", "Other"));
        };
        assert_eq!(refusal(BARRICADE, attacks), [ATTACKS]);
        let other_post = |world: &mut World| {
            let mut roster = world.resource_mut::<GuildRoster>();
            roster.data.as_mut().unwrap().members[0].fortress_position = 4;
        };
        assert_eq!(refusal(BARRICADE, other_post), [NO_RIGHT]);
        let all_taken = |world: &mut World| {
            for place in [42, 43] {
                world.spawn(SiegeStructure::new(place, 0, StructureKind::Barricade));
            }
        };
        assert_eq!(refusal(BARRICADE, all_taken), [NO_PLACE]);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. The slot, the type of the
    /// item, the fortress and the place.
    #[test]
    fn the_item_is_used_at_the_clicked_place_once_the_gauge_is_full() {
        let (mut app, mut server) = offering();
        click(&mut app);
        assert_eq!(offered(&mut app), [42], "the nearer");
        for _ in 0..17 {
            app.update();
        }
        // A potion, as the only thing that he can use meanwhile.
        use_item(&mut app, POTION);
        assert!(sent(&mut server).is_empty());
        for _ in 0..3 {
            app.update();
        }
        assert_eq!(
            sent(&mut server),
            [[13, 0xEC, 0x41, 1, 0, 0, 0, 42, 0, 0, 0]]
        );
        assert!(offered(&mut app).is_empty());
    }

    fn escape(app: &mut App) {
        key(app, KeyCode::Escape, ButtonState::Pressed);
    }

    #[test]
    fn a_click_beside_them_escape_or_another_item_takes_all_away() {
        let click_beside = |app: &mut App| {
            let world = app.world_mut();
            let mut cameras = world.query::<&mut GameCursorCamera>();
            cameras.single_mut(world).unwrap().cursor_ray = Some(Ray3d::new(Vec3::ZERO, Dir3::X));
            app.update();
            click(app);
        };
        let another = |app: &mut App| use_item(app, POTION);
        for end in [click_beside, escape, another] {
            let (mut app, _server) = offering();
            assert_eq!(offered(&mut app), [42, 43]);
            end(&mut app);
            assert!(offered(&mut app).is_empty());
        }
    }

    #[test]
    fn what_stops_the_gauge_stops_the_building() {
        let cancel = |app: &mut App| {
            let stop = |mut gauges: CastGauge| {
                gauges.stop(|kind| kind == CastKind::Building);
            };
            app.world_mut().run_system_once(stop).unwrap();
            app.update();
        };
        for stop in [cancel, escape] {
            let (mut app, mut server) = offering();
            click(&mut app);
            stop(&mut app);
            app.update();
            assert!(offered(&mut app).is_empty());
            let world = app.world_mut();
            assert!(world.query::<&Cast>().iter(world).next().is_none());
            assert!(sent(&mut server).is_empty());
        }
    }

    #[test]
    fn an_offer_pulses_under_the_pointer() {
        let at = |millis: Option<u64>| (opacity(millis.map(Duration::from_millis)) * 255.0).round();
        let times = [None, Some(0), Some(590), Some(600)];
        assert_eq!(times.map(at), [120.0, 140.0, 198.0, 140.0]);
    }
}
