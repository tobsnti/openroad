//! The `.ddj` texture container and the CPU decode of its pixel formats to
//! RGBA8. Bevy-free so tools can read textures; the client builds its `Image`
//! from these pieces (`client::assets::ddj`).

use std::io::Cursor;

use byteorder::{LittleEndian, ReadBytesExt};
use ddsfile::{D3DFormat, Dds};
use num_enum::TryFromPrimitive;

/// The 12-byte container signature every real DDJ starts with.
pub const DDJ_SIGNATURE: &str = "JMXVDDJ 1000";
/// Header bytes before the embedded DDS: signature + size + resource type.
pub const DDJ_HEADER_LEN: usize = 20;

#[derive(Debug, Eq, PartialEq, TryFromPrimitive)]
#[repr(i32)]
// see https://learn.microsoft.com/en-us/windows/win32/direct3d9/d3dresourcetype
pub enum D3dResourceType {
    Surface = 1,
    Volume = 2,
    Texture = 3,
    VolumeTexture = 4,
    CubeTexture = 5,
    VertexBuffer = 6,
    IndexBuffer = 7,
    // D3DRTYPE_FORCE_DWORD = 0x7fffffff, not used?
}
/// The DDS payload inside a DDJ container, i.e. the bytes `dds_to_rgba8`
/// wants: the signature is checked and the 20-byte header skipped, so a file
/// that only carries the extension (`res_ui/nifenchantwnd.ddj`) is rejected
/// instead of being decoded as garbage pixels.
pub fn ddj_dds_payload(bytes: &[u8]) -> Option<&[u8]> {
    if bytes.len() <= DDJ_HEADER_LEN || !bytes.starts_with(DDJ_SIGNATURE.as_bytes()) {
        return None;
    }
    Some(&bytes[DDJ_HEADER_LEN..])
}

/// CPU decode of the D3D formats SRO ships to `(width, height, RGBA8 mip 0)`:
/// the uncompressed ones (A1R5G5B5, R5G6B5, X8R8G8B8, A8R8G8B8, A4R4G4B4,
/// X1R5G5B5, P8) plus DXT1 through [`decode_dxt1_rgba8`], which the loader
/// already uses for punch-through alpha. Other compressed formats return
/// `None` — callers decode those with a DDS-capable image library. The
/// counterpart of the client's `JMXVDDJ::to_image` for tools (bsr2glb,
/// worldmap_ncc).
pub fn dds_to_rgba8(dds_bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut cursor = dds_bytes;
    let dds = Dds::read(&mut cursor).ok()?;
    let (width, height) = (dds.header.width, dds.header.height);
    // mip 0 only; tolerate short source data like `JMXVDDJ::to_image`
    let mip0_bytes = |len: u32| &dds.data[..(len as usize).min(dds.data.len())];
    let mip0 = |bpp: u32| mip0_bytes(width * height * bpp);
    // Palettized DDS maps to no `D3DFormat`, so it is handled before the match.
    const DDPF_PALETTEINDEXED8: u32 = 0x20;
    if dds.header.spf.flags.bits() & DDPF_PALETTEINDEXED8 != 0
        && dds.header.spf.rgb_bit_count == Some(8)
    {
        return p8_to_rgba8(&dds.data, width, height).map(|rgba| (width, height, rgba));
    }
    let rgba = match dds.get_d3d_format()? {
        D3DFormat::A1R5G5B5 => a1r5g5b5_to_rgba8(mip0(2)),
        D3DFormat::R5G6B5 => r5g6b5_to_rgba8(mip0(2)),
        D3DFormat::X8R8G8B8 => x8r8g8b8_to_rgba8(mip0(4)),
        D3DFormat::A8R8G8B8 => a8r8g8b8_to_rgba8(mip0(4)),
        D3DFormat::A4R4G4B4 => a4r4g4b4_to_rgba8(mip0(2)),
        D3DFormat::X1R5G5B5 => x1r5g5b5_to_rgba8(mip0(2)),
        // BC1 packs 16 texels into 8 bytes, so mip 0 is half a byte per texel.
        D3DFormat::DXT1 => decode_dxt1_rgba8(mip0_bytes(width * height / 2), width, height),
        _ => return None,
    };
    Some((width, height, rgba))
}
/// Whether a DXT1/BC1 mip-0 payload actually contains a transparent texel: a
/// block in punch-through mode (`color0 <= color1`) that *uses* its 4th
/// palette index, which is transparent black in that mode. Such textures need
/// the alpha honored.
///
/// Punch-through mode alone is not enough: encoders routinely write solid-color
/// blocks with `color0 == color1`, which lands them in that mode without any
/// texel ever selecting index 3. Counting those sent fully opaque textures
/// down the CPU-decode path — a CPU mip build and an 8x larger RGBA8 upload
/// instead of native BC1.
pub fn dxt1_has_alpha(data: &[u8], width: u32, height: u32) -> bool {
    let blocks = width.div_ceil(4) as usize * height.div_ceil(4) as usize;
    (0..blocks).any(|i| {
        data.get(i * 8..i * 8 + 8).is_some_and(|b| {
            let c0 = u16::from_le_bytes([b[0], b[1]]);
            let c1 = u16::from_le_bytes([b[2], b[3]]);
            let indices = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
            // a 2-bit index equals 0b11 iff both its bits are set
            c0 <= c1 && indices & (indices >> 1) & 0x5555_5555 != 0
        })
    })
}

/// The `bits`-wide UNORM channel at `shift` of a packed texel, as 8 bits.
/// UNORM reads `v` as `v / (2^bits - 1)`, so 0 is 0.0 and the top value 1.0
/// at every width; in 8 bits that is `v * 255 / (2^bits - 1)`, truncated (at
/// most one level under the exact value). Every packed format here decodes
/// through this one rule rather than a shift of its own.
fn unorm8(word: u16, shift: u32, bits: u32) -> u8 {
    let max = (1u32 << bits) - 1;
    (((u32::from(word) >> shift) & max) * 255 / max) as u8
}

/// The RGB half of a BC1/BC2 block: the four-entry color palette and the
/// packed 2-bit texel indices. `punch_through` is BC1's `color0 <= color1`
/// mode, in which the fourth palette entry is transparent black; BC2 always
/// stores its alpha separately and never uses it.
fn bc_color_block(block: &[u8], punch_through: bool) -> ([[u8; 4]; 4], u32) {
    let expand = |c: u16| -> [u8; 3] { [unorm8(c, 11, 5), unorm8(c, 5, 6), unorm8(c, 0, 5)] };
    let c0 = u16::from_le_bytes([block[0], block[1]]);
    let c1 = u16::from_le_bytes([block[2], block[3]]);
    let idx = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);
    let (e0, e1) = (expand(c0), expand(c1));
    let lerp =
        |a: u8, b: u8, num: u32, den: u32| ((a as u32 * (den - num) + b as u32 * num) / den) as u8;
    let punch = punch_through && c0 <= c1;
    // palette[3] is transparent in punch-through mode
    let palette: [[u8; 4]; 4] = if punch {
        [
            [e0[0], e0[1], e0[2], 255],
            [e1[0], e1[1], e1[2], 255],
            [
                lerp(e0[0], e1[0], 1, 2),
                lerp(e0[1], e1[1], 1, 2),
                lerp(e0[2], e1[2], 1, 2),
                255,
            ],
            [0, 0, 0, 0],
        ]
    } else {
        [
            [e0[0], e0[1], e0[2], 255],
            [e1[0], e1[1], e1[2], 255],
            [
                lerp(e0[0], e1[0], 1, 3),
                lerp(e0[1], e1[1], 1, 3),
                lerp(e0[2], e1[2], 1, 3),
                255,
            ],
            [
                lerp(e0[0], e1[0], 2, 3),
                lerp(e0[1], e1[1], 2, 3),
                lerp(e0[2], e1[2], 2, 3),
                255,
            ],
        ]
    };
    (palette, idx)
}

/// CPU-decode a DXT1/BC1 mip payload to RGBA8, honoring the 1-bit alpha:
/// punch-through blocks (`color0 <= color1`) make their 4th index fully
/// transparent. This preserves the historical cutout workaround (e.g. gold
/// coin drops) while native BC1 is revalidated on the affected assets and
/// backends; one-bit alpha is supported by the format itself.
pub fn decode_dxt1_rgba8(data: &[u8], width: u32, height: u32) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let mut out = vec![0u8; w * h * 4];
    let bw = width.div_ceil(4) as usize;
    let bh = height.div_ceil(4) as usize;
    for by in 0..bh {
        for bx in 0..bw {
            let off = (by * bw + bx) * 8;
            let Some(block) = data.get(off..off + 8) else {
                continue;
            };
            let (palette, idx) = bc_color_block(block, true);
            for t in 0..16 {
                let ci = ((idx >> (t * 2)) & 3) as usize;
                let (px, py) = (bx * 4 + t % 4, by * 4 + t / 4);
                if px < w && py < h {
                    let o = (py * w + px) * 4;
                    out[o..o + 4].copy_from_slice(&palette[ci]);
                }
            }
        }
    }
    out
}

/// CPU-decode a DXT3/BC2 mip payload to RGBA8. Each 16-byte block is 8 bytes
/// of explicit 4-bit alpha (texel 0 in the low nibble of the first byte)
/// followed by an 8-byte BC1 color block, which BC2 always reads in
/// four-color mode. The 4-bit alpha expands by nibble replication, so 0xF
/// reaches 255 exactly.
pub fn decode_dxt3_rgba8(data: &[u8], width: u32, height: u32) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let mut out = vec![0u8; w * h * 4];
    let bw = width.div_ceil(4) as usize;
    let bh = height.div_ceil(4) as usize;
    for by in 0..bh {
        for bx in 0..bw {
            let off = (by * bw + bx) * 16;
            let Some(block) = data.get(off..off + 16) else {
                continue;
            };
            let alpha = u64::from_le_bytes(block[..8].try_into().expect("8 bytes"));
            let (palette, idx) = bc_color_block(&block[8..], false);
            for t in 0..16 {
                let ci = ((idx >> (t * 2)) & 3) as usize;
                let a = ((alpha >> (t * 4)) & 0xF) as u8;
                let (px, py) = (bx * 4 + t % 4, by * 4 + t / 4);
                if px < w && py < h {
                    let o = (py * w + px) * 4;
                    out[o..o + 3].copy_from_slice(&palette[ci][..3]);
                    out[o + 3] = a * 17;
                }
            }
        }
    }
    out
}
pub fn a8r8g8b8_to_rgba8(bytes: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len() * 2);
    let mut i = 0;
    let mut rdr = Cursor::new(bytes);

    while i < bytes.len() {
        let word = rdr.read_u32::<LittleEndian>().expect("i failed");

        // => 1 Byte = 8 Bits => 1 Pixel = 16 Bits = 2 Bytes
        // r5g6b5 =>
        //   r      g     b
        // 00000 000|000 00000
        let a = (word & 0xff000000) >> 24;
        let r = (word & 0x00ff0000) >> 16;
        let g = (word & 0x0000ff00) >> 8;
        let b = word & 0x000000ff;

        out.push(r as u8);
        out.push(g as u8);
        out.push(b as u8);
        out.push(a as u8);

        i += 4;
    }
    out
}

pub fn r5g6b5_to_rgba8(bytes: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len() * 2);
    let mut i = 0;
    let mut rdr = Cursor::new(bytes);

    while i < bytes.len() {
        let word = rdr.read_u16::<LittleEndian>().expect("i failed");

        // => 1 Byte = 8 Bits => 1 Pixel = 16 Bits = 2 Bytes
        // r5g6b5 =>
        //   r      g     b
        // 00000 000|000 00000
        let r = unorm8(word, 11, 5);
        let g = unorm8(word, 5, 6);
        let b = unorm8(word, 0, 5);

        out.push(r);
        out.push(g);
        out.push(b);
        out.push(0xff as u8);

        i += 2;
    }
    out
}

/// `A4R4G4B4` -> RGBA8. Each 4-bit channel is expanded by replicating its
/// nibble (`v * 0x11`), which maps 0x0 -> 0 and 0xF -> 255 exactly. SRO ships
/// 6 of these; bevy cannot decode the format at all.
pub fn a4r4g4b4_to_rgba8(bytes: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len() * 2);
    for chunk in bytes.chunks_exact(2) {
        let word = u16::from_le_bytes([chunk[0], chunk[1]]);
        // a    r    g    b
        // 0000 0000 0000 0000
        let a = unorm8(word, 12, 4);
        let r = unorm8(word, 8, 4);
        let g = unorm8(word, 4, 4);
        let b = unorm8(word, 0, 4);
        out.push(r);
        out.push(g);
        out.push(b);
        out.push(a);
    }
    out
}

/// `X1R5G5B5` -> RGBA8: the same layout as `A1R5G5B5` but the top bit is
/// padding, not alpha, so every texel is opaque. SRO ships 2 of these; bevy
/// cannot decode the format at all.
pub fn x1r5g5b5_to_rgba8(bytes: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len() * 2);
    for chunk in bytes.chunks_exact(2) {
        let word = u16::from_le_bytes([chunk[0], chunk[1]]);
        let r = unorm8(word, 10, 5);
        let g = unorm8(word, 5, 5);
        let b = unorm8(word, 0, 5);
        out.push(r);
        out.push(g);
        out.push(b);
        out.push(0xFF);
    }
    out
}

/// Number of palette entries in a `PALETTEINDEXED8` DDS, each BGRA8.
const P8_PALETTE_ENTRIES: usize = 256;
pub const P8_PALETTE_BYTES: usize = P8_PALETTE_ENTRIES * 4;

/// `PALETTEINDEXED8` -> RGBA8. The 1024-byte palette (256 x BGRA8) sits
/// directly after the DDS header, ahead of the index plane; the corpus size
/// arithmetic (`1024 + sum(level w*h)`) confirms that layout exactly.
///
/// Returns `None` if the buffer cannot hold a palette plus one full index
/// plane, so a malformed file is skipped rather than read out of bounds.
pub fn p8_to_rgba8(data: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let pixels = (width as usize).checked_mul(height as usize)?;
    if data.len() < P8_PALETTE_BYTES + pixels {
        tracing::warn!(
            "ddj: palettized texture too small ({} < {})",
            data.len(),
            P8_PALETTE_BYTES + pixels
        );
        return None;
    }
    let (palette, indices) = data.split_at(P8_PALETTE_BYTES);
    let mut out: Vec<u8> = Vec::with_capacity(pixels * 4);
    for &index in &indices[..pixels] {
        let entry = &palette[index as usize * 4..index as usize * 4 + 4];
        // stored BGRA, emitted RGBA
        out.push(entry[2]);
        out.push(entry[1]);
        out.push(entry[0]);
        out.push(entry[3]);
    }
    Some(out)
}

pub fn a1r5g5b5_to_rgba8(bytes: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len() * 2);
    let mut i = 0;
    let mut rdr = Cursor::new(bytes);

    while i < bytes.len() {
        let word = rdr.read_u16::<LittleEndian>().expect("i failed");

        // => 1 Byte = 8 Bits => 1 Pixel = 16 Bits = 2 Bytes
        // a1r5g5b5 =>
        // a   r      g     b
        // 0 00000 00|000 00000
        let a: u16 = if word & 0b1_00000_00000_00000 > 0 {
            0xff
        } else {
            0x00
        };
        let r = unorm8(word, 10, 5);
        let g = unorm8(word, 5, 5);
        let b = unorm8(word, 0, 5);

        out.push(r);
        out.push(g);
        out.push(b);
        out.push(a as u8);

        i += 2;
    }
    out
}

pub fn x8r8g8b8_to_rgba8(bytes: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len() * 2);
    let mut i = 0;
    let mut rdr = Cursor::new(bytes);

    while i < bytes.len() {
        let word = rdr.read_u32::<LittleEndian>().expect("i failed");

        // X8R8G8B8 	A 32-bit RGB pixel format in which 8 bits are reserved for each color.
        // see https://learn.microsoft.com/en-us/previous-versions/windows/desktop/bb153349(v=vs.85)
        let r = (word & 0x00ff0000) >> 16;
        let g = (word & 0x0000ff00) >> 8;
        let b = word & 0x000000ff;

        out.push(r as u8);
        out.push(g as u8);
        out.push(b as u8);
        out.push(0xff as u8);

        i += 4;
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    use ddsfile::NewD3dParams;

    #[test]
    fn dxt1_punchthrough_texels_are_transparent() {
        // punch-through block (color0 <= color1); all 16 indices = 3 (0xFFFFFFFF)
        let block = [0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF];
        assert!(dxt1_has_alpha(&block, 4, 4));
        let rgba = decode_dxt1_rgba8(&block, 4, 4);
        assert!(
            rgba.chunks(4).all(|px| px[3] == 0),
            "punch-through index-3 texels must be transparent"
        );
    }

    #[test]
    fn dxt1_opaque_block_stays_opaque() {
        // opaque block (color0 > color1); all indices = 0
        let block = [0xFF, 0xFF, 0x00, 0x00, 0, 0, 0, 0];
        assert!(!dxt1_has_alpha(&block, 4, 4));
        let rgba = decode_dxt1_rgba8(&block, 4, 4);
        assert!(
            rgba.chunks(4).all(|px| px[3] == 255),
            "opaque-mode texels must stay opaque"
        );
    }

    #[test]
    fn dxt1_solid_block_in_punch_mode_without_index_3_is_opaque() {
        // color0 == color1 (a solid-color block, as encoders write them) puts
        // the block in punch-through mode, but no texel selects index 3
        let solid = [0x1F, 0x00, 0x1F, 0x00, 0, 0, 0, 0];
        assert!(!dxt1_has_alpha(&solid, 4, 4));
        // ... indices 1 and 2 (0b01, 0b10) don't either
        let mixed = [0x1F, 0x00, 0x1F, 0x00, 0x99, 0x66, 0x99, 0x66];
        assert!(!dxt1_has_alpha(&mixed, 4, 4));
        // one texel on index 3 is enough, in any block of the mip
        let mut two_blocks = [solid, solid].concat();
        two_blocks[15] = 0b1100_0000;
        assert!(dxt1_has_alpha(&two_blocks, 8, 4));
    }

    /// A hand-resolved BC2 block: the first 8 bytes are 4-bit alpha (texel
    /// `t` carries nibble `t`, so alpha is `17 * t`), the last 8 are a BC1
    /// color block from red (0xF800) to blue (0x001F) with indices 0, 1, 2, 3
    /// in the first row. Both halves must land in the right place: reading
    /// the block the other way round yields different texels.
    #[test]
    fn dxt3_block_decodes_alpha_and_color_halves() {
        let block = [
            0x10, 0x32, 0x54, 0x76, 0x98, 0xBA, 0xDC, 0xFE, // 4-bit alpha
            0x00, 0xF8, 0x1F, 0x00, 0xE4, 0x00, 0x00, 0x00, // BC1 color
        ];
        let rgba = decode_dxt3_rgba8(&block, 4, 4);
        assert_eq!(&rgba[0..4], &[255, 0, 0, 0]);
        assert_eq!(&rgba[4..8], &[0, 0, 255, 17]);
        assert_eq!(&rgba[8..12], &[170, 0, 85, 34]);
        assert_eq!(&rgba[12..16], &[85, 0, 170, 51]);
        // the remaining texels keep index 0 and count the alpha nibble up
        assert_eq!(&rgba[16..20], &[255, 0, 0, 68]);
        assert_eq!(&rgba[60..64], &[255, 0, 0, 255]);
    }
    /// DXT1 is the one compressed format `dds_to_rgba8` decodes; it used to
    /// return `None` for it, which is what sent the world-map tiles down a
    /// second decoder. 4x4 BC1, both endpoints black, so every texel is black
    /// and opaque — the point is that pixels come back at all.
    #[test]
    fn dds_to_rgba8_decodes_dxt1() {
        let mut dds = Dds::new_d3d(NewD3dParams {
            height: 4,
            width: 4,
            depth: None,
            format: D3DFormat::DXT1,
            mipmap_levels: Some(1),
            caps2: None,
        })
        .unwrap();
        dds.data = vec![0u8; 8];
        let mut buf = Vec::new();
        dds.write(&mut buf).unwrap();
        let (w, h, rgba) = dds_to_rgba8(&buf).expect("DXT1 must decode on the CPU path");
        assert_eq!((w, h), (4, 4));
        assert_eq!(rgba.len(), 4 * 4 * 4);
        assert!(rgba.chunks_exact(4).all(|p| p == [0, 0, 0, 255]));
    }

    /// 4-bit channels expand by nibble replication, so 0xF -> 255 exactly and
    /// 0x0 -> 0 (a plain `<< 4` would cap white at 240).
    #[test]
    fn a4r4g4b4_expands_nibbles_to_full_range() {
        // 0xFFFF = opaque white, 0x0000 = transparent black, 0xFF00 = opaque red
        let bytes = [0xFF, 0xFF, 0x00, 0x00, 0x00, 0xFF];
        let rgba = a4r4g4b4_to_rgba8(&bytes);
        assert_eq!(&rgba[0..4], &[255, 255, 255, 255]);
        assert_eq!(&rgba[4..8], &[0, 0, 0, 0]);
        assert_eq!(&rgba[8..12], &[255, 0, 0, 255]);
        // a mid nibble replicates rather than shifting: 0x8 -> 0x88, not 0x80
        let mid = a4r4g4b4_to_rgba8(&[0x00, 0xF8]);
        assert_eq!(&mid[0..4], &[0x88, 0, 0, 255]);
    }

    /// X1R5G5B5's top bit is padding, not alpha: every texel is opaque even
    /// when that bit is 0 (which `A1R5G5B5` would decode as transparent).
    #[test]
    fn x1r5g5b5_ignores_the_top_bit_and_stays_opaque() {
        // 0x7FFF = white with the pad bit clear; 0xFFFF = white with it set
        let bytes = [0xFF, 0x7F, 0xFF, 0xFF];
        let rgba = x1r5g5b5_to_rgba8(&bytes);
        assert_eq!(&rgba[0..4], &[255, 255, 255, 255]);
        assert_eq!(&rgba[4..8], &[255, 255, 255, 255]);
    }

    fn texels(words: &[u16]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    /// 5- and 6-bit channels take the UNORM rule the BC1 endpoints use: 0 -> 0,
    /// the top value -> 255, 16 of 31 -> 131. Filling the low bits with ones
    /// instead would lift black to 7 and, in R5G6B5, hide green's lowest bit.
    #[test]
    fn r5g6b5_expands_each_channel_by_the_unorm_rule() {
        // black, white, r = b = 16 with green 32 of 63, green 1 of 63 alone
        let rgba = r5g6b5_to_rgba8(&texels(&[0x0000, 0xFFFF, 0x8410, 0x0020]));
        assert_eq!(&rgba[0..4], &[0, 0, 0, 255]);
        assert_eq!(&rgba[4..8], &[255, 255, 255, 255]);
        assert_eq!(&rgba[8..12], &[131, 129, 131, 255]);
        assert_eq!(&rgba[12..16], &[0, 4, 0, 255]);
    }

    #[test]
    fn a1r5g5b5_expands_each_channel_by_the_unorm_rule() {
        // opaque black, opaque white, opaque r = g = b = 16
        let rgba = a1r5g5b5_to_rgba8(&texels(&[0x8000, 0xFFFF, 0xC210]));
        assert_eq!(&rgba[0..4], &[0, 0, 0, 255]);
        assert_eq!(&rgba[4..8], &[255, 255, 255, 255]);
        assert_eq!(&rgba[8..12], &[131, 131, 131, 255]);
    }

    #[test]
    fn x1r5g5b5_expands_each_channel_by_the_unorm_rule() {
        // black, white, r = g = b = 16
        let rgba = x1r5g5b5_to_rgba8(&texels(&[0x0000, 0x7FFF, 0x4210]));
        assert_eq!(&rgba[0..4], &[0, 0, 0, 255]);
        assert_eq!(&rgba[4..8], &[255, 255, 255, 255]);
        assert_eq!(&rgba[8..12], &[131, 131, 131, 255]);
    }

    /// P8 indexes a 1024-byte BGRA palette that precedes the index plane.
    #[test]
    fn p8_indexes_the_leading_bgra_palette() {
        let mut data = vec![0u8; 1024];
        // entry 1 = BGRA(0x10, 0x20, 0x30, 0x40) -> RGBA(0x30, 0x20, 0x10, 0x40)
        data[4..8].copy_from_slice(&[0x10, 0x20, 0x30, 0x40]);
        // entry 2 = opaque white
        data[8..12].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
        data.extend_from_slice(&[1, 2, 0, 1]); // 2x2 index plane
        let rgba = p8_to_rgba8(&data, 2, 2).expect("decodes");
        assert_eq!(&rgba[0..4], &[0x30, 0x20, 0x10, 0x40]);
        assert_eq!(&rgba[4..8], &[0xFF, 0xFF, 0xFF, 0xFF]);
        assert_eq!(rgba.len(), 4 * 4);
    }

    /// A palettized file too small for its own palette + index plane must be
    /// skipped, never read out of bounds.
    #[test]
    fn p8_rejects_a_buffer_that_cannot_hold_the_plane() {
        let data = vec![0u8; 1024 + 3];
        assert!(p8_to_rgba8(&data, 2, 2).is_none());
    }
}
