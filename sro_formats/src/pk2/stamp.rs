//! The PK2 stamp (C-BESCHLUSS Nachtrag 2 #18): the SHA-256 over the names and
//! sizes of the archives and of every entry in their indexes. It needs the
//! indexes only, never an entry's content, so the client can take it at every
//! start instead of a pass over gigabytes; another game version still changes
//! it. `tools/data_manifest --pk2` and the client share it, so both print the
//! same hash.

use sha2::{Digest, Sha256};

/// The archives the stamp covers, in the client's asset folder.
pub const ARCHIVES: [&str; 5] = [
    "Media.pk2",
    "Map.pk2",
    "Data.pk2",
    "Music.pk2",
    "Particles.pk2",
];

/// The SHA-256 (hex) over the sorted lines `<archive> <file size>` and, for
/// every index entry (`Archive::file_sizes`), `<path> <size>`.
pub fn stamp(archives: &[(String, u64, Vec<(String, u32)>)]) -> String {
    let mut lines = Vec::new();
    for (name, len, entries) in archives {
        lines.push(format!("{name} {len}"));
        lines.extend(entries.iter().map(|(path, size)| format!("{path} {size}")));
    }
    lines.sort();
    Sha256::digest(lines.join("\n").as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_archive_of_another_size_gives_another_stamp() {
        let entries = vec![("a.txt".to_string(), 10u32)];
        let one = stamp(&[("Media.pk2".into(), 100, entries.clone())]);
        assert_eq!(one, stamp(&[("Media.pk2".into(), 100, entries.clone())]));
        assert_ne!(one, stamp(&[("Media.pk2".into(), 101, entries.clone())]));
        assert_ne!(
            one,
            stamp(&[("Media.pk2".into(), 100, vec![("a.txt".into(), 11)])])
        );
    }
}
