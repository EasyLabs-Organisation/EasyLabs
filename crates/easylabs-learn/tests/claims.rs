//! Statements of the lessons and the glossary about how a model, a block or a run
//! behaves, each held against a calculation: with the reference tensor operations of
//! `easylabs-api` where they cover it, otherwise by hand in the test.

mod common;

use common::{detail, step_text};
use easylabs_learn::{Catalog, Language};

const BOTH: [Language; 2] = [Language::En, Language::De];

fn catalog() -> Catalog {
    common::catalog_with_upcoming()
}

/// The cross-entropy of one example: the negative logarithm of the probability the model
/// gave to the right answer.
fn cross_entropy(probability_of_right: f64) -> f64 {
    -probability_of_right.ln()
}

#[test]
fn the_loss_of_guessing_is_read_at_the_output_and_proves_nothing_alone() {
    // The yardstick ln(C) counts the possible answers at the output: the scores of the
    // output head. A classifier with 8 input tokens and 2 classes guesses at ln 2, not at
    // ln 8.
    let catalog = catalog();
    for language in BOTH {
        let vocabulary = step_text(&catalog, "loss-curve", "vocabulary", language);
        assert!(
            vocabulary.contains("`std.head`"),
            "{language:?}: {vocabulary}"
        );
        assert!(vocabulary.contains("*C*"), "{language:?}: {vocabulary}");
        assert!(!vocabulary.contains("*V*"), "{language:?}: {vocabulary}");
        let cross = detail(&catalog, "cross-entropy", language);
        assert!(
            cross.contains("ln C") && !cross.contains("ln N"),
            "{language:?}: {cross}"
        );
    }

    // A loss of exactly ln 2 does not mean that nothing was learned: sure and right on
    // one example, 0.25 on the other, gives the same mean as 0.5 on both.
    let learned_some = (cross_entropy(1.0) + cross_entropy(0.25)) / 2.0;
    let guessed = (cross_entropy(0.5) + cross_entropy(0.5)) / 2.0;
    assert!((learned_some - 2_f64.ln()).abs() < 1e-12);
    assert!((guessed - 2_f64.ln()).abs() < 1e-12);

    // A loss below ln 2 does not mean that the input is used: always 0.9 for the answer
    // that 90 of 100 examples have.
    let constant = 0.9 * cross_entropy(0.9) + 0.1 * cross_entropy(0.1);
    assert!(constant < 2_f64.ln());
    assert!((constant - 0.325).abs() < 0.001);
}

#[test]
fn a_loss_below_the_yardstick_names_the_answers_it_assumes() {
    // Always 0.9 for the answer that 90 of 100 examples have gives about 0.33 only if the
    // other answer gets the remaining 0.1, that is with two possible answers. With 32
    // possible answers and the rest spread evenly over the other 31 it would be about 0.67.
    let two = -(0.9 * 0.9_f64.ln() + 0.1 * 0.1_f64.ln());
    let thirty_two = -(0.9 * 0.9_f64.ln() + 0.1 * (0.1_f64 / 31.0).ln());
    assert!((two - 0.33).abs() < 0.005, "{two}");
    assert!((thirty_two - 0.67).abs() < 0.005, "{thirty_two}");
    assert!(two < 2_f64.ln());

    let catalog = catalog();
    for (language, shown, words) in [
        (Language::En, "0.33", ["two possible answers", "0.1"]),
        (Language::De, "0,33", ["zwei möglichen Antworten", "0,1"]),
    ] {
        let story = step_text(&catalog, "loss-curve", "what-happened", language);
        let sentence = story
            .split(". ")
            .find(|sentence| sentence.contains(shown))
            .unwrap_or_else(|| panic!("{language:?}: no sentence names {shown}"));
        for word in words {
            assert!(sentence.contains(word), "{language:?}: {word}: {sentence}");
        }
    }
}

#[test]
fn a_run_tells_block_sources_apart_by_their_checksum_and_only_the_library_reads_an_origin() {
    // What a run keeps of each block source it used: the id, the path of the copy and its
    // checksum. Nothing in it says where a block came from, so the area Compare cannot
    // show what a variant changed against its original: it can only say that a source was
    // added, removed or changed. The origin of a variant is read by the Library.
    let source = easylabs_ir::BlockSource {
        id: easylabs_ir::BlockId::new("my.schedule"),
        file: "blocks/my.schedule.toml".to_owned(),
        sha256: "0".repeat(64),
    };
    let json = serde_json::to_value(&source).expect("json");
    let keys: Vec<&str> = json
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["file", "id", "sha256"]);

    let catalog = catalog();
    let mut found = Vec::new();
    for (place, text) in common::all_texts(&catalog) {
        for (language, area, origin, sources, kinds) in [
            (
                Language::En,
                "**compare**",
                ["origin", "came from"],
                "block sources",
                ["added", "removed", "changed"],
            ),
            (
                Language::De,
                "**vergleichen**",
                ["herkunft", "stammt"],
                "bausteinquellen",
                ["dazukamen", "wegfielen", "änderten"],
            ),
        ] {
            let lower = text.get(language).to_lowercase();
            for sentence in lower.split(". ") {
                // Whole words: "original" is not "origin".
                let padded: String = sentence
                    .chars()
                    .map(|character| {
                        if character.is_alphanumeric() {
                            character
                        } else {
                            ' '
                        }
                    })
                    .collect();
                let padded = format!(" {padded} ");
                let names_origin = origin
                    .iter()
                    .any(|word| padded.contains(&format!(" {word} ")));
                if sentence.contains(area) && names_origin {
                    found.push(format!("{place} {language:?}: {sentence}"));
                }
                if sentence.contains(sources) && !kinds.iter().all(|kind| sentence.contains(kind)) {
                    found.push(format!("{place} {language:?}: {sentence}"));
                }
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));

    // A variant has an id of its own, so for a run that uses it instead of the original,
    // the source of the original was removed and that of the variant added. And a
    // variant of a loss is another loss: Compare gives no verdict for such runs.
    for (language, words) in [
        (Language::En, "always counts as a different loss"),
        (Language::De, "zählt immer als anderer Verlust"),
    ] {
        let further = step_text(&catalog, "your-own-block", "try-it-yourself", language);
        assert!(further.contains(words), "{language:?}: {further}");
    }
}

/// One step of `std.sgd`, as `easylabs-engine` computes it: the direction is the gradient
/// plus `momentum` times the direction of the step before; the parameter moves by the
/// learning rate times that direction. Returns the new value and the new direction.
fn sgd_step(value: f64, gradient: f64, rate: f64, momentum: f64, before: f64) -> (f64, f64) {
    let direction = momentum * before + gradient;
    (value - rate * direction, direction)
}

#[test]
fn a_step_measures_the_loss_first_and_only_plain_descent_goes_against_the_gradient() {
    let catalog = catalog();
    // The loss of a step is measured on its batch before the parameters change, so the
    // line shows the loss before each change, and a loss that is not finite at the very
    // first step cannot come from the learning rate.
    let first = step_text(&catalog, "first-model", "what-happened", Language::En);
    assert!(first.contains("before the parameters change"), "{first}");
    assert!(!first.contains("so that the loss gets smaller"), "{first}");
    let first = step_text(&catalog, "first-model", "what-happened", Language::De);
    assert!(first.contains("bevor sich die Parameter ändern"), "{first}");
    for (language, words) in [
        (Language::En, "very first step"),
        (Language::De, "allerersten Schritt"),
    ] {
        let curve = step_text(&catalog, "loss-curve", "what-happened", language);
        assert!(curve.contains(words), "{language:?}: {curve}");
    }

    // The loss L(w) = w * w at w = 1 has the gradient 2.
    let gradient = |w: f64| 2.0 * w;
    let loss = |w: f64| w * w;
    let (small, _) = sgd_step(1.0, gradient(1.0), 0.1, 0.0, 0.0);
    assert!((small - 0.8).abs() < 1e-12 && (loss(small) - 0.64).abs() < 1e-12);
    // A rate that is too large jumps across the minimum: the loss does not fall.
    let (large, _) = sgd_step(1.0, gradient(1.0), 1.0, 0.0, 0.0);
    assert!((large + 1.0).abs() < 1e-12 && (loss(large) - 1.0).abs() < 1e-12);
    // With momentum the step remembers earlier steps and can go along the gradient: after
    // a direction of -4, momentum 0.9 and the gradient +2 move w up, from 1 to 1.16.
    let (remembered, direction) = sgd_step(1.0, gradient(1.0), 0.1, 0.9, -4.0);
    assert!((direction + 1.6).abs() < 1e-12);
    assert!(remembered > 1.0 && (remembered - 1.16).abs() < 1e-12);

    for language in BOTH {
        let gradient_text = detail(&catalog, "gradient", language);
        assert!(
            gradient_text.contains("w²"),
            "{language:?}: {gradient_text}"
        );
    }
}

/// Causal attention of one head on numbers of width 1 whose queries and keys are all zero
/// and whose values are the numbers themselves, with the reference operations: every
/// position takes the plain mean of itself and the positions before it. `scores` replaces
/// the zero scores where given, to test the mask against very large scores.
fn causal_mix(numbers: &[f32], scores: Option<&[f32]>) -> Vec<f32> {
    use easylabs_api::{Comparison, Ops, RefOps};
    let length = numbers.len();
    let mut ops = RefOps::new(0);
    let plain = vec![0.0; length * length];
    let scores = ops
        .tensor_f32(&[length, length], scores.unwrap_or(&plain))
        .expect("scores");
    let places: Vec<i64> = (0..i64::try_from(length).expect("short")).collect();
    let rows = ops.tensor_i64(&[length, 1], &places).expect("rows");
    let columns = ops.tensor_i64(&[1, length], &places).expect("columns");
    // The mask of `std.attention`: a later position gets minus infinity.
    let later = ops
        .compare(Comparison::Greater, columns, rows)
        .expect("later");
    let hidden = ops.scalar(f32::NEG_INFINITY).expect("hidden");
    let visible = ops.where_(later, hidden, scores).expect("visible");
    let shares = ops.softmax(visible, 1).expect("shares");
    let values = ops.tensor_f32(&[length, 1], numbers).expect("values");
    let mixed = ops.matmul(shares, values).expect("mixed");
    ops.read(mixed).expect("read")
}

#[test]
fn attention_without_positions_sees_a_set_of_earlier_tokens_and_the_mask_is_exact() {
    // Swapping the two tokens changes the first position: the mask already shows some
    // order, so the two sequences do not look alike as a whole.
    assert_eq!(causal_mix(&[1.0, 3.0], None), [1.0, 2.0]);
    assert_eq!(causal_mix(&[3.0, 1.0], None), [3.0, 2.0]);
    // Swapping earlier tokens while the current one stays leaves the current position
    // unchanged: one attention block does not see the order of what came before.
    let one = causal_mix(&[1.0, 3.0, 5.0], None);
    let other = causal_mix(&[3.0, 1.0, 5.0], None);
    assert_eq!(one[2], other[2]);
    assert_ne!(one[0], other[0]);
    // A later position gets a share of exactly zero, however large its score.
    let scores = [50_000.0, 100_000.0, 50_000.0, 100_000.0];
    assert_eq!(causal_mix(&[1.0, 7.0], Some(&scores))[0], 1.0);

    let catalog = catalog();
    for language in BOTH {
        let position = detail(&catalog, "position", language);
        assert!(!position.contains("would look alike"), "{position}");
        assert!(!position.contains("sähen"), "{position}");
        assert!(
            position.contains("*"),
            "{language:?}: the example is marked: {position}"
        );
    }
    let position = detail(&catalog, "position", Language::En);
    assert!(position.contains("*bites dog man*"), "{position}");
    let position = detail(&catalog, "position", Language::De);
    assert!(position.contains("*beißt Hund Mann*"), "{position}");
}

#[test]
fn layer_norm_cannot_bring_back_what_it_removed() {
    use easylabs_api::{Ops, RefOps};
    let mut ops = RefOps::new(0);
    let input = ops
        .tensor_f32(&[2, 2], &[2.0, 2.0, 9.0, 9.0])
        .expect("input");
    // Whatever scale and offset are learned, [2, 2] and [9, 9] give the same output.
    let gain = ops.tensor_f32(&[2], &[3.0, -0.5]).expect("gain");
    let bias = ops.tensor_f32(&[2], &[0.25, 4.0]).expect("bias");
    let normed = ops.layer_norm(input, gain, bias, 1e-5).expect("normed");
    let values = ops.read(normed).expect("read");
    assert_eq!(values[..2], values[2..]);
    assert_eq!(values[..2], [0.25, 4.0]);

    let catalog = catalog();
    for language in BOTH {
        let text = detail(&catalog, "layernorm", language);
        assert!(!text.contains("undo"), "{text}");
        assert!(!text.contains("rückgängig"), "{text}");
        assert!(
            text.contains("`[2, 2]`") && text.contains("`[9, 9]`"),
            "{text}"
        );
    }
}

/// The shape pairs the lesson on tensor shapes names for `std.add`, and whether they fit.
const ADD_EXAMPLES: [(&str, &[usize], &[usize], bool); 3] = [
    ("`[8, 16, 32]` and `[32]`", &[8, 16, 32], &[32], true),
    (
        "`[8, 16, 32]` and `[8, 16, 1]`",
        &[8, 16, 32],
        &[8, 16, 1],
        true,
    ),
    (
        "`[8, 16, 32]` and `[8, 16, 20]`",
        &[8, 16, 32],
        &[8, 16, 20],
        false,
    ),
];

#[test]
fn the_shape_rules_of_the_lesson_are_the_rules_of_std_add() {
    use easylabs_api::shape::broadcast_fixed;
    let catalog = catalog();
    let rules = step_text(&catalog, "insert-a-node", "what-happened", Language::En);
    for (written, one, other, fits) in ADD_EXAMPLES {
        assert!(rules.contains(written), "the lesson names {written}");
        assert_eq!(broadcast_fixed(one, other).is_some(), fits, "{written}");
    }
    // The residual connection adds the input of the new block, width `arrives`, to its
    // output, width `width`. It fails exactly when neither width is 1 and they differ;
    // a width of 1 that arrives fits every width.
    for arrives in [1_usize, 2, 64] {
        for width in 1..=70 {
            let fails = broadcast_fixed(&[8, 16, arrives], &[8, 16, width]).is_none();
            assert_eq!(fails, width != arrives && width != 1 && arrives != 1);
        }
    }
    for language in BOTH {
        let words = match language {
            Language::En => ["larger than 1", "neither 1 nor", "other than 1"],
            Language::De => ["größer als 1", "weder 1 noch", "weder 1 noch"],
        };
        let place = step_text(&catalog, "insert-a-node", "where", language);
        assert!(place.contains(words[0]), "{language:?}: {place}");
        let broken = step_text(&catalog, "insert-a-node", "break-it", language);
        assert!(broken.contains(words[1]), "{language:?}: {broken}");
        let again = step_text(&catalog, "insert-a-node", "try-it-yourself", language);
        assert!(again.contains(words[2]), "{language:?}: {again}");
        // A changed width reaches only up to the next block that sets its own width.
        let settings = step_text(&catalog, "insert-a-node", "settings", language);
        assert!(!settings.contains("everything behind it"), "{settings}");
        assert!(!settings.contains("alles dahinter"), "{settings}");
    }
}

#[test]
fn the_tasks_of_the_lesson_on_shapes_are_not_done_before_they_are_done() {
    use common::{FakeApp, graph_of};
    use easylabs_learn::{ConditionStatus, StepKind};
    let catalog = catalog();
    let lesson = catalog.lesson("insert-a-node").expect("lesson 4");
    let condition = |id: &str| match &lesson.step(id).expect("a step").kind {
        StepKind::Task { condition, .. } => condition.clone(),
        other => panic!("{id} is a {}", other.name()),
    };
    // The small network: embedding, linear, GELU, linear, output head.
    let template = [
        "std.input_ids",
        "std.embedding",
        "std.linear",
        "std.gelu",
        "std.linear",
        "std.head",
    ];
    let before = FakeApp {
        graph: Some(graph_of(&template)),
        ..FakeApp::default()
    };
    assert_eq!(
        condition("insert").evaluate(&before),
        ConditionStatus::NotMet
    );
    assert_eq!(
        condition("activation").evaluate(&before),
        ConditionStatus::NotMet
    );
    let inserted = [
        "std.input_ids",
        "std.embedding",
        "std.linear",
        "std.gelu",
        "std.linear",
        "std.add",
        "std.gelu",
        "std.linear",
        "std.head",
    ];
    let after = FakeApp {
        graph: Some(graph_of(&inserted)),
        ..FakeApp::default()
    };
    assert_eq!(condition("insert").evaluate(&after), ConditionStatus::Met);
    assert_eq!(
        condition("activation").evaluate(&after),
        ConditionStatus::Met
    );

    // The bend goes between the two linear blocks, in front of the new one.
    for language in BOTH {
        let activation = step_text(&catalog, "insert-a-node", "activation", language);
        assert!(
            !activation.contains("between it and the `std.add` block"),
            "{activation}"
        );
        assert!(
            !activation.contains("zwischen ihm und dem Baustein `std.add`"),
            "{activation}"
        );
    }
}

#[test]
fn no_text_points_to_a_step_by_its_number() {
    // Steps are named by what they do: a number changes when a step is added.
    let catalog = catalog();
    let mut found = Vec::new();
    for (place, text) in common::all_texts(&catalog) {
        for (language, word) in [(Language::En, "step "), (Language::De, "Schritt ")] {
            let text = text.get(language).to_lowercase();
            let word = word.to_lowercase();
            for (index, _) in text.match_indices(&word) {
                let next = text[index + word.len()..].chars().next();
                if next.is_some_and(|character| character.is_ascii_digit()) {
                    found.push(format!(
                        "{place} {language:?}: …{}…",
                        text[index..].chars().take(30).collect::<String>()
                    ));
                }
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn every_comparison_changes_one_thing_against_the_baseline() {
    let catalog = catalog();
    // Lesson 1 asks for the facts that lesson 3 changes: the learning rate and the seed.
    for (language, words) in [
        (Language::En, ["learning rate", "seed"]),
        (Language::De, ["Lernrate", "Startwert"]),
    ] {
        let first = step_text(&catalog, "first-model", "try-it-yourself", language);
        for word in words {
            assert!(first.contains(word), "{language:?}: {word}: {first}");
        }
    }
    for (language, words) in [
        (
            Language::En,
            [
                "seed back to its original value",
                "learning rate and the seed back",
                "at the steps both runs have",
            ],
        ),
        (
            Language::De,
            [
                "Startwert wieder auf seinen ursprünglichen Wert",
                "Lernrate und Startwert wieder",
                "an den Schritten, die beide Läufe haben",
            ],
        ),
    ] {
        let further = step_text(&catalog, "compare-runs", "try-it-yourself", language);
        for word in words {
            assert!(further.contains(word), "{language:?}: {word}: {further}");
        }
    }
    // Runs with a different learning rate are not repeats of each other.
    let story = step_text(&catalog, "compare-runs", "what-happened", Language::En);
    assert!(
        !story.contains("the two runs can even repeat exactly"),
        "{story}"
    );
    let story = step_text(&catalog, "compare-runs", "what-happened", Language::De);
    assert!(
        !story.contains("können sich die beiden Läufe sogar"),
        "{story}"
    );
    // The same random number picks the same token only from the same probabilities.
    for (language, words) in [
        (Language::En, "same probabilities"),
        (Language::De, "denselben Wahrscheinlichkeiten"),
    ] {
        let sampling = detail(&catalog, "sampling", language);
        assert!(sampling.contains(words), "{language:?}: {sampling}");
    }
}

#[test]
fn a_count_of_runs_starts_from_a_stated_entry_and_a_comparison_is_confirmed_by_hand() {
    use easylabs_learn::{Condition, Place, StepKind};
    let catalog = catalog();
    for lesson in catalog.lessons() {
        // A count of finished runs is a count of the whole project. It only counts the
        // runs of the lesson if the lesson says how many runs there are at its start.
        let counts = lesson.steps.iter().any(|step| {
            matches!(
                &step.kind,
                StepKind::Task {
                    condition: Condition::RunsFinished { at_least },
                    ..
                } if *at_least >= 2
            )
        });
        if counts {
            assert!(
                lesson
                    .needs
                    .get(Language::En)
                    .contains("exactly one finished run"),
                "{}",
                lesson.id
            );
            assert!(
                lesson
                    .needs
                    .get(Language::De)
                    .contains("genau einem fertigen Lauf"),
                "{}",
                lesson.id
            );
        }
        // Looking at a comparison is a step of its own that the person confirms, never
        // part of a task whose condition counts something else.
        for step in &lesson.steps {
            if let StepKind::Task { text, .. } = &step.kind {
                assert!(
                    !text.get(Language::En).contains("**Compare**"),
                    "{} {}: a task asks to compare",
                    lesson.id,
                    step.id
                );
            }
        }
    }
    let lesson = catalog.lesson("insert-a-node").expect("lesson 4");
    let ids: Vec<&str> = lesson.steps.iter().map(|step| step.id.as_str()).collect();
    let at = |id: &str| ids.iter().position(|step| *step == id).expect(id);
    assert_eq!(at("compare-baseline"), at("short-run") + 1);
    assert_eq!(
        lesson.step("compare-baseline").and_then(|step| step.place),
        Some(Place::Compare)
    );
}

#[test]
fn rules_of_thumb_name_possible_causes_and_no_shape_proves_a_run_healthy() {
    let catalog = catalog();
    // No text ranks causes it cannot count, and no shape of a curve proves health.
    let mut found = Vec::new();
    for (place, text) in common::all_texts(&catalog) {
        for (language, words) in [
            (Language::En, ["most often", "most common", "healthy"]),
            (Language::De, ["meistens", "häufigste", "gesund"]),
        ] {
            let lower = text.get(language).to_lowercase();
            for word in words {
                if lower.contains(word) {
                    found.push(format!("{place} {language:?}: {word}"));
                }
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
    for (language, words) in [
        (Language::En, ["stays where it is", "warm-up"]),
        (Language::De, ["bleibt, wo er ist", "Aufwärmphase"]),
    ] {
        let rate = detail(&catalog, "learning-rate", language);
        assert!(rate.contains(words[0]), "{language:?}: {rate}");
        let schedule = detail(&catalog, "learning-rate-schedule", language);
        assert!(schedule.contains(words[1]), "{language:?}: {schedule}");
    }
    // `mean` stays the same when the same examples come twice, `sum` doubles; other
    // examples change both.
    let errors = [1.0_f64];
    let twice = [1.0_f64, 1.0];
    let other = [1.0_f64, 9.0];
    let mean = |values: &[f64]| values.iter().sum::<f64>() / values.len() as f64;
    let sum = |values: &[f64]| values.iter().sum::<f64>();
    assert_eq!(mean(&errors), mean(&twice));
    assert_eq!(sum(&twice), 2.0 * sum(&errors));
    assert_eq!(mean(&other), 5.0);
    for language in BOTH {
        let story = step_text(&catalog, "own-loss", "what-happened", language);
        assert!(story.contains("`[1, 9]`"), "{language:?}: {story}");
    }
}

#[test]
fn safety_is_promised_only_as_far_as_the_program_keeps_it() {
    let catalog = catalog();
    /// A glossary entry, or a lesson with a step; words in English and German that must not
    /// stand there, and words that must.
    type Promise<'a> = (&'a str, Option<&'a str>, [&'a str; 2], [&'a str; 2]);
    let cases: [Promise<'_>; 6] = [
        (
            "safetensors",
            None,
            ["safe to open", "sicher, Dateien"],
            ["runs no code", "keinen Code aus"],
        ),
        (
            "formula",
            None,
            ["anything harmful", "nichts Schädliches"],
            ["spoil a run", "Lauf verderben"],
        ),
        (
            "formula",
            None,
            ["(none)", "(keine)"],
            ["approved", "freigegeben"],
        ),
        (
            "script",
            None,
            [
                "only after you have confirmed",
                "erst, nachdem du das bestätigt",
            ],
            ["formulas", "Formeln"],
        ),
        (
            "checkpoint",
            None,
            ["position in the data", "Stelle in den Daten"],
            ["number of steps done", "Zahl der erledigten Schritte"],
        ),
        (
            "own-loss",
            Some("what-happened"),
            ["safest way", "sicherste Weg"],
            ["spoil a run", "Lauf verderben"],
        ),
    ];
    for (place, step, absent, present) in cases {
        for (index, language) in BOTH.into_iter().enumerate() {
            let text = match step {
                Some(step) => step_text(&catalog, place, step, language),
                None => detail(&catalog, place, language),
            };
            assert!(
                !text.contains(absent[index]),
                "{place} {language:?}: {text}"
            );
            assert!(
                text.contains(present[index]),
                "{place} {language:?}: {text}"
            );
        }
    }
}

/// A feed-forward network as `std.ffn` computes it: widen, GELU, narrow, with biases.
fn feed_forward(
    ops: &mut easylabs_api::RefOps,
    x: easylabs_api::TensorHandle,
    (widen, widen_bias, narrow, narrow_bias): (&[f32], &[f32], &[f32], &[f32]),
    width: usize,
    hidden: usize,
) -> easylabs_api::TensorHandle {
    use easylabs_api::Ops;
    let widen = ops.tensor_f32(&[width, hidden], widen).expect("widen");
    let widen_bias = ops.tensor_f32(&[hidden], widen_bias).expect("bias");
    let narrow = ops.tensor_f32(&[hidden, width], narrow).expect("narrow");
    let narrow_bias = ops.tensor_f32(&[width], narrow_bias).expect("bias");
    let wide = ops.matmul(x, widen).expect("matmul");
    let wide = ops.add(wide, widen_bias).expect("add");
    let bent = ops.gelu(wide).expect("gelu");
    let narrowed = ops.matmul(bent, narrow).expect("matmul");
    ops.add(narrowed, narrow_bias).expect("add")
}

#[test]
fn experts_without_a_router_add_up_to_one_wider_feed_forward_network() {
    use easylabs_api::{Ops, RefOps};
    let mut ops = RefOps::new(0);
    let x = ops.tensor_f32(&[1, 2], &[0.5, -1.0]).expect("x");
    // Two experts of width 2 with a hidden width of 2 each.
    let first: [&[f32]; 4] = [
        &[0.3, -0.7, 1.1, 0.2],
        &[0.1, -0.4],
        &[0.5, -0.6, 0.9, 0.05],
        &[0.2, 0.3],
    ];
    let second: [&[f32]; 4] = [
        &[-1.2, 0.4, 0.6, -0.3],
        &[0.0, 0.7],
        &[-0.25, 0.8, 0.35, -1.0],
        &[-0.1, 0.4],
    ];
    let a = feed_forward(&mut ops, x, (first[0], first[1], first[2], first[3]), 2, 2);
    let b = feed_forward(
        &mut ops,
        x,
        (second[0], second[1], second[2], second[3]),
        2,
        2,
    );
    let added = ops.add(a, b).expect("add");
    let added = ops.read(added).expect("read");
    // One expert with a hidden width of 4: the widening weights side by side, the
    // narrowing weights one below the other, and the two output biases added.
    let widen: Vec<f32> = (0..2)
        .flat_map(|row| {
            let (one, other) = (first[0], second[0]);
            [
                one[row * 2],
                one[row * 2 + 1],
                other[row * 2],
                other[row * 2 + 1],
            ]
        })
        .collect();
    let widen_bias: Vec<f32> = first[1].iter().chain(second[1]).copied().collect();
    let narrow: Vec<f32> = first[2].iter().chain(second[2]).copied().collect();
    let narrow_bias: Vec<f32> = first[3].iter().zip(second[3]).map(|(a, b)| a + b).collect();
    let wide = feed_forward(
        &mut ops,
        x,
        (&widen, &widen_bias, &narrow, &narrow_bias),
        2,
        4,
    );
    let wide = ops.read(wide).expect("read");
    for (one, other) in added.iter().zip(&wide) {
        assert!((one - other).abs() < 1e-6, "{added:?} {wide:?}");
    }

    // The glossary states this for experts joined without a router, and it says that with a
    // router every expert is still computed.
    let catalog = catalog();
    for (language, words) in [
        (
            Language::En,
            [
                "Without a router",
                "`ratio` 8",
                "every expert is still computed",
            ],
        ),
        (
            Language::De,
            ["Ohne Router", "`ratio` 8", "trotzdem jeder Experte"],
        ),
    ] {
        let mixture = detail(&catalog, "mixture-of-experts", language);
        for word in words {
            assert!(mixture.contains(word), "{language:?}: {word}: {mixture}");
        }
    }
    let found = catalog.search_glossary("MoE", Language::En);
    assert_eq!(
        found.first().map(|view| view.id),
        Some("mixture-of-experts")
    );
}

#[test]
fn lesson_4_rests_on_the_graph_of_the_small_network_template() {
    // Lesson 4 expects the template with the small network to have two linear blocks
    // with an activation block between them: the new block goes behind the first linear
    // block, and the bend later goes between two linear blocks that follow each other.
    let catalog = catalog();
    let lesson = catalog.lesson("insert-a-node").expect("lesson 4");
    assert!(
        lesson
            .needs
            .get(Language::En)
            .contains("two linear blocks with an activation block between them"),
        "{}",
        lesson.needs.get(Language::En)
    );
    let graph: serde_json::Value = serde_json::from_str(include_str!(
        "../../easylabs-std/templates/tiny-mlp/graph.json"
    ))
    .expect("the graph of the template is JSON");
    let nodes = graph["nodes"].as_array().expect("the graph has nodes");
    let node = |id: &str| {
        nodes
            .iter()
            .find(|node| node["id"] == id)
            .unwrap_or_else(|| panic!("no node {id}"))
    };
    let input_of = |node: &serde_json::Value| {
        let input = node["inputs"]["x"]["node"].as_str();
        input
            .unwrap_or_else(|| panic!("{node} has no input x"))
            .to_owned()
    };
    let linear: Vec<&serde_json::Value> = nodes
        .iter()
        .filter(|node| node["block"] == "std.linear")
        .collect();
    assert_eq!(linear.len(), 2, "{graph}");
    let between = node(&input_of(linear[1]));
    assert_eq!(between["block"], "std.gelu", "{graph}");
    assert_eq!(Some(input_of(between).as_str()), linear[0]["id"].as_str());
}

#[test]
fn a_router_that_keeps_one_expert_and_renormalizes_cannot_learn() {
    use easylabs_api::{Ops, RefOps};
    let mut ops = RefOps::new(0);
    // With renormalize switched on, the weights are a softmax over the kept scores. Over one
    // kept score that is exactly 1, whatever the score is, so nothing the router could
    // change moves the weight.
    let scores = [-30.0_f32, -0.4, 0.0, 0.7, 42.0];
    let one = ops.tensor_f32(&[scores.len(), 1], &scores).expect("scores");
    let one = ops.softmax(one, 1).expect("softmax");
    assert_eq!(ops.read(one).expect("read"), vec![1.0; scores.len()]);
    // Over two kept scores the weights follow the scores, so the router can learn.
    let two = ops
        .tensor_f32(&[2, 2], &[0.7, 0.0, 1.4, 0.0])
        .expect("scores");
    let two = ops.softmax(two, 1).expect("softmax");
    let two = ops.read(two).expect("read");
    assert!(two[0] < two[2], "{two:?}");
    assert!((two[0] + two[1] - 1.0).abs() < 1e-6, "{two:?}");

    let catalog = catalog();
    for (language, words) in [
        (
            Language::En,
            [
                "`std.moe_router`",
                "With `top_k` 1 and `renormalize` switched on, the one weight is always exactly 1",
                "never learns",
            ],
        ),
        (
            Language::De,
            [
                "`std.moe_router`",
                "Mit `top_k` 1 und eingeschaltetem `renormalize` ist das eine Gewicht immer genau 1",
                "lernt nie",
            ],
        ),
    ] {
        let router = detail(&catalog, "router", language);
        for word in words {
            assert!(router.contains(word), "{language:?}: {word}: {router}");
        }
    }
    assert_eq!(
        catalog
            .term_for_block("std.moe_router", Language::En)
            .map(|view| view.id),
        Some("router")
    );
    assert_eq!(
        catalog
            .term_for_block("std.moe_scale", Language::En)
            .map(|view| view.id),
        Some("mixture-of-experts")
    );
}
