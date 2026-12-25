//! Text from a stream of tokens: characters spread over several tokens are held back until
//! they are whole and never shown as a replacement character.

mod common;

use common::{byte_tokenizer, no_bounds};
use easylabs_decode::{TokenBytes, Utf8Stream};
use easylabs_tokenizer::{BpeTokenizer, Tokenizer};

#[test]
fn an_umlaut_in_two_pieces_appears_once_it_is_whole() {
    let mut stream = Utf8Stream::new();
    assert_eq!(stream.push(&[0xC3]), "");
    assert_eq!(stream.held_back_bytes(), 1);
    assert_eq!(stream.push(&[0xA4]), "ä");
    assert_eq!(stream.held_back_bytes(), 0);
}

#[test]
fn an_emoji_in_four_pieces_appears_once_it_is_whole() {
    let mut stream = Utf8Stream::new();
    let pieces: Vec<String> = "🐻".bytes().map(|byte| stream.push(&[byte])).collect();
    assert_eq!(pieces, ["", "", "", "🐻"]);
}

#[test]
fn text_before_an_open_character_is_not_held_back() {
    let mut stream = Utf8Stream::new();
    assert_eq!(stream.push(b"ab\xF0\x9F"), "ab");
    assert_eq!(stream.push(b"\x90\xBBc"), "🐻c");
}

#[test]
fn bytes_that_can_never_become_a_character_are_dropped_and_counted() {
    let mut stream = Utf8Stream::new();
    assert_eq!(stream.push(&[0xC3]), "");
    // 'A' cannot continue the two-byte character, so 0xC3 is dropped, not replaced.
    assert_eq!(stream.push(b"A"), "A");
    assert_eq!(stream.dropped_invalid_bytes(), 1);
    assert_eq!(stream.push(&[0xFF, b'B']), "B");
    assert_eq!(stream.dropped_invalid_bytes(), 2);
    assert_eq!(stream.held_back_bytes(), 0);
}

#[test]
fn an_open_character_at_the_end_stays_held_back() {
    let mut stream = Utf8Stream::new();
    assert_eq!(stream.push(b"ok\xE2\x82"), "ok");
    assert_eq!(stream.held_back_bytes(), 2);
}

#[test]
fn the_bytes_of_byte_tokens_and_special_tokens() {
    let tokenizer = byte_tokenizer();
    let bytes = TokenBytes::of(&tokenizer).unwrap();
    assert_eq!(bytes.len(), 257);
    assert_eq!(bytes.get(0xC3).unwrap(), Some(&[0xC3u8][..]));
    assert_eq!(bytes.get(256).unwrap(), None);
    assert_eq!(bytes.get(257).unwrap_err().code(), "EL-DECODE-107");
}

#[test]
fn a_merged_token_can_end_in_the_middle_of_a_character() {
    // Merge 0 joins 'a' and the first byte of 'ä'; with one special token it is token 257.
    let limits = no_bounds();
    let tokenizer = BpeTokenizer::from_merges(&["<eos>"], &[[0x61, 0xC3]], &limits).unwrap();
    assert_eq!(tokenizer.encode("aä"), [257, 0xA4]);
    let bytes = TokenBytes::of(&tokenizer).unwrap();
    assert_eq!(bytes.get(257).unwrap(), Some(&b"a\xC3"[..]));
    let mut stream = Utf8Stream::new();
    assert_eq!(stream.push(bytes.get(257).unwrap().unwrap()), "a");
    assert_eq!(stream.push(bytes.get(0xA4).unwrap().unwrap()), "ä");
}
