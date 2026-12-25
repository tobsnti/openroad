//! The one decoder of the game's text files, for client, server and tools
//! (C-BESCHLUSS E-06). The tables of the v1.188 `textdata` folder are UTF-16LE
//! behind a byte-order mark (142 of 154 files); a few older KSRO-era tables
//! (`regioninfo.txt`, `effectsound.txt`, `effectenvsnd.txt`, `regioncode.txt`,
//! `dungeoninfo.txt`) are CP949 without one. See
//! `docs/formats/textdata-encoding.md`. The encrypted `skilldata_*enc.txt`
//! (`0xE2 0xB0` header) are no text and stay out of scope (EP-09).

use encoding_rs::{EUC_KR, UTF_16BE, UTF_16LE, UTF_8};

/// Decode raw textdata bytes into a `String`.
///
/// The encoding is chosen by BOM: `FF FE` -> UTF-16LE, `FE FF` -> UTF-16BE,
/// `EF BB BF` -> UTF-8 (a re-saved resinfo layout).
/// With no recognized BOM the bytes are treated as CP949 (WHATWG euc-kr, a
/// superset of EUC-KR), which also decodes plain ASCII unchanged. Invalid
/// sequences become U+FFFD rather than failing, matching the previous
/// `from_utf16_lossy` behaviour.
pub fn decode_textdata(bytes: &[u8]) -> String {
    let (encoding, rest) = match bytes {
        [0xFF, 0xFE, rest @ ..] => (UTF_16LE, rest),
        [0xFE, 0xFF, rest @ ..] => (UTF_16BE, rest),
        [0xEF, 0xBB, 0xBF, rest @ ..] => (UTF_8, rest),
        _ => (EUC_KR, bytes),
    };
    encoding.decode_without_bom_handling(rest).0.into_owned()
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn decodes_utf16le_with_bom() {
        // "Fire" as UTF-16LE preceded by an FF FE BOM.
        let bytes = [0xFF, 0xFE, 0x46, 0x00, 0x69, 0x00, 0x72, 0x00, 0x65, 0x00];
        assert_eq!(decode_textdata(&bytes), "Fire");
    }

    #[test]
    fn decodes_utf8_with_bom() {
        assert_eq!(decode_textdata(&[0xEF, 0xBB, 0xBF, b'F', b'i']), "Fi");
    }

    #[test]
    fn decodes_utf16be_with_bom() {
        // "Fire" as UTF-16BE preceded by an FE FF BOM.
        let bytes = [0xFE, 0xFF, 0x00, 0x46, 0x00, 0x69, 0x00, 0x72, 0x00, 0x65];
        assert_eq!(decode_textdata(&bytes), "Fire");
    }

    #[test]
    fn decodes_cp949_without_bom() {
        // "한글" (hangul) in CP949/EUC-KR, no BOM.
        let bytes = [0xC7, 0xD1, 0xB1, 0xDB];
        assert_eq!(decode_textdata(&bytes), "\u{d55c}\u{ae00}");
    }

    #[test]
    fn decodes_ascii_without_bom() {
        // Plain ASCII has no BOM and passes through the CP949 fallback intact.
        assert_eq!(decode_textdata(b"Gold"), "Gold");
    }

    #[test]
    fn decodes_cp949_tab_row() {
        // A tab-separated CP949 row like regioninfo.txt: 1<TAB><hangul><TAB>value.
        let bytes = [
            0x31, 0x09, 0xC1, 0xA6, 0xB8, 0xF1, 0x09, 0x76, 0x61, 0x6C, 0x75, 0x65,
        ];
        assert_eq!(decode_textdata(&bytes), "1\t\u{c81c}\u{baa9}\tvalue");
    }

    #[test]
    fn matches_previous_utf16le_lossy_decode() {
        // Equivalence with the old `chunks(2).skip(1) + from_utf16_lossy` path
        // on real-shaped UTF-16LE content, so migrated consumers see no change.
        let text = "1\tSN_ITEM_ETC_GOLD\t\t\t\t\t\t\t\tGold\r\n";
        let mut bytes = vec![0xFF, 0xFE];
        for unit in text.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }

        let legacy: Vec<u16> = bytes
            .chunks(2)
            .skip(1)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let legacy = String::from_utf16_lossy(&legacy);

        assert_eq!(decode_textdata(&bytes), legacy);
    }

    #[test]
    fn handles_empty_input() {
        assert_eq!(decode_textdata(&[]), "");
    }
}
