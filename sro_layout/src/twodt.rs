//! The `.2dt` reader (`Media/res_ui`, the 4th-gen window descriptors),
//! without Bevy. The client wraps [`JMXV2DT`] in its asset type
//! (`TwoDtAsset`) and adds the Bevy views (`rect`, `color`, `local_rect`).

use std::convert::TryFrom;
use std::fmt::Debug;

use num_enum::TryFromPrimitive;
use sro_textdata::decode_textdata;

/// One `.2dt` file: the records of one window, in file order.
#[derive(Debug)]
pub struct JMXV2DT {
    entry_count: u32,
    entries: Vec<Jmxv2dtEntry>,
}

pub type SroNewInterface = JMXV2DT;

/// Bytes per entry. `(filesize - 4) / entryCount == 976` holds exactly in all
/// 42 corpus files (2,312 entries), so a short tail means a truncated file
/// rather than a layout we do not know.
///
/// **Coordinate space, for whoever builds the first consumer**: these rects are
/// absolute coordinates in one flat design space, and a child is *not* clipped
/// to or re-based on its parent — 9 of the 42 files place at least one child at
/// an x or y smaller than their root's. Local layout is `child.xy - root.xy`,
/// which is a no-op for the roots authored at `(0,0)` and only those. See
/// `docs/formats/newinterface-2dt.md`.
const ENTRY_SIZE: usize = 976;

impl JMXV2DT {
    /// Every entry, in file order.
    pub fn entries(&self) -> &[Jmxv2dtEntry] {
        &self.entries
    }

    /// The `entry_count` the header declared — which may exceed
    /// `entries().len()` on a truncated file, and that difference is the
    /// signal a caller wants.
    pub fn declared_entry_count(&self) -> u32 {
        self.entry_count
    }

    /// The window's root. Exactly one entry per file carries `is_root = 1`
    /// across all 42 corpus files, so this is the descriptor's own idea of
    /// "the window", not a heuristic.
    pub fn root(&self) -> Option<&Jmxv2dtEntry> {
        self.entries.iter().find(|entry| entry.is_root())
    }

    /// Look an entry up by its `Id` — what `ContentId` points at on a tab
    /// button, and what `parent_id` refers to.
    pub fn entry(&self, id: u32) -> Option<&Jmxv2dtEntry> {
        self.entries.iter().find(|entry| entry.id() == id)
    }

    /// Look an entry up by its descriptor name (`CNIFBattleArenaRuleWnd`, …).
    pub fn entry_by_name(&self, name: &str) -> Option<&Jmxv2dtEntry> {
        self.entries.iter().find(|entry| entry.name() == name)
    }

    /// The direct children of `id`, in file order.
    pub fn children_of(&self, id: u32) -> impl Iterator<Item = &Jmxv2dtEntry> {
        self.entries
            .iter()
            .filter(move |entry| entry.parent_id() == id)
    }

    /// Parse a `.2dt` file. A file shorter than its header or its declared
    /// count yields the whole records it has.
    /// An entry's `x, y, w, h` **relative to the window root**.
    ///
    /// 2DT rects are absolute coordinates in one flat design space: a child is
    /// neither clipped to nor offset from its parent, and 9 of the 42 corpus
    /// files place at least one child at an x or y *smaller* than their root's.
    /// So local layout is `child.xy - root.xy` — a no-op only for the roots
    /// authored at `(0,0)`, e.g. `arena_game_result.2dt`, which the client
    /// centres at runtime. Without a root the absolute rect is returned
    /// unchanged (#447).
    pub fn local_xywh(&self, entry: &Jmxv2dtEntry) -> [i64; 4] {
        let [x, y, w, h] = entry.xywh().map(i64::from);
        let [rx, ry] = self.root().map_or([0, 0], |root| {
            [root.xywh()[0], root.xywh()[1]].map(i64::from)
        });
        [x - rx, y - ry, w, h]
    }

    pub fn from_bytes(bytes: &[u8]) -> JMXV2DT {
        let (entry_count, body) = match bytes.split_first_chunk::<4>() {
            Some((count, body)) => (u32::from_le_bytes(*count), body),
            None => (0, &[][..]),
        };
        let entries = body
            .as_chunks::<ENTRY_SIZE>()
            .0
            .iter()
            .take(entry_count as usize)
            .map(|record| Jmxv2dtEntry::from_record(&mut Fields(record)))
            .collect();
        JMXV2DT {
            entry_count,
            entries,
        }
    }
}

#[derive(Debug)]
#[allow(
    dead_code,
    reason = "the unread fields (prototype, unk_*) keep the 976-byte record layout readable"
)]
pub struct Jmxv2dtEntry {
    name: String,
    image: String,
    background: String,
    text: String,
    description: String,
    prototype: String,
    //  placeholder (lorem ipsum)
    /// Raw `NewInterfaceType`. Kept raw because the corpus is user data: an
    /// unknown value must not abort the load (it used to `expect`), and a
    /// caller that cares asks [`Jmxv2dtEntry::ni_type`].
    ni_type: u32,
    id: u32,
    parent_id: u32,
    grand_parent_id: u32,
    unk_02: u32,
    unk_03: u32,
    color: u32,
    client_rectangle_x: u32,
    client_rectangle_y: u32,
    client_rectangle_width: u32,
    client_rectangle_height: u32,
    // UV Mapping
    top_left_x: f32,
    top_left_y: f32,
    top_right_x: f32,
    top_right_y: f32,
    bottom_right_x: f32,
    bottom_right_y: f32,
    bottom_left_x: f32,
    bottom_left_y: f32,
    unk_04: u32,
    // CommandID?
    /// `-1` in 7 corpus rows, so this is signed.
    content_id: i32,
    is_root: u32,
    unk_07: u32,
    unk_08: u32,
    unk_09: u32,
    unk_10: u32,
    unk_11: u32,
    unk_12: u32,
    unk_13: u32,
    unk_14: u32,
    unk_15: u32,
    unk_16: u32,
    unk_17: u32,
    unk_18: u32,
    unk_19: u32,
    style: Jmxv2dtStyle,
}

impl Jmxv2dtEntry {
    /// The descriptor's own name, e.g. `CNIFBattleArenaRuleWnd`.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Foreground art path, relative to the PK2 root.
    pub fn image(&self) -> &str {
        &self.image
    }

    /// Background art path.
    pub fn background(&self) -> &str {
        &self.background
    }

    /// The `UI_STRING` key this entry displays, if any.
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    /// The control type, `None` for a value no known enum member covers —
    /// this is user data, so an unknown type is a reason to skip one control,
    /// not to fail the file.
    pub fn ni_type(&self) -> Option<Jmxv2dtType> {
        Jmxv2dtType::try_from(self.ni_type).ok()
    }

    /// The raw type value, so an unknown one can still be reported.
    pub fn raw_ni_type(&self) -> u32 {
        self.ni_type
    }

    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn parent_id(&self) -> u32 {
        self.parent_id
    }

    pub fn grand_parent_id(&self) -> u32 {
        self.grand_parent_id
    }

    /// On a `CNIFTabButton` this is the `Id` of the pane the tab shows, so two
    /// tabs sharing a `ContentId` are two verbs over one pane layout. `-1` in
    /// 7 corpus rows, hence signed.
    pub fn content_id(&self) -> i32 {
        self.content_id
    }

    pub fn is_root(&self) -> bool {
        self.is_root != 0
    }

    pub fn style(&self) -> Jmxv2dtStyle {
        self.style
    }

    /// `x, y, w, h` in the descriptor's flat design space (absolute, not
    /// relative to the parent).
    pub fn xywh(&self) -> [u32; 4] {
        [
            self.client_rectangle_x,
            self.client_rectangle_y,
            self.client_rectangle_width,
            self.client_rectangle_height,
        ]
    }

    /// The declared colour as `ARGB_8888` (despite the wiki calling it RGBA,
    /// matching the classic grammar's `COLOR` order).
    pub fn argb(&self) -> u32 {
        self.color
    }

    /// The eight UV floats, in the file's order: top-left, top-right,
    /// bottom-right, bottom-left.
    pub fn uv_quad(&self) -> [[f32; 2]; 4] {
        [
            [self.top_left_x, self.top_left_y],
            [self.top_right_x, self.top_right_y],
            [self.bottom_right_x, self.bottom_right_y],
            [self.bottom_left_x, self.bottom_left_y],
        ]
    }
}

impl Jmxv2dtEntry {
    fn from_record(bytes: &mut Fields) -> Self {
        Self {
            name: bytes.string(64),
            image: bytes.string(256),
            background: bytes.string(256),
            text: bytes.string(128),
            description: bytes.string(64),
            prototype: bytes.string(64),
            ni_type: bytes.u32(),
            id: bytes.u32(),
            parent_id: bytes.u32(),
            grand_parent_id: bytes.u32(),
            unk_02: bytes.u32(),
            unk_03: bytes.u32(),
            color: bytes.u32(),
            client_rectangle_x: bytes.u32(),
            client_rectangle_y: bytes.u32(),
            client_rectangle_width: bytes.u32(),
            client_rectangle_height: bytes.u32(),
            top_left_x: bytes.f32(),
            top_left_y: bytes.f32(),
            top_right_x: bytes.f32(),
            top_right_y: bytes.f32(),
            bottom_right_x: bytes.f32(),
            bottom_right_y: bytes.f32(),
            bottom_left_x: bytes.f32(),
            bottom_left_y: bytes.f32(),
            unk_04: bytes.u32(),
            content_id: bytes.i32(),
            is_root: bytes.u32(),
            unk_07: bytes.u32(),
            unk_08: bytes.u32(),
            unk_09: bytes.u32(),
            unk_10: bytes.u32(),
            unk_11: bytes.u32(),
            unk_12: bytes.u32(),
            unk_13: bytes.u32(),
            unk_14: bytes.u32(),
            unk_15: bytes.u32(),
            unk_16: bytes.u32(),
            unk_17: bytes.u32(),
            unk_18: bytes.u32(),
            unk_19: bytes.u32(),
            style: Jmxv2dtStyle(bytes.i32()),
        }
    }
}

/// A cursor over one record, read in field order.
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let (head, rest) = self
            .0
            .split_first_chunk::<N>()
            .expect("a record is 976 bytes");
        self.0 = rest;
        *head
    }

    /// A fixed-size, NUL-terminated CP949 field. Cutting at the first NUL
    /// also drops the stale exporter fill byte `0xFD` that 7 corpus files
    /// carry after the terminator, while a `0xFD` lead byte inside real text
    /// stays.
    fn string(&mut self, size: usize) -> String {
        let (field, rest) = self.0.split_at(size);
        self.0 = rest;
        let end = field.iter().position(|&b| b == 0).unwrap_or(size);
        decode_textdata(&field[..end])
    }

    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take())
    }

    fn i32(&mut self) -> i32 {
        i32::from_le_bytes(self.take())
    }

    fn f32(&mut self) -> f32 {
        f32::from_le_bytes(self.take())
    }
}

/// Text style, a `[Flags]` bitfield — **not** an enum.
///
/// Read as an enum over `{0, 256, 512, 65536}` it collapsed 2,092 of the
/// corpus' 2,312 entries to "none", because the dominant value is
/// `0x10100` (×2,070) = `LINE_CENTER | CENTER`, a combination no enum can
/// express. Full histogram: `0x10100` ×2070 · `0x10000` ×207 · `0x10200` ×21 ·
/// `0x200` ×6 · `0x0` ×6 · `0x100` ×1 · `0x20000` ×1.
///
/// Source: `SilkroadDoc-wiki/NewInterfaceStyle.md`, which carries `[Flags]`.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Jmxv2dtStyle(pub i32);

impl Jmxv2dtStyle {
    pub const CENTER: i32 = 0x100;
    pub const RIGHT: i32 = 0x200;
    pub const LINE_CENTER: i32 = 0x10000;

    /// No style bits at all (6 corpus entries).
    pub fn is_none(&self) -> bool {
        self.0 == 0
    }

    /// Horizontally centred text.
    pub fn is_center(&self) -> bool {
        self.0 & Self::CENTER != 0
    }

    /// Right-aligned text.
    pub fn is_right(&self) -> bool {
        self.0 & Self::RIGHT != 0
    }

    /// Vertically centred within the line box.
    pub fn is_line_center(&self) -> bool {
        self.0 & Self::LINE_CENTER != 0
    }

    /// Bits outside the three known flags — `0x20000` appears on one corpus
    /// entry and has no documented meaning.
    pub fn unknown_bits(&self) -> i32 {
        self.0 & !(Self::CENTER | Self::RIGHT | Self::LINE_CENTER)
    }
}

#[derive(Debug, Eq, PartialEq, TryFromPrimitive)]
#[repr(u32)]
pub enum Jmxv2dtType {
    CNIFMainFrame = 0,
    CNIFrame = 1,
    CNIFNormaltile = 2,
    CNIFStretch = 3,
    CNIFButton = 4,
    CNIFStatic = 5,
    CNIFEdit = 6,
    CNIFTextBox = 7,
    CNIFSlot = 8,
    CNIFLattice = 9,
    CNIFGauge = 10,
    CNIFCheckBox = 11,
    CNIFComboBox = 12,
    CNIFVirticalScroll = 13,
    CNIFPageManager = 14,
    CNIFBarWnd = 15,
    CNIFTabButton = 16,
    CNIFBothSidesGauge = 17,
    CNIFWnd = 18,
    CNIFSlideCtrl = 19,
    CNIFSpinButtonCtrl = 20,
}

impl Jmxv2dtType {
    /// The control class the type stands for. Types 0-19 after A5b §2.2, where
    /// two sources agree [F Reimagined UiLayout2dt.h, 0caa0d1ab; F TheOpenSRO
    /// docs/protocol/2DT_FORMAT.md, e34d6276a]; 20 only from this reader's own
    /// enum, and no corpus record uses it.
    pub fn class_name(&self) -> &'static str {
        match self {
            Self::CNIFMainFrame => "CNIFMainFrame",
            Self::CNIFrame => "CNIFFrame",
            Self::CNIFNormaltile => "CNIFNormalTile",
            Self::CNIFStretch => "CNIFStretchWnd",
            Self::CNIFButton => "CNIFButton",
            Self::CNIFStatic => "CNIFStatic",
            Self::CNIFEdit => "CNIFEdit",
            Self::CNIFTextBox => "CNIFTextBox",
            Self::CNIFSlot => "CNIFSlot",
            Self::CNIFLattice => "CNIFLattice",
            Self::CNIFGauge => "CNIFGauge",
            Self::CNIFCheckBox => "CNIFCheckBox",
            Self::CNIFComboBox => "CNIFComboBox",
            Self::CNIFVirticalScroll => "CNIFVerticalScroll",
            Self::CNIFPageManager => "CNIFPageManager",
            Self::CNIFBarWnd => "CNIFBarWnd",
            Self::CNIFTabButton => "CNIFTabButton",
            Self::CNIFBothSidesGauge => "CNIFBothSidesGauge",
            Self::CNIFWnd => "CNIFWnd",
            Self::CNIFSlideCtrl => "CNIFSliderCtrl",
            Self::CNIFSpinButtonCtrl => "CNIFSpinButtonCtrl",
        }
    }
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;

    /// #294: `style` is a `[Flags]` bitfield. Read as an enum over
    /// `{0, 256, 512, 65536}` the dominant corpus value `0x10100` — which is
    /// simply `LINE_CENTER | CENTER` — matched nothing and collapsed to
    /// "none", taking 2,092 of the 2,312 entries with it.
    #[test]
    fn style_combines_flags_an_enum_could_not_express() {
        let style = Jmxv2dtStyle(0x10100);

        assert!(style.is_center());
        assert!(style.is_line_center());
        assert!(!style.is_right());
        assert!(!style.is_none());
        assert_eq!(style.unknown_bits(), 0);
    }

    /// The single values still read correctly, and 0 is genuinely "no style"
    /// (6 corpus entries).
    #[test]
    fn style_reads_the_single_flags_and_none() {
        assert!(Jmxv2dtStyle(Jmxv2dtStyle::RIGHT).is_right());
        assert!(!Jmxv2dtStyle(Jmxv2dtStyle::RIGHT).is_center());
        assert!(Jmxv2dtStyle(0).is_none());
    }

    /// One corpus entry carries `0x20000`, which no source documents — it must
    /// be surfaced rather than silently folded into a known flag.
    #[test]
    fn style_surfaces_undocumented_bits() {
        let style = Jmxv2dtStyle(0x20000);

        assert!(!style.is_center() && !style.is_right() && !style.is_line_center());
        assert_eq!(style.unknown_bits(), 0x20000);
    }

    /// #294: all six string fields were read latin1 + `unidecode`, turning the
    /// corpus' 2,206 valid-CP949 strings into transliterated garbage.
    #[test]
    fn string_fields_decode_cp949_instead_of_transliterating() {
        let mut field = vec![0xB9, 0xDA, 0xBD, 0xBA]; // CP949 "박스"
        field.resize(64, 0);

        assert_eq!(Fields(&field).string(64), "박스");
    }

    /// `0xFD` is a legal CP949 lead byte *and* the stale exporter fill byte in
    /// 7 corpus files — where it always sits after the NUL terminator. The old
    /// helper stripped `0xFD` everywhere, so it ate the lead byte of real text
    /// in order to clean up padding it should never have reached. Terminating
    /// at the NUL handles both without special-casing the byte at all.
    #[test]
    fn fd_fill_after_the_terminator_is_dropped_but_a_lead_byte_is_kept() {
        let mut field = vec![0xFD, 0xC6, 0x00]; // CP949 char with an 0xFD lead, then NUL
        field.resize(16, 0xFD); // stale exporter fill past the terminator
        let decoded = Fields(&field).string(16);

        assert_eq!(decoded.chars().count(), 1, "got {decoded:?}");
        assert!(
            !decoded.contains('\u{FFFD}'),
            "lead byte was eaten: {decoded:?}"
        );
    }

    /// An empty file, or one cut inside its count header, is a file without
    /// records rather than a panic.
    #[test]
    fn a_file_shorter_than_its_header_has_no_records() {
        for bytes in [&[][..], &[1, 0][..]] {
            let parsed = JMXV2DT::from_bytes(bytes);
            assert_eq!(parsed.declared_entry_count(), 0);
            assert!(parsed.entries().is_empty());
        }
    }

    /// Byte-exact fixture of one 976-byte entry, so the accessors are tested
    /// against the real layout rather than against a constructor.
    pub(crate) fn entry_bytes(
        name: &str,
        ni_type: u32,
        id: u32,
        parent_id: u32,
        rect: (u32, u32, u32, u32),
        is_root: u32,
        content_id: i32,
    ) -> Vec<u8> {
        let mut out = Vec::with_capacity(ENTRY_SIZE);
        let mut string_field = |value: &str, size: usize| {
            let mut field = value.as_bytes().to_vec();
            field.resize(size, 0);
            out.extend_from_slice(&field);
        };
        string_field(name, 64); // name
        string_field("interface\\x.ddj", 256); // image
        string_field("", 256); // background
        string_field("UIIT_STT_X", 128); // text
        string_field("", 64); // description
        string_field("", 64); // prototype
        for value in [ni_type, id, parent_id, 0, 0, 0] {
            out.extend_from_slice(&value.to_le_bytes()); // type..unk_03
        }
        out.extend_from_slice(&0x80_11_22_33u32.to_le_bytes()); // color (ARGB)
        for value in [rect.0, rect.1, rect.2, rect.3] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        for _ in 0..8 {
            out.extend_from_slice(&0f32.to_le_bytes()); // UVs
        }
        out.extend_from_slice(&0u32.to_le_bytes()); // unk_04
        out.extend_from_slice(&content_id.to_le_bytes());
        out.extend_from_slice(&is_root.to_le_bytes());
        while out.len() < ENTRY_SIZE - 4 {
            out.extend_from_slice(&0u32.to_le_bytes()); // unk_07..unk_19
        }
        out.extend_from_slice(&0x10100i32.to_le_bytes()); // style
        assert_eq!(out.len(), ENTRY_SIZE);
        out
    }

    pub(crate) fn file_bytes(entries: &[Vec<u8>]) -> Vec<u8> {
        let mut out = (entries.len() as u32).to_le_bytes().to_vec();
        for entry in entries {
            out.extend_from_slice(entry);
        }
        out
    }

    /// #540: the record was fully decoded and completely unreadable — every
    /// field private, no accessors, `#[allow(dead_code)]` on the struct. This
    /// is the end-to-end read the four 4th-gen window docs need.
    #[test]
    fn entries_are_readable_through_accessors() {
        let file = file_bytes(&[
            entry_bytes("CNIFRootWnd", 0, 10, 0, (413, 33, 372, 371), 1, -1),
            entry_bytes("CNIFTab", 16, 9, 10, (430, 60, 80, 24), 0, 28),
        ]);
        let parsed = JMXV2DT::from_bytes(&file);

        assert_eq!(parsed.declared_entry_count(), 2);
        assert_eq!(parsed.entries().len(), 2);

        let root = parsed.root().expect("exactly one entry carries is_root");
        assert_eq!(root.name(), "CNIFRootWnd");
        assert_eq!(root.id(), 10);
        assert_eq!(root.xywh(), [413, 33, 372, 371]);
        assert_eq!(root.ni_type(), Some(Jmxv2dtType::CNIFMainFrame));
        assert_eq!(root.argb(), 0x80_11_22_33);

        let tab = parsed.entry(9).expect("lookup by Id");
        assert!(!tab.is_root());
        assert_eq!(tab.parent_id(), 10);
        assert_eq!(tab.content_id(), 28); // the pane this tab shows
        assert_eq!(tab.text(), "UIIT_STT_X");
        assert_eq!(tab.image(), "interface\\x.ddj");
        assert!(tab.style().is_center());
        assert_eq!(parsed.entry_by_name("CNIFTab").map(|e| e.id()), Some(9));
        assert_eq!(parsed.children_of(10).count(), 1);
    }

    /// The coordinate rule that only bites windows *not* authored at (0,0):
    /// rects are absolute, so local layout is `child.xy - root.xy`, and a
    /// child may legitimately land at a negative local coordinate (9 of the 42
    /// corpus files do).
    #[test]
    fn local_rect_rebases_children_onto_the_root() {
        let file = file_bytes(&[
            entry_bytes("Root", 0, 1, 0, (413, 33, 372, 371), 1, -1),
            entry_bytes("Inside", 5, 2, 1, (430, 60, 80, 24), 0, 0),
            entry_bytes("Above", 5, 3, 1, (400, 20, 10, 10), 0, 0),
        ]);
        let parsed = JMXV2DT::from_bytes(&file);

        let inside = parsed.entry(2).unwrap();
        assert_eq!(parsed.local_xywh(inside), [17, 27, 80, 24]);

        // authored above and left of its own root — absolute coords, no clip
        let above = parsed.entry(3).unwrap();
        assert_eq!(parsed.local_xywh(above), [-13, -13, 10, 10]);
    }

    /// `(filesize - 4) / entry_count == 976` holds exactly across all 42
    /// corpus files (2,312 entries), so a short tail is a truncated file and
    /// must yield the entries that are whole rather than panicking.
    #[test]
    fn entry_size_is_976_and_a_truncated_tail_is_dropped() {
        assert_eq!(ENTRY_SIZE, 976);
        let whole = entry_bytes("Root", 0, 1, 0, (0, 0, 10, 10), 1, -1);
        assert_eq!(4 + 2 * whole.len(), 4 + 2 * 976);

        let mut truncated = file_bytes(&[whole.clone(), whole]);
        truncated.truncate(4 + ENTRY_SIZE + 100); // second entry cut short
        let parsed = JMXV2DT::from_bytes(&truncated);
        assert_eq!(parsed.declared_entry_count(), 2);
        assert_eq!(parsed.entries().len(), 1, "only whole entries are kept");
    }

    /// An unknown `NewInterfaceType` used to `expect()` mid-parse and abort
    /// the load; it must degrade to "unknown control" instead.
    #[test]
    fn an_unknown_control_type_does_not_abort_the_file() {
        let file = file_bytes(&[entry_bytes("Weird", 0xDEAD, 1, 0, (0, 0, 1, 1), 1, -1)]);
        let parsed = JMXV2DT::from_bytes(&file);
        let entry = parsed.root().unwrap();
        assert_eq!(entry.ni_type(), None);
        assert_eq!(entry.raw_ni_type(), 0xDEAD);
    }
}
