//! What a person did and has not saved: a changed graph that is trained, a recipe that is set
//! up and left, a variant that goes, and a run that is paused. None of it may be lost or used
//! in an older state without a word.

mod agents_support;
mod common;
mod design_support;
mod train_support;

use easylabs_workbench::Core as _;
use easylabs_workbench::{Arrangement, CoreFailure, CoreMethod, FakeSeedGroups};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT as _, Queryable as _};

const SAVE_AND_START: &str = "Save and start";

/// A window on Design whose graph got a block that is not saved. The recipe of the project
/// names that graph, and everything goes through the stand-in core, as in the program.
fn changed_graph(test: &str) -> design_support::Design {
    changed_graph_in(Arrangement::Simple, test)
}

/// The same in `arrangement`.
fn changed_graph_in(arrangement: Arrangement, test: &str) -> design_support::Design {
    use design_support::{MAIN, Setup, design, graph, node};
    let first = graph("model", vec![node("input_1", "std.input", &[], &[])]);
    let setup = Setup::new(first)
        .on_core()
        .settings(move |settings| settings.workspace.arrangement = arrangement)
        .core(|builder| {
            builder
                .recipe("recipes/default.json", train_support::recipe(5))
                .fake_seed_groups(FakeSeedGroups {
                    groups: Some(Vec::new()),
                })
        });
    assert_eq!(train_support::recipe(5).graph, MAIN);
    let mut design = design(test, setup);
    design.click(Role::Button, "Insert Linear");
    assert!(design.unsaved(), "the inserted block is not saved");
    design
}

/// The graphs the runs of the project were computed from, as the core keeps them.
fn graphs_of_runs(design: &design_support::Design) -> Vec<easylabs_ir::Graph> {
    let project = design.core.open_project(&design.folder).unwrap();
    let runs = design.core.runs(&project).unwrap();
    runs.iter()
        .map(|run| {
            let graph = design.core.run_graph(&project, &run.run).unwrap();
            graph.expect("the run keeps its graph")
        })
        .collect()
}

#[test]
fn the_start_button_saves_the_graph_on_screen_and_trains_that_one() {
    let mut design = changed_graph("window-save-and-start");
    let on_screen = design.graph();
    design.press(Modifiers::CTRL, Key::Num4);
    assert!(!design.shown("Start training"));
    assert!(design.shown_containing("They are saved first, then the run starts."));
    design.click(Role::Button, SAVE_AND_START);
    assert_eq!(graphs_of_runs(&design), [on_screen]);
    assert!(!design.unsaved(), "the graph is saved");
}

#[test]
fn a_run_started_from_the_palette_in_another_area_trains_the_graph_on_screen() {
    let mut design = changed_graph("window-palette-start");
    let on_screen = design.graph();
    design.press(Modifiers::CTRL, Key::K);
    design
        .harness
        .get_by_role_and_label(Role::TextInput, "Search actions, settings and blocks")
        .type_text("start training");
    design.harness.run();
    design.press(Modifiers::NONE, Key::Enter);
    assert_eq!(graphs_of_runs(&design), [on_screen]);
}

#[test]
fn the_shortcut_and_a_group_of_seeds_train_the_graph_on_screen() {
    let mut design = changed_graph("window-seeds-start");
    let on_screen = design.graph();
    design.press(Modifiers::CTRL, Key::Num4);
    design.click(Role::DisclosureTriangle, "More settings");
    design.click(Role::CheckBox, "Repeat with 3 seeds");
    design.press(Modifiers::CTRL, Key::Enter);
    assert!(!design.unsaved(), "the graph was saved before the group");
    let graphs = graphs_of_runs(&design);
    assert!(!graphs.is_empty(), "the first run of the group started");
    assert!(graphs.iter().all(|graph| *graph == on_screen));
}

#[test]
fn no_run_starts_when_the_graph_cannot_be_saved_and_the_reason_is_shown() {
    let mut design = changed_graph("window-save-fails");
    let failure = CoreFailure::other("EL-IR-223", "the disk is full");
    design
        .core
        .set_failure(CoreMethod::SaveGraphWithLayout, Some(failure));
    design.press(Modifiers::CTRL, Key::Num4);
    design.click(Role::Button, SAVE_AND_START);
    assert!(graphs_of_runs(&design).is_empty());
    assert!(design.unsaved(), "the changes are still there");
    assert!(design.shown_containing("No run was started: the graph could not be saved"));
    assert!(design.shown_containing("EL-IR-223"));
    // The name of the file is not known here; what helps is said all the same, and why it
    // happened stands with the technical details.
    assert!(design.shown_containing("Free up some disk space"));
    design.click(Role::DisclosureTriangle, "Technical details");
    assert!(design.shown_containing("Typical causes: the disk is full"));
    // Once it can be saved again, the same button starts the run.
    design
        .core
        .set_failure(CoreMethod::SaveGraphWithLayout, None);
    let on_screen = design.graph();
    design.click(Role::Button, SAVE_AND_START);
    assert_eq!(graphs_of_runs(&design), [on_screen]);
}

/// On Windows "Main.json" and "main.json" are one file: a recipe that writes the name of its
/// graph in another way than the area Design still names the graph on screen.
#[test]
fn a_graph_named_with_other_capitals_is_saved_first_too() {
    use design_support::{Setup, design, graph, node};
    let first = graph("model", vec![node("input_1", "std.input", &[], &[])]);
    let mut recipe = train_support::recipe(5);
    recipe.graph = "graphs/Main.json".to_owned();
    let setup = Setup::new(first)
        .on_core()
        .core(move |builder| builder.recipe("recipes/default.json", recipe));
    let mut design = design("window-graph-capitals", setup);
    design.click(Role::Button, "Insert Linear");
    design.press(Modifiers::CTRL, Key::Num4);
    assert!(!design.shown("Start training"));
    design.click(Role::Button, SAVE_AND_START);
    assert!(!design.unsaved(), "the graph on screen was saved first");
}

/// The person decided for the change of the file and had changed the form: the form keeps
/// what they set, and they learn that it is not what the file holds.
#[test]
fn an_accepted_change_of_the_recipe_file_leaves_a_changed_form_and_says_so() {
    use agents_support::{open_agents, proposal};
    let mut design = changed_graph("window-recipe-kept");
    design.press(Modifiers::CTRL, Key::S);
    design.press(Modifiers::CTRL, Key::Num4);
    let steps = |design: &design_support::Design| {
        let field = design
            .harness
            .get_by_role_and_label(Role::TextInput, "Steps");
        field.value().unwrap_or_default()
    };
    design
        .harness
        .get_by_role_and_label(Role::TextInput, "Steps")
        .scroll_to_me();
    design.harness.run();
    design
        .harness
        .get_by_role_and_label(Role::TextInput, "Steps")
        .focus();
    design.press(common::CTRL, Key::A);
    design
        .harness
        .get_by_role_and_label(Role::TextInput, "Steps")
        .type_text("77");
    design.press(Modifiers::NONE, Key::Tab);
    assert_eq!(steps(&design), "77");

    let mut change = proposal("a", "helper", 64, "Fewer steps.");
    if let Ok(change) = &mut change.change {
        "recipes/default.json".clone_into(&mut change.file);
    }
    assert!(design.core.add_agent_proposal(&design.folder, change, None));
    open_agents(&mut design);
    design.click(Role::Button, "Accept");
    let notices = design.harness.state().notices();
    assert!(
        notices
            .iter()
            .any(|notice| notice.contains("so the form keeps your values")),
        "{notices:?}"
    );
    agents_support::close_agents(&mut design);
    assert_eq!(steps(&design), "77");
}

/// What is on screen stays although its file was replaced. Both notices say what saving does
/// then, so nobody has to open the project again to choose.
#[test]
fn the_notice_about_what_stays_on_screen_says_that_saving_asks() {
    use easylabs_gui::UiTexts;
    use easylabs_i18n::Language;
    for (language, asks) in [
        (Language::En, "EasyLabs asks which of the two is to stay."),
        (
            Language::De,
            "fragt EasyLabs, welche der beiden Fassungen bleiben soll.",
        ),
    ] {
        let texts = UiTexts::new(language).unwrap();
        for key in ["agents.graph_kept", "agents.recipe_kept"] {
            let notice = texts.text(key);
            assert!(notice.ends_with(asks), "{key}: {notice}");
        }
    }
}

/// The recipe is read again only after the save that is under way: before that, the file
/// holds what is about to be replaced.
#[test]
fn the_recipe_is_not_read_again_while_a_save_of_it_goes_on() {
    use std::sync::atomic::Ordering;
    use train_support::{Lab, Setup, lab, standard};
    fn steps(lab: &mut Lab, count: usize) {
        for _ in 0..count {
            lab.harness.step();
        }
    }
    // The window does not rest while a save is held, so it goes frame by frame.
    fn click(lab: &mut Lab, label: &str) {
        lab.harness
            .get_by_role_and_label(Role::Button, label)
            .scroll_to_me();
        steps(lab, 3);
        lab.harness
            .get_by_role_and_label(Role::Button, label)
            .click();
        steps(lab, 3);
    }
    fn wait_for(lab: &mut Lab, text: &str) {
        let since = std::time::Instant::now();
        while !lab.shows(text) {
            assert!(since.elapsed() < common::PATIENCE, "never shows “{text}”");
            lab.harness.step();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    let mut lab = lab("window-recipe-read-late", Setup::default(), standard);
    type_steps(&mut lab, "77");
    change_recipe_outside(&lab, 5);
    *lab.source.save_permits.lock().unwrap() = Some(0);
    click(&mut lab, "Save recipe");
    lab.harness
        .get_by_role_and_label(Role::TextInput, "Steps")
        .focus();
    steps(&mut lab, 2);
    lab.harness
        .get_by_role_and_label(Role::TextInput, "Steps")
        .type_text("8");
    steps(&mut lab, 2);
    click(&mut lab, "Save recipe");
    let reads = lab.source.recipe_reads.load(Ordering::SeqCst);

    // The first save ends, the second one is under way.
    *lab.source.save_permits.lock().unwrap() = Some(1);
    wait_for(&mut lab, "The recipe file was changed by another program");
    click(&mut lab, "Take the recipe of the file, drop mine");
    wait_for(&mut lab, "Preparing the recipe…");
    steps(&mut lab, 20);
    lab.expect("Preparing the recipe…");
    assert_eq!(lab.source.recipe_reads.load(Ordering::SeqCst), reads);

    *lab.source.save_permits.lock().unwrap() = None;
    common::wait_until_idle(&mut lab.harness);
    assert_eq!(lab.source.recipe_reads.load(Ordering::SeqCst), reads + 1);
    assert_eq!(steps_shown(&lab), "5");
}

/// The save itself went well: nobody may look for a fault of the disk.
#[test]
fn a_graph_changed_during_the_save_is_the_reason_that_is_said() {
    let mut design = changed_graph("window-changed-during-save");
    design.core.hold(CoreMethod::SaveGraphWithLayout);
    design.press(Modifiers::CTRL, Key::Num4);
    design
        .harness
        .get_by_role_and_label(Role::Button, SAVE_AND_START)
        .click();
    design.wait_for("the save runs", |design| {
        design.core.calls(CoreMethod::SaveGraphWithLayout) == 1
    });
    design
        .harness
        .key_press_modifiers(Modifiers::CTRL, Key::Num2);
    design.wait_for("the area Design is in front", |design| {
        design.shown("Insert Linear")
    });
    design
        .harness
        .get_by_role_and_label(Role::Button, "Insert Linear")
        .click();
    design.steps(3);
    design.core.release(CoreMethod::SaveGraphWithLayout);
    design.idle();
    assert!(graphs_of_runs(&design).is_empty());
    design.press(Modifiers::CTRL, Key::Num4);
    assert!(design.shown_containing("the graph changed while it was being saved"));
    assert!(!design.shown_containing("the graph could not be saved"));
}

#[test]
fn no_run_starts_over_a_graph_file_another_program_changed() {
    use design_support::{MAIN, graph, node};
    let mut design = changed_graph("window-changed-outside");
    let theirs = graph("theirs", vec![node("other_1", "std.input", &[], &[])]);
    assert!(
        design
            .core
            .change_from_outside(&design.folder, MAIN, theirs)
    );
    design.press(Modifiers::CTRL, Key::Num4);
    design.click(Role::Button, SAVE_AND_START);
    assert!(graphs_of_runs(&design).is_empty());
    assert!(design.shown_containing("No run was started: the graph could not be saved"));
    design.click(Role::Button, "Go to the graph");
    assert!(design.shown_containing("Another program changed the graph main"));
}

/// A run reads the graph file. With changes on screen that the file lacks, it would train the
/// graph from before them, and nothing on screen would say so.
#[test]
fn no_run_starts_from_a_graph_file_that_lacks_the_changes_on_screen() {
    use design_support::{MAIN, Setup, design, graph, node};
    use easylabs_ir::Recipe;
    let mut recipe: Recipe = train_support::recipe(5);
    recipe.graph = MAIN.to_owned();
    let first = graph("model", vec![node("input_1", "std.input", &[], &[])]);
    let setup = Setup::new(first)
        .on_core()
        .core(move |builder| builder.recipe("recipes/default.json", recipe));
    let mut design = design("window-unsaved-graph", setup);
    design.click(Role::Button, "Insert Linear");
    assert!(design.unsaved(), "the inserted block is not saved");
    // The area Train, by its key.
    design.press(Modifiers::CTRL, Key::Num4);
    let start = design
        .harness
        .query_by_role_and_label(Role::Button, "Start training")
        .is_some_and(|button| !button.accesskit_node().is_disabled());
    if start {
        design.click(Role::Button, "Start training");
        design.idle();
    }
    let project = design.core.open_project(&design.folder).unwrap();
    let runs = design.core.runs(&project).unwrap().len();
    assert!(
        runs == 0 || !design.unsaved(),
        "a run started from the graph file while the graph on screen was another one"
    );
}

/// What is set up in the recipe is work too: closing the window has to keep the changes or
/// ask, as for the graph.
#[test]
fn a_changed_recipe_is_not_lost_without_a_word_when_the_window_closes() {
    use egui::ViewportCommand;
    use train_support::{Setup, lab, standard};
    let mut lab = lab("window-recipe-lost", Setup::default(), standard);
    let steps = |lab: &train_support::Lab| {
        lab.harness
            .get_by_role_and_label(Role::TextInput, "Steps")
            .value()
            .unwrap_or_default()
    };
    lab.harness
        .get_by_role_and_label(Role::TextInput, "Steps")
        .scroll_to_me();
    lab.harness.run();
    lab.harness
        .get_by_role_and_label(Role::TextInput, "Steps")
        .focus();
    lab.harness.run();
    lab.harness.key_press_modifiers(common::CTRL, Key::A);
    lab.harness.run();
    lab.harness
        .get_by_role_and_label(Role::TextInput, "Steps")
        .type_text("77");
    lab.harness.run();
    lab.harness.key_press(Key::Tab);
    common::wait_until_idle(&mut lab.harness);
    assert_eq!(steps(&lab), "77");
    lab.request_close();
    assert!(
        lab.commands().contains(&ViewportCommand::CancelClose),
        "the window closes and drops the changed recipe without a word"
    );
}

/// The files of a variant may hold changes made in an editor. The library asks before it
/// deletes them; the inspector deletes the same files.
#[test]
fn a_variant_is_not_deleted_from_the_inspector_without_a_question() {
    use design_support::{Setup, design, graph, linear_block, node};
    use easylabs_api::Source;
    use easylabs_ir::BlockId;
    use easylabs_workbench::TaskContext;
    let mut own = linear_block();
    own.spec.id = BlockId::new("my.linear");
    own.spec.source = Source::Formula("x * 2".to_owned());
    own.file = Some(std::path::PathBuf::from("blocks/my.linear.formula"));
    let first = graph("model", vec![node("lin_1", "my.linear", &[], &[])]);
    let setup = Setup::new(first).on_core().core(|core| core.block(own));
    let mut design = design("window-variant-deleted", setup);
    design.click_node("lin_1");
    design.click(Role::Button, "Source, formula");
    design.click(Role::Button, "Make a variant");
    design.click(Role::Button, "Discard the variant");
    design.idle();
    let project = design.core.open_project(&design.folder).unwrap();
    let blocks = design
        .core
        .blocks(&project, &TaskContext::detached())
        .unwrap();
    assert!(
        blocks
            .iter()
            .any(|block| block.spec.id == BlockId::new("my.linear_variant_1")),
        "one click deleted the files of the variant, with everything changed in them"
    );
    assert!(design.shown_containing("Its files are deleted with everything you changed in it."));
}

/// The buttons of a running run say what becomes of it: a run that is paused can go on, and
/// nothing calls it cancelled.
#[test]
fn a_paused_run_is_not_called_cancelled() {
    use train_support::{Setup, checkpoint, lab, standard, started, step};
    let mut lab = lab("window-pause", Setup::default(), standard);
    lab.click("Start training");
    lab.send(0, vec![started("run-1", 0), step(1, 2.0), checkpoint(1)]);
    let pause = lab.harness.get_by_role_and_label(Role::Button, "Pause");
    let said = pause.accesskit_node().description().unwrap_or_default();
    assert!(said.contains("You can go on from there later."), "{said}");
    assert!(!lab.shows("Cancel run"), "one button stops the run");
    lab.click("Pause");
    common::wait_until_idle(&mut lab.harness);
    lab.expect("Run run-1: paused");
    lab.expect("run-1 · paused");
    assert!(
        !lab.shows("Run run-1: cancelled") && !lab.shows("run-1 · cancelled"),
        "a paused run carries the state of a cancelled one"
    );
}

/// Types `text` over what the field "Steps" of the recipe holds.
fn type_steps(lab: &mut train_support::Lab, text: &str) {
    lab.harness
        .get_by_role_and_label(Role::TextInput, "Steps")
        .scroll_to_me();
    lab.harness.run();
    lab.harness
        .get_by_role_and_label(Role::TextInput, "Steps")
        .focus();
    lab.harness.run();
    lab.harness.key_press_modifiers(common::CTRL, Key::A);
    lab.harness.run();
    lab.harness
        .get_by_role_and_label(Role::TextInput, "Steps")
        .type_text(text);
    lab.harness.run();
    lab.harness.key_press(Key::Tab);
    common::wait_until_idle(&mut lab.harness);
}

/// What the field "Steps" of the recipe holds.
fn steps_shown(lab: &train_support::Lab) -> String {
    lab.harness
        .get_by_role_and_label(Role::TextInput, "Steps")
        .value()
        .unwrap_or_default()
}

/// Whether the head of the pane says that the recipe is not saved.
fn says_not_saved(lab: &train_support::Lab) -> bool {
    lab.harness.query_all_by_label("not saved").next().is_some()
}

/// The steps the recipe file of the test project asks for.
fn steps_on_disk(lab: &train_support::Lab) -> u64 {
    lab.source.recipes.lock().unwrap()[train_support::RECIPE_FILE].steps
}

/// Another program writes the recipe file, with `steps` steps.
fn change_recipe_outside(lab: &train_support::Lab, steps: u64) {
    let mut recipes = lab.source.recipes.lock().unwrap();
    recipes.insert(
        train_support::RECIPE_FILE.to_owned(),
        train_support::recipe(steps),
    );
}

/// Types `text` into the palette and runs what it finds first.
fn choose_in_palette(lab: &mut train_support::Lab, text: &str) {
    common::press(&mut lab.harness, Modifiers::CTRL, Key::K);
    lab.harness
        .get_by_role_and_label(Role::TextInput, "Search actions, settings and blocks")
        .type_text(text);
    lab.harness.run();
    common::press(&mut lab.harness, Modifiers::NONE, Key::Enter);
    lab.harness.run();
}

/// Chooses "Close project" in the palette.
fn ask_to_close_the_project(lab: &mut train_support::Lab) {
    choose_in_palette(lab, "close project");
}

#[test]
fn the_button_and_the_shortcut_save_the_recipe_and_the_pane_says_what_is_unsaved() {
    use train_support::{Setup, lab, standard};
    let mut lab = lab("window-recipe-saved", Setup::default(), standard);
    assert!(!says_not_saved(&lab));
    type_steps(&mut lab, "77");
    assert!(says_not_saved(&lab));
    lab.click("Save recipe");
    assert_eq!(steps_on_disk(&lab), 77);
    assert!(!says_not_saved(&lab));

    type_steps(&mut lab, "78");
    common::press(&mut lab.harness, Modifiers::CTRL, Key::S);
    common::wait_until_idle(&mut lab.harness);
    assert_eq!(steps_on_disk(&lab), 78);
    // Nothing is left to ask about.
    lab.request_close();
    assert!(!lab.commands().contains(&egui::ViewportCommand::CancelClose));
}

/// A run starts with the recipe on screen, so that recipe is what the file holds from then on.
/// Nobody has to save it or is asked about it, and what is said is that the run started.
#[test]
fn a_start_saves_the_recipe_it_starts_with() {
    use easylabs_ir::Event;
    use easylabs_workbench::{JobEnd, JobMessage};
    use train_support::{Setup, lab, standard, started};
    let mut lab = lab("window-recipe-started", Setup::default(), standard);
    type_steps(&mut lab, "77");
    assert!(says_not_saved(&lab));
    lab.click("Start training");
    assert_eq!(lab.calls().starts[0].0.steps, 77);
    assert_eq!(steps_on_disk(&lab), 77);
    assert!(!says_not_saved(&lab));
    lab.expect("Run run-1 started.");
    assert!(!lab.shows("The recipe is saved."), "it takes no word away");

    let finished = Event::Finished {
        step: 77,
        loss: 0.5,
    };
    lab.send(
        0,
        vec![
            started("run-1", 0),
            JobMessage::Event(finished),
            JobMessage::Ended(JobEnd::Finished),
        ],
    );
    common::wait_until_idle(&mut lab.harness);
    lab.request_close();
    assert!(!lab.commands().contains(&egui::ViewportCommand::CancelClose));
}

/// The run computes what is on screen. That the file could not take it is a matter of its own,
/// and the card about it stays.
#[test]
fn a_run_starts_also_when_its_recipe_cannot_be_saved() {
    use train_support::{Setup, lab, standard};
    let mut full = lab("window-recipe-start-full", Setup::default(), standard);
    let failure = CoreFailure::other("EL-IR-223", "the disk is full");
    *full.source.save_failure.lock().unwrap() = Some(failure);
    type_steps(&mut full, "77");
    full.click("Start training");
    assert_eq!(full.calls().starts[0].0.steps, 77);
    full.expect("The recipe was not saved");
    full.expect("Saving “recipes/train.json” failed.");
    assert!(says_not_saved(&full));

    let mut theirs = lab("window-recipe-start-theirs", Setup::default(), standard);
    type_steps(&mut theirs, "77");
    change_recipe_outside(&theirs, 5);
    theirs.click("Start training");
    assert_eq!(theirs.calls().starts[0].0.steps, 77);
    assert_eq!(steps_on_disk(&theirs), 5, "their work is still there");
    theirs.expect("The recipe file was changed by another program");
}

#[test]
fn the_recipe_is_saved_before_the_window_closes_if_the_person_says_so() {
    use egui::ViewportCommand;
    use train_support::{Setup, lab, standard};
    let mut lab = lab("window-recipe-save-close", Setup::default(), standard);
    type_steps(&mut lab, "77");
    lab.request_close();
    assert!(lab.commands().contains(&ViewportCommand::CancelClose));
    lab.harness.run();
    lab.harness
        .get_by_role_and_label(Role::Button, "Save and close")
        .click();
    let since = std::time::Instant::now();
    while !lab.commands().contains(&ViewportCommand::Close) {
        assert!(
            since.elapsed() < common::PATIENCE,
            "the window never closes"
        );
        lab.harness.step();
    }
    assert_eq!(steps_on_disk(&lab), 77);
}

#[test]
fn closing_the_project_asks_about_the_recipe_too() {
    use train_support::{Setup, lab, standard};
    let mut lab = lab("window-recipe-project", Setup::default(), standard);
    type_steps(&mut lab, "77");
    ask_to_close_the_project(&mut lab);
    lab.expect("Save your changes?");
    lab.click("Keep working");
    assert_eq!(steps_shown(&lab), "77");
    ask_to_close_the_project(&mut lab);
    lab.click("Close without saving");
    assert!(lab.harness.state().state().project.is_none());
    assert_eq!(steps_on_disk(&lab), 100, "nothing was written");
}

/// Whoever copies the command gets the recipe on screen, and reads that changes which are not
/// saved are not in it.
#[test]
fn the_command_shown_names_the_recipe_and_says_what_it_does_not_compute() {
    use easylabs_api::{ArgumentKind, ArgumentSpec, CommandLevel, CommandSpec};
    use easylabs_workbench::Arrangement;
    use train_support::{RECIPE_FILE, Setup, lab, standard};
    const LACKS: &str = "The command computes the saved files.";
    let argument = |name: &str, kind, required| ArgumentSpec {
        name: name.to_owned(),
        kind,
        required,
        summary: format!("The {name}."),
    };
    let run = CommandSpec {
        id: "run".to_owned(),
        level: CommandLevel::Execute,
        title: "Run".to_owned(),
        summary: "Starts a run.".to_owned(),
        arguments: vec![
            argument("project", ArgumentKind::Path, true),
            argument("recipe", ArgumentKind::Path, false),
            argument("on", ArgumentKind::Text, false),
        ],
    };
    let setup = Setup {
        core: Some(Box::new(move |builder| builder.command(run))),
        // Only there the window shows the command.
        look: Some(Box::new(|settings| {
            settings.workspace.arrangement = Arrangement::Expert;
        })),
        ..Setup::default()
    };
    let mut lab = lab("window-command-recipe", setup, standard);
    let names_it = |lab: &train_support::Lab| {
        let line = lab.harness.state().command_line().unwrap_or_default();
        line.contains("--recipe") && line.contains(RECIPE_FILE)
    };
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Enter);
    assert_eq!(lab.calls().starts.len(), 1);
    assert!(names_it(&lab), "{:?}", lab.harness.state().command_line());
    assert!(!lab.shows(LACKS), "everything is saved");

    // A start that is refused shows the command too, and with changes it says so.
    type_steps(&mut lab, "77");
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Enter);
    assert_eq!(lab.calls().starts.len(), 1, "one run goes on already");
    assert!(names_it(&lab));
    lab.expect(LACKS);
    lab.click("Save recipe");
    assert!(!lab.shows(LACKS));
}

/// In the simple arrangement neither the command nor the sentence beside it is in the window.
/// Whoever copies the command is told then what it lacks. In the free arrangement the sentence
/// is there already, and copying does not say it a second time.
#[test]
fn a_copied_command_does_not_hide_that_it_lacks_what_is_not_saved() {
    use easylabs_egui_kit::a11y::announcement;
    use train_support::{Lab, Setup, lab, standard, with_real_commands};
    const COPIED: &str = "Copied to the clipboard.";
    const LACKS: &str =
        "Something in this window is not saved. The command computes the saved files.";
    let copy = |lab: &mut Lab| {
        choose_in_palette(lab, "copy command line");
        announcement(&lab.harness.ctx).unwrap_or_default()
    };
    let trained = |test: &str, expert: bool| {
        let setup = Setup {
            expert,
            core: Some(Box::new(with_real_commands)),
            ..Setup::default()
        };
        let mut lab = lab(test, setup, standard);
        common::press(&mut lab.harness, Modifiers::CTRL, Key::Enter);
        assert!(lab.harness.state().command_line().is_some());
        lab
    };

    let mut simple = trained("window-command-copied", false);
    assert_eq!(copy(&mut simple), COPIED, "everything is saved");
    type_steps(&mut simple, "77");
    assert!(!simple.shows(LACKS), "nothing speaks of the command yet");
    let both = format!("{COPIED} {LACKS}");
    assert_eq!(copy(&mut simple), both);
    // Not only for a screen reader: it stands in the status bar.
    simple.harness.get_by_role_and_label(Role::Label, &both);
    simple.click("Save recipe");
    assert_eq!(copy(&mut simple), COPIED);

    let mut free = trained("window-command-copied-free", true);
    type_steps(&mut free, "77");
    assert_eq!(copy(&mut free), COPIED);
    let said = free.harness.query_all_by_label_contains(LACKS).count();
    assert_eq!(said, 1, "once, beside the command");
}

/// Another recipe file that comes into the project must not take the place of the one the
/// person works with, also when the project is opened again.
#[test]
fn the_form_stays_with_its_recipe_file_when_the_project_gets_another_one() {
    use easylabs_workbench::GraphBase;
    use train_support::{RECIPE_FILE, Setup, recipe, standard};
    const USUAL: &str = "recipes/default.json";
    let mut lab = train_support::lab("window-recipe-remembered", Setup::default(), standard);
    let core = std::sync::Arc::clone(&lab.source.core);
    let project = core.open_project(&lab.folder).unwrap();
    let other = recipe(5);
    core.save_recipe(&project, USUAL, &other, &GraphBase::New)
        .unwrap();
    let recipes = &lab.source.recipes;
    recipes.lock().unwrap().insert(USUAL.to_owned(), other);

    for _ in 0..2 {
        ask_to_close_the_project(&mut lab);
        assert!(lab.harness.state().state().project.is_none());
        common::open_project(&mut lab.harness);
        common::press(&mut lab.harness, Modifiers::CTRL, Key::Num4);
        assert_eq!(steps_shown(&lab), "100", "the form shows another file");
    }
    let kept = &lab.harness.state().settings().recipes;
    assert!(kept.values().eq([RECIPE_FILE]), "kept beyond the program");

    // Once its file is gone, the form starts from the usual one.
    ask_to_close_the_project(&mut lab);
    let mut settings = lab.harness.state().settings().clone();
    settings.remember_recipe(&lab.folder, "recipes/gone.json".to_owned());
    let setup = Setup {
        look: Some(Box::new(move |mine| mine.recipes = settings.recipes)),
        folder: Some(lab.folder.clone()),
        core: Some(Box::new(move |core| core.recipe(USUAL, recipe(5)))),
        ..Setup::default()
    };
    let lab = train_support::lab("window-recipe-gone", setup, |core, _| {
        let source = standard(core, recipe(100));
        let recipes = &source.recipes;
        recipes.lock().unwrap().insert(USUAL.to_owned(), recipe(5));
        source
    });
    assert_eq!(steps_shown(&lab), "5");
}

#[test]
fn a_recipe_file_changed_by_another_program_is_replaced_only_on_purpose() {
    use train_support::{Setup, lab, standard};
    let mut lab = lab("window-recipe-changed", Setup::default(), standard);
    type_steps(&mut lab, "77");
    change_recipe_outside(&lab, 5);
    lab.click("Save recipe");
    assert_eq!(steps_on_disk(&lab), 5, "their work is still there");
    lab.expect("The recipe file was changed by another program");
    assert_eq!(steps_shown(&lab), "77", "and so is mine");
    lab.click("Replace the file with mine");
    assert_eq!(steps_on_disk(&lab), 77);

    type_steps(&mut lab, "78");
    change_recipe_outside(&lab, 6);
    lab.click("Save recipe");
    lab.click("Take the recipe of the file, drop mine");
    assert_eq!(steps_shown(&lab), "6");
    assert!(!says_not_saved(&lab));
}

#[test]
fn a_recipe_that_cannot_be_saved_stays_with_the_reason_and_keeps_the_window_open() {
    use train_support::{Setup, lab, standard};
    let mut lab = lab("window-recipe-fails", Setup::default(), standard);
    let failure = CoreFailure::other("EL-IR-223", "the disk is full");
    *lab.source.save_failure.lock().unwrap() = Some(failure);
    type_steps(&mut lab, "77");
    ask_to_close_the_project(&mut lab);
    lab.click("Save and close");
    lab.harness.run();
    assert!(
        lab.harness.state().state().project.is_some(),
        "the project stays open"
    );
    lab.expect("The recipe was not saved");
    lab.expect("Saving “recipes/train.json” failed.");
    lab.unfold("Technical details");
    lab.expect("Typical causes: the disk is full");
    let details = lab
        .harness
        .get_by_role_and_label(Role::MultilineTextInput, "Technical details")
        .value()
        .unwrap_or_default();
    assert!(details.contains("EL-IR-223"), "{details}");
    assert_eq!(steps_shown(&lab), "77");
    *lab.source.save_failure.lock().unwrap() = None;
    lab.click("Save again");
    assert_eq!(steps_on_disk(&lab), 77);
}

/// After a save that did not work nobody knows which recipe counts, the one on screen or the one
/// in the file. No run starts before that is settled, whatever asks for one.
#[test]
fn no_run_starts_from_a_recipe_that_could_not_be_saved() {
    use train_support::{Setup, lab, standard};
    let is_off = |lab: &train_support::Lab| {
        common::control(&lab.harness, Role::Button, "Start training")
            .accesskit_node()
            .is_disabled()
    };
    let mut full = lab("window-recipe-undecided", Setup::default(), standard);
    let failure = CoreFailure::other("EL-IR-223", "the disk is full");
    *full.source.save_failure.lock().unwrap() = Some(failure);
    type_steps(&mut full, "77");
    full.click("Save recipe");
    assert!(is_off(&full));
    full.expect("The recipe is not saved.");
    common::press(&mut full.harness, Modifiers::CTRL, Key::Enter);
    common::wait_until_idle(&mut full.harness);
    assert!(full.calls().starts.is_empty());
    *full.source.save_failure.lock().unwrap() = None;
    full.click("Save again");
    assert!(!is_off(&full));
    full.click("Start training");
    assert_eq!(full.calls().starts[0].0.steps, 77);

    let mut theirs = lab("window-recipe-whose", Setup::default(), standard);
    type_steps(&mut theirs, "77");
    change_recipe_outside(&theirs, 5);
    theirs.click("Save recipe");
    assert!(is_off(&theirs));
    theirs.expect("First choose at the top of the recipe which one counts");
    theirs.click("Take the recipe of the file, drop mine");
    theirs.click("Start training");
    assert_eq!(theirs.calls().starts[0].0.steps, 5);
}

#[test]
fn a_recipe_with_a_text_that_is_no_number_is_not_saved_without_it() {
    use train_support::{Setup, lab, standard};
    let mut lab = lab("window-recipe-unreadable", Setup::default(), standard);
    type_steps(&mut lab, "many");
    lab.click("Save recipe");
    assert_eq!(steps_on_disk(&lab), 100);
    lab.expect("one field holds a value EasyLabs cannot read");
    type_steps(&mut lab, "77");
    assert!(!lab.shows("one field holds a value EasyLabs cannot read"));
    lab.click("Save recipe");
    assert_eq!(steps_on_disk(&lab), 77);
}

#[test]
fn saving_makes_the_first_recipe_file_of_a_project() {
    use design_support::{Setup, design, graph, node};
    let first = graph("model", vec![node("input_1", "std.input", &[], &[])]);
    let mut design = design("window-recipe-first", Setup::new(first).on_core());
    let project = design.core.open_project(&design.folder).unwrap();
    assert!(project.recipes.is_empty());
    design.press(Modifiers::CTRL, Key::Num4);
    let no_file = "This project has no recipe file yet";
    assert!(design.shown_containing(no_file));
    design.click(Role::Button, "Save recipe");
    design.idle();
    let project = design.core.open_project(&design.folder).unwrap();
    assert_eq!(project.recipes, ["recipes/default.json"]);
    assert!(!design.shown_containing(no_file));
}

/// Below the curve stands in words what the loss means, where it began and where it stands.
#[test]
fn a_sentence_under_the_curve_says_what_the_loss_means_and_how_it_changed() {
    use train_support::{Setup, lab, standard, started, step};
    let mut lab = lab("window-loss-note", Setup::default(), standard);
    lab.click("Start training");
    lab.send(0, vec![started("run-1", 0), step(1, 2.0)]);
    lab.expect("The loss says how far the answers of the model are from the right ones");
    lab.expect("At the start it is 2.000.");
    lab.send(0, vec![step(2, 1.5), step(3, 1.25)]);
    lab.expect("At the start it was 2.000, after 3 steps it is 1.250.");
}

/// A technical word of the area leads to its entry in the glossary.
#[test]
fn a_word_of_the_area_train_opens_its_entry_in_the_glossary() {
    use easylabs_workbench::Area;
    use train_support::{Setup, lab, standard};
    let mut lab = lab("window-words", Setup::default(), standard);
    lab.open_more();
    lab.unfold("Advanced: learning rate, loss and more");
    lab.harness
        .get_by_role_and_label(Role::Link, "Learning rate: open in the glossary")
        .scroll_to_me();
    lab.harness.run();
    lab.harness
        .get_by_role_and_label(Role::Link, "Learning rate: open in the glossary")
        .click();
    common::wait_until_idle(&mut lab.harness);
    assert_eq!(lab.harness.state().state().area, Area::Start);
    lab.harness
        .get_by_role_and_label(Role::Article, "Learning rate");
}

/// A graph as large as the profile allows takes no further block, and the card names the
/// button that raises the approval; no setting does that.
#[test]
fn a_full_graph_names_the_button_that_allows_more_nodes() {
    use design_support::{Setup, design, graph, node};
    use easylabs_ir::SafetyProfile;
    use easylabs_workbench::FakeCore;
    let most = SafetyProfile::Learning
        .limits(&FakeCore::HARDWARE)
        .graph
        .max_nodes;
    let nodes = (0..most)
        .map(|index| node(&format!("input_{index}"), "std.input", &[], &[]))
        .collect();
    let mut design = design("window-full-graph", Setup::new(graph("model", nodes)));
    design.click(Role::Button, "Insert Linear");
    assert!(design.shown_containing("The block could not be added"));
    assert!(design.shown_containing(
        "The profile “Standard” allows more here. Click the name of the project at the top, \
         then “Change limits…”"
    ));
    let button = design
        .harness
        .query_by_role_and_label(Role::Button, "Change limits…");
    assert!(button.is_some(), "it stands at the bottom as well now");
    assert_eq!(design.graph().nodes.len(), most);
}

/// The button of the block search leads to the blocks the project has, and says below, not
/// only on hover, how a new one is made.
#[test]
fn the_button_for_own_blocks_says_where_it_leads_and_how_blocks_are_made() {
    use design_support::{Setup, design, graph, node};
    use easylabs_workbench::Area;
    let first = graph("model", vec![node("input_1", "std.input", &[], &[])]);
    let mut design = design("window-own-blocks", Setup::new(first));
    assert!(design.shown_containing("There you also make new ones, with “New block…”."));
    design.click(Role::Button, "See your own blocks");
    assert_eq!(design.harness.state().state().area, Area::Library);
}

/// What few people change is folded behind one line. Behind it, what a run builds on and the kind
/// of training are folded too, before the first finished run as well as after it: their lines say
/// what applies, and a click opens them.
#[test]
fn what_few_people_need_is_folded_also_when_a_run_has_finished() {
    use easylabs_gui::areas::RunPhase;
    use easylabs_workbench::FakeStart;
    use train_support::{Setup, interrupted, lab, standard};
    let offering = || Setup {
        core: Some(Box::new(|core: easylabs_workbench::FakeCoreBuilder| {
            core.fake_start(FakeStart {
                choices: Some(Vec::new()),
                ..FakeStart::default()
            })
        })),
        ..Setup::default()
    };
    let radio = |lab: &train_support::Lab, name: &str| {
        lab.harness
            .query_by_role_and_label(Role::RadioButton, name)
            .is_some()
    };
    let mut first = lab("window-first-folded", offering(), standard);
    assert!(!first.shows("What to start from?") && !first.shows("Processor (CPU)"));
    first.open_more();
    first.expect("Processor (CPU)");
    first.expect("What to start from? Now: new, with random numbers");
    assert!(!radio(&first, "From a run") && !radio(&first, "Adapt with LoRA"));
    first.unfold("Kind of training: Train normally");
    assert!(radio(&first, "Adapt with LoRA"));

    let (mut entry, log) = interrupted("run-old", 5);
    entry.phase = RunPhase::Finished;
    let mut later = lab("window-later-folded", offering(), move |core, recipe| {
        standard(core, recipe).with_run(entry, log, Some(5))
    });
    later.open_more();
    assert!(!radio(&later, "From a run") && !radio(&later, "Adapt with LoRA"));
    later.unfold("What to start from? Now: new, with random numbers");
    later.unfold("Kind of training: Train normally");
    assert!(radio(&later, "From a run") && radio(&later, "Adapt with LoRA"));
}

/// The inspector shows what a node has. No measured value ever reaches it, so nothing there
/// promises one.
#[test]
fn the_inspector_promises_no_measured_values() {
    use design_support::{Setup, design, graph, node};
    let first = graph("model", vec![node("lin_1", "std.linear", &[], &[])]);
    let mut design = design("window-no-metrics", Setup::new(first));
    design.click_node("lin_1");
    assert!(design.shown("GETS DATA FROM"), "{:#?}", design.labels());
    assert!(!design.shown_containing("Metrics"));
}

/// The start button tells of the key the settings bind, and of none if there is none.
#[test]
fn the_start_button_names_the_key_the_settings_bind() {
    use easylabs_workbench::{ActionId, ActionRegistry, KeyChord};
    use train_support::{Setup, lab, standard};
    let bound = |chords: Vec<KeyChord>| Setup {
        look: Some(Box::new(
            move |settings: &mut easylabs_workbench::AppSettings| {
                ActionRegistry::standard()
                    .unwrap()
                    .rebind(&mut settings.shortcuts, ActionId::StartRun, chords)
                    .unwrap();
            },
        )),
        ..Setup::default()
    };
    let told = |lab: &train_support::Lab| {
        lab.harness
            .get_by_role_and_label(Role::Button, "Start training")
            .accesskit_node()
            .description()
    };
    let usual = lab("window-key-standard", Setup::default(), standard);
    assert_eq!(told(&usual).as_deref(), Some("Shortcut: Ctrl+Enter."));
    let other = vec![KeyChord::parse("Ctrl+Shift+F9").unwrap()];
    let other = lab("window-key-other", bound(other), standard);
    assert_eq!(told(&other).as_deref(), Some("Shortcut: Ctrl+Shift+F9."));
    let none = lab("window-key-none", bound(Vec::new()), standard);
    assert_eq!(told(&none), None);
}

/// Only a run that is computed has a learning rate now. Experts read it below the curve.
#[test]
fn the_learning_rate_of_a_stopped_run_is_that_of_its_last_step() {
    use train_support::{Setup, checkpoint, lab, standard, started, step};
    let experts = Setup {
        expert: true,
        ..Setup::default()
    };
    let mut lab = lab("window-last-rate", experts, standard);
    lab.click("Start training");
    lab.send(0, vec![started("run-1", 0), step(1, 2.0), checkpoint(1)]);
    lab.expect("Learning rate now: 0.01");
    lab.click("Pause");
    common::wait_until_idle(&mut lab.harness);
    lab.expect("Learning rate at the last step: 0.01");
    assert!(!lab.shows("Learning rate now"));
}

/// The seed a run was computed with stands where experts look at the run.
#[test]
fn the_area_train_shows_the_seed_of_the_run() {
    let mut design = changed_graph_in(Arrangement::Expert, "window-run-seed");
    design.press(Modifiers::CTRL, Key::Num4);
    design.click(Role::Button, SAVE_AND_START);
    design.idle();
    assert_eq!(train_support::recipe(5).seed, 1);
    assert!(design.shown_containing("Seed: 1"));
}

/// The list of what goes to another machine was read from the graph file as it was before the
/// changes on screen. Once they are saved the new graph can need other files, for example a
/// block of the project: nothing starts before the window has read and shown the list again.
#[test]
fn a_graph_saved_for_a_start_shows_again_what_goes_to_another_machine() {
    use design_support::{Setup, design, graph, node};
    use easylabs_workbench::{
        FakeMachines, MachineConnection, MachineFacts, MachineInfo, SentFile, SentKind,
    };
    let attic = MachineInfo {
        id: "id-of-Attic".to_owned(),
        connection: MachineConnection {
            name: "Attic".to_owned(),
            host: "lab.example".to_owned(),
            port: MachineConnection::SSH_PORT,
            user: "anna".to_owned(),
            key_file: None,
            folder: MachineConnection::usual_folder("anna"),
        },
        facts: Some(MachineFacts {
            system: "Linux".to_owned(),
            architecture: "x86_64".to_owned(),
            memory_mib: 32 * 1024,
            cards: Vec::new(),
            silent_driver: false,
        }),
    };
    let machines = FakeMachines {
        machines: Some(vec![attic]),
        files: Some(vec![SentFile {
            kind: SentKind::Run,
            file: "graphs/main.json".to_owned(),
            bytes: 1024,
        }]),
        ..FakeMachines::default()
    };
    let first = graph("model", vec![node("input_1", "std.input", &[], &[])]);
    let setup = Setup::new(first).on_core().core(|builder| {
        builder
            .recipe("recipes/default.json", train_support::recipe(5))
            .fake_machines(machines)
    });
    let mut design = design("window-save-and-send", setup);
    design.click(Role::Button, "Insert Linear");
    design.press(Modifiers::CTRL, Key::Num4);
    design.click(Role::DisclosureTriangle, "More settings");
    design.click(Role::RadioButton, "Attic at anna@lab.example");
    assert_eq!(design.core.calls(CoreMethod::FilesToSend), 1);
    // For another machine the button only saves, and the sentence above it says why.
    assert!(!design.shown(SAVE_AND_START));
    assert!(design.shown_containing("After that, this place shows what is sent to the machine"));
    design.click(Role::Button, "Save the graph");
    assert!(!design.unsaved(), "the graph is saved");
    assert_eq!(
        design.core.calls(CoreMethod::StartRunOn),
        0,
        "the run was sent with the list of the graph before"
    );
    assert_eq!(design.core.calls(CoreMethod::FilesToSend), 2);
    design.click(Role::Button, "Start training");
    assert_eq!(design.core.calls(CoreMethod::StartRunOn), 1);
}
