//! World map window state (M key).
//!
//! Idea: `worldmap_mapinfo.txt` declares both the tiled world map (id 0) and
//! the single-image city maps with their region rectangles; a kind-1
//! rectangle containing the player's region *is* the client's town test, so
//! opening the window inside Jangan shows the Jangan map and opening it in
//! the field shows the world map (vanilla behavior). The map to show is
//! picked on every open; the world↔city toggle and the world map's city
//! buttons switch it while browsing. The extensible [`MapMarkers`] layer
//! carries the member signs (`wmap_sign_party*.ddj`,
//! `wmap_sign_apprenticeship.ddj`); [`sync_party_markers`] fills its party
//! entries from the net-side [`PartyRoster`], [`sync_academy_markers`] those of
//! the academy from its [`AcademyRoster`] and [`sync_quest_markers`] those of
//! the quest selected in the quest window, while a union roster has no client
//! state yet.

use bevy::prelude::*;

use crate::assets::textdata::teleport::{TeleportInfo, TeleportTable};
use crate::core::keys::{KeyAction, KeyActionPressed};
use crate::plugins::hud::minimap::MinimapDungeonContext;
use crate::plugins::hud::quest::model::{QuestJournal, QuestWindowState};
use crate::plugins::map::terrain::REGION_SIZE;
use crate::plugins::net::academy::AcademyRoster;
use crate::plugins::net::entities::DisplayName;
use crate::plugins::net::party::PartyRoster;
use crate::plugins::player::Player;
use crate::plugins::settings::keymap::KEY_WORLD_MAP;
use crate::plugins::textdata::{ClientTextNames, ClientWorldMap, Tables};
use crate::plugins::world_origin::WorldOrigin;
use crate::scenes::game_scene::server_position_to_sro;
use crate::util::region::RegionIdExt;

#[derive(Resource)]
pub struct WorldMapState {
    pub open: bool,
    /// The `MapDef.id` currently shown (0 = world map).
    pub current_map: u32,
    /// Dungeon mode: `(dungeon region id, DungeonMapDef.map_id)` of the
    /// floor map shown instead of `current_map`. Set on open while inside a
    /// dungeon; the floor selector buttons switch it.
    pub dungeon_map: Option<(u16, u32)>,
    /// One-shot: center the viewport on the player after the next rebuild.
    pub center_on_player: bool,
}

impl Default for WorldMapState {
    fn default() -> Self {
        Self {
            open: false,
            current_map: 0,
            dungeon_map: None,
            center_on_player: true,
        }
    }
}

/// What kind of sign a map marker renders as (art exists for all of these).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkerKind {
    /// The catch-all pin (`wmap_sign_location`), filled from the teleporter
    /// table by [`static_location_markers`].
    Generic,
    /// An NPC of the selected quest, fed by [`sync_quest_markers`].
    Quest,
    /// Fed from [`PartyRoster`] by [`sync_party_markers`].
    Party,
    /// Union (an alliance of parties) — no union packet is parsed at all, so
    /// there is no roster to feed this from.
    #[allow(dead_code)]
    UnionParty,
    /// Fed from [`AcademyRoster`] by [`sync_academy_markers`].
    Academy,
}

#[derive(Clone, Debug)]
pub struct MapMarker {
    pub kind: MarkerKind,
    /// Display name. Drawn as the world map's hover label, and the join that
    /// tells the minimap which spawned entity a party marker belongs to.
    pub name: String,
    /// Global server-space coordinates (the minimap's `(-sro.x, sro.z)`
    /// convention), world units.
    pub gx: f32,
    pub gz: f32,
}

/// Positions to draw on every map (party members, academy members, quest
/// targets…). Producers push into it; [`sync_party_markers`] owns the
/// [`MarkerKind::Party`] entries and leaves every other kind untouched.
#[derive(Resource, Default)]
pub struct MapMarkers(pub Vec<MapMarker>);

/// The party roster as world-map markers.
///
/// A member's position is region-local, so it goes through the same
/// `server_position_to_sro` conversion as every other networked position, then
/// into the minimap's mirrored-X global convention that [`MapMarker`] uses.
///
/// Members inside a dungeon are skipped: their coordinates live in the
/// dungeon's own local frame (`region & 0x8000`), which only a dungeon floor
/// map can place — the overworld marker layer has no position for them. So is
/// a member whose position field is absent, which is now the common case rather
/// than an edge one: party records are presence-masked, so a member the server
/// has not placed yet simply has no `region` at all.
///
/// **So is the local player.** 0x3065 sends the *whole* party, not "the
/// others", so the player is one of its members — and every surface that draws
/// this layer already draws the player itself (the world map's `WmArrow`, the
/// minimap's centre arrow), so a party sign for yourself is a duplicate
/// wherever it lands. The join is `own_name`, which is the only one available:
/// a member is keyed by a party JID and a spawned entity by its network id, so
/// nothing but the name connects them. An unknown own name keeps every marker —
/// drawing one dot too many beats dropping a real member's.
pub fn party_markers(roster: &PartyRoster, own_name: Option<&str>) -> Vec<MapMarker> {
    roster
        .members
        .iter()
        .filter(|member| match (own_name, member.name.as_deref()) {
            (Some(own), Some(name)) => own != name,
            _ => true,
        })
        .filter(|member| !member.region.is_some_and(|region| region.is_dungeon()))
        .filter_map(|member| {
            let region = member.region?;
            let position = member.position_world.as_ref()?;
            let sro = server_position_to_sro(
                region,
                position.x as f32,
                position.y as f32,
                position.z as f32,
            );
            Some(MapMarker {
                kind: MarkerKind::Party,
                // An unnamed member still gets a marker: the position is what
                // the map is for, and the label is only a tooltip.
                name: member.name.clone().unwrap_or_default(),
                gx: -sro.x,
                gz: sro.z,
            })
        })
        .collect()
}

/// Rebuild the party marker entries whenever the roster changes.
///
/// The roster resource lives in the networking plugin, which a HUD-only test
/// app need not have — hence the optional lookup. The player query is fallible
/// for the same reason, and a missing local player simply means no name to
/// filter on (see [`party_markers`]).
pub fn sync_party_markers(
    roster: Option<Res<PartyRoster>>,
    player: Query<&DisplayName, With<Player>>,
    mut markers: ResMut<MapMarkers>,
) {
    let Some(roster) = roster else {
        return;
    };
    if !roster.is_changed() {
        return;
    }
    let own_name = player.single().ok().map(|name| name.0.as_str());
    markers.0.retain(|marker| marker.kind != MarkerKind::Party);
    markers.0.extend(party_markers(&roster, own_name));
}

/// The members of the academy as [`party_markers`] has those of the party. Who is
/// offline has no sign, and the server knows no place, region 0, for who has not
/// been in the world since it started.
pub fn academy_markers(roster: &AcademyRoster, own_name: Option<&str>) -> Vec<MapMarker> {
    let members = roster.0.iter().flat_map(|academy| &academy.members);
    let others = members.filter(|member| own_name != Some(member.name.as_str()));
    let on_map = others.filter(|member| {
        let region = member.place.region;
        !member.offline && region != 0 && !region.is_dungeon()
    });
    on_map
        .map(|member| {
            let at = member.place;
            let sro = server_position_to_sro(at.region, at.x.into(), at.y.into(), at.z.into());
            MapMarker {
                kind: MarkerKind::Academy,
                name: member.shown_name.clone(),
                gx: -sro.x,
                gz: sro.z,
            }
        })
        .collect()
}

/// Rebuild the marker entries of the academy whenever its roster changes, as
/// [`sync_party_markers`] does those of the party.
pub fn sync_academy_markers(
    roster: Option<Res<AcademyRoster>>,
    player: Query<&DisplayName, With<Player>>,
    mut markers: ResMut<MapMarkers>,
) {
    let Some(roster) = roster.filter(|roster| roster.is_changed()) else {
        return;
    };
    let own_name = player.single().ok().map(|name| name.0.as_str());
    markers
        .0
        .retain(|marker| marker.kind != MarkerKind::Academy);
    markers.0.extend(academy_markers(&roster, own_name));
}

/// These NPCs as world-map markers, where the data puts them: the player may be
/// far from them. One inside a dungeon is skipped, as a party member is.
fn quest_markers(npcs: &[u32], tables: &Tables) -> Vec<MapMarker> {
    let marker = |&npc: &u32| {
        let npc = npc as i32;
        let (region, place) = tables.npc_pos.get(npc)?;
        if region.is_dungeon() {
            return None;
        }
        let row = tables.character_data.get(&npc);
        let name = row.and_then(|row| tables.text_names.name(row.name_key()?));
        let sro = server_position_to_sro(region, place.x, place.y, place.z);
        Some(MapMarker {
            kind: MarkerKind::Quest,
            name: name.unwrap_or_default().to_string(),
            gx: -sro.x,
            gz: sro.z,
        })
    };
    npcs.iter().filter_map(marker).collect()
}

/// The maps show the NPCs of the quest that is selected in the quest window, also
/// when that is closed [F OpenVSRO, e404152d5].
pub fn sync_quest_markers(
    journal: Res<QuestJournal>,
    window: Res<QuestWindowState>,
    tables: Res<Tables>,
    mut markers: ResMut<MapMarkers>,
) {
    if !journal.is_changed() && !window.is_changed() {
        return;
    }
    let quest = window.selected.and_then(|id| journal.active_quest(id));
    let npcs = quest.map(|quest| quest.target_npcs.as_slice());
    markers.0.retain(|marker| marker.kind != MarkerKind::Quest);
    let markers_of_quest = quest_markers(npcs.unwrap_or_default(), &tables);
    markers.0.extend(markers_of_quest);
}

/// Whether the map keeps itself centered on the moving player. Deliberately
/// its own resource (not a `WorldMapState` field): panning and toggling
/// mutate it every frame and must not trip the window-rebuild system's
/// change detection.
#[derive(Resource)]
pub struct WorldMapFollow(pub bool);

impl Default for WorldMapFollow {
    fn default() -> Self {
        Self(true)
    }
}

/// The player's global server-space XZ (same mirrored-X convention as the
/// minimap).
pub fn player_global_xz(origin: &WorldOrigin, transform: &Transform) -> (f32, f32) {
    let sro = origin.to_sro(transform.translation);
    (-sro.x, sro.z)
}

/// How far the arrow of one that stands as `transform` is turned on a map. The art points east,
/// and the angle in server space (0 = east, counterclockwise looking down with north up) is
/// negated, because UI rotation runs clockwise on screen (y down).
pub fn arrow_turn(transform: &Transform) -> Rot2 {
    // the model faces -Z at identity; un-mirror render X into server space
    let facing = transform.rotation * Vec3::NEG_Z;
    Rot2::radians(-facing.z.atan2(-facing.x))
}

/// Build the static location markers from the teleporter table (#71).
///
/// Idea: the world map's marker layer has always been renderable but had no
/// producer — every category the issue lists is blocked on a system we do not
/// have yet (party, quest, pets, academy) except this one, which is pure data:
/// `teleportdata.txt` already names every teleporter, its arrival region and
/// its region-local position, and we already load it as [`TeleportTable`].
/// Converting a row to the marker layer's global convention is exactly
/// [`server_position_to_sro`] followed by the minimap's `(-sro.x, sro.z)`.
///
/// Dungeon rows (region bit 15) are skipped: their coordinates are
/// dungeon-local offsets in a DOF's own frame, so they have no place on an
/// overworld map — projecting them anyway would scatter markers across
/// Jangan. Rows whose `SN_ZONE_*` key does not resolve keep the key as the
/// name rather than being dropped, so a missing string is visible instead of
/// silently costing a marker.
pub fn static_location_markers(
    teleport: &TeleportTable,
    names: &ClientTextNames,
) -> Vec<MapMarker> {
    let mut markers: Vec<MapMarker> = Vec::new();
    let mut rows: Vec<(&u32, &TeleportInfo)> = teleport.info.iter().collect();
    // HashMap order is not stable across runs; the marker list is compared in
    // tests and drawn in order, so sort by the teleporter id.
    rows.sort_by_key(|(id, _)| **id);
    for (_, info) in rows {
        if info.region.is_dungeon() {
            continue;
        }
        let sro = server_position_to_sro(
            info.region,
            info.position.x,
            info.position.y,
            info.position.z,
        );
        markers.push(MapMarker {
            kind: MarkerKind::Generic,
            name: names
                .name(&info.name_key)
                .unwrap_or(&info.name_key)
                .to_string(),
            gx: -sro.x,
            gz: sro.z,
        });
    }
    markers
}

/// Publish the static markers once the teleporter table has loaded. Runs on
/// change rather than once, because textdata arrives asynchronously and the
/// resource is empty until it does.
pub fn publish_static_location_markers(tables: Res<Tables>, mut markers: ResMut<MapMarkers>) {
    let names = &tables.text_names;
    let teleport = &tables.teleport;
    if !tables.is_changed() {
        return;
    }
    let Some(table) = teleport.table() else {
        return;
    };
    let fresh = static_location_markers(table, &names);
    // keep every dynamic marker (party/academy/quest producers push their own)
    markers.0.retain(|m| !matches!(m.kind, MarkerKind::Generic));
    markers.0.extend(fresh);
}

/// The `KeyWorldMap` shortcut, `M` unless the player rebound it.
pub(crate) const WORLD_MAP_KEY: KeyAction = KeyAction {
    option: KEY_WORLD_MAP,
};

/// The map shortcut toggles the map. Opening picks the map for the player's
/// current region: a covering city map, else the world.
pub fn toggle_world_map(
    mut pressed: MessageReader<KeyActionPressed>,
    origin: Res<WorldOrigin>,
    tables: Res<Tables>,
    dungeon: Option<Res<MinimapDungeonContext>>,
    player: Query<&Transform, With<Player>>,
    mut state: ResMut<WorldMapState>,
) {
    let worldmap = &tables.world_map;
    if !pressed.read().any(|press| press.is(WORLD_MAP_KEY)) {
        return;
    }
    if state.open {
        state.open = false;
        return;
    }
    open_for_player_region(&origin, &worldmap, &player, dungeon.as_deref(), &mut state);
}

/// Shared open path (M key and the minimap's map button). Inside a dungeon
/// (context present) the dungeon's own floor map opens — the player's floor
/// when the Dungeonmap table names it, else the region's first floor; a
/// dungeon without map data falls back to the overworld pick.
pub fn open_for_player_region(
    origin: &WorldOrigin,
    worldmap: &ClientWorldMap,
    player: &Query<&Transform, With<Player>>,
    dungeon: Option<&MinimapDungeonContext>,
    state: &mut WorldMapState,
) {
    if let Some(ctx) = dungeon {
        let def = worldmap.table().and_then(|table| {
            table
                .dungeon_floor(ctx.region_id, &ctx.floor)
                .or_else(|| table.dungeon_floors(ctx.region_id).first())
        });
        if let Some(def) = def {
            state.dungeon_map = Some((ctx.region_id, def.map_id));
            state.center_on_player = true;
            state.open = true;
            return;
        }
    }
    state.dungeon_map = None;
    let map_id = player
        .single()
        .ok()
        .and_then(|transform| {
            let (gx, gz) = player_global_xz(origin, transform);
            let rx = (gx / REGION_SIZE).floor() as i32;
            let rz = (gz / REGION_SIZE).floor() as i32;
            worldmap
                .table()
                .and_then(|table| table.city_map_for_region(rx, rz))
                .map(|map| map.id)
        })
        .unwrap_or(0);
    state.current_map = map_id;
    state.center_on_player = true;
    state.open = true;
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::assets::textdata::characterdata::{CharacterData, CharacterDataRow};
    use crate::assets::textdata::names::TextdataNames;
    use crate::assets::textdata::npcpos::NpcPositions;
    use crate::assets::textdata::teleport::Point;
    use crate::plugins::net::academy::tests::{academy, member};
    use crate::plugins::net::party::tests::{core, party_data};
    use crate::plugins::textdata::ClientCharacterData;
    use crate::plugins::textdata::ClientNpcPos;
    use packets::agent::academy::{AcademyPlace, ACADEMY_APPRENTICE};
    use packets::agent::character_data::ActiveQuest;
    use std::collections::HashMap;

    /// Drives a synthetic 0x3065 through the roster and asserts what the map
    /// layer gets out of it: one Party marker per overworld member, placed at
    /// the region-local position folded into global space.
    #[test]
    fn party_data_becomes_party_markers() {
        let mut roster = PartyRoster::default();
        // Jangan (25000 = 0x61A8 -> sector 168x97), and one member inside a
        // dungeon region (bit 15 set) that the overworld layer cannot place.
        let mut in_dungeon = core(2, "Bob", 0x8001);
        in_dungeon.position_world = None;
        roster.apply_data(&party_data(vec![core(1, "Alice", 25000), in_dungeon]));

        let markers = party_markers(&roster, None);
        assert_eq!(markers.len(), 1);
        assert_eq!(markers[0].kind, MarkerKind::Party);
        assert_eq!(markers[0].name, "Alice");
        // core()'s position is (100, 0, 200) region-local.
        assert!((markers[0].gx - (168.0 * REGION_SIZE + 100.0)).abs() < 1e-3);
        assert!((markers[0].gz - (97.0 * REGION_SIZE + 200.0)).abs() < 1e-3);
    }

    /// 0x3065 sends the whole party, so the local player is one of its members
    /// — and every surface that draws this layer draws the player itself. A
    /// party sign under your own arrow is a duplicate, which is what put a
    /// second dot on the world map.
    #[test]
    fn the_local_player_is_not_one_of_their_own_party_markers() {
        let mut roster = PartyRoster::default();
        roster.apply_data(&party_data(vec![
            core(1, "Alice", 25000),
            core(2, "Bob", 25000),
        ]));

        let names = |own| {
            party_markers(&roster, own)
                .into_iter()
                .map(|marker| marker.name)
                .collect::<Vec<_>>()
        };

        assert_eq!(names(Some("Alice")), vec!["Bob".to_string()]);
        // not knowing our own name draws one dot too many rather than
        // dropping a real member's
        assert_eq!(names(None), vec!["Alice".to_string(), "Bob".to_string()]);
        // and a name nobody in the party has changes nothing
        assert_eq!(
            names(Some("Nobody")),
            vec!["Alice".to_string(), "Bob".to_string()]
        );
    }

    /// The sync system owns only its own kind: foreign markers survive, and a
    /// stale party marker does not.
    #[test]
    fn sync_party_markers_replaces_only_party_entries() {
        let mut app = App::new();
        app.init_resource::<MapMarkers>()
            .init_resource::<PartyRoster>()
            .add_systems(Update, sync_party_markers);
        app.world_mut()
            .resource_mut::<MapMarkers>()
            .0
            .push(MapMarker {
                kind: MarkerKind::Generic,
                name: "quest".into(),
                gx: 0.0,
                gz: 0.0,
            });
        app.world_mut()
            .resource_mut::<PartyRoster>()
            .apply_data(&party_data(vec![core(1, "Alice", 25000)]));
        app.update();

        let markers = &app.world().resource::<MapMarkers>().0;
        assert_eq!(markers.len(), 2);
        assert_eq!(
            markers
                .iter()
                .filter(|m| m.kind == MarkerKind::Party)
                .count(),
            1
        );

        // Party dissolves -> the party marker goes, the generic one stays.
        app.world_mut()
            .resource_mut::<PartyRoster>()
            .apply_data(&party_data(vec![]));
        app.update();
        let markers = &app.world().resource::<MapMarkers>().0;
        assert_eq!(markers.len(), 1);
        assert_eq!(markers[0].kind, MarkerKind::Generic);
    }

    /// A sign for who is in the world on the surface, but not for the player.
    #[test]
    fn the_map_has_a_sign_for_the_members_of_the_academy_it_can_place() {
        let placed = |name: &str, region| {
            let mut member = member(1, name, ACADEMY_APPRENTICE);
            let (x, y, z) = (100, 0, 200);
            member.place = AcademyPlace {
                world: 1,
                region,
                x,
                y,
                z,
            };
            member
        };
        let mut offline = placed("Gone", 25000);
        offline.offline = true;
        let roster = AcademyRoster(Some(academy(vec![
            placed("Me", 25000),
            placed("Alice", 25000),
            placed("Deep", 0x8001),
            placed("New", 0),
            offline,
        ])));

        let markers = academy_markers(&roster, Some("Me"));
        assert_eq!(markers.len(), 1, "{markers:?}");
        assert_eq!(markers[0].kind, MarkerKind::Academy);
        assert_eq!(markers[0].name, "Alice");
        assert!((markers[0].gx - (168.0 * REGION_SIZE + 100.0)).abs() < 1e-3);
        assert!((markers[0].gz - (97.0 * REGION_SIZE + 200.0)).abs() < 1e-3);
    }

    #[test]
    fn the_maps_show_the_npcs_of_the_selected_quest() {
        let positions = concat!(
            "2003\t25000\t332.0\t0.0\t1406.0\r\n",
            "2005\t25000\t1584.0\t0.0\t1407.0\r\n",
            "15004\t-32764\t100.0\t0.0\t200.0\r\n",
        );
        let names = [
            ("SN_NPC_CH_SMITH", "Blacksmith Chulsan"),
            ("SN_NPC_CH_POTION", "Herbalist Yangyun"),
        ];
        let names = names.map(|(key, name)| (key.to_string(), name.to_string()));
        let quest = |ref_id, npcs: &[u32]| ActiveQuest {
            ref_id,
            target_npcs: npcs.to_vec(),
            ..default()
        };
        let mut app = App::new();
        app.init_resource::<QuestWindowState>()
            .insert_resource(QuestJournal {
                active: Some(vec![quest(3, &[2003, 2005, 15004, 1]), quest(5, &[2005])]),
                ..default()
            })
            .insert_resource(Tables {
                npc_pos: ClientNpcPos::from_table(NpcPositions::parse(positions).unwrap()),
                text_names: ClientTextNames::from_table(TextdataNames(names.into())),
                character_data: smith_and_herbalist(),
                ..default()
            })
            .insert_resource(MapMarkers(vec![MapMarker {
                kind: MarkerKind::Party,
                name: "Alice".into(),
                gx: 0.0,
                gz: 0.0,
            }]))
            .add_systems(Update, sync_quest_markers);

        let mut shown = |selected| {
            let mut window = app.world_mut().resource_mut::<QuestWindowState>();
            window.selected = selected;
            app.update();
            let markers = app.world().resource::<MapMarkers>().0.iter();
            let markers = markers.map(|marker| (marker.name.clone(), marker.gx, marker.gz));
            markers.collect::<Vec<_>>()
        };
        let at = |name: &str, x: f32, z: f32| {
            let (gx, gz) = (168.0 * REGION_SIZE + x, 97.0 * REGION_SIZE + z);
            (name.to_string(), gx, gz)
        };
        let alice = ("Alice".to_string(), 0.0, 0.0);
        let smith = at("Blacksmith Chulsan", 332.0, 1406.0);
        let herbalist = at("Herbalist Yangyun", 1584.0, 1407.0);
        assert_eq!(shown(None), [alice.clone()]);
        assert_eq!(shown(Some(3)), [alice.clone(), smith, herbalist.clone()]);
        assert_eq!(shown(Some(5)), [alice.clone(), herbalist]);
        assert_eq!(shown(Some(7)), [alice]);
    }

    /// Refs 2003 and 2005: codename at column 2, `SN_*` name key at column 5.
    fn smith_and_herbalist() -> ClientCharacterData {
        let row = |code: &str| {
            let mut fields = vec![String::from("0"); 105];
            fields[2] = code.to_string();
            fields[5] = format!("SN_{code}");
            crate::assets::textdata::test_row::<CharacterDataRow>(fields)
        };
        ClientCharacterData::from_table(CharacterData(
            [(2003, row("NPC_CH_SMITH")), (2005, row("NPC_CH_POTION"))]
                .into_iter()
                .collect(),
        ))
    }

    fn info(name_key: &str, region: u16, position: Point) -> TeleportInfo {
        TeleportInfo {
            codename: "TP".to_string(),
            name_key: name_key.to_string(),
            owner_ref: 0,
            region,
            position,
            radius: 1.0,
            can_be_resurrect_pos: false,
            can_goto_resurrect_pos: false,
        }
    }

    fn table(rows: Vec<(u32, TeleportInfo)>) -> TeleportTable {
        TeleportTable {
            info: rows.into_iter().collect(),
            by_owner_ref: HashMap::new(),
            links: HashMap::new(),
            buildings: HashMap::new(),
        }
    }

    /// #71: the one category that is not blocked on a missing system. A
    /// teleporter's region + region-local position becomes a marker in the
    /// map layer's global convention.
    #[test]
    fn teleporters_become_static_location_markers() {
        // region 25000 = (x 168, z 97) in the 8/7-bit split
        let region: u16 = 25000;
        let (rx, rz) = region.to_x_z();
        let markers = static_location_markers(
            &table(vec![(
                1,
                info("SN_ZONE_JANGAN", region, Point::new(100.0, 0.0, 200.0)),
            )]),
            &ClientTextNames::default(),
        );
        assert_eq!(markers.len(), 1);
        assert_eq!(markers[0].kind, MarkerKind::Generic);
        assert_eq!(markers[0].gx, rx as f32 * 1920.0 + 100.0);
        assert_eq!(markers[0].gz, rz as f32 * 1920.0 + 200.0);
        // an unresolved SN_ key stays visible as itself
        assert_eq!(markers[0].name, "SN_ZONE_JANGAN");
    }

    /// Dungeon rows carry dungeon-local offsets, not region-tiled ones, so
    /// projecting them onto the overworld map would scatter markers.
    #[test]
    fn dungeon_teleporters_are_not_projected_onto_the_world_map() {
        let dungeon: u16 = 0x8001;
        assert!(dungeon.is_dungeon());
        let markers = static_location_markers(
            &table(vec![(
                2,
                info(
                    "SN_ZONE_DUNGEON",
                    dungeon,
                    Point::new(-9000.0, 0.0, 12000.0),
                ),
            )]),
            &ClientTextNames::default(),
        );
        assert!(markers.is_empty());
    }
}
