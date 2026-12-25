//! Decoding under a bound of the caller: the size is counted before the text is built.

mod common;

use common::roomy_limits;
use easylabs_tokenizer::{
    AnyTokenizer, BpeTokenizer, ByteTokenizer, DecodeOptions, InvalidUtf8, SpecialDecoding,
    Tokenizer, TokenizerError,
};

const STRICT: DecodeOptions = DecodeOptions {
    invalid_utf8: InvalidUtf8::Error,
    specials: SpecialDecoding::Skip,
};
const LOSSY: DecodeOptions = DecodeOptions {
    invalid_utf8: InvalidUtf8::Replace,
    specials: SpecialDecoding::Skip,
};

/// "a" doubled 16 times: merge `i` joins the token of merge `i - 1` with itself, so the
/// last token (id 272 with one special token) stands for 65 536 bytes.
fn doubling() -> BpeTokenizer {
    let mut merges = vec![[97, 97]];
    for index in 1..16u32 {
        let previous = 257 + index - 1;
        merges.push([previous, previous]);
    }
    BpeTokenizer::from_merges(&["<s>"], &merges, &roomy_limits()).unwrap()
}

#[test]
fn a_long_output_is_refused_after_counting_up_to_the_token_that_goes_over() {
    let tokenizer = doubling();
    let long = 272;
    assert_eq!(tokenizer.decode(&[long]).unwrap().len(), 65_536);
    // A thousand of them would be 65 536 000 bytes; the sixteenth goes over a million.
    let ids = vec![long; 1_000];
    assert_eq!(
        tokenizer.decode_within(&ids, &STRICT, 1_000_000),
        Err(TokenizerError::DecodedTooLarge {
            bytes: 16 * 65_536,
            limit: 1_000_000,
        })
    );
    let any = AnyTokenizer::Bpe(tokenizer.clone());
    assert_eq!(
        any.decode_within(&ids, &STRICT, 1_000_000)
            .unwrap_err()
            .code(),
        "EL-TOK-214"
    );
}

#[test]
fn an_output_within_the_bound_is_what_decode_with_gives() {
    let tokenizer = doubling();
    let ids = [97, 272, 256, 98, 257, 258];
    let whole = tokenizer.decode_with(&ids, &STRICT).unwrap();
    assert_eq!(whole.len(), 1 + 65_536 + 1 + 2 + 4);
    assert_eq!(
        tokenizer.decode_within(&ids, &STRICT, whole.len()).unwrap(),
        whole
    );
    assert_eq!(
        tokenizer
            .decode_within(&ids, &STRICT, whole.len() - 1)
            .unwrap_err()
            .code(),
        "EL-TOK-214"
    );
    // The special token 256 is skipped and counts nothing; with Error it is refused.
    let error = DecodeOptions {
        specials: SpecialDecoding::Error,
        ..STRICT
    };
    assert_eq!(
        tokenizer.decode_within(&ids, &error, usize::MAX),
        Err(TokenizerError::SpecialTokenInText { id: 256 })
    );
    assert_eq!(
        tokenizer
            .decode_within(&[97, 9_999], &STRICT, usize::MAX)
            .unwrap_err()
            .code(),
        "EL-TOK-007"
    );
}

#[test]
fn a_replaced_byte_counts_as_the_three_bytes_of_its_replacement() {
    let tokenizer = ByteTokenizer::new(&["<pad>"], &roomy_limits()).unwrap();
    // Ten bytes 0xFF are ten invalid sequences: ten U+FFFD, 30 bytes.
    let ids = [0xFF_u32; 10];
    let text = tokenizer.decode_with(&ids, &LOSSY).unwrap();
    assert_eq!(text.len(), 30);
    assert_eq!(tokenizer.decode_within(&ids, &LOSSY, 30).unwrap(), text);
    assert_eq!(
        tokenizer.decode_within(&ids, &LOSSY, 29),
        Err(TokenizerError::DecodedTooLarge {
            bytes: 30,
            limit: 29,
        })
    );
    // Without replacement they are an error of the text, not of its size.
    assert_eq!(
        tokenizer
            .decode_within(&ids, &STRICT, 30)
            .unwrap_err()
            .code(),
        "EL-TOK-008"
    );
    assert_eq!(
        tokenizer
            .decode_within(&[104, 105, 256, 33], &STRICT, 3)
            .unwrap(),
        "hi!"
    );
    assert_eq!(
        tokenizer
            .decode_within(&[104, 105, 256, 33], &STRICT, 2)
            .unwrap_err()
            .code(),
        "EL-TOK-214"
    );
    let any = AnyTokenizer::Byte(tokenizer);
    assert_eq!(any.decode_within(&ids, &LOSSY, 30).unwrap().len(), 30);
}
