//! How the sample data of every template was made.
//!
//! Every example is computed here from a short text or a small grammar written for EasyLabs,
//! or from a rule, with a seeded random number generator; nothing is taken from another
//! source. The program `examples/write_sample_data.rs` writes the files of the templates
//! from these functions, and the test `sample_data_is_what_its_generator_makes` checks that
//! the files built into the crate are exactly that.

use easylabs_api::Generator;
use easylabs_ir::{
    ClassName, DatasetFormat, DatasetManifest, DatasetSplit, FormatError, JsonFile, SCHEMA_VERSION,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

/// The seed of every random choice made for sample data.
pub const DATA_SEED: u64 = 20_261_219;

/// The tokens of the text templates: a space, the 26 letters, full stop and comma.
pub const LETTERS: &str = " abcdefghijklmnopqrstuvwxyz.,";

/// The text the language models of the templates learn from. It was written for EasyLabs
/// and is free of any claim; it holds only the characters of [`LETTERS`].
pub const STORY: &str = "the lab opens early in the morning. a small lamp hums above the bench, \
and the kettle begins to sing. on the table lie a notebook, a pencil and a cup of tea. the \
notebook is full of numbers, and every number tells a short story about a model that tried to \
learn. a model starts out knowing nothing. it guesses, and most of its guesses are wrong. then \
it looks at how wrong it was, and it changes a little. after many small changes, the guesses \
become better. this is all that training is, a long walk made of small steps. the first model \
in the notebook reads one letter and guesses the next. it learns that a space often comes after \
a dot, that the letter q likes the letter u, and that the word the appears again and again. it \
cannot remember more than one letter, so it never learns whole words. the second model can look \
back. it reads the letters before the current one and decides which of them matter. with this \
attention it starts to finish words, and sometimes even short phrases. it still makes funny \
mistakes, but they are better mistakes. outside, the garden is quiet. rain falls on the leaves, \
and a bird sits on the fence. the bird does not care about models. it cares about seeds, and \
about the cat that sleeps under the old tree. in the afternoon the lab gets busy. people bring \
questions, and the questions turn into small experiments. what happens if the learning rate is \
larger. what happens if the model is wider. each question gets a run, and each run gets a line \
in the notebook. some runs fail. the loss jumps, or it stops falling, or it becomes a number \
that is not a number at all. a failed run is not a waste. it shows where the edge is, and the \
next run starts a little further from it. in the evening the lamp is turned off, the kettle is \
cold, and the notebook is closed. tomorrow there will be new questions, new runs and new \
numbers. the models will start again from nothing, and step by step they will learn.";

/// The sample data of one template.
pub struct Generated {
    /// The id of the template.
    pub template: &'static str,
    /// The name of the dataset, and of its manifest `data/<name>.json`.
    pub dataset: &'static str,
    /// What each token id stands for, in the order of the ids.
    pub vocabulary: Vec<String>,
    /// The name of each answer; empty when the targets are tokens.
    pub classes: Vec<ClassName>,
    /// The lines of the split `train`.
    pub train: String,
    /// The lines of the split `validation`.
    pub validation: String,
}

impl Generated {
    /// The path of the manifest inside the template folder.
    pub fn manifest_path(&self) -> String {
        format!("data/{}.json", self.dataset)
    }

    /// The manifest that lists both splits with their sizes and checksums.
    pub fn manifest(&self) -> Result<Vec<u8>, FormatError> {
        let split = |name: &str, lines: &str| DatasetSplit {
            name: name.to_owned(),
            file: format!("data/{name}.jsonl"),
            sha256: sha256(lines.as_bytes()),
            bytes: lines.len() as u64,
        };
        DatasetManifest {
            schema_version: SCHEMA_VERSION,
            name: self.dataset.to_owned(),
            title: None,
            format: DatasetFormat::JsonLines,
            vocabulary: self.vocabulary.clone(),
            classes: self.classes.clone(),
            splits: vec![
                split("train", &self.train),
                split("validation", &self.validation),
            ],
        }
        .to_json()
    }
}

/// The sample data of every template, in the order of the catalogue.
pub fn all() -> Vec<Generated> {
    vec![
        story_windows("tiny-mlp", "letters-16", 16),
        repeated_patterns(),
        sentence_windows("char-lm", "sentences-32", 32),
        signals(),
        two_contexts(),
    ]
}

/// The SHA-256 checksum of `bytes` as 64 lower-case hex digits.
pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// One example as a line of JSON Lines.
fn line(ids: &[i64], target: &[i64]) -> String {
    let join = |values: &[i64]| {
        values
            .iter()
            .map(i64::to_string)
            .collect::<Vec<_>>()
            .join(",")
    };
    format!(
        "{{\"ids\":[{}],\"target\":[{}]}}\n",
        join(ids),
        join(target)
    )
}

/// A whole number below `bound` from `generator`.
fn below(generator: &mut Generator, bound: u64) -> u64 {
    generator.next_u64() % bound
}

/// `text` as token ids of [`LETTERS`].
fn letter_ids(text: &str) -> Vec<i64> {
    text.chars()
        .filter_map(|character| LETTERS.find(character))
        .map(|id| id as i64)
        .collect()
}

/// Every character of `text` as an entry of a vocabulary.
fn characters(text: &str) -> Vec<String> {
    text.chars().map(String::from).collect()
}

/// The class called `en` in English and `de` in German.
fn class(en: &str, de: &str) -> ClassName {
    ClassName {
        en: en.to_owned(),
        de: de.to_owned(),
    }
}

/// Windows of `positions` tokens of `ids`, every `stride` tokens a new one; the target of a
/// position is the token that follows it.
fn windows(ids: &[i64], positions: usize, stride: usize) -> String {
    let mut lines = String::new();
    let mut start = 0;
    while start + positions < ids.len() {
        let window = &ids[start..=start + positions];
        lines.push_str(&line(&window[..positions], &window[1..]));
        start += stride;
    }
    lines
}

/// Windows of `positions` letters of the story, every 8 letters a new one; the target of a
/// position is the letter that follows it. The first nine tenths of the text are the
/// split `train`, the rest is `validation`, so the two share no letter.
fn story_windows(template: &'static str, dataset: &'static str, positions: usize) -> Generated {
    const STRIDE: usize = 8;
    let ids = letter_ids(STORY);
    let cut = ids.len() * 9 / 10;
    Generated {
        template,
        dataset,
        vocabulary: characters(LETTERS),
        classes: Vec::new(),
        train: windows(&ids[..cut], positions, STRIDE),
        validation: windows(&ids[cut..], positions, STRIDE),
    }
}

/// The words of the sentences of [`sentence`], written for EasyLabs. Every noun starts with
/// a consonant, so "a" fits before it; the verbs are in the form that follows one noun.
const DETERMINERS: [&str; 5] = ["the", "the", "a", "my", "our"];
const ADJECTIVES: [&str; 12] = [
    "small", "old", "red", "quiet", "happy", "tired", "green", "bright", "slow", "brave", "warm",
    "cold",
];
const NOUNS: [&str; 24] = [
    "cat", "dog", "bird", "fox", "mouse", "robot", "teacher", "farmer", "child", "baker", "sailor",
    "painter", "garden", "river", "lamp", "table", "kettle", "boat", "letter", "window", "cake",
    "map", "song", "book",
];
const TRANSITIVE_VERBS: [&str; 12] = [
    "sees", "finds", "paints", "carries", "likes", "follows", "opens", "reads", "builds",
    "watches", "draws", "helps",
];
const INTRANSITIVE_VERBS: [&str; 8] = [
    "sleeps", "waits", "sings", "runs", "smiles", "rests", "listens", "laughs",
];
const PREPOSITIONS: [&str; 8] = [
    "near", "under", "behind", "on", "by", "over", "beside", "past",
];

/// One of `words`, each with the same chance.
fn pick<'a>(generator: &mut Generator, words: &[&'a str]) -> &'a str {
    words[below(generator, words.len() as u64) as usize]
}

/// A noun with its determiner and, one time in three, an adjective: "the old map".
fn noun_phrase(generator: &mut Generator) -> String {
    let determiner = pick(generator, &DETERMINERS);
    let noun = pick(generator, &NOUNS);
    if below(generator, 3) == 0 {
        format!("{determiner} {} {noun}", pick(generator, &ADJECTIVES))
    } else {
        format!("{determiner} {noun}")
    }
}

/// What the subject does or is: "sees the cat", "sleeps" or "is warm", one time in three
/// followed by a place: "under the table".
fn verb_phrase(generator: &mut Generator) -> String {
    let mut phrase = match below(generator, 5) {
        0 | 1 => {
            let verb = pick(generator, &TRANSITIVE_VERBS);
            format!("{verb} {}", noun_phrase(generator))
        }
        2 | 3 => pick(generator, &INTRANSITIVE_VERBS).to_owned(),
        _ => format!("is {}", pick(generator, &ADJECTIVES)),
    };
    if below(generator, 3) == 0 {
        let preposition = pick(generator, &PREPOSITIONS);
        phrase.push_str(&format!(" {preposition} {}", noun_phrase(generator)));
    }
    phrase
}

/// A subject and what it does: "the fox sleeps under the table".
fn clause(generator: &mut Generator) -> String {
    let subject = noun_phrase(generator);
    format!("{subject} {}", verb_phrase(generator))
}

/// One sentence with its full stop: one clause, two clauses joined by ", and", or a clause
/// after "when" and a second one after a comma.
fn sentence(generator: &mut Generator) -> String {
    match below(generator, 4) {
        0 => {
            let first = clause(generator);
            format!("{first}, and {}.", clause(generator))
        }
        1 => {
            let first = clause(generator);
            format!("when {first}, {}.", clause(generator))
        }
        _ => format!("{}.", clause(generator)),
    }
}

/// Sentences drawn from the stream `name`, separated by a space, until the text has at
/// least `letters` letters. A sentence in `avoid` is skipped. Returns the text and the
/// sentences it holds.
pub fn sentences(
    name: &str,
    letters: usize,
    avoid: &BTreeSet<String>,
) -> (String, BTreeSet<String>) {
    let mut generator = Generator::for_name(DATA_SEED, name);
    let mut text = String::new();
    let mut used = BTreeSet::new();
    while text.len() < letters {
        let next = sentence(&mut generator);
        if avoid.contains(&next) {
            continue;
        }
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(&next);
        used.insert(next);
    }
    (text, used)
}

/// Windows of `positions` letters of sentences from a small grammar (71 words written
/// for EasyLabs), every 16 letters a new one; the target of a position is the letter that
/// follows it. The split `train` holds at least 12,000 letters of sentences, `validation`
/// at least 2,400 letters of further sentences from another stream, none of which occurs
/// in `train`: the model has to continue sentences it never saw.
fn sentence_windows(template: &'static str, dataset: &'static str, positions: usize) -> Generated {
    const STRIDE: usize = 16;
    let (train, seen) = sentences(&format!("{template}/train"), 12_000, &BTreeSet::new());
    // The name of the stream is not the name of the split: another name makes other data.
    let (validation, _) = sentences(&format!("{template}/valid"), 2_400, &seen);
    Generated {
        template,
        dataset,
        vocabulary: characters(LETTERS),
        classes: Vec::new(),
        train: windows(&letter_ids(&train), positions, STRIDE),
        validation: windows(&letter_ids(&validation), positions, STRIDE),
    }
}

/// Sequences of 16 tokens that repeat a pattern of 4 different tokens out of 16; the target
/// of a position is the token that follows it. From the fourth position on, the next token
/// is the one three positions back.
fn repeated_patterns() -> Generated {
    const VOCABULARY: u64 = 16;
    const PATTERN: usize = 4;
    const POSITIONS: usize = 16;
    let lines = |name: &str, count: usize| {
        let mut generator = Generator::for_name(DATA_SEED, &format!("tiny-transformer/{name}"));
        let mut lines = String::new();
        for _ in 0..count {
            let mut pool: Vec<i64> = (0..VOCABULARY as i64).collect();
            for place in 0..PATTERN {
                let other = place + below(&mut generator, VOCABULARY - place as u64) as usize;
                pool.swap(place, other);
            }
            let sequence: Vec<i64> = (0..=POSITIONS).map(|at| pool[at % PATTERN]).collect();
            lines.push_str(&line(&sequence[..POSITIONS], &sequence[1..]));
        }
        lines
    };
    Generated {
        template: "tiny-transformer",
        dataset: "patterns",
        vocabulary: characters("abcdefghijklmnop"),
        classes: Vec::new(),
        train: lines("train", 256),
        // The name of the stream, not of the split: another name makes other data.
        validation: lines("valid", 64),
    }
}

/// Sequences of 16 tokens: the letters a to g (ids 0 to 6) and the signal `!` (id 7). The
/// target of a position is 1 if a signal stood at or before it, else 0. The first signal is
/// at a random position, and with a chance of one in five there is none; after it, every
/// token is a further signal with a chance of one in eight.
fn signals() -> Generated {
    const POSITIONS: u64 = 16;
    const SIGNAL: i64 = 7;
    let lines = |name: &str, count: usize| {
        let mut generator = Generator::for_name(DATA_SEED, &format!("signal-classifier/{name}"));
        let mut lines = String::new();
        for _ in 0..count {
            let first = below(&mut generator, POSITIONS + 4);
            let mut seen = false;
            let (mut ids, mut target) = (Vec::new(), Vec::new());
            for at in 0..POSITIONS {
                let again = at > first && below(&mut generator, 8) == 0;
                let token = if at == first || again {
                    SIGNAL
                } else {
                    below(&mut generator, 7) as i64
                };
                seen |= token == SIGNAL;
                ids.push(token);
                target.push(i64::from(seen));
            }
            lines.push_str(&line(&ids, &target));
        }
        lines
    };
    Generated {
        template: "signal-classifier",
        dataset: "signals",
        vocabulary: characters("abcdefg!"),
        classes: vec![class("no", "nein"), class("yes", "ja")],
        train: lines("train", 256),
        // The name of the stream, not of the split: another name makes other data.
        validation: lines("valid", 64),
    }
}

/// A task for a mixture of experts: two numbers and a context decide a yes or no, and the
/// context turns the answer around.
///
/// Each number is one of 32 steps between -1 and 1 (ids 2 to 33 for the first, 34 to 65
/// for the second); the context is `+` (id 0) or `-` (id 1). Under `+` the answer is "yes"
/// (class 1) where `0.83 a + 0.57 b - 0.12 > 0` at the middle of the two steps, otherwise
/// "no" (class 0); under `-` it is the other way round. A sequence reads context, first
/// number, second number; the first two positions have the class "wait" (2). Of the 1024
/// pairs of numbers, 768 are for training and 256 for validation, each under both
/// contexts. Every step of each number occurs in many training pairs, so the held-back
/// pairs can be answered from what the steps mean, not only from pairs seen before.
fn two_contexts() -> Generated {
    const STEPS: i64 = 32;
    const TRAIN: usize = 768;
    const WAIT: i64 = 2;
    let middle = |step: i64| -1.0 + (2 * step + 1) as f64 / STEPS as f64;
    let mut pairs: Vec<(i64, i64)> = (0..STEPS)
        .flat_map(|first| (0..STEPS).map(move |second| (first, second)))
        .collect();
    let mut generator = Generator::for_name(DATA_SEED, "moe-experts/split");
    for last in (1..pairs.len()).rev() {
        let other = below(&mut generator, last as u64 + 1) as usize;
        pairs.swap(last, other);
    }
    let lines = |pairs: &[(i64, i64)]| {
        let mut lines = String::new();
        for (first, second) in pairs {
            let yes = 0.83 * middle(*first) + 0.57 * middle(*second) - 0.12 > 0.0;
            for (context, answer) in [(0, yes), (1, !yes)] {
                let ids = [context, 2 + first, 2 + STEPS + second];
                lines.push_str(&line(&ids, &[WAIT, WAIT, i64::from(answer)]));
            }
        }
        lines
    };
    let steps = |number: char| (0..STEPS).map(move |step| format!("{number}{step}"));
    Generated {
        template: "moe-experts",
        dataset: "two-contexts",
        vocabulary: characters("+-")
            .into_iter()
            .chain(steps('a'))
            .chain(steps('b'))
            .collect(),
        classes: vec![
            class("no", "nein"),
            class("yes", "ja"),
            class("wait", "warten"),
        ],
        train: lines(&pairs[..TRAIN]),
        validation: lines(&pairs[TRAIN..]),
    }
}
