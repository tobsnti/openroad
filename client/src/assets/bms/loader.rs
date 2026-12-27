//! The Bevy side of `.bms`: the asset type, its loader and the mesh build.
//! The parser (`parse_bms` and the section readers) knows nothing of Bevy;
//! `BmsAsset` wraps its result so only this file names Bevy's asset traits.

use std::ops::Deref;

use bevy::asset::io::Reader;
use bevy::asset::{Asset, AssetLoader, AssetPath, Handle, LoadContext, RenderAssetUsages};
use bevy::image::Image;
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::Mesh;
use bevy::reflect::TypePath;

use crate::assets::bms::mesh::JMXVBMS;
use crate::assets::bms::{parse_bms, BmsLoaderError};
use crate::assets::texture_detail::in_folder;

/// A parsed `.bms` as a Bevy asset.
#[derive(Asset, TypePath)]
pub struct BmsAsset {
    bms: JMXVBMS,
    /// The light in a room of a dungeon, a picture that its second texture
    /// coordinates lay over the mesh.
    #[dependency]
    pub room_light: Option<Handle<Image>>,
}

impl Deref for BmsAsset {
    type Target = JMXVBMS;

    fn deref(&self) -> &JMXVBMS {
        &self.bms
    }
}

impl From<JMXVBMS> for BmsAsset {
    fn from(bms: JMXVBMS) -> Self {
        let room_light = None;
        Self { bms, room_light }
    }
}

/// Where the light of a dungeon's room is. A building outside brings such a
/// picture along too, which the client does not show.
fn room_light(bms: &JMXVBMS) -> Option<AssetPath<'static>> {
    let path = bms.vertex_data.lightmap_path.as_ref()?;
    let path = AssetPath::from(format!("data://{}", path.display()));
    in_folder(&path, "data", "prim/lightmap/dun/").then_some(path)
}

#[derive(Default, TypePath)]
pub struct BmsLoader;

impl AssetLoader for BmsLoader {
    type Asset = BmsAsset;
    type Settings = ();
    type Error = BmsLoaderError;
    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut buf = Vec::new();
        reader.read_to_end(&mut buf).await?;
        let bms = parse_bms(&buf)?;
        let room_light = room_light(&bms).map(|path| load_context.load(path));
        Ok(BmsAsset { bms, room_light })
    }

    fn extensions(&self) -> &[&str] {
        &["bms"]
    }
}

impl BmsAsset {
    /// Builds a Bevy mesh from this `.bms`.
    ///
    /// `reverse_winding` flips the triangle winding order. Every SRO resource —
    /// characters, world/map objects, equipment — is placed with a mirroring
    /// (negative-determinant) transform for the SRO -> Bevy coordinate conversion
    /// (`scale.x = -1`), which reverses the effective winding at render time and
    /// makes backface culling discard the front faces (walls disappear, character
    /// surfaces turn inside-out). Reversing the winding here compensates. The flag
    /// is derived from the placement transform's determinant via the single shared
    /// rule (`util::mesh::needs_winding_reversal`); positive-determinant placements
    /// and two-sided parts (`commands::SpawnResource`) pass `false` and keep the
    /// source order.
    ///
    /// `with_skinning` controls whether the JOINT_INDEX/JOINT_WEIGHT attributes go
    /// in, and MUST match whether the spawning entity gets a `SkinnedMesh`: Bevy
    /// specializes the render pipeline from the mesh *attributes* but picks the
    /// mesh bind group from the *entity's* skin data, so a joint-attributed mesh
    /// on an unskinned entity draws a skinned pipeline with the model-only bind
    /// group — a wgpu validation error that quits the app. Skeleton-less spawns of
    /// skinned `.bms` files (ground drops of armor, skill-object models) are the
    /// normal case, not an anomaly.
    ///
    /// `usage` decides whether the vertex data stays readable on the CPU after
    /// the GPU upload. Only pass `MAIN_WORLD` along with `RENDER_WORLD` when
    /// CPU code reads the triangles: mesh raycasts (nameplate occlusion against
    /// static map objects) silently miss a RENDER_WORLD-only mesh. Everything
    /// else should be RENDER_WORLD-only, so the main-world copy is dropped and
    /// the upload moves the buffers instead of deep-cloning them during
    /// Extract. Handle, `Assets::contains` and the AABB (`final_aabb`) all
    /// survive extraction, so the spawn caches and frustum culling keep working.
    pub fn to_mesh(
        &self,
        reverse_winding: bool,
        with_skinning: bool,
        usage: RenderAssetUsages,
    ) -> Mesh {
        let bms = self;
        let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, usage);

        let mut positions: Vec<[f32; 3]> = Vec::with_capacity(bms.vertex_data.vertices.len());
        let mut normals: Vec<[f32; 3]> = Vec::with_capacity(bms.vertex_data.vertices.len());
        let mut uv0: Vec<[f32; 2]> = Vec::with_capacity(bms.vertex_data.vertices.len());
        let mut indices = Vec::with_capacity(bms.indices.len() * 3);
        for (a, b, c) in &bms.indices {
            if reverse_winding {
                indices.extend_from_slice(&[*a, *c, *b]);
            } else {
                indices.extend_from_slice(&[*a, *b, *c]);
            }
        }

        for vertex in &bms.vertex_data.vertices {
            positions.push(vertex.position.to_array());
            normals.push(vertex.normal.to_array());
            uv0.push(vertex.uv_0.to_array());
        }

        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uv0);
        if self.room_light.is_some() {
            let uv1 = bms.vertex_data.vertices.iter();
            let uv1 = uv1.map(|vertex| vertex.uv_1.unwrap_or_default().to_array());
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, uv1.collect::<Vec<_>>());
        }

        if let Some(bone_data) = bms.bone_data.as_ref().filter(|_| with_skinning) {
            let mut joint_indices: Vec<[u16; 4]> = Vec::with_capacity(bone_data.bone_data.len());
            let mut joint_weights: Vec<[f32; 4]> = Vec::with_capacity(bone_data.bone_data.len());

            for b in &bone_data.bone_data {
                let (b1, mut w1) = if b.index1 == 0xFF {
                    (0, 0.0)
                } else {
                    (b.index1 as u16, (b.weight1 as f32 / u16::MAX as f32))
                };

                let (b2, mut w2) = if b.index2 == 0xFF {
                    (0, 0.0)
                } else {
                    (b.index2 as u16, (b.weight2 as f32 / u16::MAX as f32))
                };

                // there are some outliers which are not normalized
                //
                // `w_sum > 0.0` is the half this was missing. A vertex whose
                // two influences are both unused (`0xFF`, or a stored weight of
                // zero) sums to zero, and the normalization below then divides
                // `0.0 / 0.0` and writes **NaN** into `ATTRIBUTE_JOINT_WEIGHT`
                // — the skinning shader cannot place such a vertex, so its
                // triangles collapse and the mesh disappears. Measured over the
                // user's own install (2026-10-26, census in the report): **164
                // of 9,900,184 vertices in 6 of 20,281 `.bms`**, worst
                // `nature/china/dunghuang/reed/w_cd_reeds_l.bms` with **69 of
                // 136**. With no influence at all the honest value is the zero
                // weight the file states, not a rescaled one. SroPk2Studio
                // (MIT) guards the same division with `tot > 0.0f` — the guard
                // here is ours, their code only confirms the reading.
                let w_sum = w1 + w2;
                if w_sum > 0.0 && w_sum != 1.0 {
                    let diff = 1.0 - (w_sum);
                    let f1 = w1 / w_sum;
                    let f2 = w2 / w_sum;
                    w1 += f1 * diff;
                    w2 += f2 * diff;
                }

                joint_indices.push([b1, b2, 0, 0]);
                joint_weights.push([w1, w2, 0.0, 0.0]);
            }
            if bone_data.bone_data.len() == bms.vertex_data.vertices.len() {
                mesh.insert_attribute(
                    Mesh::ATTRIBUTE_JOINT_WEIGHT,
                    VertexAttributeValues::Float32x4(joint_weights),
                );
                mesh.insert_attribute(
                    Mesh::ATTRIBUTE_JOINT_INDEX,
                    VertexAttributeValues::Uint16x4(joint_indices),
                );
            }
        }

        mesh.insert_indices(Indices::U16(indices));

        mesh
    }
}

#[cfg(test)]
mod tests {
    use bevy::math::{Vec2, Vec3};

    use super::*;
    use crate::assets::bms::skeleton::{BoneData, MeshBones};
    use crate::assets::bms::vertex::{Vertex, VertexData};

    fn fixture(with_bones: bool) -> JMXVBMS {
        let vertices = (0..3)
            .map(|i| Vertex {
                position: Vec3::new(i as f32, 0.0, 0.0),
                normal: Vec3::Y,
                uv_0: Vec2::ZERO,
                uv_1: None,
                morphing_data: None,
                float: 0.0,
                int0: 0,
                int1: 0,
            })
            .collect::<Vec<_>>();
        let bone_data = with_bones.then(|| MeshBones {
            bones: vec!["Bone01".into()],
            bone_data: vec![
                BoneData {
                    index1: 0,
                    weight1: u16::MAX,
                    index2: 0xFF,
                    weight2: 0,
                };
                vertices.len()
            ],
        });
        JMXVBMS {
            name: "test".into(),
            vertex_data: VertexData {
                vertices,
                lightmap_path: None,
                new_vertex_data: None,
            },
            indices: vec![(0, 1, 2)],
            bounding_box: (Vec3::ZERO, Vec3::ONE),
            navmesh: None,
            material: "mat".into(),
            bone_data,
        }
    }

    /// Both influences unused is a real shape in the data — 69 of the 136
    /// vertices of `w_cd_reeds_l.bms` carry `0xFF/0xFF`. The weights have to
    /// stay the zeros the file states; before the `w_sum > 0.0` guard the
    /// normalization turned them into NaN, and a NaN-weighted vertex takes its
    /// triangles out of the picture.
    #[test]
    fn a_vertex_with_no_influence_keeps_finite_weights() {
        let mut bms = fixture(true);
        let vertex_count = bms.vertex_data.vertices.len();
        bms.bone_data = Some(MeshBones {
            bones: vec!["Bone01".into()],
            bone_data: vec![
                BoneData {
                    index1: 0xFF,
                    weight1: 0,
                    index2: 0xFF,
                    weight2: 0,
                };
                vertex_count
            ],
        });

        let mesh = BmsAsset::from(bms).to_mesh(false, true, RenderAssetUsages::default());
        let Some(VertexAttributeValues::Float32x4(weights)) =
            mesh.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT)
        else {
            panic!("a skinned mesh carries joint weights");
        };
        assert_eq!(weights.len(), vertex_count);
        for weight in weights {
            assert!(
                weight.iter().all(|w| w.is_finite()),
                "NaN weight written: {weight:?}"
            );
            assert_eq!(*weight, [0.0; 4]);
        }
    }

    #[test]
    fn joint_attributes_follow_with_skinning_flag() {
        let bms = BmsAsset::from(fixture(true));
        let skinned = bms.to_mesh(false, true, RenderAssetUsages::default());
        assert!(skinned.contains_attribute(Mesh::ATTRIBUTE_JOINT_INDEX));
        assert!(skinned.contains_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT));
        // An unskinned spawn of the same skinned .bms must not carry joint
        // attributes: the pipeline (specialized from attributes) and the bind
        // group (per-entity skin data) would disagree — wgpu validation error.
        let unskinned = bms.to_mesh(false, false, RenderAssetUsages::default());
        assert!(!unskinned.contains_attribute(Mesh::ATTRIBUTE_JOINT_INDEX));
        assert!(!unskinned.contains_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT));
    }

    /// A room of a dungeon has its light laid over it, a building outside not.
    #[test]
    fn only_a_room_brings_its_light() {
        let lit = |folder: &str| {
            let mut bms = fixture(false);
            bms.vertex_data.lightmap_path = Some(format!("Prim/LightMap/{folder}/a.ddj").into());
            for (i, vertex) in bms.vertex_data.vertices.iter_mut().enumerate() {
                vertex.uv_1 = Some(Vec2::new(0.25 * i as f32, 1.0));
            }
            bms
        };
        let room = lit("Dun");
        let path = room_light(&room).unwrap();
        assert_eq!(path.to_string(), "data://Prim/LightMap/Dun/a.ddj");
        assert_eq!(room_light(&lit("bldg")), None);
        assert_eq!(room_light(&fixture(false)), None);

        let mesh = |bms: &BmsAsset| bms.to_mesh(false, false, RenderAssetUsages::default());
        let mut room = BmsAsset::from(room);
        assert!(!mesh(&room).contains_attribute(Mesh::ATTRIBUTE_UV_1));
        room.room_light = Some(Handle::default());
        let mesh = mesh(&room);
        let Some(VertexAttributeValues::Float32x2(uv)) = mesh.attribute(Mesh::ATTRIBUTE_UV_1)
        else {
            panic!("no second texture coordinates")
        };
        assert_eq!(uv, &[[0.0, 1.0], [0.25, 1.0], [0.5, 1.0]]);
    }

    #[test]
    fn has_skinning_data_requires_per_vertex_bone_data() {
        assert!(fixture(true).has_skinning_data());
        assert!(!fixture(false).has_skinning_data());
        let mut truncated = fixture(true);
        truncated.bone_data.as_mut().unwrap().bone_data.pop();
        assert!(!truncated.has_skinning_data());
    }
}

#[cfg(test)]
mod corpus_tests {
    use std::path::PathBuf;

    use bevy::asset::io::AssetReader;
    use bevy_pk2::prelude::Archive;
    use futures::AsyncReadExt;

    use crate::assets::bms::navmesh::BmsNavMesh;
    use crate::assets::bms::parse_bms;

    /// Parses every `.bms` inside the real game's Data.pk2 and sanity-checks
    /// all nav mesh indices. Needs `SRO_PK2_PATH` pointing at a directory with
    /// Data.pk2 (same variable the client uses); skips silently otherwise, so
    /// CI without game data stays green.
    #[test]
    fn parse_all_bms_navmeshes_from_data_pk2() {
        let Some(dir) = std::env::var_os("SRO_PK2_PATH") else {
            eprintln!("SRO_PK2_PATH not set; skipping .bms nav mesh verification");
            return;
        };
        let data_pk2 = PathBuf::from(dir).join("Data.pk2");
        if !data_pk2.exists() {
            eprintln!("{} not found; skipping", data_pk2.display());
            return;
        }

        let archive = Archive::configured(&data_pk2);
        let mut paths: Vec<PathBuf> = archive
            .root
            .get_all_entries()
            .into_iter()
            .filter(|(path, entry)| {
                entry.is_file()
                    && path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("bms"))
            })
            .map(|(path, _)| path)
            .collect();
        paths.sort();

        let mut parsed = 0_usize;
        let mut with_navmesh = 0_usize;
        let mut failures: Vec<(PathBuf, String)> = Vec::new();
        let mut panicked: Vec<PathBuf> = Vec::new();

        for path in &paths {
            let bytes = futures::executor::block_on(async {
                let mut reader = AssetReader::read(&archive, path)
                    .await
                    .map_err(|e| e.to_string())?;
                let mut buf = Vec::new();
                reader
                    .read_to_end(&mut buf)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok::<_, String>(buf)
            });
            let bytes = match bytes {
                Ok(bytes) => bytes,
                Err(e) => {
                    failures.push((path.clone(), format!("read failed: {e}")));
                    continue;
                }
            };

            // The loader must never panic on file input — the `catch_unwind`
            // stays as the assertion for that, not as a workaround.
            match std::panic::catch_unwind(|| parse_bms(&bytes)) {
                Err(_) => panicked.push(path.clone()),
                Ok(Err(e)) => failures.push((path.clone(), e.to_string())),
                Ok(Ok(bms)) => {
                    parsed += 1;
                    if let Some(nav) = &bms.navmesh {
                        with_navmesh += 1;
                        if let Err(e) = check_navmesh(nav) {
                            failures.push((path.clone(), e));
                        }
                    }
                }
            }
        }

        println!(
            "parsed {parsed}/{} .bms files, {with_navmesh} with nav mesh section",
            paths.len()
        );
        assert!(
            !paths.is_empty(),
            "no .bms entries found in {}",
            data_pk2.display()
        );
        assert!(
            with_navmesh > 0,
            "no nav meshes parsed at all — navmesh_offset/nav_flag handling is likely wrong"
        );
        assert!(
            panicked.is_empty(),
            "the loader must return Err on malformed input, never panic — {} panicked: {:#?}",
            panicked.len(),
            &panicked[..panicked.len().min(5)]
        );
        // Three files in the user's Data.pk2 have every offset shifted,
        // VertexOffset included, so the vertex section itself is unreachable
        // from the header and the skin-anchored correction has nothing to
        // measure against. They are rejected cleanly rather than recovered.
        const UNRECOVERABLE: [&str; 3] = [
            "avatar_m_ghost_captain_part2.bms",
            "avatar_w_2012_new_devil_wing_part1.bms",
            "avatar_w_2012_new_devil_wing_part2.bms",
        ];
        let unexpected: Vec<_> = failures
            .iter()
            .filter(|(path, _)| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                !UNRECOVERABLE.contains(&name.as_ref())
            })
            .collect();
        assert!(
            unexpected.is_empty(),
            "{} of {} .bms files failed unexpectedly, first few: {:#?}",
            unexpected.len(),
            paths.len(),
            &unexpected[..unexpected.len().min(5)]
        );
    }

    /// Diagnostic: where does the `0x400` second-UV vertex flag actually
    /// occur across Data.pk2, and do any *item* meshes (weapons) carry it?
    /// Gates the UV2-basis alchemy-streak mode (gap #10 in
    /// docs/rendering-mobile-shader-comparison.md): the mobile port pans its
    /// enhancement glow along the weapon's second UV set, but our format doc
    /// (docs/formats/bms-jmxvbms.md) names the flag `LightMapUV` with a
    /// trailing lightmap path — i.e. static world geometry, not items. For
    /// every flagged mesh this samples the UV2 value range (a per-mesh 0..1
    /// parameterization would be usable; a world-atlas spread would not) and
    /// the lightmap path. Run:
    /// cargo test -p client probe_bms_uv2_census -- --ignored --nocapture
    #[test]
    #[ignore = "diagnostic; needs real assets/Data.pk2"]
    fn probe_bms_uv2_census() {
        use std::collections::BTreeMap;
        use std::io::Cursor;

        use crate::assets::bms::header::Header;
        use crate::assets::bms::vertex::VertexData;

        let archive = Archive::configured(&PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../assets/Data.pk2"
        )));
        let mut paths: Vec<PathBuf> = archive
            .root
            .get_all_entries()
            .into_iter()
            .filter(|(path, entry)| {
                entry.is_file()
                    && path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("bms"))
            })
            .map(|(path, _)| path)
            .collect();
        paths.sort();

        let mut failures = 0u32;
        // path prefix (first three components, lowercased) → (meshes, 0x400 hits)
        let mut by_prefix: BTreeMap<String, (u32, u32)> = BTreeMap::new();
        let mut flag_histogram: BTreeMap<u32, u32> = BTreeMap::new();
        let mut hit_details: Vec<String> = Vec::new();
        let mut hits = 0u32;
        let mut item_hits = 0u32;

        for path in &paths {
            let Some(bytes) = archive.read_file_bytes(path) else {
                failures += 1;
                continue;
            };
            // header + (for flagged meshes) vertex data; malformed files
            // report an error and are counted as failures
            let parsed = std::panic::catch_unwind(|| {
                let mut cursor = Cursor::new(bytes.as_slice());
                cursor.set_position(12);
                let header = Header::read(&mut cursor).ok()?;
                let detail = if header.vertex_flag & 0x400 != 0 {
                    cursor.set_position(header.vertex_offset as u64);
                    let vertex_data = VertexData::from(&mut cursor, header.vertex_flag).ok()?;
                    let mut min = bevy::math::Vec2::MAX;
                    let mut max = bevy::math::Vec2::MIN;
                    for v in &vertex_data.vertices {
                        if let Some(uv) = v.uv_1 {
                            min = min.min(uv);
                            max = max.max(uv);
                        }
                    }
                    Some(format!(
                        "{} vertices, uv2 range ({:.3},{:.3})..({:.3},{:.3}), lightmap {:?}",
                        vertex_data.vertices.len(),
                        min.x,
                        min.y,
                        max.x,
                        max.y,
                        vertex_data.lightmap_path
                    ))
                } else {
                    None
                };
                Some((header.vertex_flag, detail))
            });
            let Ok(Some((vertex_flag, detail))) = parsed else {
                failures += 1;
                continue;
            };

            let prefix: String = path
                .iter()
                .take(3)
                .map(|c| c.to_string_lossy().to_ascii_lowercase())
                .collect::<Vec<_>>()
                .join("/");
            let is_item = prefix.starts_with("res/item");
            let entry = by_prefix.entry(prefix).or_default();
            entry.0 += 1;
            *flag_histogram.entry(vertex_flag).or_default() += 1;
            if let Some(detail) = detail {
                entry.1 += 1;
                hits += 1;
                if is_item {
                    item_hits += 1;
                }
                if hit_details.len() < 30 || is_item {
                    hit_details.push(format!("{}: {detail}", path.display()));
                }
            }
        }

        println!(
            "{} .bms files, {failures} unreadable/unparseable, {hits} with flag 0x400 \
             ({item_hits} under res/item)",
            paths.len()
        );
        println!("vertex_flag histogram:");
        for (flag, count) in &flag_histogram {
            println!("  0x{flag:04x}: {count}");
        }
        println!("meshes / 0x400 hits by prefix:");
        for (prefix, (total, flagged)) in &by_prefix {
            println!("  {prefix}: {total} meshes, {flagged} with uv2");
        }
        for d in &hit_details {
            println!("uv2 hit: {d}");
        }
    }

    /// All indices a nav mesh stores must point inside its own arrays.
    fn check_navmesh(nav: &BmsNavMesh) -> Result<(), String> {
        let vertex_count = nav.vertices.len();
        for (i, cell) in nav.cells.iter().enumerate() {
            for v in cell.vertices {
                if v as usize >= vertex_count {
                    return Err(format!(
                        "cell {i}: vertex index {v} out of range ({vertex_count} vertices)"
                    ));
                }
            }
        }
        for (kind, edges) in [
            ("outline", &nav.outline_edges),
            ("inline", &nav.inline_edges),
        ] {
            for (i, edge) in edges.iter().enumerate() {
                if edge.src_vertex as usize >= vertex_count
                    || edge.dst_vertex as usize >= vertex_count
                {
                    return Err(format!("{kind} edge {i}: vertex index out of range"));
                }
                for cell in [edge.src_cell, edge.dst_cell] {
                    if cell != u16::MAX && cell as usize >= nav.cells.len() {
                        return Err(format!(
                            "{kind} edge {i}: cell index {cell} out of range ({} cells)",
                            nav.cells.len()
                        ));
                    }
                }
            }
        }
        let grid = &nav.outline_lookup;
        if grid.cells.len() != (grid.width * grid.height) as usize {
            return Err(format!(
                "outline grid has {} cells, expected {}x{}",
                grid.cells.len(),
                grid.width,
                grid.height
            ));
        }
        for (i, cell) in grid.cells.iter().enumerate() {
            for &outline in cell {
                if outline as usize >= nav.outline_edges.len() {
                    return Err(format!(
                        "grid cell {i}: outline index {outline} out of range ({} outline edges)",
                        nav.outline_edges.len()
                    ));
                }
            }
        }
        Ok(())
    }
}
