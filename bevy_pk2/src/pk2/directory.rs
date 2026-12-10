use bevy::asset::io::AssetReaderError;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Cursor;
use std::path::PathBuf;

use bevy::prelude::info;
use bytes::Bytes;

use crate::pk2::blowfish::Blowfish;
use crate::pk2::constants::{BLOCK_SIZE, HEADER_SIZE, MAX_DIR_DEPTH};
use crate::pk2::entry::Entry;
use crate::pk2::errors::Error;
use crate::pk2::util::{read_block, CursorExt};

/// Represents a directory entry in the PK2 archive.
#[derive(Clone)]
pub struct Directory {
    entry: Entry,
    pub entries: HashMap<PathBuf, Entry>,
    pub directories: HashMap<PathBuf, Directory>,
}

impl From<Entry> for Directory {
    /// Creates a [Directory] from a given [Entry].
    fn from(entry: Entry) -> Self {
        if !entry.is_dir() {
            panic!("{:?} is not a directory", entry.path_buf().as_path());
        }
        Directory {
            entry,
            entries: HashMap::new(),
            directories: HashMap::new(),
        }
    }
}

impl Directory {
    /// Expands a directory recursively. Used for indexing.
    ///
    /// The directory tree is walked with a visited-set on block positions: a
    /// hostile or corrupt archive can point a subdirectory back at an ancestor,
    /// which used to recurse until the stack died. An already-expanded position
    /// is skipped, and errors propagate instead of `unwrap`-ing.
    ///
    /// The number of directories is bounded by the archive's own size: every
    /// directory lists its entries in a block of its own, so an archive of N
    /// blocks holds at most N directories. A tree that names more is corrupt
    /// or hostile. (It was bounded by the per-chain block cap, which a real
    /// archive with 5361 directories exceeds.)
    pub fn expand(&mut self, cursor: &mut Cursor<Bytes>, blowfish: &Blowfish) -> Result<(), Error> {
        let mut visited = HashSet::new();
        let max_directories = cursor.get_ref().len() / BLOCK_SIZE;
        self.expand_guarded(cursor, blowfish, &mut visited, max_directories, 0)
    }

    fn expand_guarded(
        &mut self,
        cursor: &mut Cursor<Bytes>,
        blowfish: &Blowfish,
        visited: &mut HashSet<u64>,
        max_directories: usize,
        depth: usize,
    ) -> Result<(), Error> {
        if depth >= MAX_DIR_DEPTH {
            return Err(Error::DirectoryTooDeep(self.entry.position));
        }
        if visited.len() >= max_directories {
            return Err(Error::TooManyDirectories(self.entry.position));
        }
        if !visited.insert(self.entry.position) {
            // already expanded from this block - a cycle in the tree
            return Ok(());
        }
        let entries = cursor.read_block(self.entry.position, blowfish)?;
        let mapped_entries: HashMap<PathBuf, Entry> = entries
            .iter()
            .filter(|e| !e.is_empty())
            .filter(|e| e.name[0] != 0x2E)
            .map(|entry| (entry.path_buf(), *entry))
            .collect();
        self.entries.extend(mapped_entries);

        let mut dirs: HashMap<PathBuf, Directory> = entries
            .iter()
            .filter(|e| e.is_dir())
            .filter(|e| e.name[0] != 0x2E) // 0x2E -> "."
            .map(|e| Directory::from(*e))
            .map(|d| (d.entry.path_buf(), d))
            .collect();

        for d in dirs.values_mut() {
            d.expand_guarded(cursor, blowfish, visited, max_directories, depth + 1)?;
        }

        self.directories.extend(dirs);

        Ok(())
    }

    /// Indexes all archive entries recursively
    pub fn index(file: &mut File, blowfish: &Blowfish) -> Result<Directory, Error> {
        let entries = read_block(file, HEADER_SIZE as u64, blowfish)?;
        // 0x2E -> "."
        let mut root_dir_entry = *entries
            .iter()
            .find(|e| e.is_dir() && e.name[0] == 0x2e)
            .ok_or(Error::InvalidBlock("archive has no root directory entry"))?;
        root_dir_entry.name[0] = 0;
        let mut root_dir = Directory::from(root_dir_entry);
        root_dir.expand_from_file(file, blowfish)?;
        Ok(root_dir)
    }

    /// File-backed counterpart of [`Self::expand`], with the same guards.
    pub fn expand_from_file(&mut self, file: &mut File, blowfish: &Blowfish) -> Result<(), Error> {
        let mut visited = HashSet::new();
        let max_directories = file.metadata().map_err(Error::IO)?.len() as usize / BLOCK_SIZE;
        self.expand_from_file_guarded(file, blowfish, &mut visited, max_directories, 0)
    }

    fn expand_from_file_guarded(
        &mut self,
        file: &mut File,
        blowfish: &Blowfish,
        visited: &mut HashSet<u64>,
        max_directories: usize,
        depth: usize,
    ) -> Result<(), Error> {
        if depth >= MAX_DIR_DEPTH {
            return Err(Error::DirectoryTooDeep(self.entry.position));
        }
        if visited.len() >= max_directories {
            return Err(Error::TooManyDirectories(self.entry.position));
        }
        if !visited.insert(self.entry.position) {
            return Ok(());
        }
        let entries = read_block(file, self.entry.position, blowfish)?;
        let path = self.entry.path_buf().clone();
        let mapped_entries: HashMap<PathBuf, Entry> = entries
            .iter()
            .filter(|e| !e.is_empty())
            .filter(|e| e.name[0] != 0x2E)
            .map(|entry| {
                let mut cloned_path = path.clone();
                cloned_path.push(entry.path_buf());
                (entry.path_buf(), *entry)
            })
            .collect();
        self.entries.extend(mapped_entries);

        let mut dirs: HashMap<PathBuf, Directory> = entries
            .iter()
            .filter(|e| e.is_dir())
            .filter(|e| e.name[0] != 0x2E) // 0x2E -> "."
            .map(|e| Directory::from(*e))
            .map(|d| (d.entry.path_buf(), d))
            .collect();

        for d in dirs.values_mut() {
            d.expand_from_file_guarded(file, blowfish, visited, max_directories, depth + 1)?;
        }

        self.directories.extend(dirs);

        Ok(())
    }

    /// Prints out all entries of a directory recursively.
    pub fn print_entries(&self) {
        self.directories.iter().for_each(|(p, d)| {
            info!("Dir: {:?}", p.as_path());
            d.print_entries();
        });
        self.entries
            .iter()
            .filter(|(_, e)| e.is_file())
            .for_each(|(p, _)| {
                info!("File: {:?}", p.as_path());
            });
    }

    pub fn load_file(&self, path: PathBuf) -> Result<(u64, usize), AssetReaderError> {
        let p = path.clone();
        let mut components = p.iter();
        let entry_path = match components.next() {
            None => return Err(AssetReaderError::NotFound(path)),
            Some(path) => PathBuf::from(path),
        };

        let entry = self
            .entries
            .get(&entry_path)
            .ok_or(AssetReaderError::NotFound(entry_path.clone()))?;

        if entry.is_dir() {
            let dir = self
                .directories
                .get(&entry_path)
                .ok_or(AssetReaderError::NotFound(entry_path.clone()))?;
            let sub_path = PathBuf::from_iter(components);
            return dir.load_file(sub_path);
        } else if entry.is_file() {
            return Ok((entry.position, entry.size as usize));
        }

        Err(AssetReaderError::NotFound(entry_path))
    }

    pub fn get_all_entries(&self) -> HashMap<PathBuf, Entry> {
        let base_path = self.entry.path_buf();
        let mut entries = HashMap::new();

        for (entry_path, entry) in &self.entries {
            if entry.is_dir() {
                // a dir entry whose block was skipped as a cycle has no
                // expanded Directory - list the entry itself and move on
                let Some(dir) = self.directories.get(entry_path) else {
                    let mut pb = base_path.clone();
                    pb.push(entry.path_buf());
                    entries.insert(pb, *entry);
                    continue;
                };
                let sub_entries = dir.get_all_entries();
                sub_entries.iter().for_each(|(k, v)| {
                    let mut pb = base_path.clone();
                    pb.push(k);
                    entries.insert(pb, *v);
                });
                let mut pb = base_path.clone();
                pb.push(entry.path_buf());
                entries.insert(pb, *entry);
            } else if entry.is_file() {
                let mut bp = base_path.clone();
                bp.push(entry.path_buf());
                entries.insert(bp, *entry);
            }
        }

        entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pk2::constants::{BLOCK_SIZE, ENTRY_SIZE};
    use crate::pk2::key::Pk2Key;

    /// A fixture key, not the real archive key: these tests encrypt and
    /// decrypt with the same cipher, so any valid key exercises the walk.
    fn test_cipher() -> Blowfish {
        let key = Pk2Key::from_config("testkey", "00112233445566778899").unwrap();
        Blowfish::from_key(&key).expect("fixture key is valid")
    }

    /// One 128-byte directory entry named `d`, whose subtree starts at `child`.
    fn dir_entry_bytes(child: u64) -> [u8; ENTRY_SIZE] {
        let mut e = [0u8; ENTRY_SIZE];
        e[0] = 1; // EntryType::Dir
        e[1] = b'd'; // a name, and not "." — both filters want that
        e[106..114].copy_from_slice(&child.to_le_bytes()); // position
        e
    }

    /// An encrypted block of empty entries: a leaf directory in a real archive
    /// still points at a block, it just has nothing in it. Plain zero bytes
    /// would not do — they decrypt to garbage and the chain pointer with them.
    fn empty_block(blowfish: &Blowfish) -> Vec<u8> {
        let mut buf = [0u8; BLOCK_SIZE];
        blowfish.encrypt(&mut buf);
        buf.to_vec()
    }

    /// One encrypted block holding that single directory entry.
    fn dir_block(child: u64, blowfish: &Blowfish) -> Vec<u8> {
        let mut buf = [0u8; BLOCK_SIZE];
        buf[..ENTRY_SIZE].copy_from_slice(&dir_entry_bytes(child));
        blowfish.encrypt(&mut buf);
        buf.to_vec()
    }

    /// A tree nested deeper than `MAX_DIR_DEPTH` has to be an error rather
    /// than a stack overflow. The directory bound cannot catch it: every block
    /// here has a unique offset and is a directory of its own — but every
    /// level is one more stack frame.
    #[test]
    fn a_tree_deeper_than_the_cap_is_rejected() {
        let blowfish = test_cipher();
        let levels = MAX_DIR_DEPTH + 2;
        // Block 0 is the empty leaf the deepest level points back at, so the
        // chain starts at block 1.
        let mut bytes = empty_block(&blowfish);
        for level in 1..=levels {
            let child = if level == levels {
                0
            } else {
                ((level + 1) * BLOCK_SIZE) as u64
            };
            bytes.extend_from_slice(&dir_block(child, &blowfish));
        }
        let mut cursor = Cursor::new(Bytes::from(bytes));
        let mut root = Directory::from(Entry::from(&dir_entry_bytes(BLOCK_SIZE as u64)[..]));

        assert!(matches!(
            root.expand(&mut cursor, &blowfish),
            Err(Error::DirectoryTooDeep(_))
        ));
    }

    /// One encrypted block of directory entries, `prefix` plus their index as
    /// names, each pointing at its own child block.
    fn dirs_block(prefix: u8, children: &[u64], blowfish: &Blowfish) -> Vec<u8> {
        let mut buf = [0u8; BLOCK_SIZE];
        for (i, child) in children.iter().enumerate() {
            let mut e = dir_entry_bytes(*child);
            e[1..4].copy_from_slice(&[prefix, b'0' + (i / 10) as u8, b'0' + (i % 10) as u8]);
            buf[i * ENTRY_SIZE..(i + 1) * ENTRY_SIZE].copy_from_slice(&e);
        }
        blowfish.encrypt(&mut buf);
        buf.to_vec()
    }

    fn count_directories(dir: &Directory) -> usize {
        dir.directories.len()
            + dir
                .directories
                .values()
                .map(count_directories)
                .sum::<usize>()
    }

    /// An archive with more directories than one chain may have blocks
    /// indexes, through the shipped file path: a user's Media.pk2 holds 5361
    /// directories, and the tree walk used to count them against the
    /// per-chain cap of 4096 and refuse the archive as a chain loop. This one
    /// holds 4820, in three levels of 20, 20 and 11.
    #[test]
    fn an_archive_with_more_than_4096_directories_indexes() {
        let blowfish = test_cipher();
        let block = |index: usize| (HEADER_SIZE + index * BLOCK_SIZE) as u64;
        // block 0: the "." entry; 1: the root's listing; then 20 + 400 listings
        // and 4400 empty leaves
        let (first_b, first_c, first_leaf) = (2, 22, 422);
        let mut bytes = vec![0u8; HEADER_SIZE];
        let mut dot = dir_entry_bytes(block(1));
        dot[1] = b'.';
        let mut dot_block = [0u8; BLOCK_SIZE];
        dot_block[..ENTRY_SIZE].copy_from_slice(&dot);
        blowfish.encrypt(&mut dot_block);
        bytes.extend_from_slice(&dot_block);
        let a: Vec<u64> = (0..20).map(|i| block(first_b + i)).collect();
        bytes.extend(dirs_block(b'a', &a, &blowfish));
        for i in 0..20 {
            let b: Vec<u64> = (0..20).map(|j| block(first_c + i * 20 + j)).collect();
            bytes.extend(dirs_block(b'b', &b, &blowfish));
        }
        for i in 0..400 {
            let c: Vec<u64> = (0..11).map(|j| block(first_leaf + i * 11 + j)).collect();
            bytes.extend(dirs_block(b'c', &c, &blowfish));
        }
        for _ in 0..4400 {
            bytes.extend(empty_block(&blowfish));
        }
        let path = std::env::temp_dir().join(format!("bevy_pk2_dirs_{}.pk2", std::process::id()));
        std::fs::write(&path, &bytes).expect("write the fixture archive");
        let indexed = File::open(&path)
            .map_err(Error::IO)
            .and_then(|mut file| Directory::index(&mut file, &blowfish));
        std::fs::remove_file(&path).ok();

        let root = indexed.expect("the archive indexes");
        assert_eq!(count_directories(&root), 20 + 20 * 20 + 20 * 20 * 11);
    }

    /// The counter-test: a tree shallower than the cap still expands. Without
    /// it the guard above would also pass with the depth set to zero.
    #[test]
    fn a_tree_within_the_cap_still_expands() {
        let blowfish = test_cipher();
        let levels = 4; // the deepest shipped Media.pk2 nests 4 levels
        let mut bytes = empty_block(&blowfish);
        for level in 1..=levels {
            let child = if level == levels {
                0
            } else {
                ((level + 1) * BLOCK_SIZE) as u64
            };
            bytes.extend_from_slice(&dir_block(child, &blowfish));
        }
        let mut cursor = Cursor::new(Bytes::from(bytes));
        let mut root = Directory::from(Entry::from(&dir_entry_bytes(BLOCK_SIZE as u64)[..]));

        assert!(root.expand(&mut cursor, &blowfish).is_ok());
        assert_eq!(root.directories.len(), 1);
    }
}
