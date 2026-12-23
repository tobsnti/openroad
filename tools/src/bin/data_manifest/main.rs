//! `data_manifest` — the manifest of a data folder and the stamp of the PK2 archives.
//!
//! The data stamp in a PR text names the data a data-dependent test ran on
//! (KONZEPT/07 §7.4). Two sources feed it:
//! - `data_manifest <folder>` writes `manifest.json` **next to** the folder
//!   (`<parent>/manifest.json`, never inside it): the SHA-256 and size of every
//!   file, sorted by path. `--pruefen` compares the folder with that file and
//!   exits non-zero, naming each file, when they differ. `--fassung <text>`
//!   records the game version.
//! - `data_manifest --pk2 <folder>` prints the SHA-256 over the names and sizes
//!   of the five PK2 archives and of every entry in their indexes. It reads the
//!   index with the key from the environment and never an entry's content, so
//!   it takes seconds, not a pass over gigabytes; another game version still
//!   changes it.
//!
//! `scripts/stamp.py` takes the first eight characters of each.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use bevy_pk2::prelude::{Archive, Pk2Key};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const ARCHIVES: [&str; 5] = [
    "Media.pk2",
    "Map.pk2",
    "Data.pk2",
    "Music.pk2",
    "Particles.pk2",
];

#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct Manifest {
    version: u32,
    fassung: String,
    files: BTreeMap<String, FileEntry>,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
struct FileEntry {
    sha256: String,
    size: u64,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hash_file(path: &Path) -> std::io::Result<String> {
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

/// Every file under `dir`, keyed by its path relative to `dir` with `/`.
fn scan(dir: &Path) -> std::io::Result<BTreeMap<String, FileEntry>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, FileEntry>) -> std::io::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            let kind = std::fs::symlink_metadata(&path)?.file_type();
            if kind.is_dir() {
                walk(root, &path, out)?;
            } else if kind.is_file() {
                let rel = path.strip_prefix(root).expect("below the root");
                let rel = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/");
                let size = std::fs::metadata(&path)?.len();
                out.insert(
                    rel,
                    FileEntry {
                        sha256: hash_file(&path)?,
                        size,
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

fn manifest_path(dir: &Path) -> std::io::Result<PathBuf> {
    let dir = dir.canonicalize()?;
    let parent = dir
        .parent()
        .ok_or_else(|| std::io::Error::other("the folder has no parent"))?;
    Ok(parent.join("manifest.json"))
}

/// What differs between the manifest and the folder, one line per file.
fn differences(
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
    for path in found.keys().filter(|p| !expected.contains_key(*p)) {
        out.push(format!("{path}: not in the manifest"));
    }
    out
}

/// The SHA-256 over the sorted lines `<archive> <file size>` and, for every
/// index entry, `<path> <size>`.
fn pk2_stamp(archives: &[(String, u64, Vec<(String, u32)>)]) -> String {
    let mut lines = Vec::new();
    for (name, len, entries) in archives {
        lines.push(format!("{name} {len}"));
        lines.extend(entries.iter().map(|(path, size)| format!("{path} {size}")));
    }
    lines.sort();
    hex(&Sha256::digest(lines.join("\n").as_bytes()))
}

fn pk2(dir: &Path) -> Result<String, String> {
    let key = Pk2Key::resolve().map_err(|e| e.to_string())?;
    let mut archives = Vec::new();
    for name in ARCHIVES {
        let path = dir.join(name);
        let len = std::fs::metadata(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?
            .len();
        let archive =
            Archive::open(&path, &key).map_err(|e| format!("{}: {e:?}", path.display()))?;
        archives.push((name.to_string(), len, archive.file_sizes()));
    }
    Ok(pk2_stamp(&archives))
}

fn run(args: &[String]) -> Result<bool, String> {
    let mut folder = None;
    let (mut check, mut stamp_pk2, mut fassung) = (false, false, String::new());
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--pruefen" => check = true,
            "--pk2" => stamp_pk2 = true,
            "--fassung" => fassung = it.next().ok_or("--fassung needs a text")?.clone(),
            other if !other.starts_with("--") && folder.is_none() => {
                folder = Some(PathBuf::from(other))
            }
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    let folder = folder
        .ok_or("usage: data_manifest [--pruefen] [--fassung <text>] <folder> | --pk2 <folder>")?;
    if stamp_pk2 {
        println!("{}", pk2(&folder)?);
        return Ok(true);
    }
    let found = scan(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let file = manifest_path(&folder).map_err(|e| e.to_string())?;
    if check {
        let text =
            std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let manifest: Manifest =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
        let found_lines = differences(&manifest.files, &found);
        for line in &found_lines {
            println!("{line}");
        }
        println!(
            "data_manifest: {} files, {} differ",
            found.len(),
            found_lines.len()
        );
        return Ok(found_lines.is_empty());
    }
    let manifest = Manifest {
        version: 1,
        fassung,
        files: found,
    };
    let text = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    std::fs::write(&file, text + "\n").map_err(|e| format!("{}: {e}", file.display()))?;
    println!(
        "data_manifest: {} files -> {}",
        manifest.files.len(),
        file.display()
    );
    Ok(true)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("data_manifest: {e}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "data_manifest_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let data = root.join("data");
        std::fs::create_dir_all(data.join("sub")).unwrap();
        std::fs::write(data.join("a.txt"), "one").unwrap();
        std::fs::write(data.join("sub/b.txt"), "two").unwrap();
        (root, data)
    }

    #[test]
    fn the_manifest_lands_next_to_the_folder_and_checks_clean() {
        let (root, data) = folder();
        let args = |extra: &[&str]| {
            extra
                .iter()
                .map(|s| s.to_string())
                .chain([data.display().to_string()])
                .collect::<Vec<_>>()
        };
        assert!(run(&args(&["--fassung", "1.188"])).unwrap());
        assert!(root.join("manifest.json").exists());
        assert!(!data.join("manifest.json").exists());
        assert!(run(&args(&["--pruefen"])).unwrap());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn one_changed_file_changes_the_manifest_file_and_is_named() {
        let (root, data) = folder();
        let before = scan(&data).unwrap();
        std::fs::write(data.join("sub/b.txt"), "TWO").unwrap();
        let after = scan(&data).unwrap();
        let named = differences(&before, &after);
        assert_eq!(named.len(), 1);
        assert!(named[0].starts_with("sub/b.txt: expected "), "{named:?}");
        let text = |files| {
            serde_json::to_string(&Manifest {
                version: 1,
                fassung: String::new(),
                files,
            })
            .unwrap()
        };
        assert_ne!(text(before), text(after));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_missing_and_an_extra_file_are_named() {
        let (root, data) = folder();
        let before = scan(&data).unwrap();
        std::fs::remove_file(data.join("a.txt")).unwrap();
        std::fs::write(data.join("c.txt"), "x").unwrap();
        let named = differences(&before, &scan(&data).unwrap());
        assert_eq!(named.len(), 2);
        assert!(named
            .iter()
            .any(|l| l.starts_with("a.txt") && l.ends_with("missing")));
        assert!(named.iter().any(|l| l == "c.txt: not in the manifest"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_archive_of_another_size_gives_another_pk2_stamp() {
        let entries = vec![("a.txt".to_string(), 10u32)];
        let one = pk2_stamp(&[("Media.pk2".into(), 100, entries.clone())]);
        assert_eq!(
            one,
            pk2_stamp(&[("Media.pk2".into(), 100, entries.clone())])
        );
        assert_ne!(
            one,
            pk2_stamp(&[("Media.pk2".into(), 101, entries.clone())])
        );
        assert_ne!(
            one,
            pk2_stamp(&[("Media.pk2".into(), 100, vec![("a.txt".into(), 11)])])
        );
    }
}
