//! The evaluation of generated text: scores of a given text, measures of a run, and the
//! comparison of several settings or seeds, as data and as a Markdown report.

mod common;

use common::{EOS, block_use, byte_tokenizer, close, registry, settings, spelling_model};
use easylabs_decode::{
    BigramModel, CompareOptions, Decoder, Variant, block_ids, edit_distance, repetition_rate,
};
use easylabs_ir::ParamValue;

#[test]
fn the_repetition_rate_is_the_share_of_repeated_n_grams() {
    // Bigrams of 1 2 1 2 1 2: 12 21 12 21 12, five in all, two different: 1 - 2/5.
    close(repetition_rate(&[1, 2, 1, 2, 1, 2], 2).unwrap(), 0.6, 1e-12);
    assert_eq!(repetition_rate(&[1, 2, 3], 2), Some(0.0));
    assert_eq!(repetition_rate(&[1], 2), None);
    close(repetition_rate(&[7, 7, 7, 7], 1).unwrap(), 0.75, 1e-12);
    assert_eq!(repetition_rate(&[1, 2], 0), None);
}

#[test]
fn the_edit_distance_counts_insertions_deletions_and_replacements() {
    assert_eq!(edit_distance(&[1, 2, 3], &[1, 3]), 1);
    assert_eq!(edit_distance(&[], &[1, 2]), 2);
    assert_eq!(edit_distance(&[1, 2, 3], &[3, 2, 1]), 2);
    assert_eq!(edit_distance(&[4, 5], &[4, 5]), 0);
}

#[test]
fn a_given_text_is_scored_token_by_token() {
    // A model over 257 tokens in which 'a' is followed by 'b' with the logit 2 and every
    // other next token has the logit 0. The text "ab" with no start token has one target,
    // 'b' after 'a': -ln p = ln(e^2 + 256) - 2, and it is the most likely token, a hit.
    // "ba" has the target 'a' after 'b', with all logits 0: ln 257, not a hit (ties go to
    // the lower id 0).
    let vocab = 257;
    let mut table = vec![0.0; vocab * vocab];
    table[0x61 * vocab + 0x62] = 2.0;
    let mut model = BigramModel::new(vocab, 8, table).unwrap();
    let tokenizer = byte_tokenizer();
    let registry = registry();
    let mut decoder = Decoder::new(&mut model, &tokenizer, &registry);

    let score = decoder.score("ab", None, 1024).unwrap();
    assert_eq!(score.scored_tokens, 1);
    assert_eq!(score.hits, 1);
    let nats = (2f64.exp() + 256.0).ln() - 2.0;
    close(score.mean_nats, nats, 1e-9);
    close(score.perplexity, nats.exp(), 1e-9);

    let both = decoder.score("aba", None, 1024).unwrap();
    assert_eq!(both.scored_tokens, 2);
    assert_eq!(both.hits, 1);
    close(both.mean_nats, (nats + 257f64.ln()) / 2.0, 1e-9);

    assert_eq!(
        decoder.score("a", None, 1024).unwrap_err().code(),
        "EL-DECODE-201"
    );
    assert_eq!(
        decoder.score("abc", None, 2).unwrap_err().code(),
        "EL-DECODE-101"
    );
    let started = decoder.score("a", Some("<eos>"), 1024).unwrap();
    assert_eq!(started.scored_tokens, 1);
    close(started.mean_nats, 257f64.ln(), 1e-9);
}

#[test]
fn settings_and_seeds_are_compared_as_data_and_as_a_report() {
    let word = [0x42, 0x61, 0x7C, 0x62];
    let mut model = spelling_model(&word, 16);
    let tokenizer = byte_tokenizer();
    let registry = registry();
    let greedy = settings(block_use(block_ids::GREEDY, &[]), 0);
    let hot = |seed| {
        let mut hot = settings(
            block_use(
                block_ids::TEMPERATURE,
                &[("temperature", ParamValue::Float(4.0))],
            ),
            seed,
        );
        hot.limits.max_new_tokens = 6;
        hot
    };
    let variants = [
        Variant {
            label: "greedy".to_owned(),
            settings: greedy.clone(),
        },
        Variant {
            label: "greedy again".to_owned(),
            settings: greedy,
        },
        Variant {
            label: "hot, seed 1".to_owned(),
            settings: hot(1),
        },
        Variant {
            label: "hot, seed 2".to_owned(),
            settings: hot(2),
        },
    ];
    let options = CompareOptions {
        ngram: 2,
        reference: Some("Ba|b".to_owned()),
        start_token: None,
        max_reference_bytes: 1024,
    };
    let comparison = Decoder::new(&mut model, &tokenizer, &registry)
        .compare("B", &variants, &options)
        .unwrap();

    assert_eq!(comparison.runs.len(), 4);
    assert_eq!(comparison.runs[0].generated.ids(), [0x61, 0x7C, 0x62, EOS]);
    assert_eq!(comparison.runs[0].generated.text, "a|b");
    assert_eq!(comparison.runs[0].length_tokens, 4);
    assert_eq!(comparison.runs[0].length_characters, 3);
    close(comparison.runs[0].repetition_rate.unwrap(), 0.0, 0.0);
    let mean = comparison.runs[0].mean_log_probability.unwrap();
    let expected = 10.0 - (10f64.exp() + 256.0).ln();
    close(mean, expected, 1e-9);

    // Six pairs for four runs, in order (0,1), (0,2), (0,3), (1,2), (1,3), (2,3).
    assert_eq!(comparison.pairs.len(), 6);
    let same = &comparison.pairs[0];
    assert_eq!((same.first, same.second), (0, 1));
    assert!(same.same_tokens);
    assert_eq!(same.first_difference, None);
    assert_eq!(same.edit_distance, 0);
    let seeds = &comparison.pairs[5];
    assert_eq!((seeds.first, seeds.second), (2, 3));
    assert_eq!(
        seeds.same_tokens,
        comparison.runs[2].generated.ids() == comparison.runs[3].generated.ids()
    );

    // The reference text "Ba|b" is the word itself: three targets, all hits.
    let reference = comparison.reference.as_ref().unwrap();
    assert_eq!(reference.scored_tokens, 3);
    assert_eq!(reference.hits, 3);

    let report = comparison.to_markdown();
    for needed in [
        "# Generation comparison",
        "| greedy |",
        "| hot, seed 2 |",
        "a\\|b",
        "Perplexity",
        "decode.temperature",
        "seed",
    ] {
        assert!(
            report.contains(needed),
            "the report lacks {needed:?}:\n{report}"
        );
    }
    assert!(
        !report.contains("a|b |"),
        "a pipe in the text breaks the table:\n{report}"
    );
}

#[test]
fn a_comparison_needs_variants_and_an_n_gram_length() {
    let mut model = spelling_model(&[0x42, 0x61], 16);
    let tokenizer = byte_tokenizer();
    let registry = registry();
    let mut decoder = Decoder::new(&mut model, &tokenizer, &registry);
    let options = CompareOptions {
        ngram: 2,
        reference: None,
        start_token: None,
        max_reference_bytes: 1024,
    };
    assert_eq!(
        decoder.compare("B", &[], &options).unwrap_err().code(),
        "EL-DECODE-202"
    );
    let variant = Variant {
        label: "greedy".to_owned(),
        settings: settings(block_use(block_ids::GREEDY, &[]), 0),
    };
    let zero = CompareOptions {
        ngram: 0,
        ..options
    };
    assert_eq!(
        decoder
            .compare("B", std::slice::from_ref(&variant), &zero)
            .unwrap_err()
            .code(),
        "EL-DECODE-203"
    );
}
