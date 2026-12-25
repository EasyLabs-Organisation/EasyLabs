//! Taking a loaded model of the library into the open project: every state of it, and what is
//! said about the graph and the profile before somebody runs into it. Every request ends in a
//! transport in memory.

mod common;
mod library_support;
mod models_support;

use common::{
    WIDE, create_project, harness_with, open_project, press, save_settings, scratch_folder,
    services,
};
use easylabs_egui_kit::testing::assert_named;
use easylabs_gui::areas::LibraryArea;
use easylabs_gui::{App, Areas, CoreDatasets, DataArea, LibraryNetwork};
use easylabs_i18n::Language;
use easylabs_ir::SafetyProfile;
use easylabs_workbench::{
    Area, CoreFailure, CoreMethod, FakeCore, FakeStart, HoldOut, ModelInfo, StartChoice,
    StartOrigin,
};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use library_support::{FixedDetector, calm, click, expect, shows, wait_for_text};
use models_support::{
    ModelServer, REVISION, Reply, TestEntry, catalog, content, file_url, model_file_url, plenty,
};
use std::{path::Path, sync::Arc, time::Duration};

const TAKE: &str = "Add to my project";
/// A project whose file asks for "Learning", so that it can get no other profile.
const LEARNING: Option<SafetyProfile> = Some(SafetyProfile::Learning);

fn tiny() -> ModelInfo {
    ModelInfo {
        name: "model.tiny".to_owned(),
        source: "https://huggingface.co/example/model-tiny".to_owned(),
        revision: REVISION.to_owned(),
        bytes: 5_000,
    }
}

/// A window in `language` that shows the loaded model "Tiny model". With `project`, a
/// project is open that is approved for "Learning" and whose file asks for this profile.
fn with_model(
    test: &str,
    language: Language,
    project: Option<SafetyProfile>,
    start: FakeStart,
) -> (Harness<'static, App>, Arc<FakeCore>) {
    let scratch = scratch_folder(test);
    let bytes = content(5_000, 3);
    let files: &[(&str, &[u8])] = &[("model.safetensors", &bytes)];
    let entry = TestEntry::model("model.tiny", "Tiny model", files);
    let server = ModelServer::new();
    server.on(
        &model_file_url(&entry.repository, "model.safetensors"),
        vec![Reply::File(bytes.clone())],
    );
    let core = common::fake_core(Duration::ZERO);
    core.fake_start(|set| *set = start);
    let mut harness = window(&scratch, language, &core, server, entry);
    if let Some(wish) = project {
        create_project(&core, &scratch);
        assert!(core.ask_for(&common::project_folder(&scratch), wish));
        open_project(&mut harness);
        press(&mut harness, Modifiers::CTRL, Key::Num6);
        common::wait_until_idle(&mut harness);
    }
    (harness, core)
}

/// The window with the library in front and the model loaded.
fn window(
    scratch: &Path,
    language: Language,
    core: &Arc<FakeCore>,
    server: Arc<ModelServer>,
    entry: TestEntry,
) -> Harness<'static, App> {
    save_settings(scratch, |settings| settings.language = Some(language));
    let services = services(Arc::clone(core), scratch).with_library_network(LibraryNetwork {
        transport: server,
        space: plenty(),
    });
    let area = LibraryArea::new(FixedDetector::new()).with_library_catalog(catalog(1, &[entry]));
    let mut harness = harness_with(services, Areas::standard().with(Box::new(area)), WIDE);
    harness.key_press_modifiers(Modifiers::CTRL, Key::Num6);
    calm(&mut harness);
    let (list, load, now, done) = match language {
        Language::De => (
            "Es wird nichts heruntergeladen, bevor du zustimmst",
            "Herunterladen …: Tiny model",
            "Zustimmen und herunterladen (",
            "Heruntergeladen und geprüft:",
        ),
        _ => (
            "Nothing is downloaded before you agree",
            "Download…: Tiny model",
            "Agree and download (",
            "Downloaded and checked:",
        ),
    };
    wait_for_text(&mut harness, list);
    click(&mut harness, load);
    click(&mut harness, now);
    wait_for_text(&mut harness, done);
    harness
}

fn can_take(harness: &Harness<'static, App>) -> bool {
    !harness
        .get_by_role_and_label(Role::Button, TAKE)
        .accesskit_node()
        .is_disabled()
}

/// A core whose project has no model yet and that takes the one of the library.
fn takes() -> FakeStart {
    FakeStart {
        choices: Some(Vec::new()),
        taken: Some(tiny()),
        asked: Vec::new(),
    }
}

#[test]
fn a_loaded_model_is_taken_into_the_open_project() {
    let (mut harness, core) = with_model("take-model", Language::En, LEARNING, takes());
    expect(&harness, "Nothing is downloaded for it.");
    expect(&harness, "The graph of the model does not come with it yet");
    expect(&harness, "starts no run from a ready-made model");
    expect(&harness, "Start from one of your own runs here.");
    assert!(can_take(&harness));
    assert_named(&harness);

    click(&mut harness, TAKE);
    common::wait_until_idle(&mut harness);
    expect(&harness, "Added. The project calls the model model.tiny.");
    expect(&harness, "The graph of the model does not come with it yet");
    let asked = core.fake_start(|start| start.asked.clone());
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].entry, "model.tiny");
    assert_eq!(asked[0].name, "model.tiny");
    assert_eq!(asked[0].version, REVISION);
    let files = Path::new("installed").join("model.tiny").join("files");
    assert!(asked[0].folder.ends_with(files), "{:?}", asked[0].folder);
}

/// A project made in the window asks for "Standard": its approval can be raised there.
#[test]
fn a_profile_that_allows_ready_made_models_is_named_with_its_button() {
    let wish = Some(SafetyProfile::Standard);
    let (harness, _) = with_model("take-model-raise", Language::En, wish, takes());
    expect(&harness, "starts no run from a ready-made model");
    expect(
        &harness,
        "The profile “Standard” allows it: click the name of the project at the top, then \
         “Change limits…”",
    );
    assert!(!shows(&harness, "Start from one of your own runs here."));
}

#[test]
fn a_model_the_project_has_already_is_not_taken_again() {
    let start = FakeStart {
        choices: Some(vec![StartChoice {
            origin: StartOrigin::Model(tiny()),
            blocked: Some(CoreFailure::other("EL-CORE-139", "not in learning")),
        }]),
        ..takes()
    };
    let (harness, _) = with_model("take-model-again", Language::En, LEARNING, start);
    expect(&harness, "This project has the model already");
    assert!(!shows(&harness, TAKE));
}

/// An earlier version of the model, which the project took under the name of the entry.
fn earlier() -> StartChoice {
    let model = ModelInfo {
        revision: "an-earlier-one".to_owned(),
        ..tiny()
    };
    StartChoice {
        origin: StartOrigin::Model(model),
        blocked: None,
    }
}

/// The model of the library as the project has it beside the earlier version.
fn second() -> ModelInfo {
    ModelInfo {
        name: "model.tiny_2".to_owned(),
        ..tiny()
    }
}

fn names_asked(core: &FakeCore) -> Vec<String> {
    core.fake_start(|start| start.asked.iter().map(|offer| offer.name.clone()).collect())
}

#[test]
fn a_model_whose_name_is_taken_gets_a_free_one_that_is_said_before_the_click() {
    for (language, take, before, after) in [
        (
            Language::En,
            TAKE,
            "The project will call it model.tiny_2: another model there has the name model.tiny",
            "Added. The project calls the model model.tiny_2.",
        ),
        (
            Language::De,
            "Ins Projekt übernehmen",
            "Im Projekt heißt es dann model.tiny_2: Den Namen model.tiny hat dort schon",
            "Übernommen. Im Projekt heißt das Modell model.tiny_2.",
        ),
    ] {
        let start = FakeStart {
            choices: Some(vec![earlier()]),
            taken: Some(second()),
            asked: Vec::new(),
        };
        let test = format!("take-model-second-{language:?}");
        let (mut harness, core) = with_model(&test, language, LEARNING, start);
        expect(&harness, before);
        assert_named(&harness);
        click(&mut harness, take);
        common::wait_until_idle(&mut harness);
        assert_eq!(names_asked(&core), ["model.tiny_2"]);
        expect(&harness, after);
        assert!(!shows(&harness, before));
    }
}

#[test]
fn a_model_the_project_has_under_a_name_with_a_number_is_there() {
    let second = StartChoice {
        origin: StartOrigin::Model(second()),
        blocked: None,
    };
    let start = FakeStart {
        choices: Some(vec![earlier(), second]),
        ..takes()
    };
    let (harness, _) = with_model("take-model-second-there", Language::En, LEARNING, start);
    expect(
        &harness,
        "This project has the model already, under the name model.tiny_2.",
    );
    assert!(!shows(&harness, TAKE));
}

/// What the project has can change after the window read it, or be impossible to read.
#[test]
fn after_a_refused_name_the_next_click_takes_a_free_one() {
    let (mut harness, core) = with_model("take-model-refused", Language::En, LEARNING, takes());
    let refused = CoreFailure::other("EL-CORE-136", "another model of this name");
    core.set_failure(CoreMethod::TakeModel, Some(refused));
    click(&mut harness, TAKE);
    common::wait_until_idle(&mut harness);
    expect(&harness, "EasyLabs then gives it a free name");
    expect(&harness, "The project will call it model.tiny_2");
    core.set_failure(CoreMethod::TakeModel, None);
    click(&mut harness, TAKE);
    common::wait_until_idle(&mut harness);
    assert_eq!(names_asked(&core), ["model.tiny", "model.tiny_2"]);
    assert!(!shows(&harness, "The model was not added"));
}

#[test]
fn without_a_project_the_button_says_what_is_missing() {
    let (harness, _) = with_model("take-model-no-project", Language::En, None, takes());
    assert!(!can_take(&harness));
    expect(&harness, "Open a project first.");
}

#[test]
fn a_core_that_takes_no_models_shows_no_button() {
    let (harness, _) = with_model(
        "take-model-not-offered",
        Language::En,
        LEARNING,
        FakeStart::default(),
    );
    assert!(!shows(&harness, TAKE));
    assert!(!shows(&harness, "Use it in the project"));
}

#[test]
fn while_a_model_is_taken_the_window_says_that_it_cannot_be_stopped() {
    let (mut harness, core) = with_model("take-model-held", Language::En, LEARNING, takes());
    core.hold(CoreMethod::TakeModel);
    click(&mut harness, TAKE);
    wait_for_text(&mut harness, "This cannot be stopped.");
    assert_named(&harness);
    core.release(CoreMethod::TakeModel);
    common::wait_until_idle(&mut harness);
    expect(&harness, "Added.");
}

#[test]
fn a_model_that_was_not_taken_is_a_card_with_its_code_in_both_languages() {
    for (language, take, title, what) in [
        (
            Language::En,
            TAKE,
            "The model was not added",
            "“model.tiny”",
        ),
        (
            Language::De,
            "Ins Projekt übernehmen",
            "Das Modell wurde nicht übernommen",
            "Das Projekt hat schon ein anderes Modell mit dem Namen „model.tiny“.",
        ),
    ] {
        let test = format!("take-model-failed-{language:?}");
        let (mut harness, core) = with_model(&test, language, LEARNING, takes());
        let taken = CoreFailure::other("EL-CORE-136", "another model of this name");
        core.set_failure(CoreMethod::TakeModel, Some(taken));
        click(&mut harness, take);
        common::wait_until_idle(&mut harness);
        expect(&harness, title);
        expect(&harness, what);
        assert!(!shows(&harness, "[missing"), "every value has its text");
        // It can be tried again.
        core.set_failure(CoreMethod::TakeModel, None);
        click(&mut harness, take);
        common::wait_until_idle(&mut harness);
        assert!(!shows(&harness, title));
    }
}

/// A window that shows the loaded dataset "Short stories", whose one file is `file`, with a
/// project open when `project` is set.
fn with_dataset(test: &str, file: &str, project: bool) -> (Harness<'static, App>, Arc<FakeCore>) {
    let scratch = scratch_folder(test);
    let bytes = content(5_000, 3);
    let entry = TestEntry::dataset("data.stories", "Short stories", &[(file, &bytes)]);
    let server = ModelServer::new();
    server.on(
        &file_url(&entry.repository, file),
        vec![Reply::File(bytes.clone())],
    );
    let core = common::fake_core(Duration::ZERO);
    save_settings(&scratch, |_| {});
    let services = services(Arc::clone(&core), &scratch).with_library_network(LibraryNetwork {
        transport: server,
        space: plenty(),
    });
    let library = LibraryArea::new(FixedDetector::new()).with_library_catalog(catalog(1, &[entry]));
    let data = DataArea::with_source(Arc::new(CoreDatasets::new(core.clone())));
    let areas = Areas::standard()
        .with(Box::new(library))
        .with(Box::new(data));
    let mut harness = harness_with(services, areas, WIDE);
    if project {
        create_project(&core, &scratch);
        open_project(&mut harness);
    }
    press(&mut harness, Modifiers::CTRL, Key::Num6);
    wait_for_text(&mut harness, "Nothing is downloaded before you agree");
    click(&mut harness, "Download…: Short stories");
    click(&mut harness, "Agree and download (");
    wait_for_text(&mut harness, "Downloaded and checked:");
    (harness, core)
}

#[test]
fn a_loaded_dataset_goes_into_the_project_with_one_click_and_only_once() {
    let (mut harness, core) = with_dataset("dataset-to-project", "train.txt", true);
    let imports = |core: &FakeCore| core.fake_hold_out(|set| set.imports.clone());
    click(&mut harness, "Add to my project");
    common::wait_until_idle(&mut harness);
    assert_eq!(harness.state().state().area, Area::Data);
    let taken = imports(&core);
    assert_eq!(taken.len(), 1);
    assert!(taken[0].0.ends_with("train.txt"), "{:?}", taken[0].0);
    assert_eq!(taken[0].1, Some(HoldOut::default()));

    press(&mut harness, Modifiers::CTRL, Key::Num6);
    common::wait_until_idle(&mut harness);
    click(&mut harness, "Add to my project");
    common::wait_until_idle(&mut harness);
    assert_eq!(harness.state().state().area, Area::Data);
    expect(&harness, "“train” is in your project already.");
    assert_eq!(imports(&core).len(), 1, "nothing is added a second time");
}

#[test]
fn a_dataset_no_run_can_learn_from_is_only_looked_at() {
    let (harness, _) = with_dataset("dataset-only-look", "data.jsonl", true);
    expect(&harness, "You cannot train with this yet.");
    assert!(!shows(&harness, "Add to my project"));
    // What can be done with it is in sight.
    expect(&harness, "You can open the file with other programs.");
    expect(&harness, "Show the files");
}
