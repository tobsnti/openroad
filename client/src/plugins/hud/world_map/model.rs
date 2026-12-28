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
//! the academy from its [`AcademyRoster`] and [`sync_quest_markers`] its quest
//! pins from the net-side [`QuestMarks`], while a union roster has no client
//! state yet.

use bevy::prelude::*;

use crate::assets::textdata::teleport::{TeleportInfo, TeleportTable};
use crate::plugins::hud::chat::model::ChatState;
use crate::plugins::hud::minimap::MinimapDungeonContext;
use crate::plugins::map::terrain::REGION_SIZE;
use crate::plugins::net::academy::AcademyRoster;
use crate::plugins::net::entities::{DisplayName, NetworkEntities};
use crate::plugins::net::party::PartyRoster;
use crate::plugins::net::quest::{QuestMarkTarget, QuestMarks};
use crate::plugins::player::Player;
use crate::plugins::settings::keymap::KEY_WORLD_MAP;
use crate::plugins::settings::options::GameOptions;
use crate::plugins::textdata::{authored_npc_name, ClientTextNames, ClientWorldMap, Tables};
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
    /// A server-placed quest mark (`0x30D6`), fed from
    /// [`QuestMarks`] by [`sync_quest_markers`].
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

/// Server-placed quest marks as world-map markers.
///
/// Idea: the wire gives the mark's *target spawn record*, not a quest (see
/// [`QuestMarks`]), so the position is exact and the label is whatever the
/// client can find out about that target. Two sources, in this order:
///
/// 1. the **spawned** entity's [`DisplayName`], joined through the unique-id
///    index — that is the name the server itself used, so it wins;
/// 2. otherwise the player's **own tables**, keyed by the mark's position
///    (`textdata::authored_npc_name`). This is the one that matters in
///    practice: a quest mark points at an NPC the player has usually never
///    been near, so there is no spawned entity to ask.
///
/// There is no third source. The body carries no quest id (measured —
/// `packets::agent::quest::QuestMarkAdd`), so no quest name exists, and the
/// four mark states have **no string in the player's data** either: nothing in
/// `textuisystem.txt` names New / Open / Complete / Hard. Writing those four
/// words here would be our prose and a copy out of a no-license source at the
/// same time, so a target neither route resolves keeps an empty label — the
/// pin still draws, because the position is what a map is for and the label is
/// only a hover tooltip.
///
/// Dungeon marks are skipped for the same reason a party member in a dungeon
/// is: their coordinates live in the dungeon's own frame (`region & 0x8000`),
/// which no overworld map can place.
///
/// Sorted by mark handle — the handle is monotonic, so this is placement
/// order, and `QuestMarks` is a map whose iteration order is not stable.
pub fn quest_markers(
    marks: &QuestMarks,
    name_of: impl Fn(&QuestMarkTarget) -> Option<String>,
) -> Vec<MapMarker> {
    let mut handles: Vec<(&u32, &QuestMarkTarget)> = marks.0.iter().collect();
    handles.sort_by_key(|(handle, _)| **handle);
    handles
        .into_iter()
        .filter(|(_, target)| !target.region.is_dungeon())
        .map(|(_, target)| {
            let sro = server_position_to_sro(
                target.region,
                target.x as f32,
                // Truncated toward zero by the server, so a target below zero
                // arrives wrapped; the map discards height anyway.
                target.y as i32 as f32,
                target.z as f32,
            );
            MapMarker {
                kind: MarkerKind::Quest,
                name: name_of(target).unwrap_or_default(),
                gx: -sro.x,
                gz: sro.z,
            }
        })
        .collect()
}

/// Rebuild the quest entries whenever the server's mark set changes.
///
/// The marks and the unique-id index live in the networking plugin, which a
/// HUD-only test app need not have — hence the optional lookups, the same way
/// [`sync_party_markers`] takes its roster.
pub fn sync_quest_markers(
    marks: Option<Res<QuestMarks>>,
    index: Option<Res<NetworkEntities>>,
    named: Query<&DisplayName>,
    tables: Res<Tables>,
    mut markers: ResMut<MapMarkers>,
) {
    let characters = &tables.character_data;
    let text_names = &tables.text_names;
    let positions = &tables.npc_pos;
    let Some(marks) = marks else {
        return;
    };
    if !marks.is_changed() {
        return;
    }
    let name_of = |target: &QuestMarkTarget| {
        index
            .as_ref()
            .zip(target.target_unique_id)
            .and_then(|(index, unique_id)| index.get(unique_id))
            .and_then(|entity| named.get(entity).ok())
            .map(|name| name.0.clone())
            .or_else(|| {
                authored_npc_name(
                    &positions,
                    &characters,
                    &text_names,
                    target.region,
                    target.x as f32,
                    target.z as f32,
                )
            })
    };
    markers.0.retain(|marker| marker.kind != MarkerKind::Quest);
    markers.0.extend(quest_markers(&marks, name_of));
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

/// Toggle with M (unless the chat input is capturing keys). Opening picks the
/// map for the player's current region: a covering city map, else the world.
pub fn toggle_world_map(
    keys: Res<ButtonInput<KeyCode>>,
    chat: Res<ChatState>,
    options: Res<GameOptions>,
    origin: Res<WorldOrigin>,
    tables: Res<Tables>,
    dungeon: Option<Res<MinimapDungeonContext>>,
    player: Query<&Transform, With<Player>>,
    mut state: ResMut<WorldMapState>,
) {
    let worldmap = &tables.world_map;
    // Rebindable via the Key Map tab; M by default.
    let Some(key) = options.key_for(KEY_WORLD_MAP) else {
        return;
    };
    if !keys.just_pressed(key) || chat.input_open {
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
    use crate::plugins::net::entities::NetworkId;
    use crate::plugins::net::party::tests::{core, party_data};
    use crate::plugins::net::quest::{on_quest_mark_add, on_quest_mark_remove};
    use crate::plugins::textdata::ClientCharacterData;
    use crate::plugins::textdata::ClientNpcPos;
    use packets::agent::academy::{AcademyPlace, ACADEMY_APPRENTICE};
    use packets::agent::quest::{QuestMarkAdd, QuestMarkRemove, QUEST_MARK_NEW};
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

    /// The captured `0x30D6` of 2026-08-10T18:19:22.552Z: region 25000, the
    /// target's position truncated to (1584, 0, 1407), target unique id 243.
    /// The fold must put it at the same global point a party member at those
    /// region-local coordinates gets, and label it with what the client knows
    /// about entity 243 — nothing, when it has never been spawned.
    #[test]
    fn quest_marks_become_quest_markers() {
        let mut marks = QuestMarks::default();
        marks.0.insert(
            0x52e647e8,
            QuestMarkTarget {
                region: 25000,
                x: 1584,
                y: 0,
                z: 1407,
                target_unique_id: Some(243),
            },
        );
        // and one inside a dungeon (bit 15), whose coordinates no overworld
        // map can place
        marks.0.insert(
            0x52e647e9,
            QuestMarkTarget {
                region: 0x8001,
                x: 10,
                y: 0,
                z: 20,
                target_unique_id: Some(7),
            },
        );

        let markers = quest_markers(&marks, |target| {
            (target.target_unique_id == Some(243)).then(|| "Smith".to_string())
        });
        assert_eq!(markers.len(), 1);
        assert_eq!(markers[0].kind, MarkerKind::Quest);
        assert_eq!(markers[0].name, "Smith");
        assert!((markers[0].gx - (168.0 * REGION_SIZE + 1584.0)).abs() < 1e-3);
        assert!((markers[0].gz - (97.0 * REGION_SIZE + 1407.0)).abs() < 1e-3);

        // an unknown target still draws; the label is only a hover tooltip
        let unlabelled = quest_markers(&marks, |_| None);
        assert_eq!(unlabelled.len(), 1);
        assert_eq!(unlabelled[0].name, "");
    }

    /// The whole path the client was missing, driven by the two packets and
    /// nothing else: `0x30D6` puts a pin on the map layer, `0x30D7` takes it
    /// off again, and neither touches a marker of another kind.
    #[test]
    fn a_quest_mark_packet_adds_a_map_marker_and_its_removal_takes_it_away() {
        let mut app = App::new();
        app.add_message::<QuestMarkAdd>()
            .add_message::<QuestMarkRemove>()
            .init_resource::<QuestMarks>()
            .init_resource::<MapMarkers>()
            .init_resource::<NetworkEntities>()
            .init_resource::<Tables>()
            .add_systems(
                Update,
                (on_quest_mark_add, on_quest_mark_remove, sync_quest_markers).chain(),
            );
        app.world_mut()
            .resource_mut::<MapMarkers>()
            .0
            .push(MapMarker {
                kind: MarkerKind::Party,
                name: "Alice".into(),
                gx: 0.0,
                gz: 0.0,
            });
        // the target of mark 0x52e647e8 is spawned, so the pin gets its name
        app.world_mut()
            .spawn((NetworkId(243), DisplayName("Smith".to_string())));

        app.world_mut().write_message(QuestMarkAdd {
            mark_id: 0x52e647e8,
            flags: 0x82,
            mark: QUEST_MARK_NEW,
            region: 25000,
            x: 1584,
            y: 0,
            z: 1407,
            target_unique_id: Some(243),
        });
        app.update();

        let markers = &app.world().resource::<MapMarkers>().0;
        assert_eq!(markers.len(), 2, "the party marker survives");
        let quest: Vec<&MapMarker> = markers
            .iter()
            .filter(|m| m.kind == MarkerKind::Quest)
            .collect();
        assert_eq!(quest.len(), 1);
        assert_eq!(quest[0].name, "Smith");
        assert!((quest[0].gx - (168.0 * REGION_SIZE + 1584.0)).abs() < 1e-3);

        app.world_mut().write_message(QuestMarkRemove {
            mark_id: 0x52e647e8,
        });
        app.update();

        let markers = &app.world().resource::<MapMarkers>().0;
        assert_eq!(markers.len(), 1);
        assert_eq!(markers[0].kind, MarkerKind::Party);
    }

    /// The order of the two name sources, which is the one rule that could
    /// invert without a compile error: the server's own name wins for a
    /// *spawned* target, and the player's own tables answer for a target that
    /// was never spawned — the normal case for a quest mark, which points at
    /// an NPC far from the player.
    ///
    /// Both halves run through the real system, with literal rows of the three
    /// tables the chain joins (`npcpos.txt`, `characterdata_5000.txt`,
    /// `textdata_object.txt`) for refs 2003 and 2005.
    #[test]
    fn a_spawned_target_keeps_the_servers_name_and_the_tables_answer_for_the_rest() {
        let mut app = App::new();
        app.init_resource::<QuestMarks>()
            .init_resource::<MapMarkers>()
            .init_resource::<NetworkEntities>()
            .insert_resource(Tables {
                npc_pos: ClientNpcPos::from_table(
                    NpcPositions::parse(concat!(
                        "2003\t25000\t332.73001\t0.0\t1406.7\r\n",
                        "2005\t25000\t1584.08\t0.0\t1407.29\r\n",
                    ))
                    .unwrap(),
                ),
                text_names: ClientTextNames::from_table(TextdataNames(
                    [
                        (
                            "SN_NPC_CH_SMITH".to_string(),
                            "Blacksmith Chulsan".to_string(),
                        ),
                        (
                            "SN_NPC_CH_POTION".to_string(),
                            "Herbalist Yangyun".to_string(),
                        ),
                    ]
                    .into_iter()
                    .collect(),
                )),
                character_data: char_data_for_chain(),
                ..Default::default()
            })
            .add_systems(Update, sync_quest_markers);

        // mark 1's target is spawned and the server called it something else
        app.world_mut()
            .spawn((NetworkId(55), DisplayName("Chulsan the Second".to_string())));
        {
            let mut marks = app.world_mut().resource_mut::<QuestMarks>();
            marks.0.insert(
                1,
                QuestMarkTarget {
                    region: 25000,
                    x: 332,
                    y: 0,
                    z: 1406,
                    target_unique_id: Some(55),
                },
            );
            // mark 2's target was never spawned
            marks.0.insert(
                2,
                QuestMarkTarget {
                    region: 25000,
                    x: 1584,
                    y: 0,
                    z: 1407,
                    target_unique_id: Some(243),
                },
            );
        }
        app.update();

        let names: Vec<String> = app
            .world()
            .resource::<MapMarkers>()
            .0
            .iter()
            .filter(|marker| marker.kind == MarkerKind::Quest)
            .map(|marker| marker.name.clone())
            .collect();
        // sorted by mark handle, so mark 1 then mark 2
        assert_eq!(
            names,
            vec![
                "Chulsan the Second".to_string(),
                "Herbalist Yangyun".to_string()
            ]
        );
    }

    /// The two characterdata rows the chain test joins: codename at column 2,
    /// `SN_*` name key at column 5.
    fn char_data_for_chain() -> ClientCharacterData {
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
