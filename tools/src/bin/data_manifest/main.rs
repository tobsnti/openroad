//! `data_manifest` — the manifest of a data folder and the stamp of the PK2 archives.
//!
//! The data stamp in a PR text names the data a data-dependent test ran on
//! (KONZEPT/07 §7.4). Two sources feed it:
//! - `data_manifest <folder>` writes `manifest.json` **next to** the folder
//!   (`<parent>/manifest.json`, never inside it): the SHA-256 and size of every
//!   file, sorted by path (`sro_textdata::manifest`, which the server checks at
//!   its start). `--pruefen` compares the folder with that file and exits
//!   non-zero, naming each file, when a listed file is missing or changed; an
//!   unlisted file is named as a warning. Names beginning with `.` are skipped. `--fassung <text>` records
//!   the game version.
//! - `data_manifest --pk2 <folder>` prints the PK2 stamp
//!   (`sro_formats::pk2::stamp`, which the client prints at its start). It
//!   reads the indexes with the key from the environment.
//!
//! `scripts/stamp.py` takes the first eight characters of each.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use bevy_pk2::prelude::{Archive, Pk2Key};
use sro_formats::pk2::stamp::{stamp, ARCHIVES};
use sro_textdata::manifest;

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
    Ok(stamp(&archives))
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
    if check {
        let Some(check) = manifest::check(&folder)? else {
            return Err(format!("no manifest.json next to {}", folder.display()));
        };
        for line in &check.differences {
            println!("{line}");
        }
        for file in &check.extra {
            println!("{file}: not in the manifest (warning only)");
        }
        println!(
            "data_manifest: {} files, {} differ, {} not listed",
            check.files,
            check.differences.len(),
            check.extra.len()
        );
        return Ok(check.differences.is_empty());
    }
    let (file, written) = manifest::write(&folder, &fassung)?;
    println!(
        "data_manifest: {} files -> {}",
        written.files.len(),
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
