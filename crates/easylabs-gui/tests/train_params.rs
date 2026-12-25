//! The settings of loss, optimizer and learning rate schedule in the area Train: each is
//! reached and changed, a wrong value stays in its row and keeps the start off, and one step
//! back takes exactly one change back.

mod common;
mod train_support;

use easylabs_api::{BlockKind, BlockSpec, GradientCheck, ParamKind, ParamSpec, Source};
use easylabs_i18n::Language;
use easylabs_ir::{BlockId, ParamValue, Recipe, SafetyProfile};
use easylabs_workbench::{Acceptance, BlockInfo, BlockSlot, NewProject, TaskContext};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use train_support::{Lab, Setup, TestSource, lab, standard};

fn block(id: &str, title: &str, kind: BlockKind, params: Vec<ParamSpec>) -> BlockInfo {
    BlockInfo {
        spec: BlockSpec {
            params,
            ..BlockSpec::native(id, kind, title, "What it does.")
        },
        texts: None,
        acceptance: Acceptance::Passed {
            gradient: GradientCheck::NotApplicable,
            values: None,
        },
        file: None,
        refuses_tokens: false,
    }
}

fn float(name: &str, default: f64) -> ParamSpec {
    ParamSpec::optional(
        name,
        ParamKind::Float,
        ParamValue::Float(default),
        &format!("About {name}."),
    )
}

/// The blocks the recipe of the tests uses, with settings of their own.
fn blocks() -> Vec<BlockInfo> {
    let warmup = ParamSpec::optional(
        "warmup",
        ParamKind::Int,
        ParamValue::Int(0),
        "How long the rate rises.",
    );
    vec![
        block(
            "std.cross_entropy",
            "Cross entropy",
            BlockKind::Loss,
            Vec::new(),
        ),
        block(
            "std.sgd",
            "SGD",
            BlockKind::Optimizer,
            vec![float("momentum", 0.0), float("decay", 0.0).advanced()],
        ),
        block(
            "std.constant",
            "Constant rate",
            BlockKind::Schedule,
            vec![
                ParamSpec::required("lr", ParamKind::Float, "The learning rate."),
                warmup,
            ],
        ),
    ]
}

fn expert() -> Setup {
    Setup {
        expert: true,
        blocks: blocks(),
        ..Setup::default()
    }
}

impl Lab {
    fn value_of(&self, label: &str) -> String {
        self.harness
            .get_by_role_and_label(Role::TextInput, label)
            .value()
            .unwrap_or_default()
    }

    /// Replaces the text of the field `label` by `text`, letter by letter, and leaves the
    /// field with Tab.
    fn enter(&mut self, label: &str, text: &str) {
        self.harness
            .get_by_role_and_label(Role::TextInput, label)
            .scroll_to_me();
        self.harness.run();
        self.harness
            .get_by_role_and_label(Role::TextInput, label)
            .focus();
        self.harness.run();
        self.harness.key_press_modifiers(common::CTRL, Key::A);
        self.harness.run();
        for letter in text.chars() {
            self.harness
                .get_by_role_and_label(Role::TextInput, label)
                .type_text(&letter.to_string());
            self.harness.run();
        }
        self.harness.key_press(Key::Tab);
        common::wait_until_idle(&mut self.harness);
    }

    /// Opens the list `list` of the recipe.
    fn open(&mut self, list: &str) {
        self.harness
            .get_by_role_and_label(Role::ComboBox, list)
            .scroll_to_me();
        self.harness.run();
        self.harness
            .get_by_role_and_label(Role::ComboBox, list)
            .click();
        self.harness.run();
    }

    /// Chooses the entry `name` in the list `list` of the recipe.
    fn choose(&mut self, list: &str, name: &str) {
        self.open(list);
        self.click(name);
    }

    /// What the box of the list `list` shows, and what is said about it.
    fn chosen(&self, list: &str) -> (String, String) {
        let shown = self.harness.get_by_role_and_label(Role::ComboBox, list);
        let about = shown.accesskit_node().description();
        (shown.value().unwrap_or_default(), about.unwrap_or_default())
    }

    /// What is said about the entry `name` of the list that is open.
    fn about_entry(&self, name: &str) -> String {
        let entry = self.harness.get_by_role_and_label(Role::Button, name);
        entry.accesskit_node().description().unwrap_or_default()
    }

    /// Undo with the keyboard on no text field, so that it reaches the recipe.
    fn undo(&mut self) {
        self.harness
            .get_by_role_and_label(Role::Button, "Refresh")
            .focus();
        self.harness.run();
        common::press(&mut self.harness, Modifiers::CTRL, Key::Z);
    }

    fn can_start(&self) -> bool {
        !common::control(&self.harness, Role::Button, "Start training")
            .accesskit_node()
            .is_disabled()
    }

    /// Starts a run and gives its recipe.
    fn started_recipe(&mut self) -> Recipe {
        self.click("Start training");
        let calls = self.calls();
        calls.starts.last().expect("a run starts").0.clone()
    }
}

#[test]
fn a_setting_goes_into_the_run_and_the_others_keep_their_defaults() {
    let mut lab = lab("params-set", expert(), standard);
    lab.expect("About momentum.");
    lab.enter("momentum", "0.9");
    let recipe = lab.started_recipe();
    let params = &recipe.optimizer.params;
    assert_eq!(params.get("momentum"), Some(&ParamValue::Float(0.9)));
    assert_eq!(params.len(), 1, "a default is not written down: {params:?}");
}

#[test]
fn a_whole_number_has_buttons_and_each_click_is_one_step() {
    let mut lab = lab("params-steps", expert(), standard);
    lab.click("Increase warmup");
    lab.click("Increase warmup");
    assert_eq!(lab.value_of("warmup"), "2");
    lab.undo();
    assert_eq!(lab.value_of("warmup"), "1");
    lab.undo();
    assert_eq!(lab.value_of("warmup"), "0");
}

#[test]
fn typing_in_two_rows_is_two_steps_back() {
    let mut lab = lab("params-undo", expert(), standard);
    lab.enter("momentum", "0.75");
    lab.enter("decay", "0.25");
    lab.undo();
    assert_eq!(lab.value_of("decay"), "0.0");
    assert_eq!(
        lab.value_of("momentum"),
        "0.75",
        "only the last change went"
    );
    lab.undo();
    assert_eq!(lab.value_of("momentum"), "0.0");
}

#[test]
fn a_wrong_value_stays_in_its_row_and_keeps_the_start_off() {
    let mut lab = lab("params-wrong", expert(), standard);
    lab.enter("momentum", "much");
    assert_eq!(lab.value_of("momentum"), "much");
    lab.expect("is not a number");
    lab.expect("A setting of a block needs a fix.");
    assert!(!lab.can_start());
    // Another setting of the same block does not wipe it away.
    lab.enter("decay", "0.5");
    assert_eq!(lab.value_of("momentum"), "much");
    assert!(!lab.can_start());
    lab.enter("momentum", "0.5");
    assert!(lab.can_start());
}

#[test]
fn both_places_show_the_one_learning_rate() {
    let mut lab = lab("params-rate", expert(), standard);
    assert_eq!(lab.value_of("Learning rate"), "0.01");
    assert_eq!(lab.value_of("lr"), "0.01");
    lab.enter("lr", "0.05");
    assert_eq!(lab.value_of("Learning rate"), "0.05");
    lab.enter("Learning rate", "0.2");
    assert_eq!(lab.value_of("lr"), "0.2");
    // What one place refuses, the other does not let through.
    lab.enter("lr", "-1");
    lab.expect("is not a learning rate");
    assert!(!lab.can_start());
}

#[test]
fn a_setting_the_block_does_not_have_is_named_and_removed() {
    let mut lab = lab("params-unknown", expert(), |core, mut recipe| {
        let stray = ParamValue::Float(0.1);
        recipe.optimizer.params.insert("lr_old".to_owned(), stray);
        TestSource::new(core, recipe)
    });
    lab.expect("The recipe sets “lr_old”");
    assert!(!lab.can_start(), "the engine refuses it at the start");
    lab.click("Remove “lr_old”");
    assert!(lab.can_start());
    assert!(lab.started_recipe().optimizer.params.is_empty());
}

/// A block of the project gets a setting in an editor: the row is there when the person comes
/// back, and what the recipe sets no longer counts as unknown.
#[test]
fn the_settings_follow_a_block_that_another_program_changed() {
    let own = |params| block("my_sgd", "My SGD", BlockKind::Optimizer, params);
    let edited_elsewhere = |lab: &mut Lab, block: BlockInfo| {
        lab.harness.input_mut().focused = false;
        lab.harness.step();
        assert!(lab.source.core.add_own_block(&lab.folder, block));
        lab.harness.input_mut().focused = true;
        lab.harness.step();
        common::wait_until_idle(&mut lab.harness);
    };
    let mut lab = lab("params-edited-block", expert(), |core, mut recipe| {
        let share = ParamValue::Float(0.25);
        recipe.optimizer.id = BlockId::new("my_sgd");
        recipe.optimizer.params.insert("share".to_owned(), share);
        TestSource::new(core, recipe)
    });
    edited_elsewhere(&mut lab, own(Vec::new()));
    lab.expect("The recipe sets “share”");
    assert!(!lab.can_start());

    edited_elsewhere(&mut lab, own(vec![float("share", 0.5)]));
    assert!(!lab.shows("The recipe sets “share”"));
    assert_eq!(lab.value_of("share"), "0.25");
    assert!(lab.can_start());
}

#[test]
fn a_wrong_setting_of_the_recipe_file_keeps_the_start_off_unseen() {
    let setup = Setup {
        blocks: blocks(),
        ..Setup::default()
    };
    let lab = lab("params-file", setup, |core, mut recipe| {
        let wrong = ParamValue::Text("much".to_owned());
        recipe.optimizer.params.insert("momentum".to_owned(), wrong);
        TestSource::new(core, recipe)
    });
    assert!(!lab.can_start());
    lab.expect("It stands under “More settings”");
}

#[test]
fn the_simple_view_reaches_every_setting_through_its_folds() {
    let setup = Setup {
        blocks: blocks(),
        language: Language::De,
        ..Setup::default()
    };
    let mut lab = lab("params-folds", setup, standard);
    let hidden = |lab: &Lab, label: &str| {
        let row = lab.harness.query_by_role_and_label(Role::TextInput, label);
        row.is_none()
    };
    assert!(hidden(&lab, "momentum"));
    for fold in [
        "Mehr Einstellungen",
        "Erweitert: Lernrate, Verlust und mehr",
        "Weitere Einstellungen: Optimierer",
    ] {
        lab.unfold(fold);
    }
    assert!(!hidden(&lab, "momentum") && !hidden(&lab, "decay"));
}

/// The blocks of the tests, a formula loss of the project that suits text, one that computes
/// with `target`, and a script that does not take the numbers of tokens either.
fn blocks_with_own_losses() -> Vec<BlockInfo> {
    let own = |id: &str, title: &str, source: Source, refuses_tokens: bool| {
        let mut info = block(id, title, BlockKind::Loss, Vec::new());
        info.spec.source = source;
        info.refuses_tokens = refuses_tokens;
        info
    };
    let picking = "-mean(pick(log_softmax(pred), target))".to_owned();
    let squares = "mean(square(pred - target))".to_owned();
    let script = "fn loss(prediction, target) { mean(prediction - target) }".to_owned();
    let mut all = blocks();
    all.extend([
        own("my.text", "Loss for text", Source::Formula(picking), false),
        own("my.squares", "Squares", Source::Formula(squares), true),
        own("my.script", "Script", Source::Script(script), true),
    ]);
    all
}

/// The recipe calls a block what the area Design calls it. Its id, which the recipe file says,
/// shows where the name is pointed at, and is read after it.
#[test]
fn the_lists_show_titles_and_the_id_where_a_name_is_pointed_at() {
    let mut lab = lab("params-titles", expert(), standard);
    for (list, title, id) in [
        ("Loss", "Cross entropy", "std.cross_entropy"),
        ("Optimizer", "SGD", "std.sgd"),
        ("Learning rate schedule", "Constant rate", "std.constant"),
    ] {
        assert_eq!(lab.chosen(list), (title.to_owned(), id.to_owned()));
        lab.open(list);
        assert_eq!(lab.about_entry(title), id);
        assert!(!lab.shows(id), "{id} stands there unasked");
        let entry = lab.harness.get_by_role_and_label(Role::Button, title);
        let place = entry.rect().center();
        lab.harness.hover_at(place);
        // It waits for the pointer to rest.
        lab.harness.run_steps(8);
        lab.expect(id);
        lab.click(title);
    }
}

/// A copy of a block has the title of the first copy. Its id tells the two apart, and what is
/// chosen by it is what runs.
#[test]
fn two_blocks_with_the_same_title_are_told_apart_by_their_id() {
    let copy = |id| block(id, "My SGD (variant)", BlockKind::Optimizer, Vec::new());
    let mut blocks = blocks();
    blocks.extend([copy("my_sgd_variant_1"), copy("my_sgd_variant_2")]);
    let setup = Setup {
        expert: true,
        blocks,
        ..Setup::default()
    };
    let mut lab = lab("params-same-title", setup, standard);
    lab.open("Optimizer");
    lab.expect("My SGD (variant) (my_sgd_variant_1)");
    lab.click("My SGD (variant) (my_sgd_variant_2)");
    let (shown, about) = lab.chosen("Optimizer");
    assert_eq!(shown, "My SGD (variant) (my_sgd_variant_2)");
    assert_eq!(about, "my_sgd_variant_2");
    lab.choose("Optimizer", "SGD");
    assert_eq!(
        lab.chosen("Optimizer").0,
        "SGD",
        "no other one is called so"
    );
    lab.choose("Optimizer", "My SGD (variant) (my_sgd_variant_1)");
    let started = lab.started_recipe().optimizer.id;
    assert_eq!(started, BlockId::new("my_sgd_variant_1"));
}

/// The blocks EasyLabs comes with, as a new project lists them.
fn built_in_blocks(test: &str) -> Vec<BlockInfo> {
    let scratch = common::scratch_folder(test);
    let core = common::real::live_core(&scratch);
    let request = NewProject {
        template: "tiny-bytes".to_owned(),
        folder: common::project_folder(&scratch),
        name: "Demo".to_owned(),
        profile: SafetyProfile::Learning,
        language: Language::En,
    };
    let task = &TaskContext::detached();
    let project = core.create_project(&request, task).unwrap();
    core.blocks(&project, task).unwrap()
}

/// The titles are those of the language of the window.
#[test]
fn the_built_in_blocks_are_called_by_their_title_in_the_language_of_the_window() {
    let built_in = built_in_blocks("params-real-titles");
    for (language, list, constant, cosine) in [
        (
            Language::En,
            "Learning rate schedule",
            "Constant rate",
            "Cosine decay",
        ),
        (
            Language::De,
            "Lernratenplan",
            "Feste Lernrate",
            "Kosinus-Abfall",
        ),
    ] {
        let setup = Setup {
            expert: true,
            language,
            blocks: built_in.clone(),
            ..Setup::default()
        };
        let mut lab = lab(&format!("params-titles-{language:?}"), setup, standard);
        assert_eq!(
            lab.chosen(list),
            (constant.to_owned(), "std.constant".to_owned())
        );
        lab.open(list);
        assert_eq!(lab.about_entry(cosine), "std.cosine");
    }
}

/// The loss is judged where it is chosen, in words and before a start: the list says it, the
/// line below says what to do, and the start says where that stands.
#[test]
fn a_loss_that_does_not_suit_text_says_so_when_it_is_chosen() {
    let setup = Setup {
        expert: true,
        blocks: blocks_with_own_losses(),
        ..Setup::default()
    };
    let mut lab = lab("params-loss-fit", setup, standard);
    let blocked = "The loss does not suit the data.";
    assert!(!lab.shows(blocked) && lab.can_start());

    lab.choose("Loss", "Squares (does not suit the data)");
    lab.expect("Let pick read them, for example -mean(pick(log_softmax(pred), target))");
    lab.expect(blocked);
    assert!(!lab.can_start());

    lab.choose("Loss", "Script (does not suit the data)");
    lab.expect("Give the script a function accepts");
    assert!(!lab.shows("Let pick read them") && !lab.can_start());

    lab.choose("Loss", "Loss for text");
    assert!(!lab.shows(blocked) && !lab.shows("Does not suit the data"));
    assert_eq!(lab.started_recipe().loss.id.as_str(), "my.text");
}

/// In the simple arrangement the choice of the loss is folded away. A recipe file may name
/// any loss, so the start says why it waits and where to look.
#[test]
fn a_recipe_with_a_loss_that_does_not_suit_text_does_not_start() {
    for (language, blocked) in [
        (Language::En, "under “More settings”"),
        (Language::De, "unter „Mehr Einstellungen“"),
    ] {
        let setup = Setup {
            language,
            blocks: blocks_with_own_losses(),
            ..Setup::default()
        };
        let test = format!("params-loss-file-{language:?}");
        let lab = lab(&test, setup, |core, mut recipe| {
            recipe.loss.id = BlockId::new("my.squares");
            TestSource::new(core, recipe)
        });
        lab.expect(blocked);
        assert!(!lab.shows("pick(log_softmax(pred), target)"));
    }
}

/// Every setting of every loss, optimizer and schedule EasyLabs comes with has its row, with
/// its text in both languages.
#[test]
fn every_setting_of_the_built_in_blocks_has_its_row() {
    let built_in = built_in_blocks("params-built-in");
    let mut rows = 0;
    for slot in BlockSlot::ALL {
        let of_kind = built_in.iter().filter(|info| info.spec.kind == slot.kind());
        for (index, used) in of_kind.enumerate() {
            for language in [Language::En, Language::De] {
                let setup = Setup {
                    expert: true,
                    language,
                    blocks: built_in.clone(),
                    ..Setup::default()
                };
                let test = format!("params-real-{}-{index}", slot.name());
                let id = used.spec.id.clone();
                let lab = lab(&test, setup, move |core, mut recipe| {
                    let chosen = match slot {
                        BlockSlot::Loss => &mut recipe.loss,
                        BlockSlot::Optimizer => &mut recipe.optimizer,
                        BlockSlot::Schedule => &mut recipe.schedule,
                    };
                    chosen.id = id;
                    TestSource::new(core, recipe)
                });
                for param in &used.spec.params {
                    let role = match param.kind {
                        ParamKind::Bool => Role::Switch,
                        _ => Role::TextInput,
                    };
                    let mut found = lab.harness.query_all_by_role_and_label(role, &param.name);
                    assert!(found.next().is_some(), "{}: {}", used.spec.id, param.name);
                    let texts = used.texts.as_ref().expect("built-in blocks have texts");
                    lab.expect(texts.params[&param.name].get(language));
                    rows += 1;
                }
            }
        }
    }
    assert!(rows > 0, "there are built-in settings to look at");
}
