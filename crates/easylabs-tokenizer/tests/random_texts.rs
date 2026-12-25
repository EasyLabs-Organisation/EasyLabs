//! Round trips and robustness on texts from a fixed seed.

mod common;

use common::{Rng, never_cancel, roomy_limits};
use easylabs_tokenizer::{BpeConfig, BpeTokenizer, ByteTokenizer, Tokenizer};

const SEED: u64 = 0x5EED_2026;

fn corpus(rng: &mut Rng) -> Vec<String> {
    (0..40).map(|_| rng.text(300)).collect()
}

#[test]
fn random_texts_round_trip_through_the_byte_tokenizer() {
    let mut rng = Rng(SEED);
    let tokenizer = ByteTokenizer::new(&["<a>", "<b>"], &roomy_limits()).unwrap();
    for case in 0..500 {
        let text = rng.text(400);
        let ids = tokenizer.encode(&text);
        assert_eq!(ids.len(), text.len(), "case {case}");
        assert_eq!(tokenizer.decode(&ids).unwrap(), text, "case {case}");
    }
}

#[test]
fn random_texts_round_trip_through_a_bpe_tokenizer_trained_on_other_random_texts() {
    let mut rng = Rng(SEED ^ 1);
    let training = corpus(&mut rng);
    let config = BpeConfig {
        vocab_size: 700,
        special_tokens: vec!["<bos>".into(), "<eos>".into()],
        min_pair_count: 2,
    };
    let tokenizer = BpeTokenizer::train(
        training.iter().map(String::as_str),
        &config,
        &roomy_limits(),
        &mut never_cancel(),
    )
    .unwrap();
    assert!(
        tokenizer.merges().len() > 50,
        "{}",
        tokenizer.merges().len()
    );

    for case in 0..500 {
        let text = rng.text(400);
        let ids = tokenizer.encode(&text);
        assert!(ids.len() <= text.len(), "case {case}");
        assert_eq!(tokenizer.decode(&ids).unwrap(), text, "case {case}");
    }
    // The training texts themselves, too, and all of them joined.
    for text in &training {
        assert_eq!(tokenizer.decode(&tokenizer.encode(text)).unwrap(), *text);
    }
    let joined: String = training.concat();
    assert_eq!(
        tokenizer.decode(&tokenizer.encode(&joined)).unwrap(),
        joined
    );
}

#[test]
fn random_ids_never_panic_when_decoded() {
    let mut rng = Rng(SEED ^ 2);
    let training = corpus(&mut rng);
    let config = BpeConfig {
        vocab_size: 500,
        special_tokens: vec!["<bos>".into()],
        min_pair_count: 2,
    };
    let bpe = BpeTokenizer::train(
        training.iter().map(String::as_str),
        &config,
        &roomy_limits(),
        &mut never_cancel(),
    )
    .unwrap();
    let byte = ByteTokenizer::new(&["<bos>"], &roomy_limits()).unwrap();
    for case in 0..500 {
        let length = rng.below(60);
        let ids: Vec<u32> = (0..length)
            .map(|_| match rng.below(4) {
                0 => u32::try_from(rng.below(0x1_0000_0000)).unwrap(),
                1 => u32::try_from(rng.below(520)).unwrap(),
                _ => u32::try_from(rng.below(256)).unwrap(),
            })
            .collect();
        for tokenizer in [&bpe as &dyn Tokenizer, &byte] {
            // Either a text or an error with a code; and the replacing form agrees with the
            // strict form whenever the strict form succeeds.
            let strict = tokenizer.decode(&ids);
            let lossy = tokenizer.decode_lossy(&ids);
            if let Ok(text) = &strict {
                assert_eq!(lossy.as_ref().unwrap(), text, "case {case}");
            }
            if let Err(error) = &strict {
                assert!(error.code().starts_with("EL-TOK-"), "{error}");
            }
        }
    }
}

#[test]
fn the_replacing_decoder_agrees_with_the_standard_library_on_bytes() {
    let mut rng = Rng(SEED ^ 3);
    let tokenizer = ByteTokenizer::new(&[] as &[&str], &roomy_limits()).unwrap();
    for case in 0..300 {
        let length = rng.below(40);
        let bytes: Vec<u8> = (0..length)
            .map(|_| u8::try_from(rng.below(256)).unwrap())
            .collect();
        let ids: Vec<u32> = bytes.iter().map(|&byte| u32::from(byte)).collect();
        assert_eq!(
            tokenizer.decode_lossy(&ids).unwrap(),
            String::from_utf8_lossy(&bytes),
            "case {case}"
        );
        assert_eq!(
            tokenizer.decode(&ids).is_ok(),
            std::str::from_utf8(&bytes).is_ok(),
            "case {case}"
        );
    }
}
