//! `navmesh/object.ifo`: the number a map object is placed by, and its file. Beside it lies
//! `navmesh/objectstring.ifo`: the objects of the map that have a name, and where they stand.

use std::collections::HashMap;
use std::path::{PathBuf, MAIN_SEPARATOR_STR};

use crate::nvm::REGION_SIZE;

pub struct ObjectInfoIndex(pub HashMap<u32, ObjectInfo>);

pub struct ObjectInfo {
    pub id: u32,
    /// The row's `0x`-prefixed flag word. Kept as the full `u32`: the corpus
    /// only ever uses 0 or 1 (`{0: 2590, 1: 177}`), but the field is 8 hex
    /// digits wide and its other bits have no documented meaning yet.
    pub flag: u32,
    pub path: PathBuf,
}

impl ObjectInfo {
    /// Parse one `object.ifo` row, or `None` if it does not match — a
    /// malformed row is skipped by the caller rather than aborting the load.
    pub fn parse(line: &str) -> Option<Self> {
        let (id, rest) = line.split_once(' ')?;
        let (flag, path) = rest.split_once(' ')?;
        let path = path
            .strip_prefix('"')?
            .strip_suffix('"')?
            .replace(r"\\", r"\")
            .replace(r"\", MAIN_SEPARATOR_STR);
        Some(Self {
            id: id.parse().ok()?,
            flag: u32::from_str_radix(flag.strip_prefix("0x")?, 16).ok()?,
            path: PathBuf::from(path),
        })
    }

    /// Whether this object is a compound (`.cpd`) rather than a single mesh.
    pub fn is_compound(&self) -> bool {
        self.path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e == "cpd")
    }
}

/// A row of `navmesh/objectstring.ifo`.
#[derive(Debug, PartialEq)]
pub struct NamedObject {
    pub name: String,
    pub region: u16,
    /// What the `.nvm` of each region that it reaches into knows it by: the region that it is
    /// of and a number in that. What none of them holds has 0xFFFF and a number of its own: most
    /// of it is a zone in the mesh of a floor, which [names it](crate::bms::navmesh::BmsNavMesh).
    pub key: (u16, i16),
    /// From the corner of the region.
    pub position: [f32; 3],
    /// Its turn about the upright axis, in radians.
    pub yaw: f32,
}

impl NamedObject {
    /// One row, or `None` for a line that is none: the key in one word, a flag, the x and z of the
    /// region, then the floats by their bits and the name.
    pub fn parse(line: &str) -> Option<Self> {
        let bits = |word: &str| u32::from_str_radix(word.strip_prefix("0x")?, 16).ok();
        let mut words = line.splitn(9, ' ');
        let key = bits(words.next()?)?;
        let mut words = words.skip(1);
        let mut square = || words.next()?.parse::<u8>().ok();
        let (column, row) = (square()?, square()?);
        let mut float = || Some(f32::from_bits(bits(words.next()?)?));
        let [x, y, z] = [float()?, float()?, float()?];
        // Seven doors of the Forgotten World are written down from the corner of the region next
        // to theirs, and the `.nvm` of their own has them in it.
        let position = [x.rem_euclid(REGION_SIZE), y, z.rem_euclid(REGION_SIZE)];
        let yaw = float()?;
        let name = words.next()?.strip_prefix('"')?.strip_suffix('"')?;
        Some(Self {
            name: name.to_owned(),
            region: u16::from_be_bytes([row, column]),
            key: ((key >> 16) as u16, key as i16),
            position,
            yaw,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rows of a gate of the fortress Jangan and of the heart of that of Hotan, which no
    /// `.nvm` holds, as they are in the user's file, and the file's second line, which is the
    /// number of the rows.
    #[test]
    fn a_named_object_has_its_region_and_its_place() {
        let row = "0x46490001 0x00000000 73 70 0x42e3f772 0x41f1b0b0 0x41a6096c 0x3fc90fd7 \
                   \"STRUCTURE_POS_JA_GATE_03\"";
        let gate = NamedObject::parse(row).expect("a row");
        assert_eq!(gate.name, "STRUCTURE_POS_JA_GATE_03");
        assert_eq!((gate.region, gate.key), (0x4649, (0x4649, 1)));
        assert_eq!(gate.position.map(f32::round), [114.0, 30.0, 21.0]);
        assert!((gate.yaw - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
        let row = "0xffff0025 0x00000000 70 64 0x448e25b4 0x4399e7c7 0x43dc7ebc 0x00000000 \
                   \"STRUCTURE_POS_HT_FORT_STONE_01\"";
        let heart = NamedObject::parse(row).expect("a row");
        assert_eq!((heart.region, heart.key), (0x4046, (0xFFFF, 0x25)));
        assert_eq!(NamedObject::parse("189"), None);
    }

    /// A door whose row counts from the region to the right of its own. In `nv_7be5.nvm` it is at
    /// 692.9, 1318.1.
    #[test]
    fn a_named_object_is_in_its_own_region() {
        let row = "0x7be58805 0x00000000 229 123 0xc4996336 0x44246e74 0x44a4c4c4 0xc096cbe5 \
                   \"POS_STRUCTURE_GOD_BIG_GATE_TOGUI_3\"";
        let door = NamedObject::parse(row).expect("a row");
        assert_eq!(door.region, 0x7be5);
        assert_eq!(door.position.map(f32::round), [693.0, 658.0, 1318.0]);
    }

    /// A real `object.ifo` row.
    #[test]
    fn parses_a_shipped_row() {
        let info = ObjectInfo::parse(r#"00001 0x00000001 "res\bldg\china\dungeon\snake.bsr""#)
            .expect("parses");
        assert_eq!(info.id, 1);
        assert_eq!(info.flag, 1);
        assert!(info.path.to_string_lossy().ends_with("snake.bsr"));
        assert!(!info.is_compound());
    }

    /// The flag is hex. A decimal-only class made any hex letter fail the
    /// match, and the digits were then parsed base-10 — so `0x00000010` used
    /// to mean 10 rather than 16 (#284).
    #[test]
    fn the_flag_is_parsed_as_hex() {
        let info = ObjectInfo::parse(r#"00002 0x0000001A "res\a.bsr""#).expect("hex parses");
        assert_eq!(info.flag, 0x1A);
        let ten = ObjectInfo::parse(r#"00003 0x00000010 "res\b.bsr""#).expect("parses");
        assert_eq!(ten.flag, 0x10, "hex 10 is sixteen, not ten");
    }

    /// The corpus only uses 0 and 1, so the shipped data decodes identically
    /// under the old and new readings — this pins that no behaviour changed
    /// for real files.
    #[test]
    fn the_shipped_flag_values_are_unchanged() {
        assert_eq!(
            ObjectInfo::parse(r#"00004 0x00000000 "res\c.bsr""#)
                .unwrap()
                .flag,
            0
        );
        assert_eq!(
            ObjectInfo::parse(r#"00005 0x00000001 "res\d.bsr""#)
                .unwrap()
                .flag,
            1
        );
    }

    /// A malformed row is skipped, not a panic.
    #[test]
    fn a_malformed_row_is_none() {
        assert!(ObjectInfo::parse("not an object row").is_none());
        assert!(ObjectInfo::parse(r#"00001 0xZZZZZZZZ "res\a.bsr""#).is_none());
        assert!(ObjectInfo::parse("").is_none());
    }

    /// `.cpd` rows are compounds; a path with no extension must not panic.
    #[test]
    fn compound_detection_tolerates_a_missing_extension() {
        let cpd = ObjectInfo::parse(r#"00006 0x00000000 "res\thing.cpd""#).unwrap();
        assert!(cpd.is_compound());
        let bare = ObjectInfo::parse(r#"00007 0x00000000 "res\noext""#).unwrap();
        assert!(!bare.is_compound());
    }
}
