//! What the window needs of the files of a project beyond the command line: a project made
//! with its language and profile, graph files, variants of blocks and datasets. None of it
//! needs a worker.

mod common;

use common::{Scratch, config, no_worker};
use easylabs_core::{
    Core, GraphWrite, HeldOut, HoldOut, ORIGIN_SUFFIX, ProjectRequest, SplitState,
    project_blocks::BlockFile,
};
use easylabs_ir::{BlockId, Graph, Language, ProjectFile, ProjectTrust, SafetyProfile, TomlFile};
use std::{fs, ops::ControlFlow};

fn core(scratch: &Scratch, settings: &str) -> Core {
    Core::new(config(&scratch.path(settings), no_worker()))
}

fn request(folder: std::path::PathBuf) -> ProjectRequest {
    ProjectRequest {
        folder,
        name: "Labor".to_owned(),
        template: "tiny-bytes".to_owned(),
        language: Language::De,
        profile: SafetyProfile::Standard,
        asks_for: SafetyProfile::Standard,
    }
}

#[test]
fn a_project_is_made_with_the_language_and_profile_the_user_chose() {
    let scratch = Scratch::new("made-as");
    let core = core(&scratch, "settings");
    let folder = scratch.path("lab");
    let project = core.create_project_as(&request(folder.clone())).unwrap();
    assert_eq!(project.file.name, "Labor");
    assert_eq!(project.file.language, Language::De);
    assert_eq!(project.file.safety_profile.wish(), SafetyProfile::Standard);
    assert_eq!(
        project.trust,
        ProjectTrust::Approved {
            up_to: SafetyProfile::Standard
        }
    );
    assert_eq!(project.effective.profile(), Some(SafetyProfile::Standard));
    let file = ProjectFile::load(&folder.join("easylabs.toml"), 64 * 1024).unwrap();
    assert_eq!(file.language, Language::De);
    assert_eq!(project.graphs, ["graphs/main.json"]);
}

#[test]
fn making_a_project_replaces_nothing_and_leaves_nothing_when_refused() {
    let scratch = Scratch::new("made-as-refused");
    let core = core(&scratch, "settings");
    let full = scratch.path("full");
    fs::create_dir_all(&full).unwrap();
    fs::write(full.join("notes.txt"), b"mine").unwrap();
    let error = core.create_project_as(&request(full.clone())).unwrap_err();
    assert_eq!(error.code(), "EL-CORE-003", "{error}");
    assert_eq!(fs::read(full.join("notes.txt")).unwrap(), b"mine");
    assert_eq!(fs::read_dir(&full).unwrap().count(), 1);
    // A message names the chosen folder by its last part, never the folders above it.
    assert!(
        !error.to_string().contains(&*scratch.root.to_string_lossy()),
        "{error}"
    );

    let mut unknown = request(scratch.path("new"));
    unknown.template = "giant".to_owned();
    let error = core.create_project_as(&unknown).unwrap_err();
    assert_eq!(error.code(), "EL-CORE-004", "{error}");
    assert!(!scratch.path("new").exists());

    // An empty folder the user made stays, also when making the project fails.
    let empty = scratch.path("empty");
    fs::create_dir_all(&empty).unwrap();
    let mut wrong = request(empty.clone());
    wrong.name = "bad\u{7}name".to_owned();
    assert!(core.create_project_as(&wrong).is_err());
    assert!(empty.is_dir());
    assert_eq!(fs::read_dir(&empty).unwrap().count(), 0);

    // Every folder the call made is removed again, not only the innermost one.
    let mut deep = request(scratch.path("outer").join("middle").join("lab"));
    deep.name = "bad\u{7}name".to_owned();
    assert!(core.create_project_as(&deep).is_err());
    assert!(!scratch.path("outer").exists());
}

#[test]
fn the_origin_of_a_variant_is_read_with_the_limits_of_the_folder_as_it_is_now() {
    let scratch = Scratch::new("origin-limits");
    let core = core(&scratch, "settings");
    let folder = scratch.path("lab");
    let project = project_in(&core, &folder, SafetyProfile::Learning);
    write_block(&folder, "double");
    let project = core.open_project(&project.folder).unwrap();
    let made = core
        .create_variant(&project, &BlockId::new("double"))
        .unwrap();
    let origin = folder.join(format!("{}{ORIGIN_SUFFIX}", made.file));
    let mut text = fs::read_to_string(&origin).unwrap();
    let most = usize::try_from(project.limits.files.max_file_bytes).unwrap();
    text.push_str(&format!("# {}\n", "x".repeat(most)));
    fs::write(&origin, text).unwrap();
    // A value of the caller with freer limits than the folder has grants nothing.
    let mut freer = project.clone();
    freer.limits = SafetyProfile::Free.limits(&easylabs_ir::Hardware { memory_mib: 8_192 });
    assert!(core.variant_origin(&freer, &made.block).is_err());
}

#[test]
fn a_graph_is_read_saved_new_and_replaced_only_on_purpose() {
    let scratch = Scratch::new("graphs");
    let core = core(&scratch, "settings");
    let folder = scratch.path("lab");
    let project = core.create_project(&folder, "lab", "tiny-bytes").unwrap();
    let graph = core.load_graph(&project, "graphs/main.json").unwrap();
    assert_eq!(graph.nodes.len(), 6);

    core.save_graph(&project, "graphs/copy.json", &graph, GraphWrite::New)
        .unwrap();
    let saved = Graph::from_json(&fs::read(folder.join("graphs/copy.json")).unwrap()).unwrap();
    assert_eq!(saved, graph);
    let before = fs::read(folder.join("graphs/copy.json")).unwrap();

    let mut smaller = graph.clone();
    smaller.name = "smaller".to_owned();
    let error = core
        .save_graph(&project, "graphs/copy.json", &smaller, GraphWrite::New)
        .unwrap_err();
    assert_eq!(error.code(), "EL-CORE-008", "{error}");
    assert_eq!(fs::read(folder.join("graphs/copy.json")).unwrap(), before);

    core.save_graph(&project, "graphs/copy.json", &smaller, GraphWrite::Replace)
        .unwrap();
    assert_eq!(
        core.load_graph(&project, "graphs/copy.json").unwrap().name,
        "smaller"
    );
    assert_eq!(
        core.open_project(&folder).unwrap().graphs,
        ["graphs/copy.json", "graphs/main.json"]
    );
}

#[test]
fn a_graph_path_outside_the_graphs_folder_is_refused() {
    let scratch = Scratch::new("graph-paths");
    let core = core(&scratch, "settings");
    let folder = scratch.path("lab");
    let project = core.create_project(&folder, "lab", "tiny-bytes").unwrap();
    let graph = core.load_graph(&project, "graphs/main.json").unwrap();
    for path in [
        "../outside.json",
        "graphs/../easylabs.toml",
        "recipes/default.json",
        "graphs/sub/x.json",
        "graphs/x.txt",
        "graphs/CON.json",
        "C:/x.json",
    ] {
        let error = core
            .save_graph(&project, path, &graph, GraphWrite::Replace)
            .unwrap_err();
        assert_eq!(error.code(), "EL-CORE-022", "{path}: {error}");
        let error = core.load_graph(&project, path).unwrap_err();
        assert_eq!(error.code(), "EL-CORE-022", "{path}: {error}");
    }
    assert!(!scratch.path("outside.json").exists());
    assert_eq!(fs::read_dir(folder.join("graphs")).unwrap().count(), 1);
}

/// The longest message the core passes on, in bytes.
const SHOWN_BYTES: usize = 8_192;

#[test]
fn an_error_with_graphs_and_variants_is_bounded_like_every_error_of_the_core() {
    let scratch = Scratch::new("bounded");
    let core = core(&scratch, "settings");
    let folder = scratch.path("lab");
    let project = core.create_project(&folder, "lab", "tiny-bytes").unwrap();
    let graph = core.load_graph(&project, "graphs/main.json").unwrap();
    let long = "\u{202e}x".repeat(10_000);
    let path = format!("graphs/{long}.json");
    let block = BlockId::new(long.clone());
    let errors = [
        core.load_graph(&project, &path).unwrap_err(),
        core.save_graph(&project, &path, &graph, GraphWrite::New)
            .unwrap_err(),
        core.create_variant(&project, &block).unwrap_err(),
        core.discard_variant(&project, &block).unwrap_err(),
    ];
    for error in errors {
        let message = error.to_string();
        assert!(message.len() <= SHOWN_BYTES, "{} bytes", message.len());
        assert!(!message.contains('\u{202e}'), "{message}");
        assert!(error.code().starts_with("EL-"), "{}", error.code());
    }
}

#[test]
fn a_folder_open_for_reading_only_is_never_changed() {
    let scratch = Scratch::new("read-only-files");
    let maker = core(&scratch, "maker");
    let folder = scratch.path("lab");
    maker.create_project(&folder, "lab", "tiny-bytes").unwrap();
    write_block(&folder, "double");
    let other = core(&scratch, "other");
    let project = other.open_project(&folder).unwrap();
    assert_eq!(project.trust, ProjectTrust::ReadOnly);
    let graph = other.load_graph(&project, "graphs/main.json").unwrap();
    let refused = |error: easylabs_core::CoreError| assert_eq!(error.code(), "EL-IR-321");
    refused(
        other
            .save_graph(&project, "graphs/main.json", &graph, GraphWrite::Replace)
            .unwrap_err(),
    );
    refused(
        other
            .create_variant(&project, &BlockId::new("double"))
            .unwrap_err(),
    );
    let source = scratch.path("words.txt");
    fs::write(&source, "one\ntwo\n").unwrap();
    let error = other
        .import_dataset(&project, &source, "words", None, &mut |_| {
            ControlFlow::Continue(())
        })
        .unwrap_err();
    assert_eq!(error.code(), "EL-IR-321", "{error}");
    assert!(!folder.join("data/words.json").exists());
    assert_eq!(fs::read_dir(folder.join("blocks")).unwrap().count(), 1);
    // A graph of the earlier application is not taken in either.
    let legacy = scratch.path("old.json");
    fs::write(
        &legacy,
        br#"{ "schema": "easy-labs-tensor-graph-v1", "context": 16, "vocab": 16, "batch": 4,
  "nodes": [
    { "id": "tokens", "op": "input_ids", "inputs": [], "options": {} },
    { "id": "layer_01", "op": "embedding", "inputs": ["tokens"], "options": { "width": 8 } },
    { "id": "layer_02", "op": "head", "inputs": ["layer_01"], "options": {} }
  ],
  "output": "layer_02" }"#,
    )
    .unwrap();
    refused(other.import_graph(&project, &legacy, "old").unwrap_err());
    assert!(!folder.join("graphs/old.json").exists());
    // The file is fine: the one who made the project can take it in.
    let own = maker.open_project(&folder).unwrap();
    maker.import_graph(&own, &legacy, "old").unwrap();
}

/// Writes the formula block `id` into the project in `folder`.
fn write_block(folder: &std::path::Path, id: &str) {
    fs::create_dir_all(folder.join("blocks")).unwrap();
    fs::write(
        folder.join(format!("blocks/{id}.toml")),
        format!(
            "schema_version = 1\nid = \"{id}\"\nkind = \"layer\"\ntitle = \"Double\"\n\
             summary = \"Doubles its input.\"\nsource = \"x * 2\"\n"
        ),
    )
    .unwrap();
}

#[test]
fn a_variant_is_a_copy_with_its_origin_and_only_a_variant_is_discarded() {
    let scratch = Scratch::new("variants");
    let core = core(&scratch, "settings");
    let folder = scratch.path("lab");
    core.create_project(&folder, "lab", "tiny-bytes").unwrap();
    write_block(&folder, "double");
    let project = core.open_project(&folder).unwrap();

    let made = core
        .create_variant(&project, &BlockId::new("double"))
        .unwrap();
    assert_eq!(made.block, BlockId::new("double_variant_1"));
    assert_eq!(made.origin, BlockId::new("double"));
    assert_eq!(made.file, "blocks/double_variant_1.toml");
    let text = fs::read_to_string(folder.join(&made.file)).unwrap();
    assert!(text.contains("id = \"double_variant_1\""), "{text}");
    assert!(text.contains("x * 2"), "{text}");
    assert!(
        folder
            .join(format!("{}{ORIGIN_SUFFIX}", made.file))
            .is_file()
    );
    let second = core
        .create_variant(&project, &BlockId::new("double"))
        .unwrap();
    assert_eq!(second.block, BlockId::new("double_variant_2"));
    assert_eq!(
        core.open_project(&folder).unwrap().blocks,
        [
            "blocks/double.toml",
            "blocks/double_variant_1.toml",
            "blocks/double_variant_2.toml"
        ]
    );

    // A block of the engine has no source in the project to copy.
    let error = core
        .create_variant(&project, &BlockId::new("std.linear"))
        .unwrap_err();
    assert_eq!(error.code(), "EL-CORE-022", "{error}");
    // A block the user wrote is not a variant and is never discarded.
    let error = core
        .discard_variant(&project, &BlockId::new("double"))
        .unwrap_err();
    assert_eq!(error.code(), "EL-CORE-022", "{error}");
    assert!(folder.join("blocks/double.toml").is_file());

    // A variant a graph uses stays until the graph no longer uses it.
    let mut graph = core.load_graph(&project, "graphs/main.json").unwrap();
    graph.nodes[3].block = made.block.clone();
    core.save_graph(&project, "graphs/uses.json", &graph, GraphWrite::New)
        .unwrap();
    let error = core.discard_variant(&project, &made.block).unwrap_err();
    assert!(error.to_string().contains("graphs/uses.json"), "{error}");
    fs::remove_file(folder.join("graphs/uses.json")).unwrap();

    core.discard_variant(&project, &made.block).unwrap();
    assert!(!folder.join(&made.file).exists());
    assert!(
        !folder
            .join(format!("{}{ORIGIN_SUFFIX}", made.file))
            .exists()
    );
    assert!(folder.join("blocks/double.toml").is_file());
    assert!(folder.join("blocks/double_variant_2.toml").is_file());
}

#[test]
fn the_datasets_show_whether_their_files_are_what_the_manifest_says() {
    let scratch = Scratch::new("datasets");
    let core = core(&scratch, "settings");
    let folder = scratch.path("lab");
    let project = core.create_project(&folder, "lab", "tiny-bytes").unwrap();
    let states = core.datasets(&project).unwrap();
    assert_eq!(states.len(), 1);
    assert_eq!(states[0].file, "data/tiny.json");
    let verified = |name: &str| (name.to_owned(), SplitState::Verified);
    assert_eq!(
        states[0].splits,
        [verified("train"), verified("validation")]
    );

    let text = folder.join("data/tiny/train.txt");
    let original = fs::read(&text).unwrap();
    let mut changed = original.clone();
    changed[0] = b'a';
    fs::write(&text, &changed).unwrap();
    let states = core.datasets(&project).unwrap();
    match &states[0].splits[0].1 {
        SplitState::Changed { expected, found } => {
            assert_ne!(expected, found);
            // Each value says what it is; the size is the same here.
            for value in [expected, found] {
                assert!(value.starts_with("sha256 "), "{value}");
            }
        }
        other => panic!("expected a changed split, got {other:?}"),
    }
    // Each split is checked by itself: the other one is as it was.
    assert_eq!(states[0].splits[1].1, SplitState::Verified);
    assert_eq!(states[0].problem, None);
    // The size is compared first, and a size is not called a checksum.
    fs::write(&text, &original[1..]).unwrap();
    let size = |bytes: usize| format!("{bytes} bytes");
    assert_eq!(
        core.datasets(&project).unwrap()[0].splits[0].1,
        SplitState::Changed {
            expected: size(original.len()),
            found: size(original.len() - 1),
        }
    );
    fs::remove_file(&text).unwrap();
    let states = core.datasets(&project).unwrap();
    assert_eq!(
        states[0].splits,
        [
            ("train".to_owned(), SplitState::Missing),
            verified("validation"),
        ]
    );
    assert_eq!(states[0].problem, None);
    // What is no file cannot be checked; that is the problem of the dataset, and the other split
    // still says how it is.
    fs::create_dir(&text).unwrap();
    let states = core.datasets(&project).unwrap();
    assert_eq!(
        states[0].splits,
        [
            ("train".to_owned(), SplitState::NotChecked),
            verified("validation"),
        ]
    );
    assert!(states[0].problem.is_some());
}

#[test]
fn a_file_is_imported_in_two_parts_or_whole_if_it_is_too_small() {
    let scratch = Scratch::new("import-parts");
    let core = core(&scratch, "settings");
    let folder = scratch.path("lab");
    let project = core.create_project(&folder, "lab", "tiny-bytes").unwrap();
    let source = scratch.path("words.txt");
    let text: String = (0..400).map(|index| format!("line {index}\n")).collect();
    fs::write(&source, text).unwrap();
    let hold_out = Some(HoldOut::default());
    let mut go_on = |_| ControlFlow::Continue(());
    let imported = core
        .import_dataset(&project, &source, "words", hold_out, &mut go_on)
        .unwrap();
    let Some(HeldOut::Parts(parts)) = imported.held_out else {
        panic!("no parts: {:?}", imported.held_out);
    };
    assert_eq!((parts.train.entries, parts.validation.entries), (360, 40));
    let verified = |split: &str| (split.to_owned(), SplitState::Verified);
    let states = core.datasets(&project).unwrap();
    let words = states.iter().find(|state| state.name == "words").unwrap();
    assert_eq!(words.splits, [verified("train"), verified("validation")]);

    // One line cannot be in two parts.
    let short = scratch.path("short.txt");
    fs::write(&short, "one\n").unwrap();
    let imported = core
        .import_dataset(&project, &short, "short", hold_out, &mut go_on)
        .unwrap();
    assert_eq!(imported.held_out, Some(HeldOut::TooFew { units: 1 }));
    assert_eq!(imported.manifest.splits.len(), 1);

    // A folder open for reading only is not changed.
    let other = self::core(&scratch, "other-settings");
    let foreign = other.open_project(&folder).unwrap();
    let error = other
        .import_dataset(&foreign, &source, "more", hold_out, &mut go_on)
        .unwrap_err();
    assert_eq!(error.code(), "EL-IR-321", "{error}");
    assert!(!folder.join("data/more.json").exists());
}

#[test]
fn a_part_of_a_dataset_is_held_back_in_a_new_one_unless_it_has_one_already() {
    let scratch = Scratch::new("hold-out");
    let core = core(&scratch, "settings");
    let folder = scratch.path("lab");
    let project = core.create_project(&folder, "lab", "tiny-bytes").unwrap();
    let source = scratch.path("words.txt");
    let text: String = (0..400).map(|index| format!("line {index}\n")).collect();
    fs::write(&source, &text).unwrap();
    let mut go_on = |_| ControlFlow::Continue(());
    core.import_dataset(&project, &source, "words", None, &mut go_on)
        .unwrap();
    let hold_out = HoldOut::default();
    let made = core
        .hold_out_part(&project, "words", "words_parts", hold_out, &mut go_on)
        .unwrap();
    assert!(matches!(made.held_out, Some(HeldOut::Parts(_))));
    assert_eq!(made.manifest.name, "words_parts");
    assert_eq!(made.manifest.splits.len(), 2);
    let whole = fs::read_to_string(folder.join("data/words/train.txt")).unwrap();
    assert_eq!(whole, text);

    // The new one has a part to check with; taken from again, that part would be lost.
    let error = core
        .hold_out_part(&project, "words_parts", "again", hold_out, &mut go_on)
        .unwrap_err();
    assert_eq!(error.code(), "EL-CORE-022", "{error}");
    assert!(!folder.join("data/again.json").exists());
    let mut stop = |_| ControlFlow::Break(());
    let error = core
        .hold_out_part(&project, "words", "again", hold_out, &mut stop)
        .unwrap_err();
    assert_eq!(error.code(), "EL-DATA-003", "{error}");
    assert!(!folder.join("data/again").exists());
}

#[test]
fn a_file_is_imported_as_a_new_dataset_and_never_over_an_existing_one() {
    let scratch = Scratch::new("import");
    let core = core(&scratch, "settings");
    let folder = scratch.path("lab");
    let project = core.create_project(&folder, "lab", "tiny-bytes").unwrap();
    let source = scratch.path("words.txt");
    fs::write(&source, "one\ntwo\nthree\nfour\n").unwrap();
    let mut reports = 0;
    let imported = core
        .import_dataset(&project, &source, "words", None, &mut |_| {
            reports += 1;
            ControlFlow::Continue(())
        })
        .unwrap();
    assert!(reports >= 1);
    assert_eq!(imported.left_over, []);
    let manifest = imported.manifest;
    assert_eq!(manifest.name, "words");
    assert_eq!(manifest.splits[0].file, "data/words/train.txt");
    let names: Vec<String> = core
        .datasets(&project)
        .unwrap()
        .into_iter()
        .map(|state| state.file)
        .collect();
    assert_eq!(names, ["data/tiny.json", "data/words.json"]);

    fs::write(&source, "other\n").unwrap();
    let error = core
        .import_dataset(&project, &source, "words", None, &mut |_| {
            ControlFlow::Continue(())
        })
        .unwrap_err();
    assert_eq!(error.code(), "EL-DATA-013", "{error}");
    assert_eq!(
        fs::read_to_string(folder.join("data/words/train.txt")).unwrap(),
        "one\ntwo\nthree\nfour\n"
    );

    // A cancel leaves nothing of the import behind.
    let error = core
        .import_dataset(&project, &source, "cancelled", None, &mut |_| {
            ControlFlow::Break(())
        })
        .unwrap_err();
    assert_eq!(error.code(), "EL-DATA-003", "{error}");
    assert!(!folder.join("data/cancelled").exists());
    assert!(!folder.join("data/cancelled.json").exists());

    // Only text and JSON Lines files are taken.
    let binary = scratch.path("picture.png");
    fs::write(&binary, [0_u8, 1, 2]).unwrap();
    let error = core
        .import_dataset(&project, &binary, "picture", None, &mut |_| {
            ControlFlow::Continue(())
        })
        .unwrap_err();
    assert_eq!(error.code(), "EL-CORE-022", "{error}");
    // No message shows the folders of the machine.
    assert!(
        !error.to_string().contains(&*scratch.root.to_string_lossy()),
        "{error}"
    );

    let sample = core.preview_dataset(&project, "words", "train", 2).unwrap();
    assert_eq!(sample.items, ["one", "two"]);
    assert_eq!(sample.total, None);
    let sample = core
        .preview_dataset(&project, "words", "train", 10)
        .unwrap();
    assert_eq!(sample.items, ["one", "two", "three", "four"]);
    assert_eq!(sample.total, Some(4));
    let error = core
        .preview_dataset(&project, "words", "validation", 2)
        .unwrap_err();
    assert_eq!(error.code(), "EL-DATA-022", "{error}");
}

#[test]
fn a_project_file_written_by_the_new_way_reads_like_any_other() {
    let scratch = Scratch::new("made-as-reads");
    let core = core(&scratch, "settings");
    let folder = scratch.path("lab");
    let mut asked = request(folder.clone());
    asked.name = String::new();
    asked.language = Language::En;
    asked.profile = SafetyProfile::Learning;
    let made = core.create_project_as(&asked).unwrap();
    assert_eq!(made.file.name, "lab");
    let text = fs::read_to_string(folder.join("easylabs.toml")).unwrap();
    let file = ProjectFile::from_toml(&text).unwrap();
    assert_eq!(file, made.file);
}

/// A project in `folder` in the profile `profile`, which the user allows.
fn project_in(
    core: &Core,
    folder: &std::path::Path,
    profile: SafetyProfile,
) -> easylabs_core::Project {
    let mut asked = request(folder.to_owned());
    asked.profile = if profile == SafetyProfile::Free {
        SafetyProfile::Standard
    } else {
        profile
    };
    core.create_project_as(&asked).unwrap();
    if profile == SafetyProfile::Free {
        let path = folder.join("easylabs.toml");
        let mut file = ProjectFile::from_toml(&fs::read_to_string(&path).unwrap()).unwrap();
        file.safety_profile = easylabs_ir::RequestedProfile::new(SafetyProfile::Free);
        fs::write(&path, file.to_toml().unwrap()).unwrap();
        core.trust_project(folder, SafetyProfile::Free).unwrap();
    }
    let project = core.open_project(folder).unwrap();
    assert_eq!(project.effective.profile(), Some(profile));
    project
}

#[test]
fn a_graph_the_core_saves_it_reads_again_in_every_profile() {
    let scratch = Scratch::new("graph-sizes");
    let core = core(&scratch, "settings");
    for profile in [
        SafetyProfile::Learning,
        SafetyProfile::Standard,
        SafetyProfile::Free,
    ] {
        let folder = scratch.path(&format!("lab-{profile:?}"));
        let project = project_in(&core, &folder, profile);
        let mut graph = core.load_graph(&project, "graphs/main.json").unwrap();
        // Larger than a JSON document may be, within what every profile allows otherwise.
        let first = graph.nodes[0].clone();
        for number in 0..16 {
            let mut node = first.clone();
            node.id = easylabs_ir::NodeId::new(format!("extra_{number}"));
            for param in 0..8 {
                node.params.insert(
                    format!("note_{param}"),
                    easylabs_ir::ParamValue::Text("x".repeat(8_000)),
                );
            }
            graph.nodes.push(node);
        }
        let size = graph.to_json().unwrap().len();
        assert!(
            size > easylabs_ir::MAX_JSON_BYTES && size < 1 << 20,
            "{size}"
        );
        for write in [GraphWrite::New, GraphWrite::Replace] {
            match core.save_graph(&project, "graphs/big.json", &graph, write) {
                Ok(left_over) => {
                    assert_eq!(left_over, None, "{profile:?} {write:?}");
                    let again = core.load_graph(&project, "graphs/big.json");
                    assert!(
                        again.is_ok(),
                        "{profile:?} {write:?}: saved, then {again:?}"
                    );
                }
                Err(error) => {
                    assert_eq!(error.code(), "EL-CORE-022", "{profile:?}: {error}");
                    assert!(!folder.join("graphs/big.json").exists(), "{profile:?}");
                }
            }
        }
    }
}

#[test]
fn a_folder_open_for_reading_only_is_checked_no_freer_than_one_in_the_learning_profile() {
    let scratch = Scratch::new("read-only-limits");
    let maker = core(&scratch, "maker");
    let folder = scratch.path("lab");
    maker.create_project(&folder, "lab", "tiny-bytes").unwrap();
    let other = core(&scratch, "other");
    let reading = other.open_project(&folder).unwrap();
    assert_eq!(reading.trust, ProjectTrust::ReadOnly);
    let learning = maker.open_project(&folder).unwrap();
    assert_eq!(learning.effective.profile(), Some(SafetyProfile::Learning));
    // A graph with more nodes than the learning profile allows.
    let mut graph = maker.load_graph(&learning, "graphs/main.json").unwrap();
    let first = graph.nodes[0].clone();
    for number in 0..64 {
        let mut node = first.clone();
        node.id = easylabs_ir::NodeId::new(format!("extra_{number}"));
        graph.nodes.push(node);
    }
    // A block file larger than the learning profile reads.
    write_block(&folder, "double");
    let path = folder.join("blocks/double.toml");
    let mut text = fs::read_to_string(&path).unwrap();
    text.push_str(&format!("# {}\n", "x".repeat(2 << 20)));
    fs::write(&path, text).unwrap();
    for project in [&learning, &reading] {
        let core = if project.trust == ProjectTrust::ReadOnly {
            &other
        } else {
            &maker
        };
        // Refused by the limits before any worker is asked (there is none here).
        let checked = core.check_graph(project, &graph).unwrap_err();
        assert_eq!(
            checked.code(),
            "EL-IR-103",
            "{:?}: {checked}",
            project.trust
        );
        let listed = core.blocks(Some(project)).unwrap_err();
        assert_ne!(
            listed.code(),
            "EL-CORE-009",
            "{:?}: {listed}",
            project.trust
        );
    }
}

/// Whether `character` hides text or turns its direction around.
fn hides(character: char) -> bool {
    character.is_control()
        || matches!(
            character,
            '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'
        )
}

#[test]
fn a_name_from_the_file_system_reads_in_a_message_as_it_is() {
    let scratch = Scratch::new("names-as-they-are");
    let core = core(&scratch, "settings");

    // A folder the user chose, with a name that turns text around.
    let turned = scratch.path("dir\u{202e}txt.exe");
    fs::create_dir_all(&turned).unwrap();
    fs::write(turned.join("notes.txt"), b"mine").unwrap();
    let error = core.create_project_as(&request(turned)).unwrap_err();
    let message = error.to_string();
    assert!(!message.chars().any(hides), "{message:?}");

    // A graph file of the project, named the same way, that uses a variant.
    let folder = scratch.path("lab");
    core.create_project(&folder, "lab", "tiny-bytes").unwrap();
    write_block(&folder, "double");
    let project = core.open_project(&folder).unwrap();
    let made = core
        .create_variant(&project, &BlockId::new("double"))
        .unwrap();
    let mut graph = core.load_graph(&project, "graphs/main.json").unwrap();
    graph.nodes[3].block = made.block.clone();
    core.save_graph(&project, "graphs/uses.json", &graph, GraphWrite::New)
        .unwrap();
    fs::rename(
        folder.join("graphs/uses.json"),
        folder.join("graphs/evil\u{202e}nosj.json"),
    )
    .unwrap();
    let project = core.open_project(&folder).unwrap();
    let error = core.discard_variant(&project, &made.block).unwrap_err();
    let message = error.to_string();
    assert!(message.contains("graphs/evil"), "{message}");
    assert!(!message.chars().any(hides), "{message:?}");

    // A file to import, named the same way.
    let error = core
        .import_dataset(
            &project,
            &scratch.path("words\u{202e}lsx.jsonl"),
            "words",
            None,
            &mut |_| ControlFlow::Continue(()),
        )
        .unwrap_err();
    let message = error.to_string();
    assert!(message.contains("words"), "{message}");
    assert!(!message.chars().any(hides), "{message:?}");
}

#[test]
fn a_block_whose_texts_hide_or_turn_text_around_is_refused() {
    let limits = SafetyProfile::Standard.limits(&easylabs_ir::Hardware { memory_mib: 8_192 });
    let block = |title: &str| {
        format!(
            "schema_version = 1\nid = \"double\"\nkind = \"layer\"\ntitle = \"{title}\"\n\
             summary = \"Doubles its input.\"\nsource = \"x * 2\"\n"
        )
    };
    BlockFile::from_toml(&block("Double"), "blocks/double.toml", &limits).unwrap();
    for hidden in ['\u{200b}', '\u{202e}', '\u{2066}', '\u{feff}'] {
        let error = BlockFile::from_toml(
            &block(&format!("Dou{hidden}ble")),
            "blocks/double.toml",
            &limits,
        )
        .unwrap_err();
        assert_eq!(error.code(), "EL-CORE-021", "{error}");
        assert!(!error.to_string().chars().any(hides), "{error:?}");
    }
}

/// What a dataset holds reaches the caller of the core cleaned of characters that steer a
/// terminal or hide text and within its bounds: the entries of a preview, the errors that
/// quote a name, the problem of a dataset in the list. The files stay as they are.
#[test]
fn what_a_dataset_holds_reaches_the_caller_cleaned_and_bounded() {
    let scratch = Scratch::new("dataset-texts");
    let core = core(&scratch, "settings");
    let folder = scratch.path("lab");
    let project = core.create_project(&folder, "lab", "tiny-bytes").unwrap();
    let dirty = format!(
        "{}\u{1b}[2J\u{202e}\u{61c}\u{2060}\u{7}",
        "x".repeat(24_000)
    );
    let content = format!("{dirty}\nshort\n");
    let source = scratch.path("long.txt");
    fs::write(&source, &content).unwrap();
    core.import_dataset(&project, &source, "long", None, &mut |_| {
        ControlFlow::Continue(())
    })
    .unwrap();
    let shown_well = |text: &str, bound: usize, what: &str| {
        assert!(text.len() <= bound, "{what}: {} bytes", text.len());
        assert!(
            !text
                .chars()
                .any(|character| easylabs_ir::is_hidden(character) && character != '\n'),
            "{what}: {text:?}"
        );
    };

    // The entries of a preview, however many are asked for.
    let sample = core
        .preview_dataset(&project, "long", "train", usize::MAX)
        .unwrap();
    assert_eq!(sample.items.len(), 2);
    assert_eq!(sample.total, Some(2));
    for item in &sample.items {
        shown_well(item, easylabs_core::MAX_PREVIEW_ITEM_BYTES, "an entry");
    }
    assert_eq!(sample.items[1], "short");
    assert_eq!(
        fs::read_to_string(folder.join("data/long/train.txt")).unwrap(),
        content
    );
    let many = scratch.path("many.txt");
    fs::write(&many, "a\n".repeat(1_000)).unwrap();
    core.import_dataset(&project, &many, "many", None, &mut |_| {
        ControlFlow::Continue(())
    })
    .unwrap();
    let sample = core
        .preview_dataset(&project, "many", "train", usize::MAX)
        .unwrap();
    assert_eq!(sample.items.len(), easylabs_core::MAX_PREVIEW_ITEMS);
    assert_eq!(sample.total, None);

    // An error that quotes what it was asked.
    let error = core
        .preview_dataset(&project, "long", &dirty, 2)
        .unwrap_err();
    assert_eq!(error.code(), "EL-DATA-022", "{error}");
    shown_well(&error.to_string(), 8_192, "an unknown split");

    // A manifest that is refused, in the list of datasets.
    fs::write(
        folder.join("data/broken.json"),
        format!("{{\"{}\": 1}}", dirty.replace(['\u{1b}', '\u{7}'], "")),
    )
    .unwrap();
    let states = core.datasets(&project).unwrap();
    let broken = states
        .iter()
        .find(|state| state.name == "broken")
        .expect("the broken dataset is listed");
    let problem = broken.manifest.as_ref().unwrap_err();
    shown_well(&problem.to_string(), 8_192, "a broken manifest");
    assert!(problem.to_string().contains("EL-") || problem.code().starts_with("EL-"));
}
