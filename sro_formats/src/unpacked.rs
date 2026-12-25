//! The player's unpacked client files, for tests that read every file of a
//! format. `SRO_UNPACKED_DIR` is the folder that holds the archives as folders
//! (`Data/`, `Media/`, `Map/`, ...). None of these files enter the repository.

use std::path::{Path, PathBuf};

/// Every file with `extension` in the given archives. `None` without
/// `SRO_UNPACKED_DIR`: the test is skipped then and proves nothing.
pub fn files(archives: &[&str], extension: &str) -> Option<Vec<PathBuf>> {
    let Some(root) = std::env::var_os("SRO_UNPACKED_DIR") else {
        println!("skipped: SRO_UNPACKED_DIR is not set");
        return None;
    };
    let mut found = Vec::new();
    for archive in archives {
        collect(&Path::new(&root).join(archive), extension, &mut found);
    }
    found.sort();
    Some(found)
}

fn collect(dir: &Path, extension: &str, found: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("a readable folder").path();
        if path.is_dir() {
            collect(&path, extension, found);
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(extension))
        {
            found.push(path);
        }
    }
}
