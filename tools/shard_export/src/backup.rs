//! The tables of an uncompressed SQL Server backup, read from its bytes, with
//! no database server.
//!
//! The backup holds the database's 8 KB pages as they lie on disk. A page's
//! header names the object its rows belong to, and its end lists where each
//! row starts, so a table is read page by page and nothing else in the file is
//! taken for one of its rows. Which object a name means and what its columns
//! are stands in two system tables, read the same way: `sysschobjs` and
//! `syscolpars`. Tables made before SQL Server 2005, as the vSRO ones are,
//! carry their object id in the page header; newer ones do not and are not
//! found.

use std::collections::{BTreeMap, HashMap};

use sro_textdata::decode_textdata;

const PAGE: usize = 8192;
const SECTOR: usize = 512;

/// The object ids of the two system tables.
const SYSSCHOBJS: u32 = 34;
const SYSCOLPARS: u32 = 41;

pub struct Backup {
    bytes: Vec<u8>,
    /// Where each object's data pages in use start.
    pages: HashMap<u32, Vec<usize>>,
}

/// A table as text: its column names and its rows, by the first column.
#[derive(Debug, PartialEq)]
pub struct Rows {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Rows {
    /// The table with these columns alone.
    pub fn only(&self, names: &[&str]) -> Result<Rows, String> {
        let place = |name: &&str| {
            let place = self.columns.iter().position(|column| column == name);
            place.ok_or_else(|| format!("no column {name}"))
        };
        let places = names.iter().map(place).collect::<Result<Vec<_>, _>>()?;
        let pick = |row: &Vec<String>| places.iter().map(|&at| row[at].clone()).collect();
        Ok(Rows {
            columns: pick(&self.columns),
            rows: self.rows.iter().map(pick).collect(),
        })
    }
}

struct Column {
    name: String,
    kind: Kind,
}

#[derive(Clone, Copy)]
enum Kind {
    U8,
    I16,
    I32,
    F32,
    Text,
}

impl Backup {
    pub fn new(mut bytes: Vec<u8>) -> Result<Backup, String> {
        let (mut data, mut maps) = (Vec::new(), HashMap::new());
        let mut at = 0;
        while let Some(page) = bytes.get_mut(at..at + PAGE) {
            if !is_page(page) {
                at += SECTOR;
                continue;
            }
            restore_torn_bits(page);
            match page[1] {
                DATA_PAGE => data.push(at),
                MAP_PAGE => drop(maps.insert(place(page), at)),
                _ => {}
            }
            at += PAGE;
        }
        let mut pages: HashMap<u32, Vec<usize>> = HashMap::new();
        for at in data {
            let page = &bytes[at..at + PAGE];
            let (file, number) = place(page);
            let first = number / MAPPED * MAPPED;
            let map = maps.get(&(file, first.max(1)));
            let map = map.ok_or_else(|| format!("no map says whether page {number} is in use"))?;
            if bytes[map + 100 + (number - first) as usize] & IN_USE != 0 {
                pages.entry(u32_at(page, 24)).or_default().push(at);
            }
        }
        Ok(Backup { bytes, pages })
    }

    /// The user table `name`.
    pub fn table(&self, name: &str) -> Result<Rows, String> {
        if self.pages.is_empty() {
            return Err("no database pages: compressed, or no SQL Server backup".to_owned());
        }
        let ids: Vec<u32> = self
            .rows(SYSSCHOBJS)
            .filter(|row| row.0[17..19] == *b"U " && system_name(row.text(0)) == name)
            .map(|row| u32_at(row.0, 4))
            .collect();
        let [id] = ids[..] else {
            return Err(format!("{} tables are named {name}", ids.len()));
        };
        let columns = self.columns(id).map_err(|e| format!("{name}: {e}"))?;
        let mut rows = self
            .rows(id)
            .map(|row| values(&row, &columns))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("{name}: {e}"))?;
        rows.sort_by_key(|row| row[0].parse::<i64>().unwrap_or_default());
        Ok(Rows {
            columns: columns.into_iter().map(|c| c.name).collect(),
            rows,
        })
    }

    /// The columns of the table with this object id, in their order.
    fn columns(&self, table: u32) -> Result<Vec<Column>, String> {
        let mut columns = BTreeMap::new();
        for row in self.rows(SYSCOLPARS) {
            // `number` tells a procedure's parameters from a table's columns.
            let (id, number) = (u32_at(row.0, 4), u16_at(row.0, 8));
            if id != table || number != 0 {
                continue;
            }
            let name = system_name(row.text(0));
            let kind = match row.0[14] {
                48 => Kind::U8,
                52 => Kind::I16,
                56 => Kind::I32,
                59 => Kind::F32,
                167 => Kind::Text,
                other => return Err(format!("column {name} is of type {other}, not read here")),
            };
            columns.insert(u32_at(row.0, 10), Column { name, kind });
        }
        Ok(columns.into_values().collect())
    }

    /// The rows on the data pages of `object`.
    fn rows(&self, object: u32) -> impl Iterator<Item = Record<'_>> {
        let pages = self.pages.get(&object).into_iter().flatten();
        pages.flat_map(|&at| {
            let page = &self.bytes[at..at + PAGE];
            (0..usize::from(u16_at(page, 22)))
                .map(move |slot| usize::from(u16_at(page, PAGE - 2 * (slot + 1))))
                .filter(|&start| start != 0)
                .map(move |start| Record(&page[start..]))
                .filter(Record::is_live)
        })
    }
}

/// The page type of a table's rows.
const DATA_PAGE: u8 = 1;

/// The page type that has a byte for each of the next `MAPPED` pages of its
/// file, its own too. A page the database gave back keeps its header and its
/// rows; only this byte tells it from one in use.
const MAP_PAGE: u8 = 11;
const MAPPED: u32 = 8088;
const IN_USE: u8 = 0x40;

/// The file of a page and its number there. Page 0 is the file's header, so
/// the first map is page 1.
fn place(page: &[u8]) -> (u16, u32) {
    (u16_at(page, 36), u32_at(page, 32))
}

/// The page is protected by torn-page detection.
const TORN: u16 = 0x100;

/// Whether these bytes are a page: a header of version 1 with a known type,
/// and either the mark of torn-page detection at the end of each sector or a
/// row directory that points into the page.
fn is_page(page: &[u8]) -> bool {
    if page[0] != 1 || !(1..=20).contains(&page[1]) {
        return false;
    }
    if u16_at(page, 4) & TORN != 0 {
        let mark = page[60] & 3;
        let marked = |sector: usize| page[sector * SECTOR + SECTOR - 1] & 3 == mark;
        return matches!(mark, 1 | 2) && (1..16).all(marked);
    }
    let slots = usize::from(u16_at(page, 22));
    slots > 0
        && 96 + 2 * slots <= PAGE
        && (0..slots).all(|slot| {
            let start = usize::from(u16_at(page, PAGE - 2 * (slot + 1)));
            start == 0 || (96..PAGE - 2 * slots).contains(&start)
        })
}

/// Torn-page detection writes a mark over the low two bits of the last byte
/// of every sector but the first, and keeps the real bits in the header.
fn restore_torn_bits(page: &mut [u8]) {
    if u16_at(page, 4) & TORN == 0 {
        return;
    }
    let bits = u32_at(page, 60);
    for sector in 1..16 {
        let last = &mut page[sector * SECTOR + SECTOR - 1];
        *last = (*last & !3) | ((bits >> (2 * sector)) & 3) as u8;
    }
}

/// One row and what follows it on its page: two status bytes, where the
/// fixed columns end, those columns, the number of columns, a bit for each that is
/// NULL, then the ends of the text columns and the texts.
struct Record<'a>(&'a [u8]);

impl<'a> Record<'a> {
    /// Not deleted, and no stub of a row that moved.
    fn is_live(&self) -> bool {
        (self.0[0] >> 1) & 7 == 0
    }

    fn fixed_end(&self) -> usize {
        usize::from(u16_at(self.0, 2))
    }

    fn columns(&self) -> usize {
        usize::from(u16_at(self.0, self.fixed_end()))
    }

    /// A column added after the row was written counts as NULL.
    fn is_null(&self, column: usize) -> bool {
        let bitmap = self.fixed_end() + 2;
        column >= self.columns() || (self.0[bitmap + column / 8] >> (column % 8)) & 1 != 0
    }

    /// The `n`th text column; empty if the row ends before it.
    fn text(&self, n: usize) -> &'a [u8] {
        let count_at = self.fixed_end() + 2 + self.columns().div_ceil(8);
        let has_texts = self.0[0] & 0x20 != 0;
        if !has_texts || n >= usize::from(u16_at(self.0, count_at)) {
            return &[];
        }
        let count = usize::from(u16_at(self.0, count_at));
        let ends = count_at + 2;
        let end = |n| usize::from(u16_at(self.0, ends + 2 * n) & 0x7FFF);
        let start = if n == 0 { ends + 2 * count } else { end(n - 1) };
        &self.0[start..end(n)]
    }
}

/// A row's columns as text, NULL as nothing. The fixed ones lie in column
/// order from byte 4 on; a row they do not fill exactly is an error, for its
/// values would be read from the wrong places.
fn values(row: &Record, columns: &[Column]) -> Result<Vec<String>, String> {
    let (mut at, mut texts) = (4, 0);
    let mut out = Vec::with_capacity(columns.len());
    for (n, column) in columns.iter().enumerate() {
        let here = at;
        let value = match column.kind {
            Kind::U8 => {
                at += 1;
                row.0[here].to_string()
            }
            Kind::I16 => {
                at += 2;
                u16_at(row.0, here).cast_signed().to_string()
            }
            Kind::I32 => {
                at += 4;
                u32_at(row.0, here).cast_signed().to_string()
            }
            Kind::F32 => {
                at += 4;
                f32::from_bits(u32_at(row.0, here)).to_string()
            }
            Kind::Text => {
                texts += 1;
                korean(row.text(texts - 1))
            }
        };
        out.push(if row.is_null(n) { String::new() } else { value });
    }
    if at != row.fixed_end() {
        return Err(format!(
            "a row's fixed columns end at {}, not at {at}",
            row.fixed_end()
        ));
    }
    Ok(out)
}

/// The database's text, CP949, on one line and without tabs.
fn korean(bytes: &[u8]) -> String {
    let text = decode_textdata(bytes).replace(|c: char| c.is_control(), " ");
    text.trim_end().to_owned()
}

/// A name in the system tables: UTF-16 without the mark the decoder goes by.
fn system_name(bytes: &[u8]) -> String {
    decode_textdata(&[&[0xFF, 0xFE][..], bytes].concat())
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}
