//! The pairs, the reference and the steps of a run on preference pairs, against the engine
//! on the processor and a dataset imported into a project.

use super::*;
use easylabs_api::{
    Batch, CompileRequest, Engine, EngineError, EvalReport, PreferenceEvaluation, StepReport,
};
use easylabs_data::{ImportRequest, import_dataset, load_manifest};
use easylabs_engine::{BurnEngine, standard_registry};
use easylabs_ir::{
    BlockUse, DeviceChoice, Hardware, ParamValue, PreferenceSpec, SafetyProfile, VerifiedFile,
    Written,
};
use std::{
    f32::consts::LN_2,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
};

/// A project folder of its own for one test, removed when the test ends in any way.
struct Project(PathBuf);

impl Project {
    fn new(test: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let folder = std::env::temp_dir().join(format!(
            "easylabs-worker-preference-{test}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    /// Imports `text` as the split `train` of the dataset `name`, checked for `content`.
    fn import(&self, name: &str, text: &str, content: &Content) -> DatasetManifest {
        let format = match content {
            Content::Any if name == "text" => DatasetFormat::Text,
            _ => DatasetFormat::JsonLines,
        };
        let source = self.0.join(format!("{name}-source"));
        fs::write(&source, text).unwrap();
        import_dataset(
            &ImportRequest {
                source: &source,
                project: &self.0,
                name,
                split: "train",
                format,
                content,
            },
            &data_limits(&limits()),
            &mut |_| ControlFlow::Continue(()),
        )
        .unwrap()
        .manifest
    }

    fn pairs(&self, text: &str) -> DatasetManifest {
        self.import("pairs", text, &Content::Preferences)
    }

    fn load(&self, dataset: &DatasetManifest) -> Result<PairData, Halt> {
        self.load_with(dataset, &limits(), &mut ByteEncoder, None)
    }

    fn load_with(
        &self,
        dataset: &DatasetManifest,
        limits: &Limits,
        encoder: &mut dyn Encoder,
        start: Option<u32>,
    ) -> Result<PairData, Halt> {
        load_pairs(
            &PairSource {
                project: &self.0,
                dataset,
                split: "train",
                limits,
            },
            &mut TokenRules {
                encoder,
                start,
                vocabulary: 256,
                context: CONTEXT,
            },
            &mut going_on(),
        )
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const CONTEXT: usize = 16;

/// Eight pairs of different lengths: the chosen answer is in lower case.
const PAIRS: &str = r#"{"prompt":"a:","chosen":"one","rejected":"ONE!"}
{"prompt":"bb:","chosen":"two two","rejected":"TWO"}
{"prompt":"c","chosen":"x","rejected":"XX"}
{"prompt":"dd dd:","chosen":"four","rejected":"FOUR"}
{"prompt":"e:","chosen":"five five","rejected":"F"}
{"prompt":"ü:","chosen":"six","rejected":"SIX SIX"}
{"prompt":"g:","chosen":"seven","rejected":"SEVEN"}
{"prompt":"h","chosen":"eight","rejected":"EIGHT EIGHT"}
"#;

fn limits() -> Limits {
    SafetyProfile::Learning.limits(&Hardware { memory_mib: 16_384 })
}

fn going_on() -> impl FnMut() -> ControlFlow<()> {
    || ControlFlow::Continue(())
}

fn failed<T: std::fmt::Debug>(result: Result<T, Halt>) -> Failure {
    match result {
        Err(Halt::Failed(failure)) => failure,
        other => panic!("a failure was expected: {other:?}"),
    }
}

/// A small language model over bytes, with attention so that positions meet.
fn graph() -> Graph {
    let text = r#"{
      "schema_version": 1,
      "name": "byte-model",
      "nodes": [
        { "id": "ids", "block": "std.input_ids", "params": { "vocab": 256, "context": 16 } },
        { "id": "emb", "block": "std.embedding", "inputs": { "x": { "node": "ids", "port": "out" } },
          "params": { "vocab": 256, "width": 16 } },
        { "id": "pos", "block": "std.position", "inputs": { "x": { "node": "emb", "port": "out" } },
          "params": { "context": 16 } },
        { "id": "ln", "block": "std.layernorm", "inputs": { "x": { "node": "pos", "port": "out" } } },
        { "id": "attn", "block": "std.attention", "inputs": { "x": { "node": "ln", "port": "out" } },
          "params": { "heads": 2 } },
        { "id": "res", "block": "std.add", "inputs": { "a": { "node": "pos", "port": "out" },
          "b": { "node": "attn", "port": "out" } } },
        { "id": "out", "block": "std.head", "inputs": { "x": { "node": "res", "port": "out" } },
          "params": { "vocab": 256 } }
      ],
      "outputs": [ { "node": "out", "port": "out" } ]
    }"#;
    Graph::from_json(text.as_bytes()).unwrap()
}

/// A session of [`graph`] on the processor whose numbers come from `seed`, as a run on
/// pairs.
fn preferring(seed: u64) -> Box<dyn Session> {
    let block = |id: &str, params: &[(&str, ParamValue)]| BlockUse {
        id: id.into(),
        params: params
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect(),
    };
    let mut session = BurnEngine::new()
        .compile(&CompileRequest {
            graph: &graph(),
            registry: &standard_registry().unwrap(),
            limits: &limits(),
            batch: &preference_batch(),
            loss: &block("std.cross_entropy", &[]),
            optimizer: &block("std.adamw", &[]),
            schedule: &block("std.constant", &[("lr", ParamValue::Float(0.01))]),
            total_steps: 100,
            device: DeviceChoice::Cpu,
            seed,
        })
        .unwrap();
    session.prefer(&PreferenceSpec { beta: 0.5 }).unwrap();
    session
}

/// A session that counts how often a reference is computed and read.
struct Counting {
    inner: Box<dyn Session>,
    /// The sizes of the groups a reference was computed for.
    computed: Vec<usize>,
}

impl Counting {
    fn new(inner: Box<dyn Session>) -> Self {
        Self {
            inner,
            computed: Vec::new(),
        }
    }
}

impl Session for Counting {
    fn steps_done(&self) -> u64 {
        self.inner.steps_done()
    }
    fn train_step(&mut self, batch: &Batch) -> Result<StepReport, EngineError> {
        self.inner.train_step(batch)
    }
    fn eval(&mut self, batch: &Batch) -> Result<EvalReport, EngineError> {
        self.inner.eval(batch)
    }
    fn save(&self, path: &Path) -> Result<Written, EngineError> {
        self.inner.save(path)
    }
    fn load(&mut self, checkpoint: VerifiedFile) -> Result<(), EngineError> {
        self.inner.load(checkpoint)
    }
    fn preference_reference(
        &mut self,
        pairs: &[PreferencePair],
    ) -> Result<PreferenceReference, EngineError> {
        self.computed.push(pairs.len());
        self.inner.preference_reference(pairs)
    }
    fn train_preferences(
        &mut self,
        pairs: &[PreferencePair],
        reference: &PreferenceReference,
    ) -> Result<PreferenceStepReport, EngineError> {
        self.inner.train_preferences(pairs, reference)
    }
    fn eval_preferences(
        &mut self,
        pairs: &[PreferencePair],
        reference: Option<&PreferenceReference>,
    ) -> Result<PreferenceEvaluation, EngineError> {
        self.inner.eval_preferences(pairs, reference)
    }
    fn save_preference_reference(
        &self,
        reference: &PreferenceReference,
        path: &Path,
    ) -> Result<Written, EngineError> {
        self.inner.save_preference_reference(reference, path)
    }
    fn load_preference_reference(
        &self,
        reference: VerifiedFile,
    ) -> Result<PreferenceReference, EngineError> {
        self.inner.load_preference_reference(reference)
    }
}

const SEED: u64 = 17;
const BATCH: usize = 3;

/// The reference of a run that starts, written to `file`.
fn started(session: &mut dyn Session, data: &PairData, file: &Path) -> Reference {
    reference(
        session,
        data,
        BATCH,
        ReferenceSource::Compute(file),
        &limits(),
        &mut going_on(),
    )
    .unwrap()
}

/// The steps `from..to` of a run, as the bits of everything they report.
fn steps(
    session: &mut dyn Session,
    data: &PairData,
    reference: &Reference,
    from: u64,
    to: u64,
) -> Vec<(u64, u32, [u64; 4])> {
    (from..to)
        .map(|done| {
            let report = step(session, data, &reference.values, SEED, done, BATCH).unwrap();
            let measures = step_measures(&report).map(|(_, value)| value.to_bits());
            (report.step, report.loss.to_bits(), measures)
        })
        .collect()
}

fn verified(file: &Path) -> VerifiedFile {
    let max = limits().files.max_streamed_bytes;
    verify_file(file, &checksum(file, max).unwrap(), None, max).unwrap()
}

#[test]
fn pairs_are_read_in_the_order_of_the_file_and_every_byte_is_a_token() {
    let project = Project::new("order");
    let data = project.load(&project.pairs(PAIRS)).unwrap();
    assert_eq!(data.len(), 8);
    let all = data.pairs(&(0..8).collect::<Vec<_>>());
    let bytes = |text: &str| text.bytes().map(i64::from).collect::<Vec<_>>();
    for (pair, line) in all.iter().zip(PAIRS.lines()) {
        let expected: serde_json::Value = serde_json::from_str(line).unwrap();
        assert_eq!(pair.prompt, bytes(expected["prompt"].as_str().unwrap()));
        assert_eq!(pair.chosen, bytes(expected["chosen"].as_str().unwrap()));
        assert_eq!(pair.rejected, bytes(expected["rejected"].as_str().unwrap()));
    }
    // The letter ü is two bytes, so two tokens.
    assert_eq!(all[5].prompt, [0xC3, 0xBC, 0x3A]);
}

/// Encodes every text as one token per word, with a token for every word length.
struct WordLengths;

impl Encoder for WordLengths {
    fn encode(&mut self, text: &str) -> Result<Vec<u32>, EncodeFailure> {
        if text.contains('?') {
            return Err(EncodeFailure {
                code: "TEST-REFUSED",
                message: "a question".to_owned(),
            });
        }
        Ok(text
            .split_whitespace()
            .map(|word| u32::try_from(word.len()).unwrap())
            .collect())
    }
}

#[test]
fn the_start_token_of_a_tokenizer_stands_in_front_of_every_prompt() {
    let project = Project::new("start-token");
    let dataset = project.pairs("{\"prompt\":\"a bb\",\"chosen\":\"ccc\",\"rejected\":\"d\"}\n");
    let data = project
        .load_with(&dataset, &limits(), &mut WordLengths, Some(9))
        .unwrap();
    let pair = &data.pairs(&[0])[0];
    assert_eq!(pair.prompt, [9, 1, 2]);
    assert_eq!(pair.chosen, [3]);
    assert_eq!(pair.rejected, [1]);
    // Without one, the prompt is what the tokenizer gives.
    let data = project
        .load_with(&dataset, &limits(), &mut WordLengths, None)
        .unwrap();
    assert_eq!(data.pairs(&[0])[0].prompt, [1, 2]);
    // A start token the model does not know is refused.
    let refused = failed(project.load_with(&dataset, &limits(), &mut WordLengths, Some(256)));
    assert_eq!(refused.code, codes::PREFERENCE_DATA);
    assert!(refused.message.contains("token 256"), "{}", refused.message);
}

#[test]
fn a_pair_that_does_not_fit_the_model_is_refused_with_its_line_and_never_cut() {
    let good = "{\"prompt\":\"a\",\"chosen\":\"b\",\"rejected\":\"c\"}\n";
    // 17 tokens are the most: the last one is compared with, never read.
    let fits =
        format!("{good}{{\"prompt\":\"12345678\",\"chosen\":\"123456789\",\"rejected\":\"x\"}}\n");
    let project = Project::new("fits");
    assert_eq!(project.load(&project.pairs(&fits)).unwrap().len(), 2);
    for (test, chosen, rejected, answer) in [
        ("long-chosen", "1234567890", "x", "chosen answer"),
        ("long-rejected", "x", "1234567890", "rejected answer"),
    ] {
        let project = Project::new(test);
        let text = format!(
            "{good}{{\"prompt\":\"12345678\",\"chosen\":\"{chosen}\",\"rejected\":\"{rejected}\"}}\n"
        );
        let refused = failed(project.load(&project.pairs(&text)));
        assert_eq!(refused.code, codes::PREFERENCE_DATA);
        for part in ["line 2", answer, "18 tokens", "at most 17"] {
            assert!(
                refused.message.contains(part),
                "{part}: {}",
                refused.message
            );
        }
    }
    // Two answers that differ as text and are the same tokens prefer nothing.
    let project = Project::new("same-tokens");
    let dataset = project.pairs("{\"prompt\":\"a\",\"chosen\":\"bb\",\"rejected\":\"cc\"}\n");
    let refused = failed(project.load_with(&dataset, &limits(), &mut WordLengths, None));
    assert_eq!(refused.code, codes::PREFERENCE_DATA);
    assert!(
        refused.message.contains("same tokens"),
        "{}",
        refused.message
    );
    // What the tokenizer refuses keeps its line and its code.
    let project = Project::new("encoder");
    let dataset = project.pairs("{\"prompt\":\"a?\",\"chosen\":\"b\",\"rejected\":\"c c\"}\n");
    let refused = failed(project.load_with(&dataset, &limits(), &mut WordLengths, None));
    assert_eq!(refused.code, "EL-DATA-060");
    assert!(
        refused.message.contains("TEST-REFUSED"),
        "{}",
        refused.message
    );
}

#[test]
fn a_dataset_without_pairs_is_refused() {
    let project = Project::new("no-pairs");
    let text = project.import("text", "just text\n", &Content::Any);
    let refused = failed(project.load(&text));
    assert_eq!(refused.code, codes::PREFERENCE_DATA);
    assert!(
        refused.message.contains("no preference pairs"),
        "{}",
        refused.message
    );
    // JSON Lines with other fields: the reader names the line and the field.
    let lines = project.import("lines", "{\"text\":\"x\"}\n", &Content::Any);
    let refused = failed(project.load(&lines));
    assert_eq!(refused.code, "EL-DATA-106");
    assert!(refused.message.contains("prompt"), "{}", refused.message);
    // A split the dataset does not have.
    let mut pairs = project.pairs(PAIRS);
    pairs.splits[0].name = "other".to_owned();
    assert_eq!(failed(project.load(&pairs)).code, codes::PREFERENCE_DATA);
}

#[test]
fn only_the_file_the_run_recorded_is_read() {
    let project = Project::new("changed");
    let dataset = project.pairs(PAIRS);
    // The dataset in the project is another one than the run recorded.
    let mut recorded = dataset.clone();
    recorded.splits[0].sha256 = "0".repeat(64);
    let refused = failed(project.load(&recorded));
    assert_eq!(refused.code, codes::PREFERENCE_DATA);
    assert!(refused.message.contains("replaced"), "{}", refused.message);
    // One changed byte in the file of pairs.
    let file = project.file(&dataset.splits[0].file);
    fs::write(&file, PAIRS.replacen("one", "onf", 1)).unwrap();
    assert_eq!(failed(project.load(&dataset)).code, "EL-DATA-024");
    assert!(
        load_manifest(
            &DatasetRef {
                project: &project.0,
                name: "pairs"
            },
            &data_limits(&limits())
        )
        .is_ok()
    );
}

#[test]
fn very_many_and_very_long_pairs_are_refused_before_they_fill_the_memory() {
    let project = Project::new("memory");
    let mut small = limits();
    small.worker.memory_mib = 1;
    let share = memory_share(&small);
    assert_eq!(share, 128 * 1024);

    // More pairs than fit beside their reference.
    let most = data_limits(&small).max_entries;
    assert_eq!(most, share / BYTES_PER_PAIR);
    let lines = |count: u64| -> String {
        (0..count)
            .map(|n| format!("{{\"prompt\":\"{n}\",\"chosen\":\"a\",\"rejected\":\"b\"}}\n"))
            .collect()
    };
    let many = project.import("many", &lines(most + 1), &Content::Preferences);
    let refused = failed(project.load_with(&many, &small, &mut ByteEncoder, None));
    assert_eq!(refused.code, "EL-DATA-015");
    // As many pairs as the reader takes, but with tokens they do not fit any more.
    let full = project.import("full", &lines(most), &Content::Preferences);
    let refused = failed(project.load_with(&full, &small, &mut ByteEncoder, None));
    assert_eq!(refused.code, codes::MEMORY);
    assert!(refused.message.contains("1 MiB"), "{}", refused.message);
    // Three quarters of them fit.
    let fewer = project.import("fewer", &lines(most * 3 / 4), &Content::Preferences);
    let data = project
        .load_with(&fewer, &small, &mut ByteEncoder, None)
        .unwrap();
    assert_eq!(as_u64(data.len()), most * 3 / 4);

    // One line that is longer than its part of the share is never held.
    let long = format!(
        "{{\"prompt\":\"{}\",\"chosen\":\"a\",\"rejected\":\"b\"}}\n",
        "x".repeat(usize::try_from(share / LINE_SHARE).unwrap())
    );
    let long = project.import("long", &long, &Content::Preferences);
    let refused = failed(project.load_with(&long, &small, &mut ByteEncoder, None));
    assert_eq!(refused.code, "EL-DATA-016");

    // However much memory there is, the reference has to fit the header of its file.
    let mut large = limits();
    large.worker.memory_mib = u32::MAX;
    large.files.max_file_bytes = u64::MAX;
    assert_eq!(data_limits(&large).max_entries, MAX_PAIRS);
    const { assert!(MAX_PAIRS * 69 < 100_000_000) };
    data_limits(&large).check().unwrap();
}

#[test]
fn the_pairs_of_a_step_depend_on_the_seed_and_the_step_alone() {
    assert_eq!(step_positions(7, 3, 4, 100), step_positions(7, 3, 4, 100));
    assert_ne!(step_positions(7, 3, 4, 100), step_positions(7, 4, 4, 100));
    assert_ne!(step_positions(7, 3, 4, 100), step_positions(8, 3, 4, 100));
    let mut seen = [false; 8];
    for done in 0..50 {
        for position in step_positions(1, done, 3, 8) {
            seen[position] = true;
        }
    }
    assert_eq!(seen, [true; 8]);
}

#[test]
fn a_run_starts_at_exactly_ln_2_and_learns_to_prefer_the_chosen_answers() {
    let project = Project::new("learn");
    let data = project.load(&project.pairs(PAIRS)).unwrap();
    let mut session = preferring(1);
    let before = evaluate(session.as_mut(), &data, BATCH, &mut going_on()).unwrap();
    let reference = started(session.as_mut(), &data, &project.file(REFERENCE_FILE));
    let first = step(session.as_mut(), &data, &reference.values, SEED, 0, BATCH).unwrap();
    assert_eq!(first.loss.to_bits(), LN_2.to_bits());
    let measures = step_measures(&first);
    assert_eq!(
        measures.map(|(name, _)| name),
        [
            "chosen_share",
            "mean_margin",
            "reference_share",
            "reference_margin"
        ]
    );
    // Nothing has moved from the reference before the first step.
    assert_eq!([measures[2].1, measures[3].1], [0.0, 0.0]);
    let mut last = first;
    for done in 1..40 {
        last = step(
            session.as_mut(),
            &data,
            &reference.values,
            SEED,
            done,
            BATCH,
        )
        .unwrap();
    }
    assert!(last.loss < LN_2, "{}", last.loss);
    let after = evaluate(session.as_mut(), &data, BATCH, &mut going_on()).unwrap();
    assert_eq!(after.pairs, 8);
    assert!(
        after.chosen_share > before.chosen_share && after.mean_margin > before.mean_margin,
        "{before:?} {after:?}"
    );
    // Every pair has moved from the reference towards its chosen answer, which is what the loss
    // asks for. It does not ask that a long chosen answer gets likelier than a short rejected one.
    let all = data.pairs(&(0..data.len()).collect::<Vec<_>>());
    let judged = session
        .eval_preferences(&all, Some(&reference.values))
        .unwrap();
    assert_eq!(judged.reward.unwrap().accuracy, 1.0, "{judged:?}");
}

#[test]
fn a_run_that_was_interrupted_continues_bit_for_bit_with_the_reference_of_its_start() {
    let project = Project::new("resume");
    let data = project.load(&project.pairs(PAIRS)).unwrap();
    let saved = |session: &dyn Session, name: &str| {
        let file = project.file(name);
        session.save(&file).unwrap();
        fs::read(file).unwrap()
    };

    let mut whole = Counting::new(preferring(1));
    let reference_file = project.file(REFERENCE_FILE);
    let of_whole = started(&mut whole, &data, &reference_file);
    // Once over all pairs, in groups no larger than a step.
    assert_eq!(whole.computed, [3, 3, 2]);
    let mut reports = steps(&mut whole, &data, &of_whole, 0, 2);
    saved(&whole, "after-2");
    reports.extend(steps(&mut whole, &data, &of_whole, 2, 5));
    let end = saved(&whole, "whole");
    assert_eq!(whole.computed.len(), 3);

    let written = of_whole.saved.unwrap();
    assert_eq!(written.bytes, fs::metadata(&reference_file).unwrap().len());
    assert!(written.left_over.is_none());

    let mut resumed = Counting::new(preferring(1));
    resumed.load(verified(&project.file("after-2"))).unwrap();
    let source = ReferenceSource::Saved {
        file: &reference_file,
        sha256: &written.sha256,
    };
    let of_resumed = reference(
        &mut resumed,
        &data,
        BATCH,
        source,
        &limits(),
        &mut going_on(),
    )
    .unwrap();
    assert!(of_resumed.saved.is_none());
    assert_eq!(of_resumed.values, of_whole.values);
    let continued = steps(&mut resumed, &data, &of_resumed, 2, 5);
    assert_eq!(continued, reports[2..]);
    assert_eq!(saved(&resumed, "resumed"), end);
    // It was read, not computed.
    assert_eq!(resumed.computed, Vec::<usize>::new());

    // Computing it after a step is refused, and leaves no file behind.
    let again = project.file("again");
    let refused = failed(reference(
        &mut resumed,
        &data,
        BATCH,
        ReferenceSource::Compute(&again),
        &limits(),
        &mut going_on(),
    ));
    assert!(
        refused.message.contains("EL-ENGINE-507"),
        "{}",
        refused.message
    );
    assert!(!again.exists());
}

#[test]
fn a_reference_that_was_changed_or_belongs_elsewhere_is_refused() {
    let project = Project::new("reference");
    let data = project.load(&project.pairs(PAIRS)).unwrap();
    let file = project.file(REFERENCE_FILE);
    let mut session = preferring(1);
    let sha256 = started(session.as_mut(), &data, &file)
        .saved
        .unwrap()
        .sha256;
    let read = |session: &mut dyn Session, data: &PairData, file: &Path, sha256: &str| {
        reference(
            session,
            data,
            BATCH,
            ReferenceSource::Saved { file, sha256 },
            &limits(),
            &mut going_on(),
        )
    };
    read(session.as_mut(), &data, &file, &sha256).unwrap();

    // Every single changed byte is found by the checksum the log names.
    let bytes = fs::read(&file).unwrap();
    let broken = project.file("broken");
    for index in [0, bytes.len() / 2, bytes.len() - 1] {
        let mut changed = bytes.clone();
        changed[index] ^= 1;
        fs::write(&broken, changed).unwrap();
        let refused = failed(read(session.as_mut(), &data, &broken, &sha256));
        assert!(
            refused.message.contains("SHA-256") && refused.code.starts_with("EL-IR-"),
            "{index}: {refused:?}"
        );
    }
    // A missing file is a failure, never a reason to compute the reference again.
    let mut counting = Counting::new(preferring(1));
    failed(read(&mut counting, &data, &project.file("none"), &sha256));
    assert!(counting.computed.is_empty());

    // Another start: the reference of another model.
    let refused = failed(read(preferring(2).as_mut(), &data, &file, &sha256));
    assert!(
        refused.message.contains("EL-ENGINE-514"),
        "{}",
        refused.message
    );
    // The same model, other pairs; and the same pairs without the last one.
    let changed = PAIRS.replacen("one", "onf", 1);
    let shorter: String = PAIRS.lines().take(7).map(|l| format!("{l}\n")).collect();
    for (name, text) in [("changed", changed), ("shorter", shorter)] {
        let other = project.import(name, &text, &Content::Preferences);
        let other = project.load(&other).unwrap();
        let refused = failed(read(session.as_mut(), &other, &file, &sha256));
        assert_eq!(refused.code, codes::PREFERENCE_DATA, "{name}");
    }
}

#[test]
fn the_reference_file_names_nothing_of_the_machine() {
    let project = Project::new("private");
    let data = project.load(&project.pairs(PAIRS)).unwrap();
    let file = project.file(REFERENCE_FILE);
    started(preferring(1).as_mut(), &data, &file);
    let bytes = fs::read(&file).unwrap();
    let holds = |text: &str| {
        bytes
            .windows(text.len())
            .any(|part| part == text.as_bytes())
    };
    assert!(holds("easylabs-preference-reference"));
    assert!(!holds(&project.0.file_name().unwrap().to_string_lossy()));
    for name in ["USERNAME", "USER", "USERPROFILE", "HOME", "COMPUTERNAME"] {
        if let Ok(value) = std::env::var(name)
            && value.len() > 3
        {
            assert!(!holds(&value), "{name}");
        }
    }
}

#[test]
fn an_evaluation_changes_nothing_and_does_not_depend_on_its_groups() {
    let project = Project::new("evaluate");
    let data = project.load(&project.pairs(PAIRS)).unwrap();
    let mut session = preferring(1);
    let mut other = preferring(1);
    let of_session = started(session.as_mut(), &data, &project.file("one"));
    let of_other = started(other.as_mut(), &data, &project.file("two"));
    let first = steps(session.as_mut(), &data, &of_session, 0, 3);
    assert_eq!(steps(other.as_mut(), &data, &of_other, 0, 3), first);
    let judged = evaluate(session.as_mut(), &data, 3, &mut going_on()).unwrap();
    for groups in [1, 8, 20] {
        let again = evaluate(session.as_mut(), &data, groups, &mut going_on()).unwrap();
        assert_eq!(again, judged, "{groups}");
    }
    // The run goes on as the one that was not evaluated.
    assert_eq!(
        steps(session.as_mut(), &data, &of_session, 3, 5),
        steps(other.as_mut(), &data, &of_other, 3, 5)
    );
    // The same numbers as one evaluation of the engine over all pairs.
    let mut fresh = preferring(1);
    let judged = evaluate(fresh.as_mut(), &data, 3, &mut going_on()).unwrap();
    let whole = fresh
        .eval_preferences(&data.pairs(&(0..8).collect::<Vec<_>>()), None)
        .unwrap();
    assert_eq!(judged.chosen_share, whole.measures.preferred);
    assert_eq!(judged.mean_margin, whole.measures.mean_margin);
    assert_eq!(
        judged.held_out_measures(),
        [
            ("held_out_chosen_share", judged.chosen_share),
            ("held_out_mean_margin", judged.mean_margin)
        ]
    );
}

#[test]
fn every_long_computation_can_be_stopped_and_leaves_nothing_behind() {
    let project = Project::new("cancel");
    let dataset = project.pairs(PAIRS);
    let data = project.load(&dataset).unwrap();
    let mut session = preferring(1);
    let file = project.file(REFERENCE_FILE);
    // Stops at the second call: in the middle of the pairs, not before them.
    let stopping = || {
        let mut calls = 0;
        move || {
            calls += 1;
            if calls > 1 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        }
    };
    let stopped = reference(
        session.as_mut(),
        &data,
        BATCH,
        ReferenceSource::Compute(&file),
        &limits(),
        &mut stopping(),
    );
    assert!(matches!(stopped, Err(Halt::Cancelled)));
    assert!(!file.exists());
    let stopped = evaluate(session.as_mut(), &data, BATCH, &mut stopping());
    assert!(matches!(stopped, Err(Halt::Cancelled)));
    let stopped = load_pairs(
        &PairSource {
            project: &project.0,
            dataset: &dataset,
            split: "train",
            limits: &limits(),
        },
        &mut TokenRules {
            encoder: &mut ByteEncoder,
            start: None,
            vocabulary: 256,
            context: CONTEXT,
        },
        &mut stopping(),
    );
    assert!(matches!(stopped, Err(Halt::Cancelled)));
    // The session is as it was: the run starts at ln 2 all the same.
    let reference = started(session.as_mut(), &data, &file);
    let first = step(session.as_mut(), &data, &reference.values, SEED, 0, BATCH).unwrap();
    assert_eq!(first.loss.to_bits(), LN_2.to_bits());
}

#[test]
fn a_graph_with_a_router_is_refused_with_its_node() {
    assert!(check_graph(&graph()).is_ok());
    let mut routed = graph();
    let mut node = routed.nodes[1].clone();
    node.id = "router".into();
    node.block = ROUTER.into();
    routed.nodes.push(node);
    let refused = check_graph(&routed).unwrap_err();
    assert_eq!(refused.code, codes::PREFERENCE_GRAPH);
    assert_eq!(refused.node.unwrap().as_str(), "router");
    // The name is the one the engine registers.
    let registry = standard_registry().unwrap();
    assert!(registry.get(&ROUTER.into()).is_some());
}
