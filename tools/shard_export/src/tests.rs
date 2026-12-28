//! Tests on a backup made here: two system tables and the user tables the
//! test names, on pages with torn-page detection as the vSRO database has it.

use super::*;
use sro_textdata::decode_textdata;

const PAGE: usize = 8192;

/// A column's name and its type number.
type Columns<'a> = &'a [(&'a str, u8)];

const INT: u8 = 56;
const SMALLINT: u8 = 52;
const TINYINT: u8 = 48;
const REAL: u8 = 59;
const VARCHAR: u8 = 167;

const HIVE: Columns = &[
    ("dwHiveID", INT),
    ("btKeepMonsterCountType", TINYINT),
    ("dwOverwriteMaxTotalCount", INT),
    ("fMonsterCountPerPC", REAL),
    ("dwSpawnSpeedIncreaseRate", INT),
    ("dwMaxIncreaseRate", INT),
    ("btFlag", TINYINT),
    ("GameWorldID", SMALLINT),
    ("HatchObjType", SMALLINT),
    ("szDescString128", VARCHAR),
];

const QUOTATION: Columns = &[
    ("ID", INT),
    ("Service", INT),
    ("AssocNPC", INT),
    ("RefItemID", INT),
    ("BaseQuot", REAL),
    ("Quot_LB", REAL),
    ("Quot_UB", REAL),
    ("BaseStockAmount", INT),
    ("FluctuateAmount", INT),
    ("CurStockAmount", INT),
];

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// A row as SQL Server lays it out; `status` 0 is a row in use, 6 a deleted
/// one.
fn record(status: u8, fixed: &[u8], columns: u16, text: &[u8]) -> Vec<u8> {
    let mut row = vec![0x30 | (status << 1), 0];
    row.extend((4 + fixed.len() as u16).to_le_bytes());
    row.extend(fixed);
    row.extend(columns.to_le_bytes());
    row.extend(vec![0; usize::from(columns.div_ceil(8))]);
    row.extend(1u16.to_le_bytes());
    let end = row.len() + 2 + text.len();
    row.extend((end as u16).to_le_bytes());
    row.extend(text);
    row
}

/// A data page of `object`; its last byte in each sector carries the mark of
/// torn-page detection, the bits under it are in the header.
fn page(object: u32, rows: &[Vec<u8>]) -> Vec<u8> {
    let mut page = vec![0; PAGE];
    (page[0], page[1]) = (1, 1);
    page[4..6].copy_from_slice(&0x100u16.to_le_bytes());
    page[22..24].copy_from_slice(&(rows.len() as u16).to_le_bytes());
    page[24..28].copy_from_slice(&object.to_le_bytes());
    let mut at = 96;
    for (slot, row) in rows.iter().enumerate() {
        page[at..at + row.len()].copy_from_slice(row);
        let directory = PAGE - 2 * (slot + 1);
        page[directory..directory + 2].copy_from_slice(&(at as u16).to_le_bytes());
        at += row.len();
    }
    assert!(at <= PAGE - 2 * rows.len(), "the rows fit the page");
    let mut bits = 1u32;
    for sector in 1..16 {
        let last = &mut page[sector * 512 + 511];
        bits |= u32::from(*last & 3) << (2 * sector);
        *last = (*last & !3) | 1;
    }
    page[60..64].copy_from_slice(&bits.to_le_bytes());
    page
}

/// A backup of the table `name`, object 77, its rows on the given pages, of
/// which the database gave back the last `given_back`.
fn backup(name: &str, columns: Columns, pages: &[Vec<Vec<u8>>], given_back: usize) -> Backup {
    let mut object = 77u32.to_le_bytes().to_vec();
    object.extend([0; 9]);
    object.extend(b"U ");
    let objects = [record(0, &object, 11, &utf16(name))];
    let columns: Vec<_> = (1u32..)
        .zip(columns)
        .map(|(n, (name, kind))| {
            let mut column = 77u32.to_le_bytes().to_vec();
            column.extend([0; 2]);
            column.extend(n.to_le_bytes());
            column.push(*kind);
            record(0, &column, 12, &utf16(name))
        })
        .collect();
    let mut data = vec![page(34, &objects), page(41, &columns)];
    data.extend(pages.iter().map(|rows| page(77, rows)));
    // Page 0 is the file's header, 1 the map of the pages in use.
    let mut map = vec![0; 4 + 8088];
    map[4..][..2 + data.len() - given_back].fill(0x44);
    let mut map = page(99, &[map]);
    map[1] = 11;
    data.insert(0, map);

    // What a tape header puts before the first page.
    let mut bytes = vec![0xA5; 3 * 512];
    for (number, mut page) in (1u32..).zip(data) {
        page[32..36].copy_from_slice(&number.to_le_bytes());
        page[36..38].copy_from_slice(&1u16.to_le_bytes());
        bytes.extend(page);
    }
    Backup::new(bytes).unwrap()
}

fn hive(status: u8, id: i32, world: i16, text: &[u8]) -> Vec<u8> {
    let mut fixed = id.to_le_bytes().to_vec();
    fixed.push(1);
    fixed.extend((id * 2).to_le_bytes());
    fixed.extend(2.5f32.to_le_bytes());
    fixed.extend(30i32.to_le_bytes());
    fixed.extend(80i32.to_le_bytes());
    fixed.push(0);
    fixed.extend(world.to_le_bytes());
    fixed.extend(1i16.to_le_bytes());
    record(status, &fixed, 10, text)
}

/// Of a table that the client has most of, only the named columns are taken.
#[test]
fn a_table_is_cut_to_the_named_columns() {
    let text = |fields: &[&str]| -> Vec<String> { fields.iter().map(|&f| f.to_owned()).collect() };
    let table = Rows {
        columns: text(&["Service", "ID", "Link"]),
        rows: vec![text(&["1", "7", "3"])],
    };
    let cut = Rows {
        columns: text(&["ID", "Link"]),
        rows: vec![text(&["7", "3"])],
    };
    assert_eq!(table.only(&["ID", "Link"]).unwrap(), cut);
    assert_eq!(table.only(&["Price"]), Err("no column Price".to_owned()));
}

/// Two full pages of rows come out as the table the server reads, by id,
/// without a deleted one and those on a page given back: every value, also
/// where a sector ends, and the text, CP949 with a line break in the
/// database, on one line.
#[test]
fn a_table_is_exported_whole() {
    let text = b"\xB3\xD7 A\r\nB";
    let row = |id| hive(0, id, 1, text);
    let first: Vec<_> = (101..=250).map(row).collect();
    let mut second: Vec<_> = (1..=100).map(row).collect();
    second.push(hive(6, 999, 1, text));
    // Rows of before, on a page that is free by now.
    let old = vec![hive(0, 1000, 1, text)];
    let backup = backup("Tab_RefHive", HIVE, &[first, second, old], 1);

    let folder = std::env::temp_dir().join(format!("shard_export_{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    export::<RefHive>(&backup, "Tab_RefHive", &folder).unwrap();
    let table = Table::<RefHive>::load(folder.as_path());
    let written = decode_textdata(&fs::read(folder.join("refhive.tsv")).unwrap());
    fs::remove_dir_all(&folder).unwrap();

    let expected: Vec<_> = (1..=250)
        .map(|id| RefHive {
            id,
            by_players: 1,
            count: id * 2,
            monsters_per_player: 2.5,
            speed_step: 30,
            speed_most: 80,
            world: 1,
            hatches: 1,
        })
        .collect();
    assert_eq!(table.unwrap().rows(), expected);
    let lines: Vec<_> = written.lines().take(2).collect();
    assert!(lines[0].starts_with("// dwHiveID\tbtKeepMonsterCountType\t"));
    assert_eq!(lines[1], "1\t1\t2\t2.5\t30\t80\t0\t1\t1\t\u{b124} A  B");
}

/// `Service` is not the first column here, so a row out of use comes out too.
#[test]
fn the_rates_of_the_trade_goods_are_exported() {
    let row = |id: u32, service: u32| {
        let rates = [2.5f32, 2.0, 3.0].map(f32::to_bits);
        let numbers = [&[id, service, 7, 9][..], &rates, &[1000, 10, 990]].concat();
        let fixed: Vec<u8> = numbers.into_iter().flat_map(u32::to_le_bytes).collect();
        record(0, &fixed, 10, b"")
    };
    let backup = backup(
        "_ItemQuotation",
        QUOTATION,
        &[vec![row(2, 0), row(1, 1)]],
        0,
    );

    let folder = std::env::temp_dir().join(format!("shard_export_rates_{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    export::<ItemQuotation>(&backup, "_ItemQuotation", &folder).unwrap();
    let table = Table::<ItemQuotation>::load(folder.as_path());
    fs::remove_dir_all(&folder).unwrap();

    let expected = [(1, 1), (2, 0)].map(|(id, service)| ItemQuotation {
        id,
        service,
        npc: 7,
        item: 9,
        rate: 2.5,
        lowest: 2.0,
        highest: 3.0,
        stock: 1000,
        step: 10,
    });
    assert_eq!(table.unwrap().rows(), expected);
}

#[test]
fn what_cannot_be_read_is_an_error() {
    let missing = backup("Tab_RefHive", HIVE, &[], 0).table("Tab_RefNest");
    assert_eq!(missing.unwrap_err(), "0 tables are named Tab_RefNest");

    // A column more in the catalogue than in the row: nothing is guessed.
    let mut wider = HIVE.to_vec();
    wider.insert(9, ("Added", INT));
    let rows = vec![vec![hive(0, 1, 1, b"x")]];
    let altered = backup("Tab_RefHive", &wider, &rows, 0).table("Tab_RefHive");
    let error = "Tab_RefHive: a row's fixed columns end at 30, not at 34";
    assert_eq!(altered.unwrap_err(), error);

    let none = Backup::new(vec![0; 3 * PAGE]).unwrap();
    let none = none.table("Tab_RefHive");
    let error = "no database pages: compressed, or no SQL Server backup";
    assert_eq!(none.unwrap_err(), error);
}
