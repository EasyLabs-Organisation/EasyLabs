//! The numbers in the lessons and the glossary.
//!
//! These rules hold for every text that ships:
//!
//! - The English and the German text name the same numbers, also those written as words,
//!   such as `two`, `twice`, `half` or `zehnfache`.
//! - Every number in a text, in every way of writing it, is either worked out here from its
//!   rule ([`WORKED`]) or listed with the reason why it is not a result: a decimal number that
//!   is given ([`GIVEN`]), or a whole number or number word that counts what a sentence names,
//!   is an example input, a setting or a rule ([`PLAIN`]). A number in neither list fails.
//! - A lesson a text points to by its number exists and has that number.
//!
//! A number that is the result of a calculation is listed in [`WORKED`] even when it is a
//! whole number, so that the text and the calculation cannot drift apart.

mod common;

use common::all_texts;
use easylabs_learn::Language;
use std::collections::BTreeMap;

/// A number as a text writes it: the digits without the separators of thousands, with `.`
/// before a decimal part.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Written {
    digits: String,
    decimal: bool,
}

/// What kind of number a text names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Written with digits, also with a sign, an exponent, a percent sign, as a superscript or
    /// as a fraction such as `½`.
    Digits,
    /// Written as a word, such as `ten`, `twice`, `half` or `zehnfache`.
    Word,
    /// The number of a lesson the text points to, such as `Lesson 1`.
    Lesson,
}

/// A number found in a text.
#[derive(Debug, Clone)]
struct Found {
    /// Its value, written the same way in every language.
    written: Written,
    /// How the text writes it, such as `1,000`, `−2`, `1e-8`, `90%`, `²` or `twice`.
    shown: String,
    kind: Kind,
}

/// The numbers of `text`, in order. English writes `1,000.5`, German `1.000,5`; inside
/// `` `code` `` both write a formula the same way, with `.` before a decimal part.
fn numbers(text: &str, language: Language) -> Vec<Written> {
    found(text, language)
        .into_iter()
        .map(|found| found.written)
        .collect()
}

/// The value of a number word of `language`, such as `"2"` for `twice` or `"0.5"` for
/// `Hälfte`. Only whole words count, and only words that name a number to calculate with,
/// such as `both` and `beide` for two: not `one` or `ein`, which mostly mean "a", and no
fn number_word(word: &str, language: Language) -> Option<&'static str> {
    const EN: &[(&str, &str)] = &[
        ("zero", "0"),
        ("two", "2"),
        ("three", "3"),
        ("four", "4"),
        ("five", "5"),
        ("six", "6"),
        ("seven", "7"),
        ("eight", "8"),
        ("nine", "9"),
        ("ten", "10"),
        ("eleven", "11"),
        ("twelve", "12"),
        ("twenty", "20"),
        ("hundred", "100"),
        ("hundreds", "100"),
        ("thousand", "1000"),
        ("thousands", "1000"),
        ("million", "1000000"),
        ("millions", "1000000"),
        ("twice", "2"),
        ("both", "2"),
        ("double", "2"),
        ("doubles", "2"),
        ("doubled", "2"),
        ("doubling", "2"),
        ("triple", "3"),
        ("half", "0.5"),
        ("halve", "0.5"),
        ("halves", "0.5"),
        ("halved", "0.5"),
        ("tenth", "0.1"),
        ("tenths", "0.1"),
        ("quarter", "0.25"),
    ];
    const DE_ROOTS: &[(&str, &str)] = &[
        ("null", "0"),
        ("zwei", "2"),
        ("drei", "3"),
        ("vier", "4"),
        ("fünf", "5"),
        ("sechs", "6"),
        ("sieben", "7"),
        ("acht", "8"),
        ("neun", "9"),
        ("zehn", "10"),
        ("elf", "11"),
        ("zwölf", "12"),
        ("zwanzig", "20"),
        ("hundert", "100"),
        ("tausend", "1000"),
    ];
    const DE_SUFFIXES: &[&str] = &["", "mal", "fach", "fache", "fachen", "facher", "faches"];
    const DE: &[(&str, &str)] = &[
        ("hunderte", "100"),
        ("tausende", "1000"),
        ("million", "1000000"),
        ("millionen", "1000000"),
        ("beide", "2"),
        ("beiden", "2"),
        ("beider", "2"),
        ("beides", "2"),
        ("doppelt", "2"),
        ("doppelte", "2"),
        ("doppelten", "2"),
        ("doppelter", "2"),
        ("doppeltes", "2"),
        ("verdopple", "2"),
        ("verdoppeln", "2"),
        ("verdoppelst", "2"),
        ("verdoppelt", "2"),
        ("verdoppelte", "2"),
        ("verdoppelung", "2"),
        ("verdopplung", "2"),
        ("halb", "0.5"),
        ("halbe", "0.5"),
        ("halben", "0.5"),
        ("halber", "0.5"),
        ("halbes", "0.5"),
        ("hälfte", "0.5"),
        ("halbiere", "0.5"),
        ("halbieren", "0.5"),
        ("halbierst", "0.5"),
        ("halbiert", "0.5"),
        ("zehntel", "0.1"),
        ("viertel", "0.25"),
    ];
    let listed = |list: &[(&str, &'static str)]| {
        list.iter()
            .find(|(name, _)| *name == word)
            .map(|(_, value)| *value)
    };
    match language {
        Language::En => listed(EN),
        Language::De => listed(DE).or_else(|| {
            DE_ROOTS.iter().find_map(|(root, value)| {
                let rest = word.strip_prefix(root)?;
                DE_SUFFIXES.contains(&rest).then_some(*value)
            })
        }),
    }
}

/// The value of a superscript digit or sign, such as `2` for `²`.
fn superscript(character: char) -> Option<char> {
    const DIGITS: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];
    if character == '⁻' {
        return Some('-');
    }
    DIGITS
        .iter()
        .position(|digit| *digit == character)
        .and_then(|value| char::from_digit(u32::try_from(value).ok()?, 10))
}

/// The value of a fraction written as one character, such as `0.5` for `½`.
fn fraction(character: char) -> Option<&'static str> {
    match character {
        '½' => Some("0.5"),
        '¼' => Some("0.25"),
        '¾' => Some("0.75"),
        '⅓' => Some("0.333"),
        '⅔' => Some("0.667"),
        _ => None,
    }
}

/// The numbers of `text` with the way they are written. The numbers that only count the
/// items of a list, such as `1.` at the start of a line, are left out.
fn found(text: &str, language: Language) -> Vec<Found> {
    let characters: Vec<char> = text.chars().collect();
    let digit = |index: usize| characters.get(index).is_some_and(char::is_ascii_digit);
    let mut found = Vec::new();
    let mut code = false;
    let mut index = 0;
    while index < characters.len() {
        let character = characters[index];
        let (thousands, decimal) = match (code, language) {
            (true, _) | (false, Language::En) => (',', '.'),
            (false, Language::De) => ('.', ','),
        };
        if character == '`' {
            code = !code;
            index += 1;
            continue;
        }
        if character.is_alphabetic() {
            let start = index;
            while characters.get(index).is_some_and(|c| c.is_alphabetic()) {
                index += 1;
            }
            let word: String = characters[start..index].iter().collect::<String>();
            let word = word.to_lowercase();
            if let Some(value) = number_word(&word, language).filter(|_| !code) {
                found.push(Found {
                    written: Written {
                        digits: value.to_owned(),
                        decimal: value.contains('.'),
                    },
                    shown: word,
                    kind: Kind::Word,
                });
            }
            continue;
        }
        if superscript(character).is_some() {
            let start = index;
            let mut digits = String::new();
            while let Some(value) = characters.get(index).copied().and_then(superscript) {
                digits.push(value);
                index += 1;
            }
            found.push(Found {
                written: Written {
                    digits,
                    decimal: false,
                },
                shown: characters[start..index].iter().collect(),
                kind: Kind::Digits,
            });
            continue;
        }
        if let Some(value) = fraction(character) {
            found.push(Found {
                written: Written {
                    digits: value.to_owned(),
                    decimal: true,
                },
                shown: character.to_string(),
                kind: Kind::Digits,
            });
            index += 1;
            continue;
        }
        let before = index.checked_sub(1).map(|before| characters[before]);
        let sign = matches!(character, '-' | '−')
            && digit(index + 1)
            && !before.is_some_and(|before| before.is_alphanumeric() || ")]_".contains(before));
        if !digit(index) && !sign {
            index += 1;
            continue;
        }
        let start = index;
        let mut written = Written {
            digits: String::new(),
            decimal: false,
        };
        if sign {
            written.digits.push('-');
            index += 1;
        }
        loop {
            while digit(index) {
                written.digits.push(characters[index]);
                index += 1;
            }
            let separator = characters.get(index).copied();
            let group = (1..=3).all(|offset| digit(index + offset)) && !digit(index + 4);
            if separator == Some(thousands) && group && !written.decimal {
                index += 1;
            } else if separator == Some(decimal) && digit(index + 1) && !written.decimal {
                written.digits.push('.');
                written.decimal = true;
                index += 1;
            } else {
                break;
            }
        }
        let exponent_sign = characters
            .get(index + 1)
            .is_some_and(|c| matches!(c, '-' | '−' | '+'));
        if characters
            .get(index)
            .is_some_and(|c| matches!(c, 'e' | 'E'))
            && (digit(index + 1) || (exponent_sign && digit(index + 2)))
        {
            written.digits.push('e');
            index += 1;
            if exponent_sign {
                if characters[index] != '+' {
                    written.digits.push('-');
                }
                index += 1;
            }
            while digit(index) {
                written.digits.push(characters[index]);
                index += 1;
            }
            written.decimal = true;
        }
        if characters.get(index) == Some(&'%') {
            index += 1;
        } else if characters
            .get(index)
            .is_some_and(|c| matches!(c, ' ' | '\u{a0}' | '\u{202f}'))
            && characters.get(index + 1) == Some(&'%')
        {
            index += 2;
        }
        let shown: String = characters[start..index].iter().collect();
        let line_start = characters[..start]
            .iter()
            .rev()
            .take_while(|c| **c != '\n')
            .all(|c| *c == ' ' || *c == '\t');
        let list_item = line_start
            && !sign
            && !written.decimal
            && characters.get(index) == Some(&'.')
            && characters.get(index + 1).is_none_or(|c| c.is_whitespace());
        if list_item {
            continue;
        }
        let word_before: String = {
            let mut back = start;
            while back > 0 && matches!(characters[back - 1], ' ' | '\u{a0}') {
                back -= 1;
            }
            let end = back;
            while back > 0 && characters[back - 1].is_alphabetic() {
                back -= 1;
            }
            characters[back..end]
                .iter()
                .collect::<String>()
                .to_lowercase()
        };
        let kind = if ["lesson", "lessons", "lektion", "lektionen"].contains(&word_before.as_str())
        {
            Kind::Lesson
        } else {
            Kind::Digits
        };
        found.push(Found {
            written,
            shown: shown.replace(['\u{a0}', '\u{202f}'], " "),
            kind,
        });
    }
    found
}

/// A number in a text that is the result of a calculation.
struct Worked {
    /// Where it stands, as [`all_texts`] names the place.
    place: &'static str,
    /// The number as the English text writes it.
    shown: &'static str,
    /// The calculation.
    value: fn() -> f64,
}

/// A decimal number in a text that is given, not calculated.
struct Given {
    place: &'static str,
    shown: &'static str,
    /// Why it is not worked out.
    why: &'static str,
}

/// Whole numbers and number words in a text that are not the result of a calculation: a
/// count of things the same sentence names, an example input, a setting to try, a rule of a
/// block, or the number of an item of a list.
struct Plain {
    place: &'static str,
    /// The numbers as the English text writes them, each as often as it stands there.
    shown: &'static [&'static str],
    /// Why they are not worked out.
    why: &'static str,
}

/// A lesson a text points to by its number, such as `Lesson 3`.
struct LessonReference {
    place: &'static str,
    number: usize,
    /// The id of the lesson with that number.
    lesson: &'static str,
}

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len() as f64
}

/// The differences of the example on paper of the lesson on an own loss:
/// `pred = [1, 2, 3]`, `target = [1, 1, 5]`.
fn paper_differences() -> Vec<f64> {
    [1.0, 2.0, 3.0]
        .iter()
        .zip([1.0, 1.0, 5.0])
        .map(|(pred, target)| pred - target)
        .collect()
}

fn paper_squares() -> Vec<f64> {
    paper_differences().iter().map(|d| d * d).collect()
}

/// The example on paper of the loss for text: the probabilities a model gives three tokens at
/// two positions, and the number of the right token at each position.
const PAPER_PROBABILITIES: [[f64; 3]; 2] = [[0.5, 0.25, 0.25], [0.25, 0.25, 0.5]];
const PAPER_RIGHT: [usize; 2] = [0, 1];

/// The probabilities of the right tokens of that example.
fn paper_right_probabilities() -> Vec<f64> {
    PAPER_PROBABILITIES
        .iter()
        .zip(PAPER_RIGHT)
        .map(|(position, right)| position[right])
        .collect()
}

/// The negative logarithms of these probabilities.
fn paper_text_losses() -> Vec<f64> {
    paper_right_probabilities()
        .iter()
        .map(|p| -p.ln())
        .collect()
}

/// The mean loss of the model in the lesson on the loss curve that gives the right answer the
/// probability 1 on one example and 0.25 on another.
fn sure_and_unsure() -> f64 {
    (-(1.0_f64.ln()) - 0.25_f64.ln()) / 2.0
}

/// How many blocks of the kind `std.linear` the template with the small network has.
fn linear_blocks_of_the_small_network() -> f64 {
    let graph = small_network();
    let nodes = graph["nodes"].as_array().expect("a list of nodes");
    nodes
        .iter()
        .filter(|node| node["block"] == "std.linear")
        .count() as f64
}

/// The graph of the template with the small network, which the lesson on inserting a node
/// starts from.
fn small_network() -> serde_json::Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../easylabs-std/templates/tiny-mlp/graph.json"
    );
    let text = std::fs::read_to_string(path).expect("the graph of the small network");
    serde_json::from_str(&text).expect("a graph in JSON")
}

/// How many items the list of a step of a built-in lesson has, one per line that starts
/// with `- `.
fn items_of(lesson: &str, step: &str) -> f64 {
    let catalog = common::catalog_with_upcoming();
    common::step_text(&catalog, lesson, step, Language::En)
        .lines()
        .filter(|line| line.starts_with("- "))
        .count() as f64
}

/// The shape the check question of the lesson on inserting a node sends into a new
/// `std.linear` block, and the `width` of that block.
const QUESTION_SHAPE: [f64; 3] = [8.0, 16.0, 32.0];
const QUESTION_WIDTH: f64 = 20.0;

/// The shape `std.linear` gives: the same axes, the last one set to its `width`.
fn linear_output() -> [f64; 3] {
    [QUESTION_SHAPE[0], QUESTION_SHAPE[1], QUESTION_WIDTH]
}

/// `[2, 2]` after layer normalization without scale and offset.
fn normalized_pair() -> f64 {
    let values = [2.0_f64, 2.0];
    let centre = mean(&values);
    let spread = mean(&values.map(|value| (value - centre).powi(2)));
    (values[0] - centre) / (spread + 1e-5).sqrt()
}

/// The example of the glossary entry on the gradient: the loss `w²` at `w = 1`, a small and a
/// large learning rate.
const W: f64 = 1.0;
const SMALL_RATE: f64 = 0.1;
const LARGE_RATE: f64 = 1.0;

/// The gradient of `w²`.
fn gradient_at(w: f64) -> f64 {
    2.0 * w
}

/// The value of a learning-rate schedule written as `lr * (1 - factor * step / total_steps)`,
/// relative to `lr`, at the end of the run.
fn straight_fall_at_the_end(factor: f64) -> f64 {
    let (step, total_steps) = (100.0, 100.0);
    1.0 - factor * step / total_steps
}

fn sigmoid(x: f64) -> f64 {
    1.0 / (1.0 + (-x).exp())
}

/// The shares softmax makes of some scores.
fn softmax(scores: &[f64]) -> Vec<f64> {
    let total: f64 = scores.iter().map(|score| score.exp()).sum();
    scores.iter().map(|score| score.exp() / total).collect()
}

const WORKED: &[Worked] = &[
    Worked {
        place: "lesson own-loss, step what-happened",
        shown: "5",
        value: || mean(&[1.0, 9.0]),
    },
    Worked {
        place: "lesson own-loss, step what-happened",
        shown: "1",
        value: || mean(&[1.0]),
    },
    Worked {
        place: "lesson own-loss, step what-happened",
        shown: "doubles",
        value: || {
            let batch = [1.0, 9.0];
            let twice: Vec<f64> = batch.iter().chain(batch.iter()).copied().collect();
            twice.iter().sum::<f64>() / batch.iter().sum::<f64>()
        },
    },
    Worked {
        place: "lesson own-loss, step what-happened",
        shown: "100",
        value: || 10.0_f64 * 10.0,
    },
    Worked {
        place: "lesson own-loss, step what-happened",
        shown: "4",
        value: || 2.0_f64 * 2.0,
    },
    Worked {
        place: "glossary gradient, detail",
        shown: "2",
        value: || gradient_at(W),
    },
    Worked {
        place: "glossary gradient, detail",
        shown: "2",
        value: || gradient_at(W),
    },
    Worked {
        place: "glossary gradient, detail",
        shown: "0.8",
        value: || W - SMALL_RATE * gradient_at(W),
    },
    Worked {
        place: "glossary gradient, detail",
        shown: "1",
        value: || W.powi(2),
    },
    Worked {
        place: "glossary gradient, detail",
        shown: "0.64",
        value: || (W - SMALL_RATE * gradient_at(W)).powi(2),
    },
    Worked {
        place: "glossary gradient, detail",
        shown: "−1",
        value: || W - LARGE_RATE * gradient_at(W),
    },
    Worked {
        place: "glossary gradient, detail",
        shown: "1",
        value: || (W - LARGE_RATE * gradient_at(W)).powi(2),
    },
    Worked {
        place: "lesson loss-curve, step what-happened",
        shown: "2",
        value: || sure_and_unsure().exp(),
    },
    Worked {
        place: "lesson loss-curve, step what-happened",
        shown: "0.69",
        value: sure_and_unsure,
    },
    Worked {
        place: "lesson loss-curve, step what-happened",
        shown: "0.5",
        value: || 1.0 / 2.0,
    },
    Worked {
        place: "lesson loss-curve, step what-happened",
        shown: "0.9",
        value: || 90.0 / 100.0,
    },
    Worked {
        place: "lesson loss-curve, step what-happened",
        shown: "0.33",
        value: || -(0.9 * 0.9_f64.ln() + 0.1 * 0.1_f64.ln()),
    },
    Worked {
        place: "lesson loss-curve, step guessing",
        shown: "3.47",
        value: || 32_f64.ln(),
    },
    Worked {
        place: "lesson own-loss, step by-hand",
        shown: "0",
        value: || paper_differences()[0],
    },
    Worked {
        place: "lesson own-loss, step by-hand",
        shown: "1",
        value: || paper_differences()[1],
    },
    Worked {
        place: "lesson own-loss, step by-hand",
        shown: "−2",
        value: || paper_differences()[2],
    },
    Worked {
        place: "lesson own-loss, step by-hand",
        shown: "0",
        value: || paper_squares()[0],
    },
    Worked {
        place: "lesson own-loss, step by-hand",
        shown: "1",
        value: || paper_squares()[1],
    },
    Worked {
        place: "lesson own-loss, step by-hand",
        shown: "4",
        value: || paper_squares()[2],
    },
    Worked {
        place: "lesson own-loss, step by-hand",
        shown: "5",
        value: || paper_squares().iter().sum(),
    },
    Worked {
        place: "lesson own-loss, step by-hand",
        shown: "3",
        value: || paper_squares().len() as f64,
    },
    Worked {
        place: "lesson own-loss, step by-hand",
        shown: "1.67",
        value: || mean(&paper_squares()),
    },
    Worked {
        place: "lesson own-loss, step try-it-yourself",
        shown: "1.0",
        value: || {
            mean(
                &paper_differences()
                    .iter()
                    .map(|d| d.abs())
                    .collect::<Vec<_>>(),
            )
        },
    },
    Worked {
        place: "lesson own-loss, step try-it-yourself",
        shown: "1.29",
        value: || mean(&paper_squares()).sqrt(),
    },
    Worked {
        place: "lesson own-loss, step try-it-yourself",
        shown: "0",
        value: || mean(&[0.0_f64.powi(2), 0.0_f64.powi(2), 0.0_f64.powi(2)]),
    },
    Worked {
        place: "lesson own-loss, step text-on-paper",
        shown: "0.5",
        value: || paper_right_probabilities()[0],
    },
    Worked {
        place: "lesson own-loss, step text-on-paper",
        shown: "0.25",
        value: || paper_right_probabilities()[1],
    },
    Worked {
        place: "lesson own-loss, step text-on-paper",
        shown: "0.69",
        value: || paper_text_losses()[0],
    },
    Worked {
        place: "lesson own-loss, step text-on-paper",
        shown: "1.39",
        value: || paper_text_losses()[1],
    },
    Worked {
        place: "lesson own-loss, step text-on-paper",
        shown: "1.04",
        value: || mean(&paper_text_losses()),
    },
    Worked {
        // The loss of a model that is certain and right.
        place: "lesson own-loss, step text-on-paper",
        shown: "0",
        value: || -(1.0_f64.ln()),
    },
    Worked {
        place: "lesson own-loss, step mistakes",
        shown: "three",
        value: || items_of("own-loss", "mistakes"),
    },
    Worked {
        place: "lesson insert-a-node, needs",
        shown: "two",
        value: linear_blocks_of_the_small_network,
    },
    Worked {
        place: "lesson insert-a-node, step insert",
        shown: "three",
        value: || linear_blocks_of_the_small_network() + 1.0,
    },
    Worked {
        place: "lesson insert-a-node, step check, answer 0",
        shown: "8",
        value: || linear_output()[0],
    },
    Worked {
        place: "lesson insert-a-node, step check, answer 0",
        shown: "16",
        value: || linear_output()[1],
    },
    Worked {
        place: "lesson insert-a-node, step check, answer 0",
        shown: "20",
        value: || linear_output()[2],
    },
    Worked {
        place: "lesson your-own-block, step own-formula",
        shown: "zero",
        value: || straight_fall_at_the_end(1.0),
    },
    Worked {
        place: "lesson your-own-block, step change",
        shown: "half",
        value: || straight_fall_at_the_end(0.5),
    },
    Worked {
        place: "glossary attention-head, detail",
        shown: "8",
        value: || 32.0 / 4.0,
    },
    Worked {
        place: "glossary epoch, detail",
        shown: "100",
        value: || 1_000.0 / 10.0,
    },
    Worked {
        place: "lesson own-loss, step formula-language",
        shown: "0.000001",
        value: smallest_divisor_of_learning,
    },
    Worked {
        place: "glossary formula, detail",
        shown: "0.000001",
        value: smallest_divisor_of_learning,
    },
    Worked {
        place: "lesson loss-curve, step what-happened",
        shown: "0.1",
        value: || 1.0 - 0.9,
    },
    Worked {
        // The cosine schedule turns its progress into the angles from 0 to π, half of a
        // full turn.
        place: "glossary learning-rate-schedule, detail",
        shown: "half",
        value: || std::f64::consts::PI / (2.0 * std::f64::consts::PI),
    },
    Worked {
        place: "glossary layernorm, detail",
        shown: "0",
        value: normalized_pair,
    },
    Worked {
        place: "glossary layernorm, detail",
        shown: "0",
        value: normalized_pair,
    },
    Worked {
        // ReLU of a negative number.
        place: "glossary activation-function, detail",
        shown: "0",
        value: || f64::max(0.0, -3.0),
    },
    Worked {
        place: "glossary activation-function, detail",
        shown: "0",
        value: || sigmoid(-40.0),
    },
    Worked {
        place: "glossary activation-function, detail",
        shown: "1",
        value: || sigmoid(40.0),
    },
    Worked {
        place: "glossary activation-function, detail",
        shown: "−1",
        value: || (-40.0_f64).tanh(),
    },
    Worked {
        place: "glossary activation-function, detail",
        shown: "1",
        value: || 40.0_f64.tanh(),
    },
    Worked {
        place: "glossary mixture-of-experts, detail",
        shown: "8",
        value: || 4.0 * 2.0,
    },
    Worked {
        // The kept shares of two experts out of three, made to add up again.
        place: "glossary router, detail",
        shown: "1",
        value: || {
            let shares = softmax(&[2.0, 1.0, 0.5]);
            let kept = shares[0] + shares[1];
            shares[0] / kept + shares[1] / kept
        },
    },
    Worked {
        // With one expert kept, its share divided by itself.
        place: "glossary router, detail",
        shown: "1",
        value: || {
            let shares = softmax(&[2.0, 1.0, 0.5]);
            let kept = shares[0];
            shares[0] / kept
        },
    },
    Worked {
        place: "glossary softmax, detail",
        shown: "1",
        value: || softmax(&[3.0, -1.0, 0.5, 7.0]).iter().sum(),
    },
    Worked {
        // The loss of a model that gave the correct answer the probability 0.999.
        place: "glossary cross-entropy, detail",
        shown: "0",
        value: || -(0.999_f64.ln()),
    },
    Worked {
        place: "glossary rank, detail",
        shown: "2,048",
        value: || EXAMPLE_INPUTS * EXAMPLE_OUTPUTS,
    },
    Worked {
        // One table has the inputs times the rank, the other the rank times the outputs.
        place: "glossary rank, detail",
        shown: "768",
        value: || adapter_numbers(8.0),
    },
    Worked {
        place: "glossary rank, detail",
        shown: "twice",
        value: || adapter_numbers(16.0) / adapter_numbers(8.0),
    },
    Worked {
        place: "glossary rank, detail",
        shown: "32",
        value: || EXAMPLE_INPUTS.min(EXAMPLE_OUTPUTS),
    },
    Worked {
        place: "lesson adapt-a-model, step try-it-yourself",
        shown: "twice",
        value: || adapter_numbers(16.0) / adapter_numbers(8.0),
    },
];

/// The matrix of the example of the glossary entry on the rank of an adapter.
const EXAMPLE_INPUTS: f64 = 32.0;
const EXAMPLE_OUTPUTS: f64 = 64.0;

/// How many numbers an adapter of `rank` trains for that matrix.
fn adapter_numbers(rank: f64) -> f64 {
    EXAMPLE_INPUTS * rank + rank * EXAMPLE_OUTPUTS
}

/// The smallest distance from zero a divisor may have in the profile of a new project: the
/// reciprocal of its largest constant.
fn smallest_divisor_of_learning() -> f64 {
    let hardware = easylabs_ir::Hardware { memory_mib: 8_192 };
    1.0 / f64::from(
        easylabs_ir::SafetyProfile::Learning
            .limits(&hardware)
            .formula
            .max_constant,
    )
}

const GIVEN: &[Given] = &[
    Given {
        place: "lesson your-own-block, step change",
        shown: "0.5",
        why: "the number the example changes in the formula",
    },
    Given {
        place: "glossary gradient, detail",
        shown: "0.1",
        why: "the learning rate chosen for the example",
    },
    Given {
        place: "glossary gradient, detail",
        shown: "0.1",
        why: "the same learning rate, in the calculation of the step",
    },
    Given {
        place: "lesson loss-curve, step what-happened",
        shown: "0.25",
        why: "a probability chosen for the example",
    },
    Given {
        place: "lesson own-loss, step formula-language",
        shown: "0.0000001",
        why: "an example of a divisor that is too close to zero",
    },
    Given {
        place: "glossary formula, detail",
        shown: "0.0000001",
        why: "an example of a divisor that is too close to zero",
    },
    Given {
        place: "lesson own-loss, step formula-language",
        shown: "0.5",
        why: "shows how a number with a decimal part is written in a formula",
    },
    Given {
        place: "lesson own-loss, step text-on-paper",
        shown: "0.5",
        why: "the probability of the first token at the first position of the example",
    },
    Given {
        place: "lesson own-loss, step text-on-paper",
        shown: "0.25",
        why: "the probability of the second token at the first position of the example",
    },
    Given {
        place: "lesson own-loss, step text-on-paper",
        shown: "0.25",
        why: "the probability of the third token at the first position of the example",
    },
    Given {
        place: "lesson own-loss, step text-on-paper",
        shown: "0.25",
        why: "the probability of the first token at the second position of the example",
    },
    Given {
        place: "lesson own-loss, step text-on-paper",
        shown: "0.25",
        why: "the probability of the second token at the second position of the example",
    },
    Given {
        place: "lesson own-loss, step text-on-paper",
        shown: "0.5",
        why: "the probability of the third token at the second position of the example",
    },
    Given {
        place: "lesson own-loss, step try-it-yourself",
        shown: "-0.9",
        why: "the share of the right token in the loss the learner is asked to try, with its sign",
    },
    Given {
        place: "lesson own-loss, step try-it-yourself",
        shown: "0.1",
        why: "the share of all tokens in the same loss",
    },
    Given {
        place: "glossary adamw, detail",
        shown: "0.9",
        why: "a setting of AdamW that is often used, not a result",
    },
    Given {
        place: "glossary adamw, detail",
        shown: "0.999",
        why: "a setting of AdamW that is often used, not a result",
    },
    Given {
        place: "glossary adamw, detail",
        shown: "1e-8",
        why: "a setting of AdamW that is often used, not a result",
    },
    Given {
        place: "glossary adamw, detail",
        shown: "0.01",
        why: "a setting of AdamW that is often used, not a result",
    },
    Given {
        place: "lesson loss-curve, step try-it-yourself",
        shown: "quarter",
        why: "the part of the curve the learner is asked to look at",
    },
    Given {
        place: "lesson compare-runs, step ten-times",
        shown: "tenth",
        why: "a smaller change of the learning rate to try instead",
    },
    Given {
        place: "lesson compare-runs, step try-it-yourself",
        shown: "tenth",
        why: "the learning rate the learner is asked to try",
    },
    Given {
        place: "lesson compare-runs, step try-it-yourself",
        shown: "tenth",
        why: "the same rate, named again for the case that it was used before",
    },
];

/// Why the words for two runs, the baseline and the new one, are not worked out.
const TWO_RUNS: &str = "the two runs the lesson compares, or the two things the sentence names";

const PLAIN: &[Plain] = &[
    Plain {
        place: "lesson first-model, step areas",
        shown: &["six"],
        why: "the areas of the app, which the same sentence names one by one",
    },
    Plain {
        place: "lesson first-model, step what-happened",
        shown: &["zero", "3"],
        why: "the case of a gradient of zero the sentence explains, and the item of the list \
              above in which the loss is measured",
    },
    Plain {
        place: "lesson first-model, step try-it-yourself",
        shown: &["four", "four", "twice", "both"],
        why: "the facts named right after it, which the hint counts once more, and the same \
              question asked two times",
    },
    Plain {
        place: "lesson loss-curve, step whole-curve",
        shown: &["three"],
        why: "the places of the curve the same sentence names",
    },
    Plain {
        place: "lesson loss-curve, step guessing",
        shown: &["32"],
        why: "a number of possible answers chosen for the example",
    },
    Plain {
        place: "lesson loss-curve, step validation-line",
        shown: &["both"],
        why: "the loss on the training data and the loss on the validation data",
    },
    Plain {
        place: "lesson loss-curve, step what-happened",
        shown: &["two", "2", "1", "two", "90", "100", "2", "ten"],
        why: "the number of possible answers and the probabilities chosen for the examples, \
              the share of the most common answer, the same yardstick ln 2 again, and the usual \
              factor by which to lower a learning rate",
    },
    Plain {
        place: "lesson loss-curve, step try-it-yourself",
        shown: &["twice", "256", "50,000", "hundred"],
        why: "a longer run to think about, numbers of possible answers for the learner to \
              calculate with, and how far ahead to draw",
    },
    Plain {
        place: "lesson compare-runs, title",
        shown: &["two"],
        why: TWO_RUNS,
    },
    Plain {
        place: "lesson compare-runs, goal",
        shown: &["two"],
        why: TWO_RUNS,
    },
    Plain {
        place: "lesson compare-runs, outcome 1",
        shown: &["two"],
        why: TWO_RUNS,
    },
    Plain {
        place: "lesson compare-runs, step ten-times",
        shown: &["ten", "three"],
        why: "the change of the learning rate the task asks for, and a smaller one to try instead",
    },
    Plain {
        place: "lesson compare-runs, step compare",
        shown: &["two"],
        why: TWO_RUNS,
    },
    Plain {
        place: "lesson compare-runs, step curves",
        shown: &["two"],
        why: TWO_RUNS,
    },
    Plain {
        place: "lesson compare-runs, step noise",
        shown: &["two"],
        why: TWO_RUNS,
    },
    Plain {
        place: "lesson compare-runs, step several-seeds",
        shown: &["3", "3"],
        why: "the seeds the task asks for, as the switch and the button in the window name them",
    },
    Plain {
        place: "lesson compare-runs, step evaluate",
        shown: &["three"],
        why: "the dots on the button, by which it is found",
    },
    Plain {
        place: "lesson compare-runs, step mean-and-range",
        shown: &["95%", "three", "three", "three"],
        why: "the confidence of the range, the statements of the list, the runs of the task and the fewest runs that give a range; the confidence and the fewest runs are held against the program in `adapt_claims.rs`",
    },
    Plain {
        place: "lesson compare-runs, step what-happened",
        shown: &["two", "two", "two", "3"],
        why: "the two runs the lesson compares, and the seeds in the name of the switch that \
              repeats a recipe",
    },
    Plain {
        place: "lesson compare-runs, step check, answer 0",
        shown: &["both"],
        why: TWO_RUNS,
    },
    Plain {
        place: "lesson compare-runs, step check, answer 2",
        shown: &["two"],
        why: "a wrong answer that speaks of two changes at once",
    },
    Plain {
        place: "lesson compare-runs, step try-it-yourself",
        shown: &[
            "ten", "three", "three", "twice", "double", "two", "both", "doubling",
        ],
        why: "the rates of the task, the three rates compared (the baseline, the task and the \
              new run), the question of the lesson on the loss curve, the longer run to try, and \
              the two runs it is compared with",
    },
    Plain {
        place: "lesson insert-a-node, outcome 1",
        shown: &["two"],
        why: "the blocks before and behind the new one",
    },
    Plain {
        place: "lesson insert-a-node, step shapes",
        shown: &[
            "16", "32", "16", "32", "8", "8", "16", "32", "32", "16", "32",
        ],
        why: "an example of a shape, what its lengths mean, and how a message writes it with its \
              data type",
    },
    Plain {
        place: "lesson insert-a-node, step where",
        shown: &["1", "1"],
        why: "the length that `std.add` stretches to fit; the small network is checked against \
              it in this file",
    },
    Plain {
        place: "lesson insert-a-node, step compare-baseline",
        shown: &["two"],
        why: TWO_RUNS,
    },
    Plain {
        place: "lesson insert-a-node, step break-it",
        shown: &["two", "1", "1"],
        why: "the inputs of `std.add` and the length it stretches to fit",
    },
    Plain {
        place: "lesson insert-a-node, step activation",
        shown: &["two", "two", "both", "both"],
        why: "the two linear blocks, the two blocks that read the first of them, that both are to \
              read the new one, and the two places the sentence names",
    },
    Plain {
        place: "lesson insert-a-node, step what-happened",
        shown: &[
            "two", "two", "1", "8", "16", "32", "32", "8", "16", "32", "8", "16", "1", "two",
            "both", "1", "8", "16", "32", "8", "16", "20", "two", "two", "two",
        ],
        why: "the rules of the blocks (the axes `std.attention` needs, the inputs of `std.add` \
              and the length it stretches), example shapes that fit or do not fit, and the two \
              linear blocks of the example",
    },
    Plain {
        place: "lesson insert-a-node, step check",
        shown: &["8", "16", "32", "20"],
        why: "the shape and the width the question gives",
    },
    Plain {
        place: "lesson insert-a-node, step check, reason 0",
        shown: &["32"],
        why: "the last length of the shape the question gives",
    },
    Plain {
        place: "lesson insert-a-node, step check, answer 1",
        shown: &["8", "20", "32"],
        why: "a wrong answer: the lengths of the question in another order",
    },
    Plain {
        place: "lesson insert-a-node, step check, answer 2",
        shown: &["20", "16", "32"],
        why: "a wrong answer: the lengths of the question in another order",
    },
    Plain {
        place: "lesson insert-a-node, step try-it-yourself",
        shown: &["1", "two", "two", "both", "both", "3", "4"],
        why: "the length `std.add` stretches, the two shapes of an error, the two blocks to put \
              side by side, and the items 3 and 4 of the list above",
    },
    Plain {
        place: "lesson own-loss, step formula-language",
        shown: &["2", "two", "zero", "zero", "zero", "zero", "zero"],
        why: "how a whole number is written, the two values `min` and `max` take, and zero as \
              the number a divisor has to stay away from",
    },
    Plain {
        place: "lesson own-loss, step by-hand",
        shown: &["1", "2", "3", "1", "1", "5"],
        why: "the prediction and the target chosen for the example",
    },
    Plain {
        place: "lesson own-loss, step acceptance",
        shown: &["two"],
        why: "the two runs of the block the check compares",
    },
    Plain {
        place: "lesson own-loss, step mistakes",
        shown: &["zero"],
        why: "the border of the numbers the logarithm is defined for",
    },
    Plain {
        place: "lesson own-loss, step what-happened",
        shown: &["zero", "twice", "both", "1", "1", "9", "10", "2"],
        why: "the special case of a square root at zero, a batch that holds its examples two \
              times, the two reductions, and the errors chosen for the examples",
    },
    Plain {
        place: "lesson own-loss, step text-on-paper",
        shown: &["0", "two", "three", "0", "1", "1"],
        why: "the number of the first token, the two functions the list names, the tokens of the \
              example, the numbers of its right tokens, and the probability of a model that is \
              certain and right",
    },
    Plain {
        place: "lesson own-loss, step try-it-yourself",
        shown: &["two", "0"],
        why: "the two losses the question compares, and the value the milder loss stays away \
              from, held against it in `formulas.rs`",
    },
    Plain {
        place: "lesson your-own-block, step own-formula",
        shown: &["1", "0"],
        why: "a number of the formula, and the number of the first step",
    },
    Plain {
        place: "lesson your-own-block, step change",
        shown: &["1"],
        why: "a number of the formula",
    },
    Plain {
        place: "lesson your-own-block, step difference",
        shown: &["two"],
        why: "the original and the variant",
    },
    Plain {
        place: "lesson your-own-block, step compare",
        shown: &["both", "two"],
        why: TWO_RUNS,
    },
    Plain {
        place: "lesson your-own-block, step what-happened",
        shown: &["both", "both", "both"],
        why: "the blocks that come with the program and the blocks of your own",
    },
    Plain {
        place: "lesson your-own-block, step try-it-yourself",
        shown: &["two", "two", "two"],
        why: TWO_RUNS,
    },
    Plain {
        place: "lesson adapt-a-model, step idea",
        shown: &["two", "both"],
        why: "the ways of training the list names",
    },
    Plain {
        place: "lesson adapt-a-model, step first-loss",
        shown: &["both"],
        why: "the first loss of the run of lesson 1 and of the new run",
    },
    Plain {
        place: "lesson adapt-a-model, step same-beginning",
        shown: &["both"],
        why: "the run that trains the whole model and the run with an adapter",
    },
    Plain {
        place: "lesson adapt-a-model, step what-happened",
        shown: &["two", "two", "zero"],
        why: "the tables of an adapter, the matrix and its addition, and the product with a table of zeros, which `adapt_claims.rs` calculates",
    },
    Plain {
        place: "lesson adapt-a-model, step check, reason 0",
        shown: &["zero"],
        why: "the product with a table of zeros, which `adapt_claims.rs` calculates",
    },
    Plain {
        place: "lesson adapt-a-model, step check, reason 1",
        shown: &["zero"],
        why: "the product with a table of zeros, which `adapt_claims.rs` calculates",
    },
    Plain {
        place: "lesson adapt-a-model, step try-it-yourself",
        shown: &["twice"],
        why: "the higher rank to try, whose effect is worked out",
    },
    Plain {
        place: "glossary tensor, detail",
        shown: &["two", "three"],
        why: "the axes of a table and of a stack of tables",
    },
    Plain {
        place: "glossary shape, detail",
        shown: &["8", "3", "8", "3", "8", "16", "32", "8", "16", "32"],
        why: "examples of shapes and what their lengths mean",
    },
    Plain {
        place: "glossary data-type, detail",
        shown: &["32", "32", "64"],
        why: "parts of the names of number types",
    },
    Plain {
        place: "glossary parameter, summary",
        shown: &["both"],
        why: "the two meanings the same sentence names",
    },
    Plain {
        place: "glossary parameter, detail",
        shown: &["100,000"],
        why: "an example of a size of a model",
    },
    Plain {
        place: "glossary step, detail",
        shown: &["four"],
        why: "the parts of a step the next sentence names",
    },
    Plain {
        place: "glossary epoch, detail",
        shown: &["1,000", "10"],
        why: "the size of the dataset and of a batch chosen for the example",
    },
    Plain {
        place: "glossary gradient, detail",
        shown: &["²", "1", "1", "1"],
        why: "the loss, the value of w and the learning rates chosen for the example, and the \
              value of w again in the calculation of the step",
    },
    Plain {
        place: "glossary learning-rate, detail",
        shown: &["ten"],
        why: "the usual factor between rates to try",
    },
    Plain {
        place: "glossary sgd, detail",
        shown: &["zero"],
        why: "where weight decay pulls a weight",
    },
    Plain {
        place: "glossary adamw, summary",
        shown: &["zero"],
        why: "where weight decay pulls a weight",
    },
    Plain {
        place: "glossary adamw, detail",
        shown: &["two"],
        why: "the two running averages the same text names",
    },
    Plain {
        place: "glossary not-finite-value, detail",
        shown: &["zero", "zero", "zero"],
        why: "the cases in which a calculation is not finite",
    },
    Plain {
        place: "glossary linear-layer, detail",
        shown: &["two"],
        why: "the layers of the statement that two in a row are no more than one",
    },
    Plain {
        place: "glossary embedding, detail",
        shown: &["8", "16", "8", "16"],
        why: "an example of a shape",
    },
    Plain {
        place: "glossary position, detail",
        shown: &["two"],
        why: "the tokens of the example that are swapped",
    },
    Plain {
        place: "glossary rotary-position-embedding, detail",
        shown: &["two", "twice"],
        why: "the positions of a query and a key, and two ways of giving positions at once",
    },
    Plain {
        place: "glossary attention-head, detail",
        shown: &["32", "4"],
        why: "the width and the number of heads chosen for the example",
    },
    Plain {
        place: "glossary normalization, detail",
        shown: &["two"],
        why: "the kinds the same sentence names",
    },
    Plain {
        place: "glossary layernorm, detail",
        shown: &["zero", "2", "2", "9", "9", "both"],
        why: "the division the constant protects, and the inputs chosen for the example",
    },
    Plain {
        place: "glossary activation-function, detail",
        shown: &["0"],
        why: "a number of the formula of ReLU",
    },
    Plain {
        place: "glossary gelu, detail",
        shown: &["zero"],
        why: "where large negative inputs go",
    },
    Plain {
        place: "glossary feed-forward-network, detail",
        shown: &["four"],
        why: "a widening that is often used",
    },
    Plain {
        place: "glossary swiglu, detail",
        shown: &["twice"],
        why: "the two widenings the next sentence describes",
    },
    Plain {
        place: "glossary mixture-of-experts, detail",
        shown: &["two", "four", "2"],
        why: "a number of kept experts that is often used, and the experts and the ratio chosen \
              for the example",
    },
    Plain {
        place: "glossary router, detail",
        shown: &["0", "1", "two"],
        why: "the weight of an expert that is not kept, the setting of the example, and the \
              advice to keep more than one expert",
    },
    Plain {
        place: "glossary residual-connection, detail",
        shown: &["two"],
        why: "the inputs of an add",
    },
    Plain {
        place: "glossary weight-tying, summary",
        shown: &["both"],
        why: "the embedding and the output head",
    },
    Plain {
        place: "glossary weight-tying, detail",
        shown: &["both"],
        why: "the embedding and the output head",
    },
    Plain {
        place: "glossary vocabulary, detail",
        shown: &["0"],
        why: "the first token id",
    },
    Plain {
        place: "glossary validation, detail",
        shown: &["two"],
        why: "the training loss and the validation loss",
    },
    Plain {
        place: "glossary seed, detail",
        shown: &["two"],
        why: "the runs that are compared",
    },
    Plain {
        place: "glossary checkpoint, detail",
        shown: &["two"],
        why: "the continued run and the run without a break",
    },
    Plain {
        place: "glossary inference, detail",
        shown: &["two"],
        why: "the points of the training whose answers a person may look at side by side",
    },
    Plain {
        place: "glossary temperature, detail",
        shown: &["1", "1", "0"],
        why: "the temperature that leaves the logits as they are, and the limit of a temperature \
              that gets ever smaller",
    },
    Plain {
        place: "glossary lora, detail",
        shown: &["two"],
        why: "the small matrices of the method",
    },
    Plain {
        place: "glossary seed-group, detail",
        shown: &["both", "three"],
        why: "the recipe and the luck, and the fewest runs that give a range, held against the program in `adapt_claims.rs`",
    },
    Plain {
        place: "glossary adapter, detail",
        shown: &["two"],
        why: "the tables of an adapter",
    },
    Plain {
        place: "glossary rank, summary",
        shown: &["two"],
        why: "the tables of an adapter",
    },
    Plain {
        place: "glossary rank, detail",
        shown: &["32", "64", "32", "64", "8", "32", "8", "8", "64", "twice"],
        why: "the sides of the matrix and the rank chosen for the example, and the same numbers again in its calculations; the higher rank, whose effect is worked out",
    },
    Plain {
        place: "glossary beta, detail",
        shown: &["0"],
        why: "the border of the values β may take, held against its check in `adapt_claims.rs`",
    },
    Plain {
        place: "glossary reference, detail",
        shown: &["two"],
        why: "the number for the preferred and the number for the rejected answer",
    },
    Plain {
        place: "glossary safety-profile, detail",
        shown: &["three"],
        why: "the profiles the same text names one by one",
    },
    Plain {
        place: "glossary formula, detail",
        shown: &["two", "zero", "zero", "zero"],
        why: "the two values `min` and `max` take, and zero as the number a divisor has to stay \
              away from",
    },
    Plain {
        place: "glossary acceptance-check, detail",
        shown: &["four", "two"],
        why: "the tests the same sentence names, and the two runs the check compares",
    },
];

const LESSON_REFERENCES: &[LessonReference] = &[
    LessonReference {
        place: "lesson first-model, step try-it-yourself",
        number: 3,
        lesson: "compare-runs",
    },
    LessonReference {
        place: "lesson loss-curve, needs",
        number: 1,
        lesson: "first-model",
    },
    LessonReference {
        place: "lesson loss-curve, step whole-curve",
        number: 1,
        lesson: "first-model",
    },
    LessonReference {
        place: "lesson loss-curve, step try-it-yourself",
        number: 3,
        lesson: "compare-runs",
    },
    LessonReference {
        place: "lesson compare-runs, needs",
        number: 1,
        lesson: "first-model",
    },
    LessonReference {
        place: "lesson compare-runs, needs",
        number: 4,
        lesson: "insert-a-node",
    },
    LessonReference {
        place: "lesson compare-runs, step try-it-yourself",
        number: 2,
        lesson: "loss-curve",
    },
    LessonReference {
        place: "lesson insert-a-node, step try-it-yourself",
        number: 3,
        lesson: "compare-runs",
    },
    LessonReference {
        place: "lesson your-own-block, needs",
        number: 1,
        lesson: "first-model",
    },
    LessonReference {
        place: "lesson your-own-block, needs",
        number: 5,
        lesson: "own-loss",
    },
    LessonReference {
        place: "lesson your-own-block, step try-it-yourself",
        number: 5,
        lesson: "own-loss",
    },
    LessonReference {
        place: "lesson adapt-a-model, needs",
        number: 1,
        lesson: "first-model",
    },
    LessonReference {
        place: "lesson adapt-a-model, step idea",
        number: 1,
        lesson: "first-model",
    },
    LessonReference {
        place: "lesson adapt-a-model, step whole-model",
        number: 1,
        lesson: "first-model",
    },
    LessonReference {
        place: "lesson adapt-a-model, step first-loss",
        number: 1,
        lesson: "first-model",
    },
    LessonReference {
        place: "lesson adapt-a-model, step with-lora",
        number: 1,
        lesson: "first-model",
    },
    LessonReference {
        place: "lesson adapt-a-model, step with-lora",
        number: 1,
        lesson: "first-model",
    },
];

/// The single number `shown` names, written the same way in every language.
fn written_of(shown: &str) -> Written {
    let found = found(shown, Language::En);
    assert_eq!(found.len(), 1, "{shown:?} is one number");
    found[0].written.clone()
}

/// Whether `value` rounds to `shown`, to as many decimal places as `shown` has.
fn rounds_to(value: f64, shown: &str) -> bool {
    let digits = written_of(shown).digits;
    let places = digits.split_once('.').map_or(0, |(_, part)| part.len());
    let written: f64 = digits.parse().expect("a number");
    let tolerance = 0.5 * 10_f64.powi(-i32::try_from(places).expect("few places")) + 1e-12;
    (value - written).abs() <= tolerance
}

/// The items of `all` that are left after taking out each item of `taken` once.
fn without(all: &[String], taken: &[String]) -> Vec<String> {
    let mut left = all.to_vec();
    for item in taken {
        if let Some(index) = left.iter().position(|candidate| candidate == item) {
            left.remove(index);
        }
    }
    left
}

#[test]
fn numbers_are_read_with_the_separators_of_each_language() {
    let en = numbers("1,000 steps of 0.5, 3.47 and f32; e.g. 1.0.", Language::En);
    let de = numbers(
        "1.000 Schritte zu 0,5, 3,47 und f32; z. B. 1,0.",
        Language::De,
    );
    assert_eq!(en, de);
    let digits: Vec<&str> = en.iter().map(|number| number.digits.as_str()).collect();
    assert_eq!(digits, ["1000", "0.5", "3.47", "32", "1.0"]);
    assert_eq!(numbers("0, 1 and 4", Language::En).len(), 3);
    assert_eq!(
        numbers("Zahlen wie `0.5` und 0,5", Language::De),
        numbers("numbers such as `0.5` and 0.5", Language::En)
    );
}

#[test]
fn numbers_are_read_in_every_way_a_text_writes_them() {
    let shown = |text: &str, language: Language| -> Vec<(String, String)> {
        found(text, language)
            .into_iter()
            .map(|found| (found.shown, found.written.digits))
            .collect()
    };
    let pair = |shown: &str, digits: &str| (shown.to_owned(), digits.to_owned());
    assert_eq!(
        shown(
            "w jumps to −1, then -2; 1e-8, 90% and 90 % of w²; x−1 and EL-FORMULA-013.",
            Language::En
        ),
        [
            pair("−1", "-1"),
            pair("-2", "-2"),
            pair("1e-8", "1e-8"),
            pair("90%", "90"),
            pair("90 %", "90"),
            pair("²", "2"),
            pair("1", "1"),
            pair("013", "013"),
        ]
    );
    assert_eq!(
        shown(
            "Twice as many, ten times, a tenth, half of it, both runs, one run, the second run.",
            Language::En
        ),
        [
            pair("twice", "2"),
            pair("ten", "10"),
            pair("tenth", "0.1"),
            pair("half", "0.5"),
            pair("both", "2"),
        ]
    );
    assert_eq!(
        shown(
            "Das Zehnfache, zweimal, verdopple, die Hälfte, beide Läufe, ein Lauf, der zweite.",
            Language::De
        ),
        [
            pair("zehnfache", "10"),
            pair("zweimal", "2"),
            pair("verdopple", "2"),
            pair("hälfte", "0.5"),
            pair("beide", "2"),
        ]
    );
    assert_eq!(
        shown(
            "1. take\n2. send\n   3. measure 4. not a list",
            Language::En
        ),
        [pair("4", "4")]
    );
    let lessons: Vec<Kind> = found("Lesson 3, Lektion 4, step 5", Language::En)
        .into_iter()
        .map(|found| found.kind)
        .collect();
    assert_eq!(lessons, [Kind::Lesson, Kind::Lesson, Kind::Digits]);
    assert_eq!(
        shown("`ten` and `mean(x * 2)`", Language::De),
        [pair("2", "2")]
    );
}

#[test]
fn the_english_and_the_german_text_name_the_same_numbers() {
    let catalog = common::catalog_with_upcoming();
    let mut differences = Vec::new();
    for (place, text) in all_texts(&catalog) {
        let mut en = numbers(text.get(Language::En), Language::En);
        let mut de = numbers(text.get(Language::De), Language::De);
        en.sort();
        de.sort();
        if en != de {
            differences.push(format!("{place}: en {en:?}, de {de:?}"));
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

#[test]
fn every_decimal_number_is_worked_out_or_given_with_a_reason() {
    let catalog = common::catalog_with_upcoming();
    let mut unexplained = Vec::new();
    for (place, text) in all_texts(&catalog) {
        for number in found(text.get(Language::En), Language::En) {
            if !number.written.decimal {
                continue;
            }
            let worked = WORKED
                .iter()
                .any(|worked| worked.place == place && worked.shown == number.shown);
            let given = GIVEN
                .iter()
                .any(|given| given.place == place && given.shown == number.shown);
            if !worked && !given {
                unexplained.push(format!("{place}: {}", number.shown));
            }
        }
    }
    assert!(unexplained.is_empty(), "{}", unexplained.join("\n"));
}

#[test]
fn every_worked_number_stands_in_its_text_and_follows_from_its_rule() {
    let catalog = common::catalog_with_upcoming();
    let texts: BTreeMap<String, &easylabs_learn::Text> = all_texts(&catalog).into_iter().collect();
    let shows = |place: &str, shown: &str| {
        let text = texts
            .get(place)
            .unwrap_or_else(|| panic!("no text at {place}"));
        found(text.get(Language::En), Language::En)
            .iter()
            .any(|number| number.shown == shown)
    };
    for worked in WORKED {
        assert!(
            shows(worked.place, worked.shown),
            "{}: the text does not show {}",
            worked.place,
            worked.shown
        );
        let value = (worked.value)();
        assert!(
            rounds_to(value, worked.shown),
            "{}: {} is shown, the calculation gives {value}",
            worked.place,
            worked.shown
        );
    }
    for given in GIVEN {
        assert!(
            shows(given.place, given.shown),
            "{}: the text does not show {}",
            given.place,
            given.shown
        );
    }
}

/// Every number of every text, in every way of writing it, is listed exactly as often as it
/// stands there: worked out from its rule, or given or plain with a reason. A number that is
/// added, removed or changed in a text, and an entry that no text needs any more, make this
/// test fail.
#[test]
fn every_number_of_a_text_is_worked_out_or_listed_with_a_reason() {
    let catalog = common::catalog_with_upcoming();
    let texts = all_texts(&catalog);
    let mut listed: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for worked in WORKED {
        listed
            .entry(worked.place)
            .or_default()
            .push(worked.shown.to_owned());
    }
    for given in GIVEN {
        assert!(!given.why.is_empty(), "{}: no reason", given.place);
        listed
            .entry(given.place)
            .or_default()
            .push(given.shown.to_owned());
    }
    for plain in PLAIN {
        assert!(!plain.why.is_empty(), "{}: no reason", plain.place);
        listed
            .entry(plain.place)
            .or_default()
            .extend(plain.shown.iter().map(|shown| (*shown).to_owned()));
    }
    let mut problems = Vec::new();
    for place in listed.keys() {
        if !texts.iter().any(|(at, _)| at == place) {
            problems.push(format!("{place}: no text stands there"));
        }
    }
    for (place, text) in &texts {
        let mut stands: Vec<String> = found(text.get(Language::En), Language::En)
            .into_iter()
            .filter(|number| number.kind != Kind::Lesson)
            .map(|number| number.shown)
            .collect();
        stands.sort();
        let mut expected = listed.get(place.as_str()).cloned().unwrap_or_default();
        expected.sort();
        if stands != expected {
            problems.push(format!(
                "{place}: in the text but not listed {:?}, listed but not in the text {:?}",
                without(&stands, &expected),
                without(&expected, &stands)
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn every_lesson_a_text_points_to_has_the_number_it_is_given() {
    let catalog = common::catalog_with_upcoming();
    let lessons: Vec<&str> = catalog
        .lessons()
        .iter()
        .map(|lesson| lesson.id.as_str())
        .collect();
    let mut problems = Vec::new();
    for reference in LESSON_REFERENCES {
        if lessons.get(reference.number - 1) != Some(&reference.lesson) {
            problems.push(format!(
                "{}: lesson {} is not {}",
                reference.place, reference.number, reference.lesson
            ));
        }
    }
    for (place, text) in all_texts(&catalog) {
        let mut stands: Vec<String> = found(text.get(Language::En), Language::En)
            .into_iter()
            .filter(|number| number.kind == Kind::Lesson)
            .map(|number| number.written.digits)
            .collect();
        stands.sort();
        let mut expected: Vec<String> = LESSON_REFERENCES
            .iter()
            .filter(|reference| reference.place == place)
            .map(|reference| reference.number.to_string())
            .collect();
        expected.sort();
        if stands != expected {
            problems.push(format!(
                "{place}: points to lessons {stands:?}, listed {expected:?}"
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The lesson on inserting a node starts from the template with the small network and says
/// what that network holds.
#[test]
fn the_small_network_is_what_the_lesson_on_inserting_a_node_says() {
    let graph = small_network();
    let nodes = graph["nodes"].as_array().expect("a list of nodes");
    let node = |id: &str| {
        nodes
            .iter()
            .find(|node| node["id"] == id)
            .unwrap_or_else(|| panic!("no node {id}"))
    };
    let linear: Vec<&serde_json::Value> = nodes
        .iter()
        .filter(|node| node["block"] == "std.linear")
        .collect();
    assert_eq!(linear.len(), 2, "two linear blocks");
    // The activation block sits between them: it reads the first and the second reads it.
    let first = linear[0]["id"].as_str().expect("an id");
    let activation = nodes
        .iter()
        .find(|node| node["inputs"]["x"]["node"] == first)
        .expect("a block behind the first linear block");
    assert_eq!(activation["block"], "std.gelu");
    assert_eq!(linear[1]["inputs"]["x"]["node"], activation["id"]);
    // The width that arrives at the activation block is larger than 1.
    let width = node(first)["params"]["width"].as_u64().expect("a width");
    assert!(width > 1, "the width {width} is larger than 1");
}
