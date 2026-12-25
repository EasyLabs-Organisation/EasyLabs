//! What the evaluation reports agrees with what generation did: the token greedy decoding
//! takes is a hit, has rank 1 and leads the alternatives, even where two logits are too
//! close for their log-probabilities to differ in `f64`.

mod common;

use common::{block_use, byte_tokenizer, registry, settings};
use easylabs_decode::{BigramModel, Decoder, block_ids};

/// A model over the 257 tokens of the byte tokenizer in which 'a' is followed by 'a' with
/// the logit 0 and by 'b' with the logit 1e-20, and by nothing else. 'b' is the more likely
/// one, by a margin that the softmax rounds away: both log-probabilities are -ln 2 in f64.
fn close_call() -> BigramModel {
    let vocab = 257;
    let mut table = vec![f32::NEG_INFINITY; vocab * vocab];
    table[0x61 * vocab + 0x61] = 0.0;
    table[0x61 * vocab + 0x62] = 1e-20;
    BigramModel::new(vocab, 1, table).unwrap()
}

#[test]
fn greedy_decoding_and_its_rank_and_alternatives_agree() {
    let tokenizer = byte_tokenizer();
    let registry = registry();
    let mut model = close_call();
    let mut decoder = Decoder::new(&mut model, &tokenizer, &registry);
    let mut greedy = settings(block_use(block_ids::GREEDY, &[]), 0);
    greedy.limits.max_new_tokens = 1;
    greedy.alternatives = 2;
    let generated = decoder.generate("a", &greedy, &mut |_| {}).unwrap();
    assert_eq!(generated.ids(), [0x62]);
    let token = &generated.tokens[0];
    assert_eq!(token.rank, 1, "{token:?}");
    let order: Vec<u32> = token.alternatives.iter().map(|alt| alt.id).collect();
    assert_eq!(order, [0x62, 0x61]);
    let half = -(2.0_f64.ln());
    assert!((token.log_probability - half).abs() < 1e-15);
}

#[test]
fn the_token_greedy_decoding_takes_is_a_hit() {
    // "ab": one target, 'b' after 'a', the token greedy decoding takes after 'a'.
    let tokenizer = byte_tokenizer();
    let registry = registry();
    let mut model = close_call();
    let mut decoder = Decoder::new(&mut model, &tokenizer, &registry);
    let score = decoder.score("ab", None, 2).unwrap();
    assert_eq!(score.scored_tokens, 1);
    assert_eq!(score.hits, 1);
    // "aa": the target 'a' is not the token greedy decoding takes.
    let score = decoder.score("aa", None, 2).unwrap();
    assert_eq!(score.hits, 0);
    assert!((score.perplexity - 2.0).abs() < 1e-12);
}
