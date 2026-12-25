//! "Build every layout" (KONZEPT/06 §6.7.1, stage a): every resinfo file,
//! every `.2dt` file and the window register of the player's data read into
//! trees, checked against the counts of A5b. A data run, so `#[ignore]` in a
//! plain `cargo test`; missing data is a failure, not a skip.
//!
//! Idea: one walk collects the counts and every error as text; the data test
//! asserts the counts and an empty error list, and a self-test plants broken
//! files in a small fake Media folder and expects exactly their errors.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use sro_textdata::decode_textdata;

use crate::preprocess::Defines;
use crate::register::{read_class_layouts, Register};
use crate::resinfo::DEFINE_FILE;
use crate::tree::{read_2dt, read_resinfo, LayoutDoc, LayoutError, LayoutNode};

const TABLE: &str = include_str!("../../assets/ui/class_layouts.tsv");

#[derive(Debug, Default, PartialEq)]
struct Report {
    layouts: usize,
    other: usize,
    windows: usize,
    controls: usize,
    twodt_files: usize,
    records: usize,
    depths: [usize; 6],
    unknown_types: usize,
    register_windows: usize,
    table_rows: usize,
    errors: Vec<String>,
}

/// Files of `dir` by lower-case name, so the table can name them as the data
/// does (`ifexchange.txt`) whatever case the unpacker wrote.
fn files_in(dir: &Path) -> HashMap<String, PathBuf> {
    std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .map(|path| {
            (
                path.file_name().unwrap().to_string_lossy().to_lowercase(),
                path,
            )
        })
        .collect()
}

fn walk(media: &Path) -> Report {
    let mut report = Report::default();
    let defs = Defines::parse(&decode_textdata(
        &std::fs::read(media.join(DEFINE_FILE)).unwrap(),
    ));

    let resinfo = files_in(&media.join("resinfo"));
    let mut docs: HashMap<&str, LayoutDoc> = HashMap::new();
    for (name, path) in &resinfo {
        if !name.ends_with(".txt") {
            continue;
        }
        match read_resinfo(name, &std::fs::read(path).unwrap(), &defs) {
            Ok(doc) => {
                report.layouts += 1;
                report.windows += doc.windows.len();
                report.controls += doc.windows.iter().map(|w| w.root.len()).sum::<usize>();
                for (section, key) in doc.duplicate_keys() {
                    report
                        .errors
                        .push(format!("{name}: {section}: {} twice", key.0));
                }
                docs.insert(name, doc);
            }
            Err(LayoutError::NotLayout) => report.other += 1,
            Err(e) => report.errors.push(format!("{name}: {e}")),
        }
    }

    for (name, path) in files_in(&media.join("res_ui")) {
        if !name.ends_with(".2dt") {
            continue;
        }
        match read_2dt(&name, &std::fs::read(&path).unwrap()) {
            Ok(doc) => {
                report.twodt_files += 1;
                fn count(node: &LayoutNode, depth: usize, report: &mut Report) {
                    report.records += 1;
                    report.depths[depth] += 1;
                    report.unknown_types += usize::from(node.class.starts_with("2DT type"));
                    node.children
                        .iter()
                        .for_each(|child| count(child, depth + 1, report));
                }
                doc.windows[0]
                    .root
                    .iter()
                    .for_each(|root| count(root, 0, &mut report));
                for (_, key) in doc.duplicate_keys() {
                    report.errors.push(format!("{name}: {} twice", key.0));
                }
            }
            Err(e) => report.errors.push(format!("{name}: {e}")),
        }
    }

    let rows = read_class_layouts(TABLE).unwrap();
    report.table_rows = rows.len();
    if let Some(doc) = docs.get("ginterface.txt") {
        let register = Register::from_doc(doc);
        report.register_windows = register.entries.len();
        for entry in &register.entries {
            if !rows.iter().any(|row| row.class == entry.class) {
                report
                    .errors
                    .push(format!("register: {} has no table row", entry.class));
            }
        }
    } else {
        report.errors.push("no ginterface.txt".into());
    }
    for row in &rows {
        let Some(file) = &row.file else { continue };
        let Some(doc) = docs.get(file.to_lowercase().as_str()) else {
            report
                .errors
                .push(format!("table: {}: no layout {file}", row.class));
            continue;
        };
        let has = |section: &str| doc.windows.iter().find(|w| w.section == section);
        match &row.section {
            Some(section) if has(section).is_none_or(|w| w.root.is_empty()) => {
                report.errors.push(format!(
                    "table: {}: {file} has no controls in {section}",
                    row.class
                ));
            }
            None if has("Create").is_some() => {
                report
                    .errors
                    .push(format!("table: {}: {file} has Create, name it", row.class));
            }
            _ => {}
        }
    }
    report.errors.sort();
    report
}

/// Run with
/// `SRO_MEDIA_DIR=<dir> cargo test -p sro_layout --lib corpus -- --ignored --nocapture`.
#[test]
#[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
fn every_layout_builds() {
    let media = PathBuf::from(std::env::var("SRO_MEDIA_DIR").expect("SRO_MEDIA_DIR"));
    let report = walk(&media);
    println!("{report:?}");
    let Report {
        layouts,
        other,
        controls,
        twodt_files,
        records,
        depths,
        unknown_types,
        register_windows,
        errors,
        ..
    } = &report;
    // [F A5b B2, B3] and our own runs (M1.18-M1.20)
    assert_eq!((*layouts, *other, *controls), (236, 11, 3602));
    assert_eq!(
        (*twodt_files, *records, depths[0], *unknown_types),
        (42, 2312, 42, 0)
    );
    assert_eq!(*register_windows, 84);
    assert!(errors.is_empty(), "{errors:#?}");
}

/// The walk itself: planted broken files turn up as errors, the good ones as
/// counts.
#[test]
fn planted_broken_files_make_the_walk_red() {
    use crate::twodt::test::{entry_bytes, file_bytes};

    let media = std::env::temp_dir().join(format!("sro_layout_corpus_{}", std::process::id()));
    let write = |path: &str, bytes: &[u8]| {
        let path = media.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    };
    let layout =
        |body: &str| format!("Interface Text\nSection = Create,\"0,0,0,0\",\"0\"\n{{\n{body}}}\n");
    let block = |name: &str, class: &str| format!("{name}:{class}\n{{\n}}\n");
    write(DEFINE_FILE, b"");
    write(
        "resinfo/ginterface.txt",
        layout(&(block("GDR_EXCHANGE", "CIFExchange") + &block("GDR_X", "CIFNoSuchWindow")))
            .as_bytes(),
    );
    write(
        "resinfo/IFExchange.txt",
        layout(&block("A", "CIFStatic")).as_bytes(),
    );
    write("resinfo/ifunbalanced.txt", layout("#ifdef X\n").as_bytes());
    write(
        "resinfo/iftwice.txt",
        layout(&(block("A", "CIFStatic") + &block("A", "CIFButton"))).as_bytes(),
    );
    write("resinfo/notes.txt", b"not a layout");
    write(
        "res_ui/orphan.2dt",
        &file_bytes(&[
            entry_bytes("", 1, 10, 0, (0, 0, 9, 9), 1, 0),
            entry_bytes("", 4, 4, 99, (0, 0, 9, 9), 0, 0),
        ]),
    );
    write(
        "res_ui/ok.2dt",
        &file_bytes(&[
            entry_bytes("", 1, 10, 0, (0, 0, 9, 9), 1, 0),
            entry_bytes("", 77, 1, 0, (0, 0, 9, 9), 0, 0),
        ]),
    );

    let report = walk(&media);
    std::fs::remove_dir_all(&media).unwrap();
    assert_eq!(
        (
            report.layouts,
            report.other,
            report.twodt_files,
            report.records,
            report.unknown_types
        ),
        (3, 1, 1, 2, 1)
    );
    assert_eq!(report.register_windows, 2);
    let expected = [
        "ifunbalanced.txt: ",
        "iftwice.txt: Create: A twice",
        "orphan.2dt: record 4 has no parent",
        "register: CIFNoSuchWindow has no table row",
        "table: CCountBox: no layout ifbattery.txt",
    ];
    assert!(
        !report.errors.iter().any(|e| e.contains("CIFExchange")),
        "{:#?}",
        report.errors
    );
    for want in expected {
        assert!(
            report.errors.iter().any(|e| e.starts_with(want)),
            "missing {want:?} in {:#?}",
            report.errors
        );
    }
}
