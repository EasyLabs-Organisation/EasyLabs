//! Statements of the lessons and the glossary that a beginner takes literally: a promise
//! holds where the program keeps it, a word is explained where it first matters, and an
//! edge case that changes the answer is named.

mod common;

use common::{all_texts, detail, step_text};
use easylabs_learn::{Catalog, Language, StepKind};

const BOTH: [Language; 2] = [Language::En, Language::De];

fn catalog() -> Catalog {
    common::catalog_with_upcoming()
}

/// The words of `text` in lower case, separated by single spaces and padded with one, so
/// that a whole word can be found as `" word "`.
fn padded_words(text: &str) -> String {
    let words: String = text
        .to_lowercase()
        .chars()
        .map(|character| {
            if character.is_alphanumeric() {
                character
            } else {
                ' '
            }
        })
        .collect();
    format!(
        " {} ",
        words.split_whitespace().collect::<Vec<_>>().join(" ")
    )
}

#[test]
fn the_resource_cap_is_promised_only_where_it_works() {
    // The cap is a Job Object on Windows, a set of bounds the worker starts with on Linux, and on
    // macOS a look at it many times a second; elsewhere every attempt is refused (`easylabs-caps`),
    // and the core then reports the cap instead of running without one (`easylabs-core`,
    // `worker_process.rs`).
    let catalog = catalog();
    let mut found = Vec::new();
    for (place, text) in all_texts(&catalog) {
        if place.ends_with(", term") {
            continue;
        }
        for (language, cap, without) in [
            (Language::En, "resource cap", "starts without one"),
            (
                Language::De,
                "ressourcendeckel",
                "startet der arbeiter ohne ihn",
            ),
        ] {
            let lower = text.get(language).to_lowercase();
            for system in ["windows", "linux", "macos"] {
                if lower.contains(cap) && !lower.contains(system) {
                    found.push(format!("{place} {language:?}: no word about {system}"));
                }
            }
            if lower.contains(without) {
                found.push(format!("{place} {language:?}: a worker without a cap"));
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
    // A new project asks for its name; nobody makes or chooses a folder for it.
    for (language, words, wrong) in [
        (
            Language::En,
            "EasyLabs asks only for a name and makes the folder for it",
            "choose a folder",
        ),
        (
            Language::De,
            "EasyLabs fragt nur nach einem Namen und legt den Ordner dafür an",
            "wähle einen Ordner",
        ),
    ] {
        let start = step_text(&catalog, "first-model", "start", language);
        assert!(start.contains(words), "{language:?}: {start}");
        assert!(!start.contains(wrong), "{language:?}: {start}");
    }
}

/// Before the reason for an answer, the window says whether the answer is right. A reason that
/// begins with "Right." or "No." says that a second time: it begins with the why.
#[test]
fn a_reason_does_not_say_again_whether_the_answer_is_right() {
    let catalog = catalog();
    let texts = all_texts(&catalog);
    let reasons: Vec<_> = texts
        .iter()
        .filter(|(place, _)| place.contains(", reason "))
        .collect();
    assert!(!reasons.is_empty(), "no question has a reason");
    let english = "right correct yes exactly true no wrong false not quite not right not yet";
    let german = "richtig stimmt korrekt ja genau nein falsch nicht ganz nicht richtig noch nicht";
    let mut found = Vec::new();
    for (place, text) in reasons {
        for (language, verdicts) in [(Language::En, english), (Language::De, german)] {
            let text = text.get(language);
            // The words before the first mark: a why has more of them than a verdict.
            let first = text.split(['.', ',', ':', ';', '!']).next().unwrap_or("");
            if padded_words(verdicts).contains(&padded_words(first)) {
                found.push(format!("{place} {language:?}: {text}"));
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn the_first_lesson_explains_a_checkpoint_and_a_gradient_of_zero() {
    let catalog = catalog();
    let lesson = catalog.lesson("first-model").expect("lesson 1");
    let words = lesson
        .steps
        .iter()
        .find_map(|step| match &step.kind {
            StepKind::Terms { terms, .. } => Some(terms),
            _ => None,
        })
        .expect("a list of words");
    assert!(words.iter().any(|term| term == "checkpoint"), "{words:?}");
    for (language, saved, zero) in [
        (
            Language::En,
            "a saved state of the run",
            "where the gradient is zero",
        ),
        (
            Language::De,
            "einen gespeicherten Zustand des Laufs",
            "wo der gradient null ist",
        ),
    ] {
        let train = step_text(&catalog, "first-model", "train", language);
        assert!(train.contains(saved), "{language:?}: {train}");
        let story = step_text(&catalog, "first-model", "what-happened", language);
        assert!(story.to_lowercase().contains(zero), "{language:?}: {story}");
    }
    // Plain descent moves w by the rate times the gradient: nothing at a gradient of zero.
    let step = |w: f64, gradient: f64| w - 0.1 * gradient;
    assert_eq!(step(0.7, 0.0), 0.7);
}

#[test]
fn a_shape_of_the_curve_is_a_hint_and_not_a_verdict() {
    let catalog = catalog();
    let lesson = catalog.lesson("loss-curve").expect("lesson 2");
    for (language, absolute, hint) in [
        (
            Language::En,
            ["whether a run is going well", "has learned what it can"],
            "the shape alone cannot tell",
        ),
        (
            Language::De,
            ["ob ein lauf gut läuft", "hat gelernt, was mit diesen"],
            "kann die form allein nicht sagen",
        ),
    ] {
        let goal = lesson.goal.get(language).to_lowercase();
        let story = step_text(&catalog, "loss-curve", "what-happened", language).to_lowercase();
        for words in absolute {
            assert!(!goal.contains(words), "{language:?}: {goal}");
            assert!(!story.contains(words), "{language:?}: {story}");
        }
        let first = story
            .lines()
            .find(|line| line.starts_with("- **f"))
            .unwrap_or_else(|| panic!("{language:?}: no first shape"));
        assert!(first.contains(hint), "{language:?}: {first}");
    }
}

/// `std.cosine` as `easylabs-engine` computes it: a straight rise over `warmup` steps to the
/// full rate, then half a cosine wave down to `floor` at the last step.
fn cosine(rate: f64, floor: f64, warmup: u64, step: u64, total: u64) -> f64 {
    if step < warmup {
        return rate * (step + 1) as f64 / warmup as f64;
    }
    let progress = match total.saturating_sub(warmup) {
        0 | 1 if warmup == 0 => 0.0,
        0 | 1 => 1.0,
        falling => ((step - warmup) as f64 / (falling - 1) as f64).min(1.0),
    };
    floor + (rate - floor) * 0.5 * (1.0 + (std::f64::consts::PI * progress).cos())
}

#[test]
fn doubling_the_steps_changes_the_cosine_rate_only_after_the_warm_up() {
    for warmup in [0, 5] {
        let (short, long) = (30, 60);
        for step in 0..short {
            let before = cosine(0.01, 0.001, warmup, step, short);
            let after = cosine(0.01, 0.001, warmup, step, long);
            if step <= warmup {
                // During the warm-up and at the first step after it: the same rate.
                assert_eq!(before, after, "warm-up {warmup}, step {step}");
            } else {
                assert!(after > before, "warm-up {warmup}, step {step}");
            }
        }
    }
    let catalog = catalog();
    for (language, words) in [
        (
            Language::En,
            ["during the warm-up", "first step after it", "higher"],
        ),
        (
            Language::De,
            ["während der Aufwärmphase", "ersten Schritt danach", "höher"],
        ),
    ] {
        let further = step_text(&catalog, "compare-runs", "try-it-yourself", language);
        for word in words {
            assert!(further.contains(word), "{language:?}: {word}: {further}");
        }
    }
    // The task with ten times the rate offers a tenth as a way out; the extra run then
    // takes another rate instead of repeating it.
    for (language, words) in [
        (Language::En, "three times the original value instead"),
        (Language::De, "stattdessen das Dreifache"),
    ] {
        let further = step_text(&catalog, "compare-runs", "try-it-yourself", language);
        assert!(further.contains(words), "{language:?}: {further}");
    }
}

#[test]
fn the_rules_of_std_add_name_its_numbers_and_widths_of_one() {
    // `std.add` takes decimal numbers only, and a width of 1 fits every width
    // (`easylabs-engine`, `blocks/simple.rs`; the widths are checked in `claims.rs`).
    let catalog = catalog();
    for (language, decimal, both) in [
        (
            Language::En,
            "`std.add`: needs two inputs of decimal numbers",
            "Two different widths that are both larger than 1 do not fit",
        ),
        (
            Language::De,
            "`std.add`: braucht zwei Eingänge mit Dezimalzahlen",
            "Zwei verschiedene Breiten, die beide größer als 1 sind, passen nicht",
        ),
    ] {
        let rules = step_text(&catalog, "insert-a-node", "what-happened", language);
        assert!(rules.contains(decimal), "{language:?}: {rules}");
        assert!(rules.contains(both), "{language:?}: {rules}");
    }
    // The list of words comes before the last task, which only offers the mixture of
    // experts as a further step with its own pointer to the glossary.
    let lesson = catalog.lesson("insert-a-node").expect("lesson 4");
    let words = lesson
        .steps
        .iter()
        .find_map(|step| match &step.kind {
            StepKind::Terms { terms, .. } => Some(terms),
            _ => None,
        })
        .expect("a list of words");
    assert!(!words.iter().any(|term| term == "mixture-of-experts"));
}

#[test]
fn the_glossary_says_answers_where_it_means_more_than_tokens() {
    let catalog = catalog();
    let summary = |entry: &str, language: Language| {
        catalog
            .glossary()
            .entry(entry)
            .expect("an entry")
            .summary
            .get(language)
            .to_owned()
    };
    for language in BOTH {
        for entry in ["logits", "cross-entropy"] {
            let text = format!(
                "{} {}",
                summary(entry, language),
                detail(&catalog, entry, language)
            );
            let words = padded_words(&text);
            let (token, answer) = match language {
                Language::En => (" token ", " answer"),
                Language::De => (" token ", " antwort"),
            };
            assert!(
                !words.contains(token) || words.contains(answer),
                "{entry} {language:?}: {text}"
            );
            let (one_token, several) = match language {
                Language::En => ("one per token", "several tokens"),
                Language::De => ("eine je token", "mehreren tokens"),
            };
            assert!(!words.contains(one_token), "{entry} {language:?}");
            assert!(!words.contains(several), "{entry} {language:?}");
        }
    }
    for (language, wrong, right) in [
        (Language::En, "weighted by the scores", "softmax"),
        (Language::De, "mit den Bewertungen gewichtet", "Softmax"),
    ] {
        let mixture = detail(&catalog, "mixture-of-experts", language);
        assert!(!mixture.contains(wrong), "{language:?}: {mixture}");
        assert!(mixture.contains(right), "{language:?}: {mixture}");
    }
    // A template becomes a project of one's own in the folder all projects go to
    // (`easylabs-gui`, `projects_folder.rs`); on Linux, OpenGL is the fallback to Vulkan; and one
    // kind of graphics counts as tested, the one listed as `verified` in the rules of
    // `easylabs-devices`.
    for (language, words, folder) in [
        (Language::En, "a project of your own", "`EasyLabs Projects`"),
        (Language::De, "ein eigenes Projekt", "`EasyLabs-Projekte`"),
    ] {
        let template = detail(&catalog, "template", language);
        assert!(template.contains(words), "{language:?}: {template}");
        assert!(template.contains(folder), "{language:?}: {template}");
        let gpu = detail(&catalog, "gpu", language);
        assert!(gpu.contains("OpenGL"), "{language:?}: {gpu}");
        let tested = match language {
            Language::En => "tested only with the graphics built into an Intel processor",
            Language::De => "bisher nur mit der Grafik, die in einem Intel-Prozessor steckt",
        };
        assert!(gpu.contains(tested), "{language:?}: {gpu}");
    }
}

/// The list of blocks the app reads from the core holds every block of a project, also one
/// that failed its acceptance check, together with the reason why it cannot be used
/// (`easylabs-core`, `BlockSummary::problem`). So the check decides whether a block can be
/// used, not whether the Library shows it.
#[test]
fn the_acceptance_check_decides_whether_a_block_can_be_used() {
    let catalog = catalog();
    let entry = catalog
        .glossary()
        .entry("acceptance-check")
        .expect("the entry on the acceptance check");
    let summary = |language| entry.summary.get(language).to_lowercase();
    assert!(
        summary(Language::En).contains("before it can be used"),
        "en: {}",
        summary(Language::En)
    );
    assert!(
        summary(Language::De).contains("bevor er benutzt werden kann"),
        "de: {}",
        summary(Language::De)
    );
    for language in BOTH {
        let text = summary(language);
        assert!(
            !text.contains("library") && !text.contains("bibliothek"),
            "{language:?}: {text}"
        );
    }
}

/// All six areas are built (`easylabs-gui`, `tests/places_built.rs`), so the first lesson does not
/// warn that one may be missing; a window without one says so itself. The window "Try it" is
/// built, too (`windows/try_out`): it gives an input to a model, and two of them stand beside each
/// other. The worker is started as a program of its own, on this computer
/// (`easylabs-core/src/worker_process.rs`) or on the machine a run is given to
/// (`easylabs-remote`).
#[test]
fn windows_and_workers_are_described_as_they_are_built() {
    let catalog = catalog();
    let areas = |language| step_text(&catalog, "first-model", "areas", language).to_lowercase();
    for (language, all, unsettling) in [
        (
            Language::En,
            "six areas",
            ["finished", "not built", "preview"],
        ),
        (
            Language::De,
            "sechs bereiche",
            ["fertig", "gebaut", "vorschau"],
        ),
    ] {
        let text = areas(language);
        assert!(text.contains(all), "{language:?}: {text}");
        for word in unsettling {
            assert!(!text.contains(word), "{language:?}: {word}: {text}");
        }
    }
    let inference = |language| detail(&catalog, "inference", language).to_lowercase();
    assert!(inference(Language::En).contains("window works this way"));
    assert!(inference(Language::En).contains("beside each other"));
    assert!(!inference(Language::En).contains("not have it yet"));
    assert!(inference(Language::De).contains("arbeitet so"));
    assert!(inference(Language::De).contains("nebeneinander"));
    assert!(!inference(Language::De).contains("noch nicht"));
    let worker = |language| detail(&catalog, "worker", language).to_lowercase();
    for (language, here, there) in [
        (Language::En, "on this computer", "on that machine"),
        (Language::De, "auf diesem rechner", "auf dieser maschine"),
    ] {
        let text = worker(language);
        assert!(
            text.contains(here) && text.contains(there),
            "{language:?}: {text}"
        );
    }
}
