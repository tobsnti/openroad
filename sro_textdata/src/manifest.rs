//! The data manifest (C-BESCHLUSS E-06): the SHA-256 and size of every file of
//! a data folder, written by `tools/data_manifest` to `manifest.json` **next
//! to** the folder (never inside it, so that the manifest does not list
//! itself). The server checks its textdata against it before it starts and
//! refuses to start when a listed file is missing or changed; one scan here
//! keeps the tool and the server on the same hash. Names beginning with `.`
//! are no data (`.DS_Store`, which Finder leaves in every folder it opens):
//! the scan skips them, so opening the folder does not stop the server.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub struct Manifest {
    pub version: u32,
    /// The game version the folder is from, as the writer named it.
    pub fassung: String,
    pub files: BTreeMap<String, FileEntry>,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
pub struct FileEntry {
    pub sha256: String,
    pub size: u64,
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hash_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

/// Every file under `dir`, keyed by its path relative to `dir` with `/`;
/// names beginning with `.` (files and folders) are left out. A link counts as
/// what it points to, and one that points nowhere is an error: the server reads
/// through links, so a file left out here would go unchecked.
pub fn scan(dir: &Path) -> io::Result<BTreeMap<String, FileEntry>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, FileEntry>) -> io::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            if path
                .file_name()
                .is_some_and(|n| n.as_encoded_bytes().starts_with(b"."))
            {
                continue;
            }
            let kind = std::fs::metadata(&path)
                .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
            if kind.is_dir() {
                walk(root, &path, out)?;
            } else if kind.is_file() {
                let rel = path.strip_prefix(root).expect("below the root");
                let rel = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/");
                out.insert(
                    rel,
                    FileEntry {
                        sha256: hash_file(&path)?,
                        size: kind.len(),
                    },
                );
            }
        }
        Ok(())
    }
    let mut files = BTreeMap::new();
    walk(dir, dir, &mut files)?;
    Ok(files)
}

/// `<parent of dir>/manifest.json`.
pub fn path(dir: &Path) -> io::Result<PathBuf> {
    let dir = dir.canonicalize()?;
    let parent = dir
        .parent()
        .ok_or_else(|| io::Error::other("the folder has no parent"))?;
    Ok(parent.join("manifest.json"))
}

/// The files of the manifest that are missing or changed, one line per file.
pub fn differences(
    expected: &BTreeMap<String, FileEntry>,
    found: &BTreeMap<String, FileEntry>,
) -> Vec<String> {
    let short = |e: &FileEntry| e.sha256[..8].to_string();
    let mut out = Vec::new();
    for (path, want) in expected {
        match found.get(path) {
            None => out.push(format!("{path}: expected {}, missing", short(want))),
            Some(have) if have.sha256 != want.sha256 => out.push(format!(
                "{path}: expected {}, found {}",
                short(want),
                short(have)
            )),
            Some(_) => {}
        }
    }
    out
}

/// Writes the manifest of `dir` next to it; returns where.
pub fn write(dir: &Path, fassung: &str) -> Result<(PathBuf, Manifest), String> {
    let files = scan(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let file = path(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let manifest = Manifest {
        version: 1,
        fassung: fassung.to_string(),
        files,
    };
    let text = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    std::fs::write(&file, text + "\n").map_err(|e| format!("{}: {e}", file.display()))?;
    Ok((file, manifest))
}

/// The outcome of [`check`].
#[derive(Debug, PartialEq)]
pub struct Check {
    /// The `manifest=` field of the data stamp, as `scripts/stamp.py` writes it:
    /// the first eight characters of the SHA-256 of `manifest.json`, and
    /// `+ungelistet:<n>` with `n` files in [`Check::extra`]. A run with that is
    /// no evidence, like one without a manifest (C-BESCHLUSS E-11).
    pub stamp: String,
    pub files: usize,
    /// One line per listed file that is missing or changed; empty when the
    /// folder matches.
    pub differences: Vec<String>,
    /// The files the manifest does not list, so nothing checks them. The server
    /// reads those it knows by name.
    pub extra: Vec<String>,
}

/// `dir` against the manifest next to it; `None` when there is none.
pub fn check(dir: &Path) -> Result<Option<Check>, String> {
    let file = path(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let text = match std::fs::read(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    let manifest: Manifest =
        serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    let found = scan(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let listed = |path: &&String| manifest.files.contains_key(*path);
    let extra: Vec<String> = found.keys().filter(|p| !listed(p)).cloned().collect();
    let mut stamp = hex(&Sha256::digest(&text))[..8].to_string();
    if !extra.is_empty() {
        stamp += &format!("+ungelistet:{}", extra.len());
    }
    Ok(Some(Check {
        stamp,
        files: found.len(),
        differences: differences(&manifest.files, &found),
        extra,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("manifest_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let data = root.join("data");
        std::fs::create_dir_all(data.join("sub")).unwrap();
        std::fs::write(data.join("a.txt"), "one").unwrap();
        std::fs::write(data.join("sub/b.txt"), "two").unwrap();
        (root, data)
    }

    #[test]
    fn the_manifest_lands_next_to_the_folder_and_checks_clean() {
        let (root, data) = folder("clean");
        let (file, _) = write(&data, "1.188").unwrap();
        assert_eq!(file, root.canonicalize().unwrap().join("manifest.json"));
        assert!(!data.join("manifest.json").exists());
        let check = check(&data).unwrap().unwrap();
        assert_eq!((check.files, check.differences.len()), (2, 0));
        let text = std::fs::read(&file).unwrap();
        assert_eq!(check.stamp, hex(&Sha256::digest(&text))[..8]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn one_changed_file_is_named() {
        let (root, data) = folder("changed");
        write(&data, "").unwrap();
        std::fs::write(data.join("sub/b.txt"), "TWO").unwrap();
        let named = check(&data).unwrap().unwrap().differences;
        assert_eq!(named.len(), 1);
        assert!(named[0].starts_with("sub/b.txt: expected "), "{named:?}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_missing_file_differs_and_an_extra_one_is_only_listed() {
        let (root, data) = folder("extra");
        write(&data, "").unwrap();
        std::fs::remove_file(data.join("a.txt")).unwrap();
        std::fs::write(data.join("c.txt"), "x").unwrap();
        let check = check(&data).unwrap().unwrap();
        assert_eq!(check.differences.len(), 1, "{:?}", check.differences);
        assert!(
            check.differences[0].starts_with("a.txt") && check.differences[0].ends_with("missing")
        );
        assert_eq!(check.extra, ["c.txt"]);
        assert!(check.stamp.ends_with("+ungelistet:1"), "{}", check.stamp);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn names_beginning_with_a_dot_are_neither_written_nor_checked() {
        let (root, data) = folder("dot");
        std::fs::write(data.join(".DS_Store"), "finder").unwrap();
        let (_, written) = write(&data, "").unwrap();
        assert!(!written.files.contains_key(".DS_Store"));
        std::fs::write(data.join(".DS_Store"), "finder again").unwrap();
        std::fs::create_dir(data.join(".Trashes")).unwrap();
        std::fs::write(data.join(".Trashes/x"), "x").unwrap();
        std::fs::write(data.join("sub/.DS_Store"), "finder").unwrap();
        let check = check(&data).unwrap().unwrap();
        assert_eq!(
            (check.files, check.differences.len(), check.extra.len()),
            (2, 0, 0)
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_counts_as_what_it_points_to() {
        let (root, data) = folder("link");
        let aside = root.join("aside.txt");
        std::fs::write(&aside, "three").unwrap();
        std::os::unix::fs::symlink(&aside, data.join("c.txt")).unwrap();
        let (_, written) = write(&data, "").unwrap();
        assert_eq!(written.files["c.txt"].size, 5);
        std::fs::write(&aside, "THREE").unwrap();
        let named = check(&data).unwrap().unwrap().differences;
        assert!(named[0].starts_with("c.txt: expected "), "{named:?}");
        std::fs::remove_file(&aside).unwrap();
        let error = check(&data).unwrap_err();
        assert!(error.contains("c.txt: "), "{error}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_folder_without_a_manifest_is_unchecked_not_an_error() {
        let (root, data) = folder("none");
        assert_eq!(check(&data).unwrap(), None);
        let _ = std::fs::remove_dir_all(root);
    }
}
