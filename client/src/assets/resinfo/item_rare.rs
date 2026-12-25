//! `resinfo/ItemRare.txt` — the rare ("Seal of …") item aura table.
//!
//! Each row maps a rare item code to the effect the original client attaches
//! when the item is equipped: the `.efp` path, a scale (percent), and the
//! **weapon bone** it hangs off (`ai_end` = blade tip, `ai_start` = base,
//! `Bone01`/`Bone03` = bow/shield mounts). Tab-separated ASCII:
//! `CODE \t system\foo.efp \t 130 \t ai_end \t none`.

use bevy::asset::io::Reader;
use bevy::asset::{Asset, AssetLoader, LoadContext};
use bevy::prelude::TypePath;

use std::collections::HashMap;

use sro_textdata::{decode_textdata, LoadError, Row, Table};

/// The aura attached to one rare item when equipped.
#[derive(Clone, Debug)]
pub struct RareEffect {
    /// Effect asset path (`particles://system/...efp`).
    pub effect: String,
    /// Attach scale (the table's percent column ÷ 100).
    pub scale: f32,
    /// Weapon bone the effect hangs off (`ai_end`, `ai_start`, `Bone01`, …).
    pub bone: String,
    /// Minimum enhancement (+N opt level) required — `ItemOptionEfp.txt`
    /// rows carry it in column 5 (e.g. the +8 enchant flare); `None` for
    /// the unconditional `ItemRare.txt` raretype rows.
    pub min_opt: Option<u8>,
}

/// `ItemRare.txt` keyed by item code name (`ITEM_CH_SWORD_01_A_RARE`).
/// One code can carry several rows — e.g. the C-tier blade aura is a blade
/// wrap at `ai_start` *plus* a `_add` tip flash at `ai_end` — so every row
/// is kept.
#[derive(Asset, TypePath, Clone, Debug, Default)]
pub struct ItemRareTable(pub HashMap<String, Vec<RareEffect>>);

#[derive(Default, bevy::reflect::TypePath)]
pub struct ItemRareLoader;

impl AssetLoader for ItemRareLoader {
    type Asset = ItemRareTable;
    type Settings = ();
    type Error = std::io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        _load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut buf = Vec::new();
        reader.read_to_end(&mut buf).await?;
        Ok(ItemRareTable(
            parse_table(&buf).map_err(std::io::Error::other)?,
        ))
    }

    fn extensions(&self) -> &[&str] {
        // Loaded by explicit typed handle; the ".txt" is shared with other
        // loaders and disambiguated by the requested asset type.
        &[]
    }
}

/// A row of `itemoptionefp.txt` (8 columns) or `ItemRare.txt` (5, no
/// enhancement level): code, particle, scale percent, bone, offset, level.
#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["itemoptionefp.txt", "itemrare.txt"], columns = 8)]
pub struct RareEffectRow {
    pub code: String,
    pub effect: String,
    pub scale: f32,
    pub bone: String,
    #[row(skip = 1)]
    pub min_opt: Option<u8>,
}

/// Parse `itemoptionefp.txt` or `ItemRare.txt` into `item codename ->
/// effects`. CP949, not Latin-1: the files carry Korean in their `//` header
/// comment.
fn parse_table(bytes: &[u8]) -> Result<HashMap<String, Vec<RareEffect>>, LoadError> {
    let mut table: HashMap<String, Vec<RareEffect>> = HashMap::new();
    for row in Table::<RareEffectRow>::parse(&decode_textdata(bytes))?.into_rows() {
        table
            .entry(row.code.trim().to_string())
            .or_default()
            .push(RareEffect {
                effect: format!("particles://{}", row.effect.trim().replace('\\', "/")),
                scale: row.scale / 100.0,
                bone: row.bone.trim().to_string(),
                min_opt: row.min_opt,
            });
    }
    Ok(table)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `//` header row has 8 columns and was once inserted keyed
    /// "//Item Code Name" (#296).
    #[test]
    fn the_header_comment_row_is_not_data() {
        let text = "//Item Code Name\tEffect\tScale\tBone\tx\tMinOpt\ty\tz\r\n\
                    ITEM_A\tres\\fx\\a.efp\t150\tBip01\t0\t3\r\n";
        let table = parse_table(text.as_bytes()).unwrap();
        assert!(
            !table.keys().any(|k| k.starts_with("//")),
            "header leaked in"
        );
        assert_eq!(table.len(), 1);
        let effects = table.get("ITEM_A").expect("real row parsed");
        assert_eq!(effects[0].effect, "particles://res/fx/a.efp");
        assert_eq!(effects[0].scale, 1.5);
        assert_eq!(effects[0].bone, "Bip01");
        assert_eq!(effects[0].min_opt, Some(3));
    }

    /// CP949, not Latin-1: Korean in the header must not corrupt the parse,
    /// and a UTF-16LE BOM must still be honoured.
    #[test]
    fn cp949_and_bom_inputs_both_decode() {
        // CP949 bytes for a Korean word inside a comment line
        let mut cp949 = b"//".to_vec();
        cp949.extend_from_slice(&[0xC7, 0xD1, 0xB1, 0xB9]); // "\ud55c\uad6d"
        cp949.extend_from_slice(b"\r\nITEM_B\tres\\b.efp\t100\tBip01\r\n");
        let table = parse_table(&cp949).unwrap();
        assert_eq!(table.len(), 1);
        assert!(table.contains_key("ITEM_B"));

        let utf16: Vec<u16> = "ITEM_C\tres\\c.efp\t100\tBip01\r\n"
            .encode_utf16()
            .collect();
        let mut bytes = vec![0xFF, 0xFE];
        for u in utf16 {
            bytes.extend_from_slice(&u.to_le_bytes());
        }
        let table = parse_table(&bytes).unwrap();
        assert!(
            table.contains_key("ITEM_C"),
            "BOM-prefixed UTF-16LE decodes"
        );
    }
}
