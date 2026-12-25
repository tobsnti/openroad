//! `shard_export` — tables of the user's own vSRO database backup as text
//! files the server reads (`docs/shard-export.md`).
//!
//! The original server keeps in its shard database what the client's
//! `textdata` lacks: where monsters come from and how they behave
//! ([`sro_textdata::nest`]). This tool reads a backup of that database as
//! plain data ([`backup`]) and writes those tables next to the `textdata`
//! ones, so one reader serves both. The files are the user's game data and
//! never go into the repository.
//!
//! `cargo run -p shard_export -- <backup> <textdata folder>`

mod backup;

use std::fs;
use std::path::Path;
use std::process::ExitCode;

use backup::Backup;
use sro_textdata::nest::{RefAiSkill, RefHive, RefNest, RefTactics};
use sro_textdata::{Row, Table};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [backup, folder] = &args[..] else {
        eprintln!("usage: shard_export <backup> <textdata folder>");
        return ExitCode::from(2);
    };
    match run(Path::new(backup), Path::new(folder)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("shard_export: {why}");
            ExitCode::FAILURE
        }
    }
}

fn run(path: &Path, folder: &Path) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let backup = Backup::new(bytes)?;
    export::<RefNest>(&backup, "Tab_RefNest", folder)?;
    export::<RefHive>(&backup, "Tab_RefHive", folder)?;
    export::<RefTactics>(&backup, "Tab_RefTactics", folder)?;
    export::<RefAiSkill>(&backup, "Tab_RefAISkill", folder)
}

/// Writes the table `name` to the file `R` reads, and reads it back.
fn export<R: Row>(backup: &Backup, name: &str, folder: &Path) -> Result<(), String> {
    let table = backup.table(name)?;
    let (width, rows) = (table.columns.len(), table.rows.len());
    if width != R::COLUMNS {
        let expected = R::COLUMNS;
        return Err(format!("{name} has {width} columns, not {expected}"));
    }
    // UTF-16 with its mark, as the game's own tables: the reader takes a file
    // without one for CP949.
    let mut text = format!("\u{FEFF}// {}\n", table.columns.join("\t"));
    for row in &table.rows {
        text += &row.join("\t");
        text.push('\n');
    }
    let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let file = folder.join(R::FILES[0]);
    fs::write(&file, bytes).map_err(|e| format!("{}: {e}", file.display()))?;
    let read = Table::<R>::load(folder).map_err(|e| e.to_string())?;
    if read.len() != rows {
        return Err(format!("{name}: {rows} rows, {} read back", read.len()));
    }
    println!("{}: {rows} rows", file.display());
    Ok(())
}

#[cfg(test)]
mod tests;
