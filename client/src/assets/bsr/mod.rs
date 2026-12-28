//! `.bsr` resources. The parser lives in `sro_formats::bsr`; this module adds
//! the Bevy side (`SroResource`, `BsrLoaderV2`) and keeps the old paths
//! (`assets::bsr::bsr::parse_bsr`, `assets::bsr::collision_mesh`) working.

pub use sro_formats::bsr;
pub use sro_formats::bsr::collision_mesh;
pub mod loader;
pub mod resource;

/// Diagnostics over the real `Data.pk2`. They stay in the client because they
/// open the archive through `bevy_pk2`'s asset reader.
#[cfg(test)]
mod probes {
    use std::io::Cursor;
    use std::path::PathBuf;

    use sro_formats::buf_ext::BufExt;

    use super::bsr::*;

    /// Diagnostic: census of every EnvMap ModData payload across all `.bsr`
    /// in Data.pk2 — does any field vary per resource enough to drive a
    /// per-item sheen tint/metallicity? (Gap #3 in
    /// docs/rendering-mobile-shader-comparison.md: the mobile port carries a
    /// per-material `_MetalColor`; our TFACTOR is a constant because the
    /// sampled ModData floats never deviated from 0.5 — this measures the
    /// whole corpus instead of a sample.) `envmap_mod_alpha_test` validates
    /// Float0 and then discards it; this dumps the distribution of Float0
    /// and the payload dwords at +8..+36, grouped by resource path prefix.
    /// Run:
    /// cargo test -p client probe_envmap_moddata_census -- --ignored --nocapture
    #[test]
    #[ignore = "diagnostic; needs real assets/Data.pk2"]
    fn probe_envmap_moddata_census() {
        use std::collections::BTreeMap;

        let archive = bevy_pk2::prelude::Archive::configured(&PathBuf::from(concat!(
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
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("bsr"))
            })
            .map(|(path, _)| path)
            .collect();
        paths.sort();

        let mut resources = 0u64;
        let mut with_envmap = 0u64;
        let mut header_failures = 0u64;
        // f32 bit patterns → count, so exact values (not lossy prints) are
        // compared; offsets are relative to the entry's tag dword
        let mut float0: BTreeMap<u32, u64> = BTreeMap::new();
        const DWORD_OFFSETS: [usize; 8] = [8, 12, 16, 20, 24, 28, 32, 36];
        let mut dwords: Vec<BTreeMap<u32, u64>> = vec![BTreeMap::new(); DWORD_OFFSETS.len()];
        // path prefix (first three components, lowercased) → Float0 histogram
        let mut per_prefix: BTreeMap<String, BTreeMap<u32, u64>> = BTreeMap::new();
        let mut nondefault_samples: Vec<String> = Vec::new();

        for path in &paths {
            let Some(data) = archive.read_file_bytes(path) else {
                continue;
            };
            let Ok(header) = std::panic::catch_unwind(|| {
                let mut cursor = Cursor::new(data.as_slice());
                let _sig = cursor.get_fixed_size_string(12);
                ResourceHeader::from(&mut cursor)
            }) else {
                header_failures += 1;
                continue;
            };
            let palette = header.mod_palette_offset as usize;
            if palette >= data.len() {
                continue;
            }
            resources += 1;
            let region = &data[palette..];
            let read_u32 = |pos: usize| -> Option<u32> {
                region
                    .get(pos..pos + 4)
                    .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
            };

            // Same validated scan as `envmap_mod_alpha_test`, but collecting
            // every hit's payload instead of returning the alpha-test bit of
            // the first one.
            let set_headers = scan_mod_set_headers(region);
            let mut hits: Vec<usize> = Vec::new();
            let mut search = 0usize;
            while let Some(rel) = region
                .get(search..)
                .and_then(|r| r.windows(7).position(|w| w == b"ambient"))
            {
                let name_pos = search + rel;
                search = name_pos + 1;
                let Some(hdr) = name_pos.checked_sub(12) else {
                    continue;
                };
                if read_u32(hdr) != Some(2) || read_u32(hdr + 8) != Some(7) {
                    continue;
                }
                if !matches!(read_u32(name_pos + 7), Some(1..=16)) {
                    continue;
                }
                let first_mod = name_pos + 7 + 4;
                let end = set_headers
                    .iter()
                    .map(|(pos, ..)| *pos)
                    .find(|pos| *pos > name_pos)
                    .unwrap_or(region.len());
                let mut pos = first_mod;
                while pos + 8 <= end {
                    let valid = (|| {
                        if read_u32(pos)? != MOD_DATA_ENVMAP {
                            return None;
                        }
                        let strength =
                            f32::from_le_bytes(region.get(pos + 4..pos + 8)?.try_into().unwrap());
                        if !(0.0..=1.0).contains(&strength) {
                            return None;
                        }
                        if read_u32(pos + 8).is_some_and(|v| v > 8)
                            || read_u32(pos + 12).is_some_and(|v| v >= 0x10000)
                            || read_u32(pos + 16).is_some_and(|v| !(-1..=63).contains(&(v as i32)))
                            || read_u32(pos + 20).is_some_and(|v| v != 0)
                        {
                            return None;
                        }
                        Some(())
                    })();
                    if valid.is_some() {
                        hits.push(pos);
                    }
                    pos += 1;
                }
            }

            if hits.is_empty() {
                continue;
            }
            with_envmap += 1;
            let prefix: String = path
                .iter()
                .take(3)
                .map(|c| c.to_string_lossy().to_ascii_lowercase())
                .collect::<Vec<_>>()
                .join("/");
            for pos in hits {
                let f0_bits = read_u32(pos + 4).unwrap_or(0);
                *float0.entry(f0_bits).or_default() += 1;
                *per_prefix
                    .entry(prefix.clone())
                    .or_default()
                    .entry(f0_bits)
                    .or_default() += 1;
                if f32::from_bits(f0_bits) != 0.5 && nondefault_samples.len() < 20 {
                    nondefault_samples.push(format!(
                        "{}: Float0 = {}",
                        path.display(),
                        f32::from_bits(f0_bits)
                    ));
                }
                for (slot, offset) in DWORD_OFFSETS.iter().enumerate() {
                    if let Some(v) = read_u32(pos + offset) {
                        *dwords[slot].entry(v).or_default() += 1;
                    }
                }
            }
        }

        println!(
            "{} .bsr files, {resources} with a mod palette, {with_envmap} with EnvMap, \
             {header_failures} header parse failures",
            paths.len()
        );
        println!("Float0 distribution:");
        for (bits, count) in &float0 {
            println!("  {} (0x{bits:08x}): {count}", f32::from_bits(*bits));
        }
        for (slot, offset) in DWORD_OFFSETS.iter().enumerate() {
            let histogram = &dwords[slot];
            print!("payload dword +{offset}: {} distinct —", histogram.len());
            for (v, count) in histogram.iter().take(8) {
                print!(" 0x{v:x} (f32 {}) x{count};", f32::from_bits(*v));
            }
            println!("{}", if histogram.len() > 8 { " …" } else { "" });
        }
        println!("Float0 by path prefix:");
        for (prefix, histogram) in &per_prefix {
            let total: u64 = histogram.values().sum();
            let values: Vec<String> = histogram
                .iter()
                .map(|(bits, count)| format!("{} x{count}", f32::from_bits(*bits)))
                .collect();
            println!("  {prefix}: {total} entries — {}", values.join(", "));
        }
        for s in &nondefault_samples {
            println!("non-0.5 sample: {s}");
        }
    }
}
