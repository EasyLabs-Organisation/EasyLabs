//! What the templates learn, measured on whole files of sample data and held against
//! answers that learn nothing.
//!
//! A falling loss of training batches proves little: two batches hold different examples,
//! and much of a loss can be won without reading the input at all, by giving the answers
//! as often as they occur. Every check here therefore evaluates the whole training and
//! validation file, and compares with two baselines:
//!
//! - **Uniform**: every answer with the same chance, a loss of ln C for C answers.
//! - **Constant**: the share every answer has among the right answers of the training
//!   file, at each position or over all positions, whichever is lower on the validation
//!   file (with one extra count per answer, so no share is 0). A model below it has learnt
//!   something from the tokens it reads.
//!
//! Every template with examples of its own has to learn something that carries over to
//! examples it never saw, with the seed of its recipe and with two other seeds:
//!
//! - At the end of the recipe the validation loss is clearly below both baselines: at most
//!   [`CLEARLY_BELOW`] times the lower of the two.
//! - At the end it is not notably worse than at its best measured point on the way: of
//!   what the best point won against the constant answer, at least [`GAIN_KEPT`] is still
//!   there.
//!
//! `simple-sentences` has to do all of this in English and in German, and more: a model that
//! sees one byte learns pairs of letters, this one looks back and has to learn words. At the end
//! its loss is at most [`FAR_BELOW`] times that of the best model that sees one byte.
//!
//! `tiny-bytes` is made to run in seconds and only has to beat the uniform answer clearly on
//! the text it never saw.
//!
//! The numbers the texts of the templates state are checked here too. Each template and
//! seed is a test of its own, so the runs share the processor.

mod common;

use common::{Scratch, examples, generators, library, limits, registry, split_bytes};
use easylabs_api::{
    Batch, CompileRequest, Engine, Generator, HostTensor, HostValues, Session, TARGET,
    WeightBinding, WeightDType, WeightInfo, WeightLayout, WeightMap, WeightPlan, WeightSource,
};
use easylabs_engine::BurnEngine;
use easylabs_ir::{Language, NodeId, PortRef};
use easylabs_std::{Batches, IDS, SampleData, Template, batch_types};
use std::collections::{BTreeMap, BTreeSet};

/// The end of a run lies clearly below a baseline when its loss is at most this share of
/// the baseline's loss.
const CLEARLY_BELOW: f64 = 0.9;

/// The share of the gain of the best measured point against the constant answer that has
/// to be kept at the end of the recipe.
const GAIN_KEPT: f64 = 0.9;

/// The seeds every template is trained with: that of its recipe, and two others.
const OTHER_SEEDS: [u64; 2] = [1, 2];

/// The share of the loss of the best model that sees one byte that `simple-sentences` may have
/// at the end.
const FAR_BELOW: f64 = 0.5;

/// A template being trained, with its sample data.
struct Run<'a> {
    template: &'a Template,
    seed: u64,
    session: Box<dyn Session>,
    /// The text it trains on, if its data is plain text.
    text: Option<&'static [u8]>,
    train: SampleData,
    valid: SampleData,
    steps_done: u64,
}

/// A model measured on one whole file.
struct Measured {
    /// The loss over every position of every example.
    loss: f64,
    /// The answer with the highest score, per example and position.
    answers: Vec<Vec<i64>>,
}

impl Measured {
    /// How many examples are answered right at position `place`.
    fn right_at(&self, data: &SampleData, place: usize) -> usize {
        self.answers
            .iter()
            .zip(data.examples())
            .filter(|(answers, example)| answers[place] == example.target[place])
            .count()
    }

    /// The share of right answers over every position.
    fn right_share(&self, data: &SampleData) -> f64 {
        let right: usize = (0..data.positions())
            .map(|place| self.right_at(data, place))
            .sum();
        right as f64 / (data.len() * data.positions()) as f64
    }
}

impl<'a> Run<'a> {
    /// The recipe of `template` as it is written, with the seed of the recipe.
    fn new(template: &'a Template) -> Self {
        Self::with_seed(template, template.recipe().seed)
    }

    /// The recipe of `template` as it is written, but with `seed` for every random number
    /// of the run: the start of the weights and the order of the examples.
    fn with_seed(template: &'a Template, seed: u64) -> Self {
        Self::in_language(template, Language::En, seed)
    }

    /// The same on the data of a project in `language`.
    fn in_language(template: &'a Template, language: Language, seed: u64) -> Self {
        let recipe = template.recipe();
        let session = BurnEngine::new()
            .compile(&CompileRequest {
                graph: template.graph(),
                registry: &registry(),
                limits: &limits(),
                batch: &batch_types(),
                loss: &recipe.loss,
                optimizer: &recipe.optimizer,
                schedule: &recipe.schedule,
                total_steps: recipe.steps,
                device: recipe.device,
                seed,
            })
            .unwrap();
        Self {
            template,
            seed,
            session,
            text: template
                .takes_own_text()
                .then(|| split_bytes(template, language, "train")),
            train: examples(template, language, "train"),
            valid: examples(template, language, "validation"),
            steps_done: 0,
        }
    }

    /// Trains on until `step` steps of the recipe are done.
    fn train_to(&mut self, step: u64) {
        while self.steps_done < step {
            let batch = self.next_batch();
            self.session.train_step(&batch).unwrap();
            self.steps_done += 1;
        }
    }

    /// The batch of the next step, the same one a run of a project takes.
    fn next_batch(&self) -> Batch {
        let rows = self.template.recipe().batch as usize;
        match self.text {
            Some(text) => {
                let length = self.train.positions();
                text_batch(text, length, rows, self.seed, self.steps_done)
            }
            None => Batches::new(&self.train, rows, self.seed)
                .and_then(|batches| batches.batch(self.steps_done))
                .unwrap(),
        }
    }

    /// `start` and the `length` bytes the model goes on with, the likeliest one every time: what
    /// a trained model answers with the usual settings.
    fn goes_on(&mut self, start: &str, length: usize) -> String {
        let context = self.train.positions();
        let mut text = start.as_bytes().to_vec();
        for _ in 0..length {
            let seen = &text[text.len().saturating_sub(context)..];
            // An example needs targets; the answers do not depend on them.
            let line = format!("{{\"ids\":{seen:?},\"target\":{seen:?}}}");
            let seen = SampleData::from_json_lines(line.as_bytes()).unwrap();
            let next = *self.measure(&seen).answers[0].last().unwrap();
            text.push(u8::try_from(next).unwrap());
        }
        String::from_utf8_lossy(&text).into_owned()
    }

    fn measure(&mut self, data: &SampleData) -> Measured {
        let rows: Vec<usize> = (0..data.len()).collect();
        let report = self.session.eval(&data.batch(&rows).unwrap()).unwrap();
        let output = &report.outputs[0];
        let classes = output.shape()[2];
        let HostValues::F32(scores) = output.values() else {
            panic!("{}: the output holds no scores", self.template.id());
        };
        let answers = scores
            .chunks_exact(classes * data.positions())
            .map(|row| {
                row.chunks_exact(classes)
                    .map(|position| {
                        (0..classes)
                            .max_by(|one, other| position[*one].total_cmp(&position[*other]))
                            .unwrap() as i64
                    })
                    .collect()
            })
            .collect();
        Measured {
            loss: f64::from(report.loss.unwrap()),
            answers,
        }
    }

    /// The training and the validation file, measured after `step` steps.
    fn at(&mut self, step: u64) -> (Measured, Measured) {
        self.train_to(step);
        let train = self.train.clone();
        let valid = self.valid.clone();
        let measured = (self.measure(&train), self.measure(&valid));
        println!(
            "{} (seed {}) after {step} steps: training {:.5}, validation {:.5}",
            self.template.id(),
            self.seed,
            measured.0.loss,
            measured.1.loss
        );
        measured
    }

    /// The validation file, measured after `step` steps.
    fn valid_at(&mut self, step: u64) -> Measured {
        self.train_to(step);
        let valid = self.valid.clone();
        let measured = self.measure(&valid);
        println!(
            "{} (seed {}) after {step} steps: validation {:.5}",
            self.template.id(),
            self.seed,
            measured.loss
        );
        measured
    }

    /// The number of answers the head gives at each position.
    fn classes(&mut self) -> usize {
        let report = self.session.eval(&self.valid.batch(&[0]).unwrap()).unwrap();
        report.outputs[0].shape()[2]
    }

    /// The loss of answering every position with the same chance for every answer.
    fn uniform(&mut self) -> f64 {
        (self.classes() as f64).ln()
    }

    /// The loss of the best constant answer on the validation file, as described above.
    fn constant(&mut self) -> f64 {
        let classes = self.classes();
        let positions = self.train.positions();
        let mut per_position = vec![vec![1.0f64; classes]; positions];
        let mut pooled = vec![1.0f64; classes];
        for example in self.train.examples() {
            for (place, target) in example.target.iter().enumerate() {
                per_position[place][*target as usize] += 1.0;
                pooled[*target as usize] += 1.0;
            }
        }
        let share =
            |counts: &[f64], target: i64| counts[target as usize] / counts.iter().sum::<f64>();
        let mut by_position = 0.0;
        let mut overall = 0.0;
        for example in self.valid.examples() {
            for (place, target) in example.target.iter().enumerate() {
                by_position -= share(&per_position[place], *target).ln();
                overall -= share(&pooled, *target).ln();
            }
        }
        let count = (self.valid.len() * positions) as f64;
        let constant = (by_position / count).min(overall / count);
        println!(
            "{}: uniform {:.5}, constant {constant:.5}",
            self.template.id(),
            (classes as f64).ln()
        );
        constant
    }
}

/// The batch a run on the plain text `text` takes after `steps_done` steps: `rows` pieces of
/// `length` bytes from places drawn anew for every step, and for every byte the one that follows
/// it as the target. The worker of EasyLabs draws the very same ones.
fn text_batch(text: &[u8], length: usize, rows: usize, seed: u64, steps_done: u64) -> Batch {
    let mut generator = Generator::for_name(seed, &format!("data/{steps_done}"));
    let places = (text.len() - length) as u64;
    let (mut ids, mut targets) = (Vec::new(), Vec::new());
    for _ in 0..rows {
        let place = (generator.next_u64() % places) as usize;
        let piece = &text[place..=place + length];
        ids.extend(piece[..length].iter().map(|byte| i64::from(*byte)));
        targets.extend(piece[1..].iter().map(|byte| i64::from(*byte)));
    }
    let tensor = |values| HostTensor::i64(vec![rows, length], values).unwrap();
    Batch::from([
        (IDS.to_owned(), tensor(ids)),
        (TARGET.to_owned(), tensor(targets)),
    ])
}

/// The loss on `valid` of a model that sees one byte and nothing before it. After every byte it
/// gives each byte the share it has there among `pairs`, with `extra` counts more for every
/// pair.
fn one_byte_back(pairs: impl Iterator<Item = (i64, i64)>, extra: f64, valid: &SampleData) -> f64 {
    let mut counts = vec![vec![extra; 256]; 256];
    for (byte, next) in pairs {
        counts[byte as usize][next as usize] += 1.0;
    }
    let loss: f64 = byte_pairs(valid)
        .map(|(byte, next)| {
            let after = &counts[byte as usize];
            -(after[next as usize] / after.iter().sum::<f64>()).ln()
        })
        .sum();
    loss / (valid.len() * valid.positions()) as f64
}

/// Every byte the examples `data` read, with the one that follows it.
fn byte_pairs(data: &SampleData) -> impl Iterator<Item = (i64, i64)> {
    data.examples().iter().flat_map(|example| {
        example
            .ids
            .iter()
            .copied()
            .zip(example.target.iter().copied())
    })
}

/// The words of `text`.
fn words(text: &str) -> BTreeSet<&str> {
    text.split(|letter: char| !letter.is_alphabetic())
        .filter(|word| !word.is_empty())
        .collect()
}

/// A whole run of a recipe: the validation loss every `every` steps and at the end, and
/// both files measured at the end.
struct Learnt {
    uniform: f64,
    constant: f64,
    /// The validation loss after 0, `every`, 2 `every`, … steps and after the last step.
    curve: Vec<(u64, f64)>,
    train: Measured,
    valid: Measured,
}

impl Learnt {
    /// The best measured point of the validation loss: step and loss.
    fn best(&self) -> (u64, f64) {
        self.curve
            .iter()
            .copied()
            .min_by(|one, other| one.1.total_cmp(&other.1))
            .unwrap()
    }
}

/// Trains `run` through its whole recipe and measures it on the way.
fn learn(run: &mut Run<'_>, every: u64) -> Learnt {
    let uniform = run.uniform();
    let constant = run.constant();
    let steps = run.template.recipe().steps;
    let mut curve = Vec::new();
    let mut step = 0;
    while step < steps {
        curve.push((step, run.valid_at(step).loss));
        step += every;
    }
    let (train, valid) = run.at(steps);
    curve.push((steps, valid.loss));
    Learnt {
        uniform,
        constant,
        curve,
        train,
        valid,
    }
}

/// Checks that `learnt` carries over to held-back examples, as described above.
fn assert_generalises(id: &str, seed: u64, learnt: &Learnt) {
    let end = learnt.valid.loss;
    let (best_step, best) = learnt.best();
    println!(
        "{id} (seed {seed}): uniform {:.5}, constant {:.5}, best validation {best:.5} at step \
         {best_step}, at the end {end:.5} (training {:.5})",
        learnt.uniform, learnt.constant, learnt.train.loss
    );
    let baseline = learnt.uniform.min(learnt.constant);
    assert!(
        end <= CLEARLY_BELOW * baseline,
        "{id} (seed {seed}): {end} is not clearly below {baseline}: {:?}",
        learnt.curve
    );
    let gain = learnt.constant - best;
    assert!(
        end - best <= (1.0 - GAIN_KEPT) * gain,
        "{id} (seed {seed}): {end} at the end gives back too much of {best} at step \
         {best_step}: {:?}",
        learnt.curve
    );
}

fn template(id: &str) -> Template {
    library().template(id).unwrap().clone()
}

/// The text `part` of the template in both languages, for checks of the numbers it states.
fn texts(template: &Template, part: impl Fn(&Template, Language) -> String) -> [String; 2] {
    [part(template, Language::En), part(template, Language::De)]
}

/// Trains the template `id` with `seed`, measuring every `every` steps, and checks that it
/// generalises.
fn generalises_with(id: &str, seed: u64, every: u64) -> (Learnt, SampleData) {
    let template = template(id);
    let mut run = Run::with_seed(&template, seed);
    let learnt = learn(&mut run, every);
    assert_generalises(id, seed, &learnt);
    (learnt, run.valid)
}

#[test]
fn every_template_trains_with_the_seed_its_checks_use() {
    for template in library().templates() {
        // Of the two that read bytes, `tiny-bytes` is not measured with other seeds here.
        let seed = if template.takes_own_text() { 7 } else { 17 };
        assert_eq!(template.recipe().seed, seed, "{}", template.id());
        assert!(!OTHER_SEEDS.contains(&template.recipe().seed));
    }
}

/// The checks of simple-sentences with the data of one language and one seed. Every one is a
/// test of its own, as for char-lm.
fn simple_sentences_learn_how_sentences_are_built(language: Language, seed: u64) {
    let template = template("simple-sentences");
    let mut run = Run::in_language(&template, language, seed);
    let learnt = learn(&mut run, 50);
    assert_generalises("simple-sentences", seed, &learnt);

    // The best model that sees one byte knows the pairs of the training text, with one extra
    // count for every pair, so that no share is 0.
    let text = run.text.unwrap();
    let pairs = text
        .windows(2)
        .map(|pair| (i64::from(pair[0]), i64::from(pair[1])));
    let one_byte = one_byte_back(pairs, 1.0, &run.valid);
    // With the pairs of the held-back sentences themselves, no such model can do better there.
    let least = one_byte_back(byte_pairs(&run.valid), 0.0, &run.valid);
    let end = learnt.valid.loss;
    println!(
        "simple-sentences ({language:?}, seed {seed}): {end:.5} at the end, seeing one byte \
         {one_byte:.5}, at least {least:.5}"
    );
    let bound = FAR_BELOW * one_byte;
    assert!(end <= bound, "{end} is not far below {one_byte}");
    assert!(bound < least, "seeing one byte could be enough for {bound}");

    // What a person sees after the first training: the model goes on with whole words.
    if seed != template.recipe().seed {
        return;
    }
    let held_back = split_bytes(&template, language, "validation");
    let held_back = std::str::from_utf8(held_back).unwrap();
    let start: Vec<&str> = held_back.split(' ').take(2).collect();
    let answer = run.goes_on(&start.join(" "), 64);
    println!("simple-sentences ({language:?}): {answer:?}");
    assert!(answer.contains(".\n"), "no sentence ends: {answer:?}");
    // The last word may be cut off.
    let (whole, _) = answer.rsplit_once(char::is_whitespace).unwrap();
    let known = words(std::str::from_utf8(text).unwrap());
    for word in words(whole) {
        assert!(known.contains(word), "\"{word}\" is no word: {answer:?}");
    }
}

#[test]
fn simple_sentences_in_english_with_the_seed_of_the_recipe() {
    simple_sentences_learn_how_sentences_are_built(Language::En, 7);
}

#[test]
fn simple_sentences_in_english_with_seed_1() {
    simple_sentences_learn_how_sentences_are_built(Language::En, OTHER_SEEDS[0]);
}

#[test]
fn simple_sentences_in_english_with_seed_2() {
    simple_sentences_learn_how_sentences_are_built(Language::En, OTHER_SEEDS[1]);
}

#[test]
fn simple_sentences_in_german_with_the_seed_of_the_recipe() {
    simple_sentences_learn_how_sentences_are_built(Language::De, 7);
}

#[test]
fn simple_sentences_in_german_with_seed_1() {
    simple_sentences_learn_how_sentences_are_built(Language::De, OTHER_SEEDS[0]);
}

#[test]
fn simple_sentences_in_german_with_seed_2() {
    simple_sentences_learn_how_sentences_are_built(Language::De, OTHER_SEEDS[1]);
}

#[test]
fn tiny_bytes_guesses_a_text_it_never_saw_better_than_chance() {
    let template = template("tiny-bytes");
    let mut run = Run::new(&template);
    let uniform = run.uniform();
    run.constant();
    let (_, start) = run.at(0);
    let (_, valid) = run.at(template.recipe().steps);
    // The texts name the loss of the uniform answer, ln 256, about 5.55.
    assert!((uniform - 5.55).abs() < 0.01, "{uniform}");
    assert!((start.loss - uniform).abs() < 0.1, "{}", start.loss);
    for text in texts(&template, |t, l| t.learn(l).join(" ")) {
        assert!(text.contains("5.55") || text.contains("5,55"), "{text}");
    }
    assert!(
        valid.loss <= CLEARLY_BELOW * uniform,
        "{} against {uniform}",
        valid.loss
    );
}

#[test]
fn tiny_bytes_holds_back_only_sentences_it_does_not_train_on() {
    let template = template("tiny-bytes");
    let text = |split: &str| {
        let bytes = split_bytes(&template, Language::En, split);
        std::str::from_utf8(bytes).unwrap()
    };
    let sentences = |text: &'static str| -> Vec<&'static str> {
        text.split(['.', '\n'])
            .map(str::trim)
            .filter(|sentence| !sentence.is_empty())
            .collect()
    };
    let (train, valid) = (text("train"), text("validation"));
    let held_back = sentences(valid);
    assert!(held_back.len() >= 8, "{held_back:?}");
    for sentence in held_back {
        assert!(!train.contains(sentence), "\"{sentence}\" is trained on");
    }
    for sentence in sentences(train) {
        assert!(!valid.contains(sentence), "\"{sentence}\" is held back");
    }
    // The texts name both sizes, and an evaluation needs at least one batch.
    for text in texts(&template, |t, l| t.data_origin(l).to_owned()) {
        for bytes in [train.len(), valid.len()] {
            let digits: String = text.chars().filter(char::is_ascii_digit).collect();
            assert!(digits.contains(&bytes.to_string()), "{bytes}: {text}");
        }
    }
    let rows = template.recipe().batch as usize;
    assert!(examples(&template, Language::En, "validation").len() >= rows);
}

#[test]
fn tiny_mlp_learns_from_the_letter_it_reads() {
    let template = template("tiny-mlp");
    let mut run = Run::new(&template);
    let constant = run.constant();
    let (_, start) = run.at(0);
    let (train, valid) = run.at(template.recipe().steps);
    // At the start every guess is as good as chance: about ln 29.
    assert!((start.loss - 29f64.ln()).abs() < 0.05, "{}", start.loss);
    // The texts name the loss of the constant answer, about 2.9.
    assert!((constant - 2.9).abs() < 0.05, "{constant}");
    for text in texts(&template, |t, l| t.learn(l).join(" ")) {
        assert!(text.contains("2.9") || text.contains("2,9"), "{text}");
    }
    // After the recipe, the model is below the constant answer on held-back text.
    assert!(
        valid.loss < constant - 0.3,
        "{} against {constant}",
        valid.loss
    );
    assert!(train.loss < valid.loss, "{} {}", train.loss, valid.loss);
    // The description says it knows that a space follows a full stop.
    let letters = template.vocabulary();
    let full_stop = letters.iter().position(|l| l == ".").unwrap() as i64;
    let space = letters.iter().position(|l| l == " ").unwrap() as i64;
    let mut after_full_stop = 0;
    for (example, answers) in run.train.examples().iter().zip(&train.answers) {
        for (id, answer) in example.ids.iter().zip(answers) {
            if *id == full_stop {
                assert_eq!(*answer, space, "after a full stop");
                after_full_stop += 1;
            }
        }
    }
    assert!(after_full_stop > 10, "{after_full_stop}");
}

#[test]
fn tiny_mlp_generalises_with_the_seed_of_its_recipe() {
    generalises_with("tiny-mlp", 17, 25);
}

#[test]
fn tiny_mlp_generalises_with_other_seeds() {
    for seed in OTHER_SEEDS {
        generalises_with("tiny-mlp", seed, 25);
    }
}

#[test]
fn tiny_transformer_continues_patterns_it_never_saw() {
    let template = template("tiny-transformer");
    let mut run = Run::new(&template);
    let constant = run.constant();
    let (_, valid) = run.at(100);
    assert!(
        valid.loss < constant / 4.0,
        "{} against {constant}",
        valid.loss
    );
    // From the fourth letter on, the next one is the letter three places back.
    for place in 3..run.valid.positions() {
        let right = valid.right_at(&run.valid, place);
        assert!(
            right * 20 >= run.valid.len() * 19,
            "position {place}: {right} of {}",
            run.valid.len()
        );
    }
    // Three new letters per example can only be guessed: 1 out of 15, 14 and 13 left.
    let floor = (15f64.ln() + 14f64.ln() + 13f64.ln()) / 16.0;
    assert!(valid.loss > floor, "{} below {floor}", valid.loss);
}

#[test]
fn tiny_transformer_generalises_with_the_seed_of_its_recipe() {
    generalises_with("tiny-transformer", 17, 25);
}

#[test]
fn tiny_transformer_generalises_with_other_seeds() {
    for seed in OTHER_SEEDS {
        generalises_with("tiny-transformer", seed, 25);
    }
}

/// The checks of char-lm with one seed: it generalises, and the description is right about
/// it. Every seed is a test of its own: this is the longest run of all templates.
fn char_lm_continues_sentences_it_never_saw(seed: u64) {
    let (learnt, _) = generalises_with("char-lm", seed, 50);
    let template = template("char-lm");
    // The description: after the 400 steps of the recipe both losses lie far below 2.9,
    // the loss of the constant answer; the validation loss is lowest at the end and stays
    // a little above the training loss.
    assert_eq!(template.recipe().steps, 400);
    assert!((learnt.constant - 2.9).abs() < 0.05, "{}", learnt.constant);
    for text in texts(&template, |t, l| t.description(l).to_owned()) {
        assert!(text.contains("400"), "{text}");
        assert!(text.contains("2.9") || text.contains("2,9"), "{text}");
    }
    assert!(
        learnt.train.loss < learnt.constant / 2.0,
        "{}",
        learnt.train.loss
    );
    assert!(
        learnt.valid.loss < learnt.constant / 2.0,
        "{}",
        learnt.valid.loss
    );
    let end = learnt.valid.loss;
    assert!(
        learnt.curve.iter().all(|(_, loss)| *loss >= end),
        "{:?}",
        learnt.curve
    );
    assert!(learnt.train.loss < end, "{} {end}", learnt.train.loss);
    assert!(end - learnt.train.loss < 0.5, "{} {end}", learnt.train.loss);
}

#[test]
fn char_lm_continues_sentences_it_never_saw_with_the_seed_of_its_recipe() {
    char_lm_continues_sentences_it_never_saw(17);
}

#[test]
fn char_lm_continues_sentences_it_never_saw_with_seed_1() {
    char_lm_continues_sentences_it_never_saw(OTHER_SEEDS[0]);
}

#[test]
fn char_lm_continues_sentences_it_never_saw_with_seed_2() {
    char_lm_continues_sentences_it_never_saw(OTHER_SEEDS[1]);
}

#[test]
fn char_lm_holds_back_only_sentences_it_does_not_train_on() {
    // The data origin names 71 words; the held-back sentences are new ones.
    let (train, seen) = generators::sentences("char-lm/train", 12_000, &Default::default());
    let (valid, held_back) = generators::sentences("char-lm/valid", 2_400, &seen);
    assert!(held_back.iter().all(|sentence| !seen.contains(sentence)));
    let mut words: Vec<&str> = train
        .split([' ', '.', ','])
        .chain(valid.split([' ', '.', ',']))
        .filter(|word| !word.is_empty())
        .collect();
    words.sort_unstable();
    words.dedup();
    assert_eq!(words.len(), 71, "{words:?}");
    let template = template("char-lm");
    for text in texts(&template, |t, l| t.data_origin(l).to_owned()) {
        assert!(text.contains("71"), "{text}");
        assert!(text.contains("12,000") || text.contains("12.000"), "{text}");
        assert!(text.contains("2,400") || text.contains("2.400"), "{text}");
    }
    assert!(
        train.len() >= 12_000 && train.len() < 12_100,
        "{}",
        train.len()
    );
    assert!(
        valid.len() >= 2_400 && valid.len() < 2_500,
        "{}",
        valid.len()
    );
}

#[test]
fn signal_classifier_answers_every_position_of_held_back_sequences() {
    let template = template("signal-classifier");
    let mut run = Run::new(&template);
    let constant = run.constant();
    let (_, valid) = run.at(100);
    assert!(
        valid.loss < constant / 10.0,
        "{} against {constant}",
        valid.loss
    );
    assert!(valid.right_share(&run.valid) > 0.99);
}

#[test]
fn signal_classifier_generalises_with_the_seed_of_its_recipe() {
    generalises_with("signal-classifier", 17, 25);
}

#[test]
fn signal_classifier_generalises_with_other_seeds() {
    for seed in OTHER_SEEDS {
        generalises_with("signal-classifier", seed, 25);
    }
}

/// The share of held-back examples moe-experts has to decide right at the end, with every
/// seed it is checked with: more than nine in ten, as its description says. Every pair of
/// numbers is held back under both contexts, which turn the answer around: yes and no are
/// exactly one half of the held-back answers each, so always giving the same answer,
/// guessing, the context alone or the numbers alone are right in one half. A rule that reads
/// the context and only one of the two numbers does better, but even the best such rule,
/// chosen with the held-back answers in view, stays below nine in ten, as
/// `no_shortcut_reaches_the_share_moe_experts_has_to_reach` checks. Reaching the share
/// therefore takes the context and both numbers.
const MOE_RIGHT_SHARE: f64 = 0.9;

/// The seeds moe-experts is checked with beyond those every template is checked with: the
/// router adds a choice that depends on how training starts.
const MORE_MOE_SEEDS: [u64; 3] = [3, 4, 5];

/// How much of its weight the router has to give to other experts under one context than
/// under the other, at the last position, on average over the held-back examples (half the
/// summed differences of the mean weights). Every pair of numbers is held back under both
/// contexts, so a router that does not see the context gives both halves exactly the same
/// mean weights, up to rounding far below a thousandth. One twentieth of the weight is far
/// above that. The check says that the router reads the context; it does not say that the
/// answers depend on the choice of the router, which the texts do not claim either.
const ROUTER_SEES_THE_CONTEXT: f64 = 0.05;

/// The trainable tensors of `session`, as a checkpoint it writes holds them.
fn trained_weights(session: &dyn Session, test: &str) -> WeightMap {
    let scratch = Scratch::new(test);
    let path = scratch.path("trained.safetensors");
    session.save(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let length = u64::from_le_bytes(bytes[..8].try_into().unwrap()) as usize;
    let header: serde_json::Map<String, serde_json::Value> =
        serde_json::from_slice(&bytes[8..8 + length]).unwrap();
    let data = &bytes[8 + length..];
    let mut weights = WeightMap::new();
    for (name, tensor) in header {
        // The header of the format and the state of the optimizer are no trainable tensors.
        if name == "__metadata__" || name.starts_with("state:") {
            continue;
        }
        assert_eq!(tensor["dtype"], "F32", "{name}");
        let numbers = |value: &serde_json::Value| -> Vec<usize> {
            value
                .as_array()
                .unwrap()
                .iter()
                .map(|n| n.as_u64().unwrap() as usize)
                .collect()
        };
        let (shape, offsets) = (numbers(&tensor["shape"]), numbers(&tensor["data_offsets"]));
        let info = WeightInfo {
            dtype: WeightDType::F32,
            shape,
        };
        weights
            .insert(&name, info, data[offsets[0]..offsets[1]].to_vec())
            .unwrap();
    }
    weights
}

/// The weights the router of moe-experts gives every position of `data` with the trained
/// tensors `trained`, `[examples, positions, experts]` in one row, and the loss on `data`.
fn router_weights(
    template: &Template,
    seed: u64,
    trained: WeightMap,
    data: &SampleData,
) -> (Vec<f32>, f64) {
    let mut graph = template.graph().clone();
    graph.outputs.push(PortRef {
        node: NodeId::new("router"),
        port: "out".to_owned(),
    });
    let recipe = template.recipe();
    let mut session = BurnEngine::new()
        .compile(&CompileRequest {
            graph: &graph,
            registry: &registry(),
            limits: &limits(),
            batch: &batch_types(),
            loss: &recipe.loss,
            optimizer: &recipe.optimizer,
            schedule: &recipe.schedule,
            total_steps: recipe.steps,
            device: recipe.device,
            seed,
        })
        .unwrap();
    let mut trained = trained;
    let plan = WeightPlan {
        bindings: trained
            .names()
            .iter()
            .map(|name| WeightBinding::new(name, name, WeightLayout::Model))
            .collect(),
        keep_initial: Vec::new(),
    };
    session.load_weights(&mut trained, &plan).unwrap();
    let rows: Vec<usize> = (0..data.len()).collect();
    let report = session.eval(&data.batch(&rows).unwrap()).unwrap();
    let HostValues::F32(weights) = report.outputs[1].values() else {
        panic!("the router gives no weights");
    };
    (weights.clone(), f64::from(report.loss.unwrap()))
}

/// Checks what the description says about the router of the trained model, and that it
/// reads the context.
fn moe_router_checks(run: &Run<'_>, seed: u64, valid_loss: f64) {
    const EXPERTS: usize = 4;
    let trained = trained_weights(run.session.as_ref(), "moe-router");
    let (weights, loss) = router_weights(run.template, seed, trained, &run.valid);
    // The model with the loaded tensors is the trained one.
    assert!(
        (loss - valid_loss).abs() < 1e-6,
        "{loss} against {valid_loss}"
    );
    // The description: at every position the best two experts are kept, with two weights
    // that add up to 1; the other two get 0.
    let (rows, rest) = weights.as_chunks::<EXPERTS>();
    assert!(rest.is_empty(), "{} weights", weights.len());
    for row in rows {
        assert_eq!(row.iter().filter(|w| **w > 0.0).count(), 2, "{row:?}");
        assert!((row.iter().sum::<f32>() - 1.0).abs() < 1e-5, "{row:?}");
    }
    let positions = run.valid.positions();
    let last = positions - 1;
    let mut mean = [[0.0f64; EXPERTS]; 2];
    let mut count = [0usize; 2];
    for (index, example) in run.valid.examples().iter().enumerate() {
        let context = example.ids[0] as usize;
        let at = (index * positions + last) * EXPERTS;
        for (expert, sum) in mean[context].iter_mut().enumerate() {
            *sum += f64::from(weights[at + expert]);
        }
        count[context] += 1;
    }
    assert_eq!(count[0], count[1]);
    for (context, sums) in mean.iter_mut().enumerate() {
        for sum in sums.iter_mut() {
            *sum /= count[context] as f64;
        }
    }
    let apart: f64 = (0..EXPERTS)
        .map(|expert| (mean[0][expert] - mean[1][expert]).abs())
        .sum::<f64>()
        / 2.0;
    println!(
        "moe-experts (seed {seed}): mean weights at the last position under \"+\" {:.3?}, \
         under \"-\" {:.3?}, apart by {apart:.3}",
        mean[0], mean[1]
    );
    assert!(apart >= ROUTER_SEES_THE_CONTEXT, "{apart}: {mean:?}");
}

/// The checks of moe-experts with one seed.
fn moe_experts_learn_the_rule(seed: u64) {
    let template = template("moe-experts");
    let mut run = Run::with_seed(&template, seed);
    let learnt = learn(&mut run, 32);
    assert_generalises("moe-experts", seed, &learnt);
    moe_router_checks(&run, seed, learnt.valid.loss);
    let valid_data = run.valid;
    let last = valid_data.positions() - 1;
    let held_back = learnt.valid.right_at(&valid_data, last);
    println!(
        "moe-experts (seed {seed}): last position right in {held_back} of {} held-back \
         examples",
        valid_data.len()
    );
    assert!(
        held_back as f64 > MOE_RIGHT_SHARE * valid_data.len() as f64,
        "{held_back} of {}",
        valid_data.len()
    );
    // The description says more than nine in ten.
    assert!(
        held_back * 10 > valid_data.len() * 9,
        "{held_back} of {}",
        valid_data.len()
    );
    for text in texts(&template, |t, l| t.description(l).to_owned()) {
        assert!(
            text.contains("nine in ten") || text.contains("neun von zehn"),
            "{text}"
        );
        assert!(text.contains("768") && text.contains("256"), "{text}");
    }
}

#[test]
fn moe_experts_learn_the_rule_with_the_seed_of_their_recipe() {
    moe_experts_learn_the_rule(17);
}

#[test]
fn moe_experts_learn_the_rule_with_other_seeds() {
    for seed in OTHER_SEEDS {
        moe_experts_learn_the_rule(seed);
    }
}

#[test]
fn moe_experts_learn_the_rule_with_more_seeds() {
    for seed in MORE_MOE_SEEDS {
        moe_experts_learn_the_rule(seed);
    }
}

/// A seed with which the four experts, added without the weights of a router, stay on the
/// plateau of waiting and guessing for the whole recipe.
#[test]
fn moe_experts_learn_the_rule_with_a_seed_that_stalls_without_the_router() {
    moe_experts_learn_the_rule(7777);
}

#[test]
fn no_shortcut_reaches_the_share_moe_experts_has_to_reach() {
    let template = template("moe-experts");
    let valid = template.sample_data("validation").unwrap();
    let last = valid.positions() - 1;
    let count = valid.len() as f64;
    // The best share of right answers at the last position of any rule that reads only the
    // tokens at `places`: for every combination of them, the answer most held-back examples
    // with that combination have. No such rule can do better on the held-back file.
    let best = |places: &[usize]| -> f64 {
        let mut answers: BTreeMap<Vec<i64>, BTreeMap<i64, usize>> = BTreeMap::new();
        for example in valid.examples() {
            let key = places.iter().map(|place| example.ids[*place]).collect();
            *answers
                .entry(key)
                .or_default()
                .entry(example.target[last])
                .or_default() += 1;
        }
        answers
            .values()
            .map(|counts| *counts.values().max().unwrap())
            .sum::<usize>() as f64
            / count
    };
    // The tokens are the context, the first number and the second number.
    for places in [&[][..], &[0], &[1, 2], &[0, 1], &[0, 2]] {
        let share = best(places);
        println!("moe-experts: reading the tokens {places:?} is right in at most {share:.4}");
        assert!(share < MOE_RIGHT_SHARE, "{places:?}: {share}");
    }
    assert_eq!(best(&[0, 1, 2]), 1.0);
}

#[test]
fn moe_experts_decide_only_at_the_last_position() {
    let template = template("moe-experts");
    let run = Run::new(&template);
    let last = run.valid.positions() - 1;
    // The first two answers are always "wait": waiting there for sure and splitting yes
    // and no evenly at the end gives ln(2)/3 without any decision, which the texts name.
    for data in [&run.train, &run.valid] {
        let waits = data.examples()[0].target[0];
        assert!(
            data.examples()
                .iter()
                .all(|example| example.target[..last].iter().all(|t| *t == waits))
        );
        // Every pair of numbers comes under both contexts, with opposite answers.
        let yes = data
            .examples()
            .iter()
            .filter(|example| example.target[last] == 1)
            .count();
        assert_eq!(yes * 2, data.len());
    }
    let no_decision = 2f64.ln() / 3.0;
    assert!((no_decision - 0.231).abs() < 0.001);
    for text in texts(&template, |t, l| t.learn(l).join(" ")) {
        assert!(text.contains("0.23") || text.contains("0,23"), "{text}");
    }
}
