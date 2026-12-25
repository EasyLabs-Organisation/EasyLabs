//! The byte-level alphabet of GPT-2: every byte is written as one printable character.
//!
//! The bytes `!` to `~`, `0xA1` to `0xAC` and `0xAE` to `0xFF` stand for themselves; the
//! other 68 bytes are given the characters from U+0100 on, in byte order. So the space
//! `0x20` is `Ġ` (U+0120) and the line feed `0x0A` is `Ċ` (U+010A).

/// Whether a byte is written as the character of the same number.
fn stands_for_itself(byte: u8) -> bool {
    matches!(byte, b'!'..=b'~' | 0xA1..=0xAC | 0xAE..=0xFF)
}

/// The character for each byte.
pub(crate) fn byte_chars() -> [char; 256] {
    let mut chars = ['\0'; 256];
    let mut next = 0x100;
    for (byte, slot) in (0..=255u8).zip(chars.iter_mut()) {
        *slot = if stands_for_itself(byte) {
            char::from(byte)
        } else {
            let code = next;
            next += 1;
            char::from_u32(code).unwrap_or('\0')
        };
    }
    chars
}

/// The byte a character stands for, if it is one of the 256 characters.
pub(crate) fn char_byte(character: char) -> Option<u8> {
    let code = u32::from(character);
    if let Ok(byte) = u8::try_from(code)
        && stands_for_itself(byte)
    {
        return Some(byte);
    }
    // The 68 other bytes in order: 0x00 to 0x20, 0x7F to 0xA0, and 0xAD.
    let rank = u8::try_from(code.checked_sub(0x100)?).ok()?;
    match rank {
        0..=32 => Some(rank),
        33..=66 => Some(0x7F + (rank - 33)),
        67 => Some(0xAD),
        _ => None,
    }
}

/// Whether a byte can occur in UTF-8 text. `0xC0`, `0xC1` and `0xF5` to `0xFF` cannot.
pub(crate) fn occurs_in_utf8(byte: u8) -> bool {
    !matches!(byte, 0xC0 | 0xC1 | 0xF5..=0xFF)
}

/// The bytes a token text stands for, as the byte-level decoder of `tokenizers` reads it: if
/// every character is one of the 256, the bytes they stand for; otherwise the UTF-8 of the
/// text itself (an added token such as `<|im_start|>` written in plain characters).
pub(crate) fn token_bytes(token: &str) -> Vec<u8> {
    token
        .chars()
        .map(char_byte)
        .collect::<Option<Vec<u8>>>()
        .unwrap_or_else(|| token.as_bytes().to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_alphabet_is_a_bijection_with_the_known_points() {
        let chars = byte_chars();
        assert_eq!(chars[0x20], 'Ġ');
        assert_eq!(chars[0x0A], 'Ċ');
        assert_eq!(chars[0x00], '\u{100}');
        assert_eq!(chars[0xAD], '\u{143}');
        assert_eq!(chars[b'a' as usize], 'a');
        for byte in 0..=255u8 {
            assert_eq!(char_byte(chars[usize::from(byte)]), Some(byte));
        }
        assert_eq!(char_byte('\u{144}'), None);
        assert_eq!(char_byte(' '), None);
        assert_eq!(token_bytes("Ġthe"), b" the");
        assert_eq!(token_bytes("<|im_start|>"), b"<|im_start|>");
        assert_eq!(token_bytes("a b"), b"a b");
    }
}
