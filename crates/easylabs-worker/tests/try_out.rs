//! Trying a run out with the real worker through the core, for every template: the answer
//! belongs to the input and the checkpoint, it is the same every time, its probabilities are
//! those an evaluation computes with, and the run folder stays as it was.

mod common;

use common::{JOB_LIMIT, Lab, finish};
use easylabs_api::{CompileRequest, PortTypes, TARGET};
use easylabs_core::{
    EvaluateOptions, JobEnd, JobHandle, JobMessage, TryOutInput, TryOutModel, TryOutOptions,
    TryOutOutput, TryOutReason, TryOutSettings,
};
use easylabs_engine::{STANDARD_BLOCKS_REVISION, checkpoint_identity, standard_registry};
use easylabs_ir::{
    DType, DatasetFormat, DatasetManifest, DatasetSplit, Dim, Graph, Hardware, JsonFile, Recipe,
    SCHEMA_VERSION, SafetyProfile, TensorType, fingerprint,
};
use std::{collections::BTreeMap, fs, path::Path, time::Instant};

/// How far the loss of an answer may be from that of an evaluation: both compute with
/// 32-bit numbers, in batches of another size.
const TOLERANCE: f64 = 1e-4;

/// A lab from `template` with a run of its recipe that stopped after three steps and wrote a
/// checkpoint after each.
struct Tried {
    lab: Lab,
    recipe: Recipe,
    run: String,
    model: TryOutModel,
}

impl Tried {
    fn new(name: &str, template: &str) -> Self {
        let lab = Lab::from_template(name, template);
        let mut recipe = lab.recipe("recipes/default.json");
        recipe.checkpoint_every = 1;
        let job = lab.start(&recipe, Some(3));
        assert_eq!(finish(&job).1, JobEnd::Cancelled);
        let run = job.run_id().to_owned();
        let model = lab.core.try_out_model(&lab.project, &run).unwrap();
        Self {
            lab,
            recipe,
            run,
            model,
        }
    }

    fn start(&self, options: &TryOutOptions) -> JobHandle {
        self.lab
            .core
            .try_out(&self.lab.project, &self.run, options)
            .unwrap()
    }

    /// The whole answer to `options`, without its end.
    fn answer(&self, options: &TryOutOptions) -> (Vec<TryOutOutput>, TryOutReason) {
        let (mut pieces, end) = follow(&self.start(options));
        assert_eq!(end, JobEnd::Finished, "{pieces:?}");
        let Some(TryOutOutput::End { reason }) = pieces.pop() else {
            panic!("the answer has no end");
        };
        (pieces, reason)
    }

    /// Makes the checkpoint `name` one that the revision `written` of the built-in blocks
    /// wrote, also one that is still to come: its header carries the identity that revision
    /// gives the run, and the log of the run records the checksum of the file.
    fn rewrite(&self, name: &str, written: u32) {
        let folder = self.lab.run_path(&self.run);
        let graph = Graph::from_json(&fs::read(folder.join("graph.json")).unwrap()).unwrap();
        let registry = standard_registry().unwrap();
        let limits = SafetyProfile::Learning.limits(&Hardware { memory_mib: 16_384 });
        // The sequences of the templates are as long as the model reads.
        let rows = usize::try_from(self.recipe.batch).unwrap();
        let tokens = TensorType {
            dtype: DType::I64,
            shape: vec![Dim::Fixed(rows), Dim::Fixed(self.model.context)],
        };
        let batch = PortTypes::from([
            ("ids".to_owned(), tokens.clone()),
            (TARGET.to_owned(), tokens),
        ]);
        let request = CompileRequest {
            graph: &graph,
            registry: &registry,
            limits: &limits,
            batch: &batch,
            loss: &self.recipe.loss,
            optimizer: &self.recipe.optimizer,
            schedule: &self.recipe.schedule,
            total_steps: self.recipe.steps,
            device: self.recipe.device,
            seed: self.recipe.seed,
        };
        let own = checkpoint_identity(&request, STANDARD_BLOCKS_REVISION).unwrap();
        let earlier = checkpoint_identity(&request, written).unwrap();
        let file = folder.join(name);
        let mut bytes = fs::read(&file).unwrap();
        let recorded = fingerprint(&bytes);
        let place = bytes
            .windows(own.len())
            .position(|part| part == own.as_bytes())
            .expect("the header holds the identity of the run");
        bytes[place..place + own.len()].copy_from_slice(earlier.as_bytes());
        fs::write(&file, &bytes).unwrap();
        let log = folder.join("events.jsonl");
        let text = fs::read_to_string(&log).unwrap();
        assert!(text.contains(&recorded), "the log records the checkpoint");
        fs::write(&log, text.replace(&recorded, &fingerprint(&bytes))).unwrap();
    }

    /// The code of the refusal of `options`.
    fn refusal(&self, options: &TryOutOptions) -> String {
        let core = &self.lab.core;
        let error = core
            .try_out(&self.lab.project, &self.run, options)
            .unwrap_err();
        error.code().to_owned()
    }

    /// The entries of an input for the model, each one token, and what stands between them.
    fn entries(&self, input: &str) -> (Vec<String>, &'static str) {
        match &self.model.input {
            TryOutInput::Text | TryOutInput::Characters { .. } => (
                input
                    .chars()
                    .map(|character| character.to_string())
                    .collect(),
                "",
            ),
            TryOutInput::Names { .. } | TryOutInput::Numbers { .. } => {
                (input.split_whitespace().map(str::to_owned).collect(), " ")
            }
        }
    }

    /// The token id of `entry`.
    fn id(&self, entry: &str) -> u32 {
        let place = match &self.model.input {
            TryOutInput::Text => entry.bytes().next().map(usize::from),
            TryOutInput::Characters { known } | TryOutInput::Names { known } => {
                known.iter().position(|one| one == entry)
            }
            TryOutInput::Numbers { .. } => entry.parse().ok(),
        };
        u32::try_from(place.unwrap()).unwrap()
    }

    /// A sequence with the answer the model gives at every position of it.
    fn sequence(&self) -> Sequence {
        if self.model.classes.is_empty() {
            self.continued()
        } else {
            self.classified()
        }
    }

    /// The first token of an example and what the model writes after it, up to the length
    /// the model reads.
    fn continued(&self) -> Sequence {
        let (entries, _) = self.entries(&self.model.examples[0].input);
        let mut sequence = Sequence {
            ids: vec![self.id(&entries[0])],
            target: Vec::new(),
            loss: 0.0,
        };
        let length = u32::try_from(self.model.context).unwrap();
        let (pieces, reason) = self.answer(&order(&entries[0], length));
        assert_eq!(reason, TryOutReason::Length);
        assert_eq!(pieces.len(), self.model.context);
        for piece in &pieces {
            let TryOutOutput::Token { chosen, best, .. } = piece else {
                panic!("{piece:?}");
            };
            // The default settings take the likeliest token.
            assert_eq!(chosen, &best[0]);
            sequence.ids.push(chosen.id);
            sequence.add(chosen.id, chosen.probability);
        }
        sequence.ids.pop();
        sequence
    }

    /// An example, and the likeliest class after every token of it.
    fn classified(&self) -> Sequence {
        let (entries, between) = self.entries(&self.model.examples[0].input);
        let mut sequence = Sequence {
            ids: entries.iter().map(|entry| self.id(entry)).collect(),
            target: Vec::new(),
            loss: 0.0,
        };
        for end in 1..=entries.len() {
            let (pieces, reason) = self.answer(&order(&entries[..end].join(between), 1));
            assert_eq!(reason, TryOutReason::Answered);
            let [TryOutOutput::Classes { count, best }] = pieces.as_slice() else {
                panic!("{pieces:?}");
            };
            assert_eq!(usize::try_from(*count).unwrap(), self.model.classes.len());
            assert_eq!(best.len(), self.model.classes.len());
            let whole: f64 = best.iter().map(|class| class.probability).sum();
            assert!((whole - 1.0).abs() < TOLERANCE, "{best:?}");
            for class in best {
                let place = usize::try_from(class.id).unwrap();
                assert_eq!(class.name, self.model.classes[place]);
            }
            sequence.add(best[0].id, best[0].probability);
        }
        sequence
    }

    /// The loss an evaluation gives for a dataset that holds `sequence` as often as a batch
    /// of the recipe has rows.
    fn evaluated(&self, sequence: &Sequence) -> f64 {
        let (format, one) = if self.model.input == TryOutInput::Text {
            // Plain text is cut into pieces of the length the model reads and one byte more.
            let last = sequence.target.last();
            let bytes = sequence.ids.iter().chain(last);
            let bytes = bytes.map(|id| u8::try_from(*id).unwrap()).collect();
            (DatasetFormat::Text, bytes)
        } else {
            let line = format!(
                "{{\"ids\":{:?},\"target\":{:?}}}\n",
                sequence.ids, sequence.target
            );
            (DatasetFormat::JsonLines, line.into_bytes())
        };
        let bytes = one.repeat(usize::try_from(self.recipe.batch).unwrap());
        self.lab.write("data/again/rows", &bytes);
        let dataset = DatasetManifest {
            schema_version: SCHEMA_VERSION,
            name: "again".to_owned(),
            title: None,
            format,
            vocabulary: Vec::new(),
            classes: Vec::new(),
            splits: vec![DatasetSplit {
                name: "again".to_owned(),
                file: "data/again/rows".to_owned(),
                sha256: fingerprint(&bytes),
                bytes: u64::try_from(bytes.len()).unwrap(),
            }],
        };
        self.lab
            .write("data/again.json", &dataset.to_json().unwrap());
        let options = EvaluateOptions {
            step: None,
            dataset: Some("data/again.json".to_owned()),
            split: "again".to_owned(),
        };
        let core = &self.lab.core;
        let report = core
            .evaluate_run(&self.lab.project, &self.run, &options)
            .unwrap();
        assert_eq!(report.batches, 1);
        assert_eq!(report.correct, Some(report.positions), "{report:?}");
        report.loss
    }
}

/// A sequence with the likeliest answer at each position.
struct Sequence {
    ids: Vec<u32>,
    target: Vec<u32>,
    /// The mean of the negative logarithms of the probabilities of the targets.
    loss: f64,
}

impl Sequence {
    fn add(&mut self, target: u32, probability: f64) {
        let before = self.target.len() as f64;
        self.target.push(target);
        self.loss = (self.loss * before - probability.ln()) / (before + 1.0);
    }
}

/// Every piece of the answer of `job` from now on, and how it ended.
fn follow(job: &JobHandle) -> (Vec<TryOutOutput>, JobEnd) {
    let deadline = Instant::now() + JOB_LIMIT;
    let mut pieces = Vec::new();
    loop {
        match job.next(deadline.saturating_duration_since(Instant::now())) {
            Some(JobMessage::Output(piece)) => pieces.push(piece),
            Some(JobMessage::Ended(end)) => return (pieces, end),
            other => panic!("unexpected: {other:?}"),
        }
    }
}

/// An order for an answer of `length` tokens to `input`, with the fixed settings.
fn order(input: &str, length: u32) -> TryOutOptions {
    TryOutOptions {
        settings: TryOutSettings {
            length,
            ..TryOutSettings::default()
        },
        ..TryOutOptions::input(input)
    }
}

/// Every file below `folder` with its bytes.
fn files(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut open = vec![folder.to_owned()];
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else {
                found.insert(path.display().to_string(), fs::read(&path).unwrap());
            }
        }
    }
    found
}

/// Trains a run of `template` for three steps and tries it out.
fn is_tried_out(template: &str, input: &TryOutInput, classes: &[&str]) {
    let tried = Tried::new(&format!("try-{template}"), template);
    let model = &tried.model;
    match (&model.input, input) {
        // The dataset of the template names its tokens; how many there are is its own.
        (TryOutInput::Characters { known }, TryOutInput::Characters { .. })
        | (TryOutInput::Names { known }, TryOutInput::Names { .. }) => assert!(!known.is_empty()),
        (found, expected) => assert_eq!(found, expected),
    }
    let names: Vec<&str> = model.classes.iter().map(|name| name.en.as_str()).collect();
    assert_eq!(names, classes);
    let steps: Vec<u64> = model.checkpoints.iter().map(|one| one.step).collect();
    assert_eq!(steps, [1, 2, 3]);
    let example = &model.examples[0].input;
    let run_folder = tried.lab.run_path(&tried.run);
    let before = files(&run_folder);

    // The same input and checkpoint give the same answer, another checkpoint another one.
    let last = order(example, 8);
    let first = TryOutOptions {
        checkpoint: Some(model.checkpoints[0].name.clone()),
        ..last.clone()
    };
    let answer = tried.answer(&last);
    assert_eq!(answer, tried.answer(&last));
    assert_ne!(answer, tried.answer(&first));

    // The probabilities are those an evaluation of the same sequence computes with.
    let sequence = tried.sequence();
    let evaluated = tried.evaluated(&sequence);
    assert!(
        (sequence.loss - evaluated).abs() < TOLERANCE,
        "the answers give {}, the evaluation {evaluated}",
        sequence.loss
    );

    // What the model cannot read is refused.
    assert_eq!(tried.refusal(&order("", 8)), "EL-CORE-141");
    let long = vec![tried.entries(example).0[0].clone(); model.context + 1];
    let long = long.join(tried.entries(example).1);
    assert_eq!(tried.refusal(&order(&long, 8)), "EL-CORE-143");
    if model.input != TryOutInput::Text {
        assert_eq!(tried.refusal(&order("\u{20ac}", 8)), "EL-CORE-142");
    }
    assert_eq!(files(&run_folder), before);
}

fn characters() -> TryOutInput {
    TryOutInput::Characters { known: Vec::new() }
}

#[test]
fn a_run_of_the_template_simple_sentences_continues_text() {
    is_tried_out("simple-sentences", &TryOutInput::Text, &[]);
}

#[test]
fn a_run_of_the_template_tiny_bytes_continues_text() {
    is_tried_out("tiny-bytes", &TryOutInput::Text, &[]);
}

#[test]
fn a_run_of_the_template_char_lm_continues_text_of_its_characters() {
    is_tried_out("char-lm", &characters(), &[]);
}

#[test]
fn a_run_of_the_template_tiny_mlp_names_the_next_character() {
    is_tried_out("tiny-mlp", &characters(), &[]);
}

#[test]
fn a_run_of_the_template_tiny_transformer_names_the_next_character() {
    is_tried_out("tiny-transformer", &characters(), &[]);
}

#[test]
fn a_run_of_the_template_moe_experts_names_a_class() {
    let names = TryOutInput::Names { known: Vec::new() };
    is_tried_out("moe-experts", &names, &["no", "yes", "wait"]);
}

#[test]
fn a_run_of_the_template_signal_classifier_names_a_class() {
    is_tried_out("signal-classifier", &characters(), &["no", "yes"]);
}

/// A checkpoint of an earlier revision of the built-in blocks still answers, and the answer
/// begins with both revisions; that of any other checkpoint names none.
#[test]
fn a_checkpoint_of_an_earlier_revision_answers_and_says_so_first() {
    for template in ["tiny-bytes", "moe-experts"] {
        let tried = Tried::new(&format!("try-earlier-{template}"), template);
        let name = tried.model.checkpoints[0].name.clone();
        let last = order(&tried.model.examples[0].input, 4);
        let first = TryOutOptions {
            checkpoint: Some(name.clone()),
            ..last.clone()
        };
        let before = tried.answer(&first).0;
        let is_note = |piece: &TryOutOutput| {
            matches!(
                piece,
                TryOutOutput::EarlierBlocks { .. } | TryOutOutput::UnknownBlocks { .. }
            )
        };
        assert!(!before.iter().any(is_note), "{template}: {before:?}");
        tried.rewrite(&name, STANDARD_BLOCKS_REVISION - 1);
        let (pieces, _) = tried.answer(&first);
        let Some((note, answer)) = pieces.split_first() else {
            panic!("{template}: there is no answer");
        };
        assert_eq!(
            *note,
            TryOutOutput::EarlierBlocks {
                written: STANDARD_BLOCKS_REVISION - 1,
                current: STANDARD_BLOCKS_REVISION,
            }
        );
        assert_eq!(answer, before, "{template}");
        let (others, _) = tried.answer(&last);
        assert!(!others.iter().any(is_note), "{template}: {others:?}");
    }
}

/// A checkpoint that a later revision of the built-in blocks wrote answers as well. This
/// version cannot tell which revision that was, and says so.
#[test]
fn a_checkpoint_of_a_later_revision_answers_and_says_that_its_origin_is_unknown() {
    let tried = Tried::new("try-later", "tiny-bytes");
    let options = order(&tried.model.examples[0].input, 4);
    let (before, _) = tried.answer(&options);
    let name = tried.model.checkpoints.last().unwrap().name.clone();
    tried.rewrite(&name, STANDARD_BLOCKS_REVISION + 1);
    let (pieces, _) = tried.answer(&options);
    let Some((note, answer)) = pieces.split_first() else {
        panic!("there is no answer");
    };
    let current = STANDARD_BLOCKS_REVISION;
    assert_eq!(*note, TryOutOutput::UnknownBlocks { current });
    assert_eq!(answer, before);
}

#[test]
fn a_drawn_answer_is_the_same_for_the_same_seed_and_another_for_another() {
    let tried = Tried::new("try-seed", "char-lm");
    let drawn = |seed: u64| {
        tried.answer(&TryOutOptions {
            settings: TryOutSettings {
                temperature: 1.0,
                length: 32,
                seed,
                ..TryOutSettings::default()
            },
            ..TryOutOptions::input("a")
        })
    };
    assert_eq!(drawn(5), drawn(5));
    assert_ne!(drawn(5), drawn(6));
}

#[test]
fn an_answer_is_cancelled_in_the_middle_and_nothing_is_left_behind() {
    let tried = Tried::new("try-stop", "tiny-bytes");
    let before = files(&tried.lab.project.folder);
    let job = tried.start(&order("The", 2_048));
    let first = job.next(JOB_LIMIT);
    assert!(
        matches!(
            first,
            Some(JobMessage::Output(TryOutOutput::Token { index: 0, .. }))
        ),
        "{first:?}"
    );
    job.cancel();
    let (pieces, end) = follow(&job);
    assert_eq!(end, JobEnd::Cancelled);
    assert!(pieces.len() < 2_047, "{}", pieces.len());
    assert!(
        !pieces
            .iter()
            .any(|piece| matches!(piece, TryOutOutput::End { .. }))
    );
    assert_eq!(files(&tried.lab.project.folder), before);
}
