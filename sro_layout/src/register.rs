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
                    style: node.style,
                })
            })
            .collect();
        Self { entries }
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
    /// Window layer (`popup`, `modal`, …); filled by the window service.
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
    use std::collections::{HashMap, HashSet};
    use std::path::PathBuf;

    use super::*;
    use crate::preprocess::Defines;
    use crate::read_resinfo;
    use crate::resinfo::decode_text;

    const TABLE: &str = include_str!("../../assets/ui/class_layouts.tsv");

    fn block(name: &str, class: &str, rect: &str, ddj: &str, text: &str) -> String {
        format!(
            "\t{name}:{class}\n\t{{\n\t\tDDJ=STRING,\"{ddj}\"\n\t\tID=INTEGER,\"26\"\n\
             \t\tRect=RECT,\"{rect}\"\n\t\tStyle=INTEGER,\"4\"\n\t\tText=STRING,\"{text}\"\n\t}}\n"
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

    /// Data run over the player's unpacked Media (`SRO_MEDIA_DIR`): the
    /// register reads, every register class has a table row, and every row
    /// with a file points at a layout file of the player's data whose section
    /// exists and holds controls. Run with
    /// `SRO_MEDIA_DIR=<dir> cargo test -p sro_layout --lib register -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn the_register_and_the_table_match_the_players_data() {
        let media = PathBuf::from(std::env::var("SRO_MEDIA_DIR").expect("SRO_MEDIA_DIR"));
        let defs = Defines::parse(&decode_text(
            &std::fs::read(media.join(crate::resinfo::DEFINE_FILE)).unwrap(),
        ));
        let files: HashMap<String, PathBuf> = std::fs::read_dir(media.join("resinfo"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .map(|p| (p.file_name().unwrap().to_string_lossy().to_lowercase(), p))
            .collect();
        let read = |file: &str| {
            let path = &files[&file.to_lowercase()];
            read_resinfo(file, &std::fs::read(path).unwrap(), &defs).unwrap()
        };

        let register = Register::from_doc(&read("ginterface.txt"));
        let rows = read_class_layouts(TABLE).unwrap();
        let by_class: HashMap<_, _> = rows.iter().map(|r| (r.class.as_str(), r)).collect();
        let unlisted: Vec<_> = register
            .entries
            .iter()
            .filter(|e| !by_class.contains_key(e.class.as_str()))
            .map(|e| &e.class)
            .collect();
        let placed = register
            .entries
            .iter()
            .filter(|e| (e.rect.x, e.rect.y) != (0, 0))
            .count();
        let without_file = register
            .entries
            .iter()
            .filter(|e| {
                by_class
                    .get(e.class.as_str())
                    .is_some_and(|r| r.file.is_none())
            })
            .count();

        let mut bad = Vec::new();
        for row in &rows {
            let Some(file) = &row.file else { continue };
            if !files.contains_key(&file.to_lowercase()) {
                bad.push(format!("{}: no file {file}", row.class));
                continue;
            }
            let doc = read(file);
            match &row.section {
                Some(section) => match doc.windows.iter().find(|w| &w.section == section) {
                    Some(window) if !window.root.is_empty() => {}
                    Some(_) => bad.push(format!("{}: {file} {section} is empty", row.class)),
                    None => bad.push(format!("{}: {file} has no {section}", row.class)),
                },
                None if doc.windows.iter().any(|w| w.section == "Create") => {
                    bad.push(format!("{}: {file} has Create, name it", row.class));
                }
                None => {}
            }
        }
        println!(
            "register: {} windows ({placed} placed, {without_file} without layout file), unlisted classes: {unlisted:?}; table: {} rows, {} with file, bad rows: {bad:?}",
            register.entries.len(),
            rows.len(),
            rows.iter().filter(|r| r.file.is_some()).count(),
        );
        assert!(unlisted.is_empty() && bad.is_empty());
    }
}
