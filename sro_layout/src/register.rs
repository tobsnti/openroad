//! The window register `resinfo\ginterface.txt` (KONZEPT/06 §6.1.7) and our
//! table window class -> layout file `assets/ui/class_layouts.tsv` (§6.1.8).
//!
//! Idea: `ginterface.txt` is an ordinary resinfo file whose controls are whole
//! windows (class, screen rect, frame, title); it reads through
//! [`read_resinfo`](crate::read_resinfo) like any layout. Which file a class
//! builds its controls from the original keeps in code, so that part is our
//! own table, filled from facts and checked against the player's data.

use thiserror::Error;

use crate::tree::{Art, IRect, LayoutDoc};

/// `assets/ui/class_layouts.tsv`, built into the program.
pub const CLASS_LAYOUTS: &str = include_str!("../../assets/ui/class_layouts.tsv");

/// The windows `ginterface.txt` declares, after the `#ifdef` pass.
#[derive(Debug)]
pub struct Register {
    pub entries: Vec<RegisterEntry>,
}

/// One window of the register.
#[derive(Debug, Clone, PartialEq)]
pub struct RegisterEntry {
    /// The section it stands in (`Create` holds the HUD's windows).
    pub section: String,
    /// `CIFExchange`
    pub class: String,
    /// `GDR_EXCHANGE`
    pub name: String,
    pub id: i32,
    /// On screen; `0,0` as position means "placed by the window service"
    /// (61 of the 90 blocks before the `#ifdef` pass).
    pub rect: IRect,
    /// `interface\frame\mframe_wnd_`
    pub frame: Art,
    /// `UIIT_STT_EXCHANGE`
    pub title_key: Option<String>,
    /// How the title is set: the block's raw values.
    pub font_index: i32,
    /// ARGB.
    pub font_color: u32,
    pub halign: i32,
    pub valign: i32,
    pub style: i32,
}

impl Register {
    /// Every control of the parsed `ginterface.txt` is one window.
    pub fn from_doc(doc: &LayoutDoc) -> Self {
        let entries = doc
            .windows
            .iter()
            .flat_map(|window| {
                window.root.iter().map(|node| RegisterEntry {
                    section: window.section.clone(),
                    class: node.class.clone(),
                    name: node.name.clone(),
                    id: node.id,
                    rect: node.rect,
                    frame: node.art.clone(),
                    title_key: node.text_key.clone(),
                    font_index: node.font_index,
                    font_color: node.font_color,
                    halign: node.halign,
                    valign: node.valign,
                    style: node.style,
                })
            })
            .collect();
        Self { entries }
    }

    /// The block that gives a window its place, size, frame and title: the one
    /// `name`d, else the only one of `class`. `Err(n)` when the class has `n`
    /// blocks and none is named.
    pub fn block(
        &self,
        class: Option<&str>,
        name: Option<&str>,
    ) -> Result<Option<&RegisterEntry>, usize> {
        if let Some(name) = name {
            return Ok(self.entries.iter().find(|entry| entry.name == name));
        }
        let of_class: Vec<_> = (self.entries.iter())
            .filter(|entry| Some(entry.class.as_str()) == class)
            .collect();
        match of_class.as_slice() {
            [] => Ok(None),
            [one] => Ok(Some(*one)),
            _ => Err(of_class.len()),
        }
    }
}

/// The columns of `class_layouts.tsv`, in order.
pub const CLASS_LAYOUT_COLUMNS: [&str; 7] = [
    "class", "file", "section", "zeuge", "geprueft", "ebene", "wndpos",
];

/// One row of `class_layouts.tsv`. An empty cell is `None`.
#[derive(Debug, Clone, PartialEq)]
pub struct ClassLayout {
    pub class: String,
    /// `ifexchange.txt` under `resinfo\`; `None` for a window that has no
    /// layout file and is built from its register block alone.
    pub file: Option<String>,
    /// `None` when the file has no single window section and the caller
    /// picks one (the `ps*.txt` scenes, `ifextquickslot.txt`).
    pub section: Option<String>,
    /// Who says so: `reimagined`, `theopensro` or `eigen`.
    pub witness: String,
    /// Date of the data run that checked the row.
    pub checked: String,
    /// The layer the class's windows stand on: a constant of the client's
    /// `hud::layer` by its name in lower case (`system`); none is `window`.
    pub layer: Option<String>,
    /// Slot 0-9 in `wndpos.dat`; filled by the window service.
    pub wndpos: Option<u8>,
}

#[derive(Debug, Error, PartialEq)]
pub enum TableError {
    #[error("class_layouts.tsv: the header is not {CLASS_LAYOUT_COLUMNS:?}")]
    Header,
    #[error("class_layouts.tsv line {0}: {1}")]
    Row(usize, &'static str),
}

/// Parse `class_layouts.tsv`: a header row, then one tab-separated row per
/// class.
pub fn read_class_layouts(text: &str) -> Result<Vec<ClassLayout>, TableError> {
    let mut lines = text.lines().enumerate();
    match lines.next() {
        Some((_, header)) if header.split('\t').eq(CLASS_LAYOUT_COLUMNS) => {}
        _ => return Err(TableError::Header),
    }
    lines
        .filter(|(_, line)| !line.is_empty())
        .map(|(i, line)| {
            let cells: Vec<&str> = line.split('\t').collect();
            let [class, file, section, witness, checked, layer, wndpos] = cells[..] else {
                return Err(TableError::Row(i + 1, "not 7 cells"));
            };
            let cell = |s: &str| (!s.is_empty()).then(|| s.to_owned());
            Ok(ClassLayout {
                class: class.to_owned(),
                file: cell(file),
                section: cell(section),
                witness: witness.to_owned(),
                checked: checked.to_owned(),
                layer: cell(layer),
                wndpos: match wndpos {
                    "" => None,
                    slot => Some(slot.parse().map_err(|_| TableError::Row(i + 1, "wndpos"))?),
                },
            })
        })
        .collect()
}

#[cfg(test)]
mod test {
    use std::collections::HashSet;

    use super::*;
    use crate::preprocess::Defines;
    use crate::read_resinfo;

    const TABLE: &str = CLASS_LAYOUTS;

    fn block(name: &str, class: &str, rect: &str, ddj: &str, text: &str) -> String {
        format!(
            "\t{name}:{class}\n\t{{\n\t\tDDJ=STRING,\"{ddj}\"\n\t\tFontColor=COLOR,\"255,10,20,30\"\n\
             \t\tFontIndex=INTEGER,\"2\"\n\t\tHAlign=INTEGER,\"1\"\n\t\tID=INTEGER,\"26\"\n\
             \t\tRect=RECT,\"{rect}\"\n\t\tStyle=INTEGER,\"4\"\n\t\tText=STRING,\"{text}\"\n\
             \t\tVAlign=INTEGER,\"1\"\n\t}}\n"
        )
    }

    /// Every control of every section is a window; the `#ifdef` pass picks
    /// one of two blocks with the same name.
    #[test]
    fn each_control_of_ginterface_is_a_window() {
        let text = format!(
            "Interface Text\nSection = Create,\"0,0,0,0\",\"0\"\n{{\n#ifdef BIG\n{}#else\n{}#endif\n}}\n\
             Section = IFStall,\"0,0,0,0\",\"0\"\n{{\n{}}}\n",
            block("GDR_EXCHANGE", "CIFExchange", "200,200,363,363", r"interface\\frame\\mframe_wnd_", "UIIT_STT_EXCHANGE"),
            block("GDR_EXCHANGE", "CIFExchange", "200,200,254,361", r"interface\\frame\\mframe_wnd_", "UIIT_STT_EXCHANGE"),
            block("GDR_STALL", "CIFStall", "0,0,300,400", "", ""),
        );
        let doc = read_resinfo("ginterface.txt", text.as_bytes(), &Defines::parse("BIG")).unwrap();
        let register = Register::from_doc(&doc);
        let [exchange, stall] = &register.entries[..] else {
            panic!("two windows: {:?}", register.entries);
        };
        assert_eq!(
            exchange,
            &RegisterEntry {
                section: "Create".into(),
                class: "CIFExchange".into(),
                name: "GDR_EXCHANGE".into(),
                id: 26,
                rect: IRect {
                    x: 200,
                    y: 200,
                    w: 363,
                    h: 363
                },
                // the path as the file spells it, doubled backslashes included
                frame: Art::Frame {
                    prefix: r"interface\\frame\\mframe_wnd_".into()
                },
                title_key: Some("UIIT_STT_EXCHANGE".into()),
                font_index: 2,
                font_color: 0xFF0A141E,
                halign: 1,
                valign: 1,
                style: 4,
            }
        );
        assert_eq!(
            (
                stall.section.as_str(),
                stall.frame.clone(),
                stall.title_key.clone()
            ),
            ("IFStall", Art::None, None)
        );
    }

    /// The block a window is framed by: the one it names, else its class's only
    /// one. A class with several blocks and no name has none.
    #[test]
    fn a_window_finds_its_register_block() {
        let frame = r"interface\\frame\\mframe_wnd_";
        let text = format!(
            "Interface Text\nSection = Create,\"0,0,0,0\",\"0\"\n{{\n{}{}{}}}\n",
            block(
                "GDR_STORAGEROOM",
                "CIFStorageRoom",
                "0,0,254,317",
                frame,
                "UIIT_STT_STORAGEROOM"
            ),
            block(
                "GDR_GUILDSTORAGEROOM",
                "CIFStorageRoom",
                "0,0,254,317",
                frame,
                "UIIT_STT_GUILD_WAREHOUSE"
            ),
            block(
                "GDR_EXCHANGE",
                "CIFExchange",
                "200,200,254,361",
                frame,
                "UIIT_STT_EXCHANGE"
            ),
        );
        let doc = read_resinfo("ginterface.txt", text.as_bytes(), &Defines::default()).unwrap();
        let register = Register::from_doc(&doc);
        let found = |class: Option<&str>, name: Option<&str>| {
            register
                .block(class, name)
                .map(|entry| entry.map(|entry| entry.name.as_str()))
        };
        let storage = Some("CIFStorageRoom");
        assert_eq!(
            found(storage, Some("GDR_GUILDSTORAGEROOM")),
            Ok(Some("GDR_GUILDSTORAGEROOM"))
        );
        assert_eq!(found(Some("CIFExchange"), None), Ok(Some("GDR_EXCHANGE")));
        assert_eq!(found(None, Some("GDR_EXCHANGE")), Ok(Some("GDR_EXCHANGE")));
        assert_eq!(found(storage, None), Err(2));
        assert_eq!(found(storage, Some("GDR_NO_SUCH")), Ok(None));
        assert_eq!(found(Some("CNoSuchWindow"), None), Ok(None));
        assert_eq!(found(None, None), Ok(None));
    }

    #[test]
    fn a_table_row_reads_with_empty_cells_as_none() {
        let rows = read_class_layouts(
            "class\tfile\tsection\tzeuge\tgeprueft\tebene\twndpos\n\
             CIFExchange\tifexchange.txt\tCreate\treimagined\t2026-12-24\t\t3\n\
             CIFLoading\t\t\teigen\t2026-12-24\t\t\n",
        )
        .unwrap();
        assert_eq!(rows[0].file.as_deref(), Some("ifexchange.txt"));
        assert_eq!(rows[0].wndpos, Some(3));
        assert_eq!(
            (
                rows[1].file.clone(),
                rows[1].section.clone(),
                rows[1].layer.clone()
            ),
            (None, None, None)
        );
        assert_eq!(read_class_layouts("class\tfile\n"), Err(TableError::Header));
        assert_eq!(
            read_class_layouts(
                "class\tfile\tsection\tzeuge\tgeprueft\tebene\twndpos\nCIFX\tx.txt\n"
            ),
            Err(TableError::Row(2, "not 7 cells"))
        );
    }

    /// The table in the repo reads, names each class once and only known
    /// witnesses.
    #[test]
    fn the_repo_table_reads() {
        let rows = read_class_layouts(TABLE).unwrap();
        let classes: HashSet<_> = rows.iter().map(|r| &r.class).collect();
        assert_eq!(classes.len(), rows.len(), "a class twice");
        assert!(rows
            .iter()
            .all(|r| ["reimagined", "theopensro", "eigen"].contains(&r.witness.as_str())));
    }
}
