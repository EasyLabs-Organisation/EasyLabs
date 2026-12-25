//! The ids of the reader for `tokenizers` files against a second encoder written here from
//! the description of byte-level BPE: the patterns as plain code over a table of characters
//! whose Unicode class is written down by hand, and merging without any shortcut. And
//! `tokenizer.json` files damaged at random.

mod common;
mod hf_common;

use common::Rng;
use easylabs_tokenizer::{HfTokenizer, SpecialTokenText};
use hf_common::{Fixture, byte_char, folder_from, roomy};
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashMap},
    time::Instant,
};

/// The class of a character as the patterns ask for it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Class {
    Letter,
    Mark,
    Number,
    Space,
    Other,
}

use Class::{Letter, Mark, Number, Other, Space};

/// Characters and their classes, from the Unicode character database (general category, and
/// White_Space for spaces): the ones where a reader that asks a slightly different question
/// ("alphabetic", "numeric", "whitespace of ASCII") goes wrong come first.
const CHARACTERS: &[(char, Class)] = &[
    ('ª', Letter),
    ('ǅ', Letter),
    ('ʰ', Letter),
    ('ſ', Letter),
    ('ß', Letter),
    ('四', Letter),
    ('〆', Letter),
    ('ⓐ', Other),
    ('Ⓐ', Other),
    ('\u{301}', Mark),
    ('\u{308}', Mark),
    ('\u{93E}', Mark),
    ('\u{20DD}', Mark),
    ('\u{FE0F}', Mark),
    ('²', Number),
    ('½', Number),
    ('Ⅳ', Number),
    ('〇', Number),
    ('①', Number),
    ('٣', Number),
    ('7', Number),
    ('0', Number),
    ('\u{85}', Space),
    ('\u{A0}', Space),
    ('\u{1680}', Space),
    ('\u{2028}', Space),
    ('\u{202F}', Space),
    ('\u{3000}', Space),
    ('\u{B}', Space),
    ('\u{C}', Space),
    ('\u{1C}', Other),
    ('\u{1F}', Other),
    ('\u{180E}', Other),
    ('\u{200B}', Other),
    ('\u{200D}', Other),
    ('\u{FEFF}', Other),
    ('\u{AD}', Other),
    ('\u{E000}', Other),
    ('😀', Other),
    ('_', Other),
    ('.', Other),
    ('€', Other),
    ('\'', Other),
    ('’', Other),
    (' ', Space),
    ('\t', Space),
    ('\n', Space),
    ('\r', Space),
    ('a', Letter),
    ('s', Letter),
    ('S', Letter),
    ('t', Letter),
    ('T', Letter),
    ('r', Letter),
    ('e', Letter),
    ('v', Letter),
    ('m', Letter),
    ('l', Letter),
    ('L', Letter),
    ('d', Letter),
    ('D', Letter),
    ('ä', Letter),
];

fn class(character: char) -> Class {
    CHARACTERS
        .iter()
        .find(|(known, _)| *known == character)
        .unwrap_or_else(|| panic!("{character:?} is not in the table"))
        .1
}

/// The end of the run from `start` on whose characters all satisfy `holds`.
fn run_end(text: &[char], start: usize, holds: impl Fn(char) -> bool) -> usize {
    (start..text.len())
        .find(|&at| !holds(text[at]))
        .unwrap_or(text.len())
}

/// The length of a contraction at `at`, or 0.
fn contraction(text: &[char], at: usize, any_case: bool) -> usize {
    if text[at] != '\'' {
        return 0;
    }
    let fold = |character: char| match character {
        'ſ' if any_case => 's',
        other if any_case => other.to_ascii_lowercase(),
        other => other,
    };
    let next: String = text[at + 1..].iter().take(2).copied().map(fold).collect();
    if next.starts_with(['s', 't', 'm', 'd']) {
        2
    } else if ["re", "ve", "ll"].contains(&next.as_str()) {
        3
    } else {
        0
    }
}

/// `\s+(?!\S)|\s+`: the whole run of white space at the end of the text, all but its last
/// character before something else, and a single character as it is.
fn space_end(text: &[char], at: usize) -> usize {
    let end = run_end(text, at, |c| class(c) == Space);
    if end < text.len() && end - at > 1 {
        end - 1
    } else {
        end
    }
}

/// The pieces of the GPT-2 pattern
/// `'s|'t|'re|'ve|'m|'ll|'d| ?\p{L}+| ?\p{N}+| ?[^\s\p{L}\p{N}]+|\s+(?!\S)|\s+`.
fn gpt2_pieces(text: &[char]) -> Vec<Vec<char>> {
    let mut pieces = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let mut end = at + contraction(text, at, false);
        if end == at {
            let start = at + usize::from(text[at] == ' ');
            if start < text.len() && class(text[start]) != Space {
                // A mark is neither letter nor number here.
                let group = |c: char| match class(c) {
                    Letter => 0,
                    Number => 1,
                    Space => 2,
                    Mark | Other => 3,
                };
                let wanted = group(text[start]);
                end = run_end(text, start, |c| group(c) == wanted);
            } else {
                end = space_end(text, at);
            }
        }
        pieces.push(text[at..end].to_vec());
        at = end;
    }
    pieces
}

/// The pieces of the Qwen3.5 pattern (`QWEN35_PATTERN` in the helpers).
fn qwen_pieces(text: &[char]) -> Vec<Vec<char>> {
    let word = |c: char| matches!(class(c), Letter | Mark);
    let symbol = |c: char| class(c) == Other;
    let line = |c: char| c == '\r' || c == '\n';
    let mut pieces = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let first = text[at];
        let short = contraction(text, at, true);
        let lead = !line(first) && !matches!(class(first), Letter | Number);
        let end = if short > 0 {
            at + short
        } else if lead && at + 1 < text.len() && word(text[at + 1]) {
            run_end(text, at + 1, word)
        } else if word(first) {
            run_end(text, at, word)
        } else if class(first) == Number {
            at + 1
        } else {
            let start = at + usize::from(first == ' ');
            if start < text.len() && symbol(text[start]) {
                run_end(text, run_end(text, start, symbol), line)
            } else {
                // Only white space is left: up to the last line end of the run, if any.
                let spaces = run_end(text, at, |c| class(c) == Space);
                match (at..spaces).rev().find(|&place| line(text[place])) {
                    Some(place) => place + 1,
                    None => space_end(text, at),
                }
            }
        };
        pieces.push(text[at..end].to_vec());
        at = end;
    }
    pieces
}

/// Byte-level BPE without shortcuts: of all neighbours the pair with the best rank, the
/// leftmost first, is joined, one at a time.
struct Naive {
    vocab: HashMap<String, u32>,
    ranks: HashMap<(String, String), usize>,
}

impl Naive {
    fn of(file: &Value) -> Self {
        let vocab = file["model"]["vocab"].as_object().unwrap();
        let merges = file["model"]["merges"].as_array().unwrap();
        Self {
            vocab: vocab
                .iter()
                .map(|(token, id)| (token.clone(), u32::try_from(id.as_u64().unwrap()).unwrap()))
                .collect(),
            ranks: merges
                .iter()
                .enumerate()
                .map(|(rank, merge)| {
                    let (left, right) = match merge {
                        Value::String(text) => text.split_once(' ').unwrap(),
                        pair => (pair[0].as_str().unwrap(), pair[1].as_str().unwrap()),
                    };
                    ((left.to_owned(), right.to_owned()), rank)
                })
                .collect(),
        }
    }

    /// The ids of one piece; `None` if a byte has no token.
    fn piece(&self, piece: &[char]) -> Option<Vec<u32>> {
        let text: String = piece.iter().collect();
        let mut parts: Vec<String> = text.bytes().map(|b| byte_char(b).to_string()).collect();
        if parts.iter().any(|part| !self.vocab.contains_key(part)) {
            return None;
        }
        loop {
            let best = (1..parts.len())
                .filter_map(|at| {
                    let pair = (parts[at - 1].clone(), parts[at].clone());
                    self.ranks.get(&pair).map(|rank| (*rank, at))
                })
                .min();
            let Some((_, at)) = best else {
                return Some(parts.iter().map(|part| self.vocab[part]).collect());
            };
            let right = parts.remove(at);
            parts[at - 1].push_str(&right);
        }
    }

    fn pieces(&self, pieces: &[Vec<char>]) -> Option<Vec<u32>> {
        let ids: Option<Vec<Vec<u32>>> = pieces.iter().map(|piece| self.piece(piece)).collect();
        Some(ids?.concat())
    }
}

/// A text of characters of the table, half of it from the last 18, so that contractions,
/// words and runs of spaces occur often.
fn text(rng: &mut Rng, longest: u64) -> Vec<char> {
    let all = CHARACTERS.len() as u64;
    (0..rng.below(longest) + 1)
        .map(|_| {
            let index = match rng.below(2) {
                0 => rng.below(all),
                _ => all - 1 - rng.below(18),
            };
            CHARACTERS[usize::try_from(index).unwrap()].0
        })
        .collect()
}

/// A fixture with `count` merges of tokens that follow each other in random texts.
fn with_merges(mut fixture: Fixture, rng: &mut Rng, count: usize) -> Fixture {
    let mut known: BTreeSet<String> = fixture.vocab().into_iter().collect();
    let mut tokens: Vec<String> = Vec::new();
    while fixture.merges.len() < count {
        if tokens.len() < 2 {
            let characters: String = text(rng, 40).into_iter().collect();
            tokens = characters
                .bytes()
                .map(|b| byte_char(b).to_string())
                .collect();
            continue;
        }
        let at = usize::try_from(rng.below(tokens.len() as u64 - 1)).unwrap();
        let right = tokens.remove(at + 1);
        let joined = format!("{}{right}", tokens[at]);
        if known.insert(joined.clone()) {
            fixture = fixture.merge(&tokens[at].clone(), &right);
        } else if !fixture
            .merges
            .iter()
            .any(|(left, end)| *left == tokens[at] && *end == right)
        {
            tokens.clear();
            continue;
        }
        tokens[at] = joined;
    }
    fixture
}

#[test]
fn the_gpt2_ids_are_those_of_an_encoder_without_shortcuts() {
    let mut rng = Rng(2026);
    for _ in 0..12 {
        let fixture = with_merges(Fixture::gpt2(), &mut rng, 150);
        let naive = Naive::of(&fixture.value());
        let tokenizer = HfTokenizer::from_json(&fixture.bytes(), &roomy()).unwrap();
        for _ in 0..250 {
            let characters = text(&mut rng, 40);
            let whole: String = characters.iter().collect();
            assert_eq!(
                tokenizer.encode(&whole, SpecialTokenText::Recognize).ok(),
                naive.pieces(&gpt2_pieces(&characters)),
                "{whole:?}: {:?}",
                gpt2_pieces(&characters)
            );
        }
    }
}

#[test]
fn the_qwen_ids_are_those_of_an_encoder_without_shortcuts() {
    let mut rng = Rng(3035);
    for _ in 0..12 {
        let mut fixture = with_merges(Fixture::qwen(), &mut rng, 150);
        // The pattern alone is compared: no text is composed first.
        fixture.normalizer = Value::Null;
        let naive = Naive::of(&fixture.value());
        let Ok(tokenizer) = HfTokenizer::from_json(&fixture.bytes(), &roomy()) else {
            panic!("the Qwen pattern without NFC is refused");
        };
        for _ in 0..250 {
            let characters = text(&mut rng, 40);
            let whole: String = characters.iter().collect();
            assert_eq!(
                tokenizer.encode(&whole, SpecialTokenText::Recognize).ok(),
                naive.pieces(&qwen_pieces(&characters)),
                "{whole:?}: {:?}",
                qwen_pieces(&characters)
            );
        }
    }
}

/// The real vocabulary of SmolLM2: every digit alone, then the GPT-2 pattern.
#[test]
#[ignore = "needs EASYLABS_HF_SMOLLM2_DIR, the folder with the tokenizer.json of SmolLM2"]
fn the_smollm2_ids_are_those_of_an_encoder_without_shortcuts() {
    let folder = folder_from("EASYLABS_HF_SMOLLM2_DIR").expect("EASYLABS_HF_SMOLLM2_DIR");
    let bytes = std::fs::read(folder.join("tokenizer.json")).unwrap();
    let naive = Naive::of(&serde_json::from_slice(&bytes).unwrap());
    let tokenizer = HfTokenizer::from_json(&bytes, &roomy()).unwrap();
    let mut rng = Rng(77);
    let (mut same, mut refused) = (0, 0);
    let prose = "It's what they'll say: der Bär läßt sich's schmecken.  We've 1234 trees,\n\n\tand\r\nyou'd laugh   ";
    for round in 0..6_000 {
        let characters: Vec<char> = if round % 2 == 0 {
            text(&mut rng, 60)
        } else {
            // A cut of prose, so that long tokens and their merges occur.
            let all: Vec<char> = prose.chars().collect();
            let from = usize::try_from(rng.below(all.len() as u64)).unwrap();
            all[from..].to_vec()
        };
        let kind = |c: char| match CHARACTERS.iter().find(|(known, _)| *known == c) {
            Some((_, class)) => *class,
            None if c.is_ascii_digit() => Number,
            None if c.is_ascii_alphabetic() => Letter,
            None => Other,
        };
        let mut parts: Vec<Vec<char>> = vec![Vec::new()];
        for &character in &characters {
            if kind(character) == Number {
                parts.push(vec![character]);
                parts.push(Vec::new());
            } else {
                parts.last_mut().unwrap().push(character);
            }
        }
        let pieces: Vec<Vec<char>> = parts
            .iter()
            .flat_map(|part| gpt2_pieces_by(part, kind))
            .collect();
        let whole: String = characters.iter().collect();
        let expected = naive.pieces(&pieces);
        let found = tokenizer.encode(&whole, SpecialTokenText::Recognize);
        assert_eq!(found.ok(), expected, "{whole:?}");
        match expected {
            Some(_) => same += 1,
            None => refused += 1,
        }
    }
    println!("{same} texts with the same ids, {refused} refused by both");
    assert!(same > 3_000);
}

/// [`gpt2_pieces`] for characters beyond the table: those are letters or symbols of ASCII,
/// replaced by one of the same class before the text is cut.
fn gpt2_pieces_by(text: &[char], kind: impl Fn(char) -> Class) -> Vec<Vec<char>> {
    let known = |c: char| CHARACTERS.iter().any(|(known, _)| *known == c);
    let stand_in: Vec<char> = text
        .iter()
        .map(|&c| match kind(c) {
            _ if known(c) => c,
            Letter => 'a',
            _ => '_',
        })
        .collect();
    let mut at = 0;
    gpt2_pieces(&stand_in)
        .into_iter()
        .map(|piece| {
            let from = at;
            at += piece.len();
            text[from..at].to_vec()
        })
        .collect()
}

/// A file damaged at random is refused with a code, or it loads and every token has the id
/// a plain look at the JSON shows; no text makes the loaded tokenizer give an id it does not
/// have.
#[test]
fn a_damaged_tokenizer_file_is_refused_or_read_as_it_stands() {
    let mut rng = Rng(4711);
    let valid = Fixture::qwen()
        .merge("a", "b")
        .merge("ab", "c")
        .merge("Ġ", "ab")
        .added(259, "<|im_start|>", true, false)
        .added(260, "<think>", false, false);
    let bytes = valid.bytes();
    let texts = [
        "abc ab  abc\n",
        "a<|im_start|>b<think>",
        "Grüße 12\r\n",
        "😀\u{301}",
    ];
    let (mut taken, mut codes) = (0, BTreeSet::new());
    for round in 0..4_000 {
        let damaged = if round % 2 == 0 {
            damage_bytes(&bytes, &mut rng)
        } else {
            let mut value = valid.value();
            damage_value(&mut value, &mut rng);
            serde_json::to_vec(&value).unwrap()
        };
        let tokenizer = match HfTokenizer::from_json(&damaged, &roomy()) {
            Ok(tokenizer) => tokenizer,
            Err(error) => {
                codes.insert(error.code());
                continue;
            }
        };
        taken += 1;
        let value: Value = serde_json::from_slice(&damaged).unwrap();
        for (token, id) in value["model"]["vocab"].as_object().unwrap() {
            let id = u32::try_from(id.as_u64().unwrap()).unwrap();
            assert_eq!(tokenizer.id(token), Some(id), "round {round}: {token}");
        }
        let size = u32::try_from(tokenizer.vocab_size()).unwrap();
        for text in texts {
            if let Ok(ids) = tokenizer.encode(text, SpecialTokenText::Recognize) {
                assert!(ids.iter().all(|&id| id < size), "round {round}: {ids:?}");
                let _ = tokenizer.decode(&ids);
            }
        }
    }
    println!("{taken} of 4000 taken, codes {codes:?}");
    assert!(taken > 100, "{taken}");
    assert!(codes.len() >= 5, "{codes:?}");
}

fn damage_bytes(valid: &[u8], rng: &mut Rng) -> Vec<u8> {
    let mut bytes = valid.to_vec();
    // The end of the file holds the model and the vocabulary, its start the pipeline.
    let at = usize::try_from(rng.below(bytes.len() as u64)).unwrap();
    match rng.below(4) {
        0 => bytes[at] ^= 1 << rng.below(8),
        1 => bytes[at] = b"0123456789\"{}[],:-e"[usize::try_from(rng.below(19)).unwrap()],
        2 => {
            bytes.remove(at);
        }
        _ => {
            let from = usize::try_from(rng.below(bytes.len() as u64)).unwrap();
            let part = bytes[from..(from + 12).min(bytes.len())].to_vec();
            bytes.splice(at..at, part);
        }
    }
    bytes
}

/// Replaces one value somewhere in `value` by one a file should not have there.
fn damage_value(value: &mut Value, rng: &mut Rng) {
    let len = match value {
        Value::Object(map) => map.len(),
        Value::Array(items) => items.len(),
        _ => 0,
    };
    if len > 0 && rng.below(8) > 0 {
        let index = usize::try_from(rng.below(len as u64)).unwrap();
        let inner = match value {
            Value::Object(map) => map.iter_mut().nth(index).map(|(_, inner)| inner),
            Value::Array(items) => items.get_mut(index),
            _ => None,
        };
        return damage_value(inner.unwrap(), rng);
    }
    let odd = [
        Value::Null,
        json!(true),
        json!(-1),
        json!(0),
        json!(255),
        json!(u32::MAX),
        json!(u64::MAX),
        json!(0.5),
        json!(1e300),
        json!(""),
        json!(" "),
        json!("a b c"),
        json!("Ġ"),
        json!("\u{202E}\u{0}"),
        json!([]),
        json!([["a", "b", "c"]]),
        json!({}),
        json!({"type": "ByteLevel"}),
    ];
    *value = odd[usize::try_from(rng.below(odd.len() as u64)).unwrap()].clone();
}

/// How the time grows with the length of a text without any place to cut it.
#[test]
#[ignore = "a measurement, not a check"]
fn time_for_long_texts_without_a_place_to_cut() {
    let mut rng = Rng(1);
    let letters = Fixture::qwen()
        .merge("a", "a")
        .merge("aa", "aa")
        .merge("aaaa", "aaaa");
    let fixture = with_merges(letters, &mut rng, 400);
    let tokenizer = HfTokenizer::from_json(&fixture.bytes(), &roomy()).unwrap();
    let kinds: [(&str, String); 7] = [
        ("one letter", "a".to_owned()),
        ("letters", "astrev".to_owned()),
        ("combining marks", "\u{301}\u{308}\u{327}".to_owned()),
        ("spaces", " ".to_owned()),
        ("line ends", "\r\n".to_owned()),
        ("space and symbol", " .".to_owned()),
        ("apostrophes", "'".to_owned()),
    ];
    for (name, unit) in &kinds {
        for size in [1usize << 18, 1 << 20, 1 << 22] {
            let text = unit.repeat(size / unit.len());
            let started = Instant::now();
            let ids = tokenizer
                .encode(&text, SpecialTokenText::Recognize)
                .unwrap();
            let encoding = started.elapsed();
            let started = Instant::now();
            tokenizer.decode(&ids).unwrap();
            println!(
                "{name}: {size} bytes, {} ids, encode {encoding:?}, decode {:?}",
                ids.len(),
                started.elapsed()
            );
        }
    }
}
