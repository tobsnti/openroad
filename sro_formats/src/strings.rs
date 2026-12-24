//! Fixed-length strings as the older formats store them: a byte run, NULs and
//! `0xFD` padding dropped, folded to ASCII.

use std::io::Cursor;

use unidecode::unidecode;

/// Reads `size` bytes at the cursor as a string and moves past them.
pub fn read_str_and_jump(cursor: &mut Cursor<&[u8]>, size: u64) -> String {
    if size < 1 {
        return String::from("");
    }

    let start = cursor.position() as usize;
    let next_position = cursor.position() + size;
    let end = next_position as usize;

    let bytes = cursor.get_ref();
    let splice = &(*bytes)[start..end];
    let str = read_str(splice);

    cursor.set_position(next_position);
    str
}

/// The bytes as a string, NULs and `0xFD` padding dropped, folded to ASCII.
pub fn read_str(bytes: &[u8]) -> String {
    let mut chars: Vec<char> = Vec::with_capacity(bytes.len());

    for b in bytes {
        let c = *b as char;
        if c == '\0' || c == 'ý' {
            continue;
        }
        chars.push(c);
    }

    let str = chars.iter().cloned().collect::<String>().to_owned();
    unidecode(str.as_str())
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use bytes::Buf;

    use super::*;

    #[test]
    pub fn test_read_str_and_jump() {
        let bytes: [u8; 30] = [
            0, 0, 0, 22, 84, 104, 105, 115, 32, 105, 115, 32, 97, 32, 116, 101, 115, 116, 32, 115,
            116, 114, 105, 110, 103, 46, 0, 0, 0, 5,
        ];

        let mut cursor = Cursor::new(bytes.as_slice());
        let length = cursor.get_i32(); // 22

        assert_eq!(4, cursor.position());
        assert_eq!(22, length);

        let str = read_str_and_jump(&mut cursor, length as u64);
        assert_eq!(str, "This is a test string.");
        assert_eq!(cursor.position(), 26);

        let i = cursor.get_u32();
        assert_eq!(i, 5);
    }

    #[test]
    pub fn test_read_str() {
        let bytes: [u8; 22] = [
            84, 104, 105, 115, 32, 105, 115, 32, 97, 32, 116, 101, 115, 116, 32, 115, 116, 114,
            105, 110, 103, 46,
        ];
        let str = read_str(&bytes);
        assert_eq!(str, "This is a test string.");
    }
}
