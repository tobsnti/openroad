//! Repository tasks. `cargo xtask layers` checks the crate layers in
//! `xtask/layers.toml` against `cargo metadata`, `cargo xtask features` what the
//! server's features use of each other.

mod features;
mod layers;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("layers") => layers_task(args.collect()),
        Some("features") => features_task(),
        _ => {
            eprintln!(
                "usage: cargo xtask layers [--layers <layers.toml>] [--metadata <metadata.json>]\n       cargo xtask features"
            );
            ExitCode::from(2)
        }
    }
}

fn features_task() -> ExitCode {
    let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../server/src"));
    let read = |file: &Path| std::fs::read_to_string(root.join(file)).ok();
    match features::check(read, features::OTHER_USES, features::ITS_OWN) {
        Ok(report) => tell(&report.summary(), &report.problems),
        Err(e) => {
            eprintln!("features: {e}");
            ExitCode::from(2)
        }
    }
}

fn tell(summary: &str, problems: &[String]) -> ExitCode {
    println!("{summary}");
    for p in problems {
        println!("  {p}");
    }
    if problems.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn layers_task(args: Vec<String>) -> ExitCode {
    let mut layers_file = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/layers.toml"));
    let mut metadata_file = None;
    let mut it = args.into_iter();
    while let Some(flag) = it.next() {
        match (flag.as_str(), it.next()) {
            ("--layers", Some(v)) => layers_file = v.into(),
            ("--metadata", Some(v)) => metadata_file = Some(PathBuf::from(v)),
            _ => {
                eprintln!("layers: unknown or incomplete argument `{flag}`");
                return ExitCode::from(2);
            }
        }
    }
    match run_layers(&layers_file, metadata_file) {
        Ok(report) => tell(&report.summary(), &report.problems),
        Err(e) => {
            eprintln!("layers: {e}");
            ExitCode::from(2)
        }
    }
}

fn run_layers(
    layers_file: &PathBuf,
    metadata_file: Option<PathBuf>,
) -> Result<layers::Report, String> {
    let layers = std::fs::read_to_string(layers_file)
        .map_err(|e| format!("{}: {e}", layers_file.display()))?;
    let layers: layers::Layers =
        toml::from_str(&layers).map_err(|e| format!("{}: {e}", layers_file.display()))?;
    let json = match metadata_file {
        Some(path) => std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?,
        None => {
            let out = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
                .args(["metadata", "--format-version", "1", "--locked"])
                .output()
                .map_err(|e| format!("cargo metadata: {e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "cargo metadata failed: {}",
                    String::from_utf8_lossy(&out.stderr)
                ));
            }
            out.stdout
        }
    };
    let metadata: layers::Metadata =
        serde_json::from_slice(&json).map_err(|e| format!("metadata: {e}"))?;
    Ok(layers::check(&layers, &metadata))
}
