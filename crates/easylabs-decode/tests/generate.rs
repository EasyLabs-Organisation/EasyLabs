//! The generation loop against a bigram model whose output is known in advance.
//!
//! The model of most tests spells "Bär🐻!" after a "B": as bytes 42 C3 A4 72 F0 9F 90 BB 21,
//! then the end token 256. No byte occurs twice, so each has exactly one strong successor.
//! The expected token ids below are written out by hand from the UTF-8 encoding, not
//! computed by the code under test.

mod common;

use common::{
    BACKGROUND, EOS, ManualClock, Recording, STRONG, block_use, byte_tokenizer, close, registry,
    settings, spelling_model,
};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, CheckCase, Ops, Sampler, TensorHandle,
};
use easylabs_decode::{
    BigramModel, DecodeError, Decoder, FinishReason, GenerateSettings, GeneratedToken, Truncation,
    block_ids, generate_ids,
};
use easylabs_ir::ParamValue;
use std::{sync::atomic::AtomicBool, sync::atomic::Ordering, time::Duration};

/// "Bär🐻!" as bytes.
const WORD: [u32; 9] = [0x42, 0xC3, 0xA4, 0x72, 0xF0, 0x9F, 0x90, 0xBB, 0x21];
/// What follows the prompt "B", up to and with the end token.
const AFTER_B: [u32; 9] = [0xC3, 0xA4, 0x72, 0xF0, 0x9F, 0x90, 0xBB, 0x21, EOS];

fn greedy() -> easylabs_ir::BlockUse {
    block_use(block_ids::GREEDY, &[])
}

#[test]
fn greedy_generation_spells_the_known_word_and_streams_whole_characters() {
    let mut model = spelling_model(&WORD, 16);
    let tokenizer = byte_tokenizer();
    let registry = registry();
    let mut streamed: Vec<String> = Vec::new();
    let generated = Decoder::new(&mut model, &tokenizer, &registry)
        .generate(
            "B",
            &settings(greedy(), 0),
            &mut |token: &GeneratedToken| streamed.push(token.text.clone()),
        )
        .unwrap();

    assert_eq!(generated.ids(), AFTER_B);
    assert_eq!(generated.prompt_tokens, [0x42]);
    assert_eq!(generated.finish, FinishReason::EndToken);
    assert_eq!(generated.text, "är🐻!");
    assert_eq!(streamed, ["", "ä", "r", "", "", "", "🐻", "!", ""]);
    assert!(streamed.iter().all(|piece| !piece.contains('\u{FFFD}')));
    assert_eq!(generated.held_back_bytes, 0);
    assert_eq!(generated.dropped_invalid_bytes, 0);
    assert_eq!(generated.truncation, None);
    assert_eq!(generated.settings, settings(greedy(), 0));

    // Every row has one logit STRONG and 256 logits BACKGROUND, so the log-probability of
    // the strong successor is STRONG - ln(e^STRONG + 256 e^BACKGROUND).
    let strong = f64::from(STRONG);
    let background = f64::from(BACKGROUND);
    let expected = strong - (strong.exp() + 256.0 * background.exp()).ln();
    for (index, token) in generated.tokens.iter().enumerate() {
        assert_eq!(token.index, index);
        close(token.log_probability, expected, 1e-9);
        assert_eq!(token.rank, 1);
        assert_eq!(token.alternatives.len(), 3);
        assert_eq!(token.alternatives[0].id, token.id);
        // The runners-up share the background logit; ties go to the lower id.
        let others: Vec<u32> = token.alternatives[1..].iter().map(|a| a.id).collect();
        let mut lowest = (0..257u32).filter(|id| *id != token.id);
        assert_eq!(others, [lowest.next().unwrap(), lowest.next().unwrap()]);
        close(
            token.alternatives[1].log_probability,
            background - (strong.exp() + 256.0 * background.exp()).ln(),
            1e-9,
        );
    }
    let concatenated: String = generated.tokens.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(concatenated, generated.text);
}

#[test]
fn the_highest_number_of_new_tokens_ends_the_run_and_an_open_character_is_held_back() {
    let mut model = spelling_model(&WORD, 16);
    let tokenizer = byte_tokenizer();
    let registry = registry();
    let mut four = settings(greedy(), 0);
    four.limits.max_new_tokens = 4;
    let generated = Decoder::new(&mut model, &tokenizer, &registry)
        .generate("B", &four, &mut |_| {})
        .unwrap();
    assert_eq!(generated.ids(), [0xC3, 0xA4, 0x72, 0xF0]);
    assert_eq!(generated.finish, FinishReason::MaxNewTokens);
    assert_eq!(generated.text, "är");
    assert_eq!(generated.held_back_bytes, 1);

    let mut none = settings(greedy(), 0);
    none.limits.max_new_tokens = 0;
    let generated = Decoder::new(&mut model, &tokenizer, &registry)
        .generate("B", &none, &mut |_| {})
        .unwrap();
    assert!(generated.tokens.is_empty());
    assert_eq!(generated.finish, FinishReason::MaxNewTokens);
}

#[test]
fn a_prompt_longer_than_the_context_keeps_its_end_and_says_so() {
    let model = spelling_model(&WORD, 3);
    let mut recording = Recording::new(model);
    let contexts = recording.contexts.clone();
    let tokenizer = byte_tokenizer();
    let registry = registry();
    let mut three = settings(greedy(), 0);
    three.limits.max_new_tokens = 3;
    let generated = Decoder::new(&mut recording, &tokenizer, &registry)
        .generate("xyzB", &three, &mut |_| {})
        .unwrap();
    assert_eq!(
        generated.truncation,
        Some(Truncation {
            prompt_tokens: 4,
            kept_tokens: 3,
            dropped_tokens: 1,
        })
    );
    assert_eq!(generated.ids(), [0xC3, 0xA4, 0x72]);
    let seen = contexts.borrow();
    assert_eq!(
        *seen,
        [
            vec![u32::from(b'y'), u32::from(b'z'), 0x42],
            vec![u32::from(b'z'), 0x42, 0xC3],
            vec![0x42, 0xC3, 0xA4],
        ]
    );
}

#[test]
fn a_run_can_be_cancelled_between_two_tokens() {
    let mut model = spelling_model(&WORD, 16);
    let tokenizer = byte_tokenizer();
    let registry = registry();
    let cancel = AtomicBool::new(false);
    let generated = Decoder::new(&mut model, &tokenizer, &registry)
        .with_cancel(&cancel)
        .generate(
            "B",
            &settings(greedy(), 0),
            &mut |token: &GeneratedToken| {
                if token.index == 1 {
                    cancel.store(true, Ordering::SeqCst);
                }
            },
        )
        .unwrap();
    assert_eq!(generated.ids(), [0xC3, 0xA4]);
    assert_eq!(generated.finish, FinishReason::Cancelled);
    assert_eq!(generated.text, "ä");
}

#[test]
fn the_time_limit_is_checked_before_every_token() {
    // Each call of the model takes 10 ms on the manual clock; the limit is 35 ms. Before
    // the tokens 1 to 4 the clock shows 0, 10, 20 and 30 ms; before token 5 it shows 40.
    let clock = ManualClock::default();
    let mut recording = Recording::new(spelling_model(&WORD, 16));
    recording.clock = Some((clock.clone(), Duration::from_millis(10)));
    let tokenizer = byte_tokenizer();
    let registry = registry();
    let mut limited = settings(greedy(), 0);
    limited.limits.time_limit = Duration::from_millis(35);
    let generated = Decoder::new(&mut recording, &tokenizer, &registry)
        .with_clock(&clock)
        .generate("B", &limited, &mut |_| {})
        .unwrap();
    assert_eq!(generated.ids(), [0xC3, 0xA4, 0x72, 0xF0]);
    assert_eq!(generated.finish, FinishReason::TimeLimit);
    assert_eq!(generated.elapsed, Duration::from_millis(40));
    close(generated.tokens_per_second.unwrap(), 100.0, 1e-9);

    // A limit of exactly 30 ms has passed when the clock shows 30 ms: three tokens.
    let clock = ManualClock::default();
    let mut recording = Recording::new(spelling_model(&WORD, 16));
    recording.clock = Some((clock.clone(), Duration::from_millis(10)));
    limited.limits.time_limit = Duration::from_millis(30);
    let generated = Decoder::new(&mut recording, &tokenizer, &registry)
        .with_clock(&clock)
        .generate("B", &limited, &mut |_| {})
        .unwrap();
    assert_eq!(generated.ids(), [0xC3, 0xA4, 0x72]);
    assert_eq!(generated.finish, FinishReason::TimeLimit);
}

#[test]
fn prompts_the_run_cannot_take_are_refused() {
    let mut model = spelling_model(&WORD, 16);
    let tokenizer = byte_tokenizer();
    let registry = registry();
    let mut decoder = Decoder::new(&mut model, &tokenizer, &registry);
    let mut short = settings(greedy(), 0);
    short.limits.max_prompt_bytes = 3;
    let code = |result: Result<_, easylabs_decode::DecodeError>| result.unwrap_err().code();
    assert_eq!(
        code(decoder.generate("Bär", &short, &mut |_| {})),
        "EL-DECODE-101"
    );
    assert_eq!(
        code(decoder.generate("", &short, &mut |_| {})),
        "EL-DECODE-102"
    );
    let mut unknown_end = settings(greedy(), 0);
    unknown_end.end_tokens = vec!["<end>".to_owned()];
    assert_eq!(
        code(decoder.generate("B", &unknown_end, &mut |_| {})),
        "EL-DECODE-103"
    );
    let unknown_block = settings(block_use("decode.nothing", &[]), 0);
    assert_eq!(
        code(decoder.generate("B", &unknown_block, &mut |_| {})),
        "EL-API-211"
    );
}

#[test]
fn an_empty_prompt_works_with_a_start_token() {
    // The start token is the special token <eos> itself here; it leads to "B".
    let vocab = 257;
    let mut table = vec![0.0; vocab * vocab];
    table[EOS as usize * vocab + 0x42] = 10.0;
    table[0x42 * vocab + EOS as usize] = 10.0;
    let mut model = BigramModel::new(vocab, 8, table).unwrap();
    let tokenizer = byte_tokenizer();
    let registry = registry();
    let mut started = settings(greedy(), 0);
    started.start_token = Some("<eos>".to_owned());
    let generated = Decoder::new(&mut model, &tokenizer, &registry)
        .generate("", &started, &mut |_| {})
        .unwrap();
    assert_eq!(generated.prompt_tokens, [EOS]);
    assert_eq!(generated.ids(), [0x42, EOS]);
    assert_eq!(generated.text, "B");
}

#[test]
fn a_model_with_another_vocabulary_is_refused() {
    let mut model = BigramModel::new(4, 8, vec![0.0; 16]).unwrap();
    let tokenizer = byte_tokenizer();
    let registry = registry();
    let error = Decoder::new(&mut model, &tokenizer, &registry)
        .generate("B", &settings(greedy(), 0), &mut |_| {})
        .unwrap_err();
    assert_eq!(error.code(), "EL-DECODE-104");
}

#[test]
fn bytes_that_never_become_a_character_are_dropped_not_replaced() {
    // "B" is followed by 0xC3 and then by "A", which cannot complete the character.
    let mut model = spelling_model(&[0x42, 0xC3, 0x41], 16);
    let tokenizer = byte_tokenizer();
    let registry = registry();
    let generated = Decoder::new(&mut model, &tokenizer, &registry)
        .generate("B", &settings(greedy(), 0), &mut |_| {})
        .unwrap();
    assert_eq!(generated.ids(), [0xC3, 0x41, EOS]);
    assert_eq!(generated.text, "A");
    assert_eq!(generated.dropped_invalid_bytes, 1);
    assert!(!generated.text.contains('\u{FFFD}'));
}

/// Three tokens with logits (ln 0.5, ln 0.3, ln 0.2) after every token, the end token
/// impossible: sampled runs never end early.
fn three_way_model() -> BigramModel {
    let vocab = 257;
    let mut table = vec![f32::NEG_INFINITY; vocab * vocab];
    for from in 0..vocab {
        table[from * vocab + 0x61] = 0.5f32.ln();
        table[from * vocab + 0x62] = 0.3f32.ln();
        table[from * vocab + 0x63] = 0.2f32.ln();
    }
    BigramModel::new(vocab, 8, table).unwrap()
}

#[test]
fn a_sampled_run_repeats_with_its_seed_and_carries_nothing_over() {
    let mut model = three_way_model();
    let tokenizer = byte_tokenizer();
    let registry = registry();
    let mut decoder = Decoder::new(&mut model, &tokenizer, &registry);
    let sampled = |seed| {
        let mut chosen = settings(block_use(block_ids::CHAIN, &[]), seed);
        chosen.limits.max_new_tokens = 40;
        chosen
    };
    let first = decoder.generate("a", &sampled(1), &mut |_| {}).unwrap();
    let other = decoder.generate("a", &sampled(2), &mut |_| {}).unwrap();
    let again = decoder.generate("a", &sampled(1), &mut |_| {}).unwrap();
    assert_eq!(first.ids(), again.ids());
    assert_ne!(first.ids(), other.ids());
    assert_eq!(first.settings.seed, 1);
    assert!(first.ids().iter().all(|id| (0x61..=0x63).contains(id)));

    // A cancelled run gives the beginning of the full run with the same seed.
    let cancel = AtomicBool::new(false);
    let mut decoder = Decoder::new(&mut model, &tokenizer, &registry).with_cancel(&cancel);
    let cut = decoder
        .generate("a", &sampled(1), &mut |token: &GeneratedToken| {
            if token.index == 9 {
                cancel.store(true, Ordering::SeqCst);
            }
        })
        .unwrap();
    assert_eq!(cut.ids(), first.ids()[..10]);
}

#[test]
fn the_repetition_penalty_sees_the_prompt_and_the_generated_tokens() {
    // After every token, 'a' has the logit 0.1 and 'b' 0: greedy repeats 'a' for ever. With
    // the penalty 2 (ln 2 = 0.69), 'a' falls below 'b' as soon as it is in view, and the
    // same holds for 'b' once both are: then 'a' (0.1 - 0.69) beats 'b' (0 - 0.69) again.
    let vocab = 257;
    let mut table = vec![f32::NEG_INFINITY; vocab * vocab];
    for from in 0..vocab {
        table[from * vocab + 0x61] = 0.1;
        table[from * vocab + 0x62] = 0.0;
    }
    let mut model = BigramModel::new(vocab, 8, table).unwrap();
    let tokenizer = byte_tokenizer();
    let registry = registry();
    let mut penalised = settings(
        block_use(
            block_ids::REPETITION_PENALTY,
            &[
                ("penalty", ParamValue::Float(2.0)),
                ("temperature", ParamValue::Float(0.0)),
            ],
        ),
        0,
    );
    penalised.limits.max_new_tokens = 3;
    let generated = Decoder::new(&mut model, &tokenizer, &registry)
        .generate("a", &penalised, &mut |_| {})
        .unwrap();
    assert_eq!(generated.ids(), [0x62, 0x61, 0x61]);
}

/// A sampler that answers with a token outside every vocabulary from its second call on.
struct Rogue {
    calls: usize,
}

impl Sampler for Rogue {
    fn sample(
        &mut self,
        ops: &mut dyn Ops,
        logits: TensorHandle,
    ) -> Result<TensorHandle, BlockError> {
        self.calls += 1;
        let _ = ops.shape(logits)?;
        let id = if self.calls >= 2 { 9999 } else { 0x41 };
        Ok(ops.tensor_i64(&[], &[id])?)
    }
}

#[test]
fn a_token_outside_the_vocabulary_is_refused_at_any_step() {
    let mut registry = registry();
    registry
        .register(Block {
            spec: BlockSpec::native(
                "test.rogue",
                BlockKind::Sampler,
                "Rogue",
                "Breaks the rules.",
            ),
            example: CheckCase::default(),
            factory: BlockFactory::sampler(|_| Ok(Box::new(Rogue { calls: 0 }))),
        })
        .unwrap();
    let mut model = spelling_model(&WORD, 16);
    let tokenizer = byte_tokenizer();
    let error = Decoder::new(&mut model, &tokenizer, &registry)
        .generate("B", &settings(block_use("test.rogue", &[]), 0), &mut |_| {})
        .unwrap_err();
    assert_eq!(error.code(), "EL-DECODE-106");
}

#[test]
fn a_run_on_ids_chooses_the_same_tokens_as_one_on_text() {
    let mut model = spelling_model(&WORD, 16);
    let tokenizer = byte_tokenizer();
    let registry = registry();
    let mut five = settings(greedy(), 0);
    five.end_tokens = Vec::new();
    five.limits.max_new_tokens = 5;
    let text = Decoder::new(&mut model, &tokenizer, &registry)
        .generate("B", &five, &mut |_| {})
        .unwrap();

    let mut handed_over: Vec<GeneratedToken> = Vec::new();
    let ids = generate_ids(
        &mut model,
        &registry,
        &[0x42],
        &five,
        None,
        &mut |token: &GeneratedToken| handed_over.push(token.clone()),
    )
    .unwrap();

    assert_eq!(handed_over, ids.tokens);
    assert_eq!(ids.finish, FinishReason::MaxNewTokens);
    assert_eq!(ids.truncation, None);
    let chosen: Vec<u32> = ids.tokens.iter().map(|token| token.id).collect();
    assert_eq!(chosen, AFTER_B[..5]);
    assert_eq!(chosen, text.ids());
    for (of_ids, of_text) in ids.tokens.iter().zip(&text.tokens) {
        assert_eq!(of_ids.text, "");
        let without_text = GeneratedToken {
            text: String::new(),
            ..of_text.clone()
        };
        assert_eq!(*of_ids, without_text);
    }
}

#[test]
fn a_run_on_ids_stops_before_the_next_token_once_it_is_cancelled() {
    let mut model = spelling_model(&WORD, 16);
    let registry = registry();
    let mut endless = settings(greedy(), 0);
    endless.end_tokens = Vec::new();
    let cancel = AtomicBool::new(false);
    let ids = generate_ids(
        &mut model,
        &registry,
        &[0x42],
        &endless,
        Some(&cancel),
        &mut |token: &GeneratedToken| cancel.store(token.index == 1, Ordering::SeqCst),
    )
    .unwrap();
    assert_eq!(ids.tokens.len(), 2);
    assert_eq!(ids.finish, FinishReason::Cancelled);
}

#[test]
fn a_run_on_ids_refuses_what_only_a_tokenizer_knows_and_ids_the_model_lacks() {
    let mut model = spelling_model(&WORD, 16);
    let registry = registry();
    let mut plain = settings(greedy(), 0);
    plain.end_tokens = Vec::new();
    let mut run = |prompt: &[u32], with: &GenerateSettings| {
        generate_ids(&mut model, &registry, prompt, with, None, &mut |_| {}).unwrap_err()
    };
    assert_eq!(run(&[], &plain), DecodeError::EmptyPrompt);
    assert_eq!(
        run(&[0x42, 257], &plain),
        DecodeError::UnknownToken {
            id: 257,
            vocabulary: 257,
        }
    );
    // `<eos>` is a name of the byte tokenizer; the ids alone say nothing about it.
    assert_eq!(
        run(&[0x42], &settings(greedy(), 0)),
        DecodeError::UnknownSpecialToken {
            name: "<eos>".to_owned(),
        }
    );
}
