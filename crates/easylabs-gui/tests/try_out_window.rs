//! The window "Try it": every state it can be in, in both languages, an answer that arrives
//! piece by piece, is cancelled, refused or breaks off, two models beside each other, the
//! line of the command line, and what happens to an answer when the window is closed,
//! another project is opened or the program ends.
//!
//! The stand-in core plays its answers by a clock the test moves.

mod common;
mod try_out_support;

use easylabs_i18n::Language;
use easylabs_ir::SafetyProfile;
use easylabs_workbench::{
    Arrangement, CoreFailure, CoreMethod, FakeTryOut, JobEnd, JobMessage, Navigation, TryOutChance,
    TryOutInput, TryOutModel, TryOutOutput, TryOutSettings,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Rect, ViewportCommand, ViewportEvent, ViewportId};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use try_out_support::{Setup, TryOut, classes, letters, offering, text};

const BOTH: [Language; 2] = [Language::En, Language::De];

/// Opens the settings of the answer and writes `value` into the field `key`.
#[track_caller]
fn set(window: &mut TryOut, key: &str, value: &str) {
    let label = window.text(key);
    if window
        .harness
        .query_by_role_and_label(Role::TextInput, &label)
        .is_none()
    {
        let title = window.text("try_out.settings.title");
        window.press_node(Role::DisclosureTriangle, &title);
    }
    write(window, &label, value);
}

/// Replaces the text of the field `label` by `value`, as a person does with the keyboard.
#[track_caller]
fn write(window: &mut TryOut, label: &str, value: &str) {
    let harness = &mut window.harness;
    harness
        .get_by_role_and_label(Role::TextInput, label)
        .focus();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    harness.key_press(Key::Backspace);
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, label)
        .type_text(value);
    harness.run();
}

/// The place of the part `name` of the window "Try it".
#[track_caller]
fn place(window: &TryOut, role: Role, name: &str) -> Rect {
    let title = window.text("window.try_out");
    let whole = window.harness.get_by_role_and_label(Role::Window, &title);
    whole.get_by_role_and_label(role, name).rect()
}

/// Fails unless the part `name` can be seen: below the button that closes the window, where
/// the page begins, and above the edge of the window.
#[track_caller]
fn assert_in_view(window: &TryOut, role: Role, name: &str) {
    let title = window.text("window.try_out");
    let whole = window.harness.get_by_role_and_label(Role::Window, &title);
    let bottom = whole.rect().bottom();
    let close = window.text("window_placeholder.close");
    let top = place(window, Role::Button, &close).bottom();
    let part = place(window, role, name);
    assert!(
        top < part.top() && part.bottom() < bottom,
        "“{name}” at {part:?} is not between {top} and {bottom}"
    );
}

/// What the field `label` holds.
#[track_caller]
fn held(window: &TryOut, label: &str) -> String {
    window
        .harness
        .get_by_role_and_label(Role::TextInput, label)
        .value()
        .unwrap_or_default()
}

/// What stands in the field of the answer: the input and what the model wrote after it.
#[track_caller]
fn answered(window: &TryOut) -> String {
    let field = window.text("try_out.answer.text");
    let field = window.harness.get_by_role_and_label(Role::Group, &field);
    let lines: Vec<String> = field
        .query_all_by(|node| node.role() == Role::Label)
        .filter_map(|line| {
            let line = line.accesskit_node();
            line.value().or_else(|| line.label())
        })
        .collect();
    assert!(!lines.is_empty(), "the answer is on screen");
    lines.concat()
}

/// The messages of an answer that writes the letters `written` one after the other.
fn writes(written: &[&str]) -> Vec<(u64, JobMessage)> {
    let pieces = (0_u32..).zip(written).map(|(index, letter)| {
        let chance = TryOutChance {
            id: letter.bytes().next().map_or(0, u32::from),
            name: text(letter, letter),
            probability: 0.75,
        };
        let piece = TryOutOutput::Token {
            index,
            text: (*letter).to_owned(),
            best: vec![chance.clone()],
            chosen: chance,
        };
        (10, JobMessage::Output(piece))
    });
    pieces
        .chain([(20, JobMessage::Ended(JobEnd::Finished))])
        .collect()
}

#[test]
fn without_a_trained_model_the_window_says_what_is_missing_and_leads_to_train() {
    for language in BOTH {
        let empty = Setup::new(offering(Vec::new())).language(language);
        let mut window = empty.open("try-out-no-run");
        window.expect("try_out.empty.no_run");
        window.expect("try_out.empty.no_run_hint");
        window.click("try_out.empty.go_to_train");
        assert_eq!(
            window.harness.state().state().area,
            easylabs_workbench::Area::Train
        );

        let mut early = Setup::new(offering(vec![letters("run-1")])).language(language);
        early.checkpoints = false;
        let window = early.open("try-out-no-checkpoint");
        window.expect("try_out.empty.no_checkpoint");
        window.expect("try_out.empty.no_checkpoint_hint");
    }
}

#[test]
fn the_header_opens_the_window_from_every_area() {
    for language in BOTH {
        let setup = Setup::new(offering(vec![letters("run-1")])).language(language);
        let mut window = setup.closed("try-out-header");
        for key in [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
        ] {
            window.press(Modifiers::CTRL, key);
            assert!(!window.is_open(), "{key:?}");
            window.click_in_header("window.try_out");
            assert!(window.is_open(), "{key:?}");
            window.expect("try_out.ask");
            window.click("window_placeholder.close");
        }
    }
}

#[test]
fn while_the_window_reads_it_says_so_and_what_fails_can_be_read_again() {
    for language in BOTH {
        let setup = Setup::new(offering(vec![letters("run-1")])).language(language);
        let mut window = setup.closed("try-out-reading");
        let broken = CoreFailure::other("EL-CORE-147", "no place for an input");
        window
            .core
            .set_failure(CoreMethod::TryOutModel, Some(broken));
        window.core.hold(CoreMethod::TryOutModel);
        window.harness.key_press_modifiers(Modifiers::CTRL, Key::T);
        common::settle(&mut window.harness, "the model is being read", |app| {
            app.running_tasks()
                .contains(&"task.try_out_model".to_owned())
        });
        window.expect("try_out.loading_model");
        window.expect("try_out.input.waiting");
        window.core.release(CoreMethod::TryOutModel);
        window.rest();
        window.expect("try_out.problem.model");
        let explained = window
            .harness
            .state()
            .texts()
            .general()
            .explain("EL-CORE-147", &[]);
        assert!(window.shows(&explained.what), "{}", explained.what);

        window.core.set_failure(CoreMethod::TryOutModel, None);
        window.click("action.retry");
        assert!(!window.shows(&window.text("try_out.problem.model")));
        assert!(window.enabled("try_out.ask"));
    }
}

#[test]
fn runs_that_cannot_be_read_are_a_card_with_a_way_to_try_again() {
    let mut window = Setup::new(offering(vec![letters("run-1")])).closed("try-out-runs");
    let broken = CoreFailure::other("EL-WB-999", "the folder is gone");
    window.core.set_failure(CoreMethod::Runs, Some(broken));
    window.open();
    window.expect("try_out.problem.runs");
    // A code without an explanation is still named, and says what to do.
    let general = window.format("try_out.problem.general", &[("code", "EL-WB-999")]);
    assert!(window.shows(&general));
    window.core.set_failure(CoreMethod::Runs, None);
    window.click("action.retry");
    assert!(window.enabled("try_out.ask"));
}

#[test]
fn an_answer_arrives_piece_by_piece_with_the_probabilities_of_each_token() {
    for language in BOTH {
        let setup = Setup::new(offering(vec![letters("run-1")])).language(language);
        let mut window = setup.open("try-out-answer");
        let input = window.text("try_out.input.label");
        assert_eq!(held(&window, &input), "abc", "an example stands ready");
        set(&mut window, "try_out.setting.length", "3");
        window.click("try_out.ask");
        window.expect("try_out.answer.starting");
        assert!(window.bars().is_empty(), "nothing is made up before");

        window.arrive(1);
        let progress = |done: &str| {
            let args = [("done", done), ("length", "3")];
            window.format("try_out.answer.progress", &args)
        };
        assert!(window.shows(&progress("1")));
        let first = window.bars();
        assert_eq!(first.len(), 5, "the five likeliest: {first:?}");
        let half = match language {
            Language::En => "50.0 %",
            Language::De => "50,0 %",
        };
        let chosen = window.format("try_out.chosen", &[("name", "")]);
        assert!(first[0].contains(chosen.trim()), "{first:?}");
        assert!(first[0].ends_with(half), "{first:?}");

        window.arrive(5);
        window.expect("try_out.answer.cut");
        window.expect("try_out.answer.nonsense");
        assert!(window.enabled("try_out.ask"));
        let right = format!("{}: d", window.text("try_out.answer.right"));
        assert!(window.shows(&right), "the example has a right answer");
        // The way through the positions, from the first to the last.
        let position = |window: &TryOut, position: &str| {
            let args = [("position", position), ("count", "3")];
            window.shows(&window.format("try_out.answer.position", &args))
        };
        assert!(position(&window, "1") && !window.enabled("try_out.answer.previous"));
        window.click("try_out.answer.next");
        window.click("try_out.answer.next");
        assert!(position(&window, "3") && !window.enabled("try_out.answer.next"));
    }
}

/// The form alone nearly fills the window, and the answer stands below it.
#[test]
fn an_answer_comes_into_view_with_its_input_and_lets_the_person_look_elsewhere() {
    for language in BOTH {
        let setup = Setup::new(offering(vec![letters("run-1")])).language(language);
        let mut window = setup.open("try-out-in-view");
        let input = window.text("try_out.input.label");
        let answer = window.text("try_out.answer.text");
        window.click("try_out.ask");
        window.arrive(1);
        assert_in_view(&window, Role::Group, &answer);
        assert_in_view(&window, Role::TextInput, &input);

        // The pieces that follow do not pull the page back from what the person looks at.
        let run = window.text("try_out.model.run");
        window
            .harness
            .get_by_role_and_label(Role::ComboBox, &run)
            .scroll_to_me();
        window.harness.run();
        let before = place(&window, Role::ComboBox, &run);
        window.arrive(1);
        assert_eq!(place(&window, Role::ComboBox, &run), before, "{language:?}");

        window.arrive(100);
        window.expect("try_out.answer.cut");
        assert_in_view(&window, Role::Group, &answer);
        assert_in_view(&window, Role::TextInput, &input);
    }
}

/// Outside the arrangement for experts the window is the input and the answer. What only some
/// people need stands behind two lines that say what it is.
#[test]
fn the_simple_arrangement_shows_the_input_and_the_answer_and_folds_the_rest() {
    for language in BOTH {
        let mut setup = Setup::new(offering(vec![letters("run-1")])).language(language);
        setup.settings = Box::new(|_| {});
        let mut window = setup.open("try-out-simple");
        let now = window.format("try_out.model.now", &[("run", "run-1")]);
        let run = window.text("try_out.model.run");
        let folded = |window: &TryOut, name: &str, inside: Role, part: &str| {
            let harness = &window.harness;
            harness.get_by_role_and_label(Role::DisclosureTriangle, name);
            harness.query_by_role_and_label(inside, part).is_none()
        };
        assert!(folded(&window, &now, Role::ComboBox, &run));
        let input = window.text("try_out.input.label");
        assert_eq!(held(&window, &input), "abc");
        window.click("try_out.ask");
        window.arrive(100);
        window.expect("try_out.answer.cut");
        window.expect("try_out.answer.nonsense");
        let answer = window.text("try_out.answer.text");
        assert_in_view(&window, Role::Group, &answer);

        let closer = window.text("try_out.answer.closer");
        let copy = window.text("try_out.command.copy");
        assert!(folded(&window, &closer, Role::Button, &copy));
        assert!(window.bars().is_empty());
        window.press_node(Role::DisclosureTriangle, &closer);
        assert_eq!(window.bars().len(), 5);
        assert!(!folded(&window, &closer, Role::Button, &copy));
        window.press_node(Role::DisclosureTriangle, &now);
        assert!(!folded(&window, &now, Role::ComboBox, &run));
    }
}

/// A line that is closed may not hide why no model can be asked.
#[test]
fn a_model_that_cannot_be_read_opens_the_line_of_its_choice() {
    let mut setup = Setup::new(offering(vec![letters("run-1")]));
    setup.settings = Box::new(|_| {});
    let mut window = setup.closed("try-out-simple-problem");
    let broken = CoreFailure::other("EL-CORE-147", "no place for an input");
    window
        .core
        .set_failure(CoreMethod::TryOutModel, Some(broken));
    window.open();
    window.expect("try_out.problem.model");
    window.core.set_failure(CoreMethod::TryOutModel, None);
    window.click("action.retry");
    assert!(window.enabled("try_out.ask"));
}

/// The answer goes on from the input, so both are one text; a line break of the answer stays one,
/// and dots say that the model would go on.
#[test]
fn the_model_writes_on_behind_the_input() {
    let piece = |index: u32, written: &str| {
        let chance = TryOutChance {
            id: index,
            name: text(written, written),
            probability: 0.75,
        };
        JobMessage::Output(TryOutOutput::Token {
            index,
            text: written.to_owned(),
            best: vec![chance.clone()],
            chosen: chance,
        })
    };
    let mut window = Setup::new(FakeTryOut {
        script: Some(vec![
            (10, piece(0, "d")),
            (10, piece(1, "\n")),
            (10, piece(2, "ef")),
            (20, JobMessage::Ended(JobEnd::Finished)),
        ]),
        ..offering(vec![letters("run-1")])
    })
    .open("try-out-runs-on");
    window.click("try_out.ask");
    window.arrive(100);
    let answer = window.text("try_out.answer.text");
    let field = window.harness.get_by_role_and_label(Role::Group, &answer);
    let [first, second] = ["abcd", "ef…"].map(|line| {
        let line = field.get_by_role_and_label(Role::Label, line);
        line.rect()
    });
    assert!(first.bottom() <= second.top(), "{first:?} and {second:?}");
}

/// A button alone in a line of its own looks left over.
#[test]
fn the_second_model_and_the_refresh_share_one_line() {
    for language in BOTH {
        let setup = Setup::new(offering(vec![letters("run-1")])).language(language);
        let window = setup.open("try-out-one-line");
        let beside = window.text("try_out.model.beside");
        let beside = place(&window, Role::CheckBox, &beside);
        let refresh = window.text("try_out.model.reload");
        let refresh = place(&window, Role::Button, &refresh);
        assert!(
            beside.y_range().contains(refresh.center().y),
            "{language:?}: {beside:?} and {refresh:?}"
        );
    }
}

#[test]
fn an_answer_is_cancelled_in_the_middle_and_what_arrived_stays() {
    let mut window = Setup::new(offering(vec![letters("run-1")])).open("try-out-cancel");
    window.click("try_out.ask");
    window.arrive(2);
    assert_eq!(window.core.running_jobs(), 1);
    window.click("action.cancel");
    window.arrive(0);
    window.expect("try_out.answer.stopped");
    assert_eq!(window.core.running_jobs(), 0);
    let position = window.format(
        "try_out.answer.position",
        &[("position", "1"), ("count", "2")],
    );
    assert!(window.shows(&position), "both pieces are still there");
    // The same can be asked again at once.
    assert!(window.enabled("try_out.ask"));
    window.arrive(100);
    window.expect("try_out.answer.stopped");
}

/// An answer that ends in the middle of a word is no mistake: the model writes as long as one lets
/// it. A sign at the end says that it would go on.
#[test]
fn an_answer_as_long_as_was_asked_for_shows_that_the_model_would_go_on() {
    let ends_open = |window: &TryOut| answered(window).ends_with('…');
    let mut window = Setup::new(offering(vec![letters("run-1")])).open("try-out-cut");
    window.click("try_out.ask");
    window.arrive(1);
    assert!(!ends_open(&window), "it is still being written");
    window.arrive(100);
    window.expect("try_out.answer.cut");
    assert!(!window.shows(&window.text("try_out.answer.finished")));
    assert!(ends_open(&window));
}

/// A click lets such an answer go on. What stands there stays, and the question becomes the one
/// that gives the whole answer, also on the command line.
#[test]
fn an_answer_goes_on_where_its_length_ended_it() {
    for language in BOTH {
        let setup = Setup::new(offering(vec![letters("run-1")])).language(language);
        let mut window = setup.open("try-out-go-on");
        set(&mut window, "try_out.setting.length", "3");
        window.click("try_out.ask");
        window.arrive(100);
        let begun = answered(&window).trim_end_matches('…').to_owned();
        assert_eq!(begun.len(), "abc".len() + 3, "{begun}");

        window.click("try_out.answer.go_on");
        assert_eq!(answered(&window), begun, "{language:?}: nothing is new yet");
        assert!(!window.shows(&window.text("try_out.answer.cut")));
        window.arrive(2);
        assert_eq!(
            answered(&window),
            begun,
            "{language:?}: the first ones again"
        );
        window.arrive(100);
        let whole = answered(&window);
        assert!(whole.starts_with(&begun), "{language:?}: {whole}");
        assert_eq!(whole.trim_end_matches('…').len(), "abc".len() + 6);
        window.expect("try_out.answer.cut");
        assert!(window.shows("--length 6 abc"), "{language:?}");

        let asked = window.asked();
        let [before, after] = asked.as_slice() else {
            panic!("not two questions: {asked:?}");
        };
        assert_eq!((before.settings.length, after.settings.length), (3, 6));
        assert_eq!(before.prompt, after.prompt);
        // The settings are those of the next question.
        let length = window.text("try_out.setting.length");
        assert_eq!(held(&window, &length), "3");
    }
}

/// A graphics card may round differently the second time. Then the answer is the new one from the
/// first token on that is another, with nothing of the old one behind it.
#[test]
fn an_answer_that_goes_on_differently_keeps_only_what_is_the_same() {
    let mut window = Setup::new(FakeTryOut {
        script: Some(writes(&["d", "e", "f"])),
        ..offering(vec![letters("run-1")])
    })
    .open("try-out-differs");
    window.click("try_out.ask");
    window.arrive(100);
    assert_eq!(answered(&window), "abcdef…");
    window
        .core
        .fake_try_out(|try_out| try_out.script = Some(writes(&["d", "a", "b", "c"])));
    window.click("try_out.answer.go_on");
    window.arrive(100);
    assert_eq!(answered(&window), "abcdabc…");
    let position = [("position", "1"), ("count", "4")];
    assert!(window.shows(&window.format("try_out.answer.position", &position)));
}

/// An answer has a greatest length: there it ends for good, and before it only what is left can
/// be added.
#[test]
fn an_answer_does_not_go_on_beyond_the_greatest_length() {
    let most = TryOutSettings::MAX_LENGTH;
    let mut window = Setup::new(FakeTryOut {
        script: Some(writes(&["d"])),
        ..offering(vec![letters("run-1")])
    })
    .open("try-out-longest");
    let go_on = window.text("try_out.answer.go_on");
    for (length, goes_on) in [(most, false), (most - 1, true)] {
        set(&mut window, "try_out.setting.length", &length.to_string());
        window.click("try_out.ask");
        window.arrive(100);
        window.expect("try_out.answer.cut");
        assert_eq!(window.shows(&go_on), goes_on, "{length} tokens");
    }
    window.click("try_out.answer.go_on");
    let asked = window.asked();
    assert_eq!(asked.last().map(|asked| asked.settings.length), Some(most));
}

/// Outside the arrangement for experts a button puts in one example after the other. The heading
/// says what a model that writes text does with the input.
#[test]
fn a_button_puts_in_one_example_after_the_other() {
    for language in BOTH {
        let simple = |model| {
            let mut setup = Setup::new(offering(vec![model])).language(language);
            setup.settings = Box::new(|_| {});
            setup
        };
        let next = "try_out.input.next_example";
        let mut window = simple(letters("run-1")).open("try-out-next-example");
        window.expect("try_out.input.title_text");
        let input = window.text("try_out.input.label");
        assert_eq!(held(&window, &input), "abc");
        window.click(next);
        assert_eq!(held(&window, &input), "fed");
        window.click(next);
        assert_eq!(held(&window, &input), "abc", "the first one after the last");
        write(&mut window, &input, "ff");
        window.click(next);
        assert_eq!(held(&window, &input), "abc", "instead of an own input");

        let window = simple(classes("run-1")).open("try-out-only-example");
        window.expect("try_out.input.title");
        assert!(!window.enabled(next), "the only one stands there");
    }
}

#[test]
fn what_the_core_refuses_is_explained_and_the_input_stays() {
    for language in BOTH {
        let setup = Setup::new(offering(vec![letters("run-1")])).language(language);
        let mut window = setup.open("try-out-refused");
        let input = window.text("try_out.input.label");
        write(&mut window, &input, "axb");
        window.click("try_out.ask");
        window.expect("try_out.problem.refused");
        let explained = window
            .harness
            .state()
            .texts()
            .general()
            .explain("EL-CORE-142", &[]);
        assert!(window.shows(&explained.what) && window.shows(&explained.fix));
        assert_eq!(held(&window, &input), "axb");
        assert_eq!(window.core.running_jobs(), 0);

        // Too long is said while it is written, with both numbers.
        write(&mut window, &input, "aaaaaaaaaa");
        let args = [("count", "10"), ("most", "8")];
        assert!(window.shows(&window.format("try_out.input.too_long", &args)));
        // Nothing to ask with.
        write(&mut window, &input, "");
        assert!(!window.enabled("try_out.ask"));
        assert_eq!(held(&window, &input), "", "an emptied field stays empty");
    }
}

#[test]
fn the_answer_of_an_earlier_checkpoint_says_which_revisions_of_the_blocks_differ() {
    let chance = TryOutChance {
        id: 0,
        name: text("a", "a"),
        probability: 0.75,
    };
    let note = TryOutOutput::EarlierBlocks {
        written: 3,
        current: 4,
    };
    let piece = TryOutOutput::Token {
        index: 0,
        text: "a".to_owned(),
        best: vec![chance.clone()],
        chosen: chance,
    };
    for language in BOTH {
        let mut window = Setup::new(offering(vec![letters("run-1")]))
            .language(language)
            .open("try-out-earlier");
        let args = [("written", "3"), ("current", "4")];
        let said = window.format("try_out.answer.earlier_blocks", &args);
        window.click("try_out.ask");
        window.arrive(100);
        window.expect("try_out.answer.cut");
        assert!(!window.shows(&said), "{language:?}: another checkpoint");
        window.core.fake_try_out(|try_out| {
            try_out.script = Some(vec![
                (10, JobMessage::Output(note.clone())),
                (10, JobMessage::Output(piece.clone())),
                (20, JobMessage::Ended(JobEnd::Finished)),
            ]);
        });
        window.click("try_out.ask");
        // It is said as soon as the answer begins, and stays when it is complete.
        window.arrive(1);
        assert_eq!(window.count(&said), 1, "{language:?}: {said}");
        window.arrive(1);
        window.expect("try_out.answer.cut");
        assert_eq!(window.count(&said), 1, "{language:?}: {said}");
    }
}

#[test]
fn an_answer_that_breaks_off_says_why_and_keeps_what_arrived() {
    let chance = TryOutChance {
        id: 0,
        name: text("a", "a"),
        probability: 0.75,
    };
    let piece = TryOutOutput::Token {
        index: 0,
        text: "a".to_owned(),
        best: vec![chance.clone()],
        chosen: chance,
    };
    let died = CoreFailure::other("EL-CORE-013", "the worker went away");
    let mut window = Setup::new(FakeTryOut {
        script: Some(vec![
            (10, JobMessage::Output(piece)),
            (20, JobMessage::Ended(JobEnd::Failed(died))),
        ]),
        ..offering(vec![letters("run-1")])
    })
    .open("try-out-broken");
    window.click("try_out.ask");
    window.arrive(1);
    window.arrive(1);
    window.expect("try_out.problem.failed");
    assert_eq!(window.bars(), ["a (chosen): 75.0 %"]);
    let general = window.format("try_out.problem.general", &[("code", "EL-CORE-013")]);
    assert!(window.shows(&general), "{general}");
    // The cause and the advice need no value of the failure, so they are the explained ones.
    let explained = window
        .harness
        .state()
        .texts()
        .general()
        .explain("EL-CORE-013", &[]);
    assert!(explained.known);
    assert!(window.shows(&explained.fix), "{}", explained.fix);
    // The cause is for those who want to know more.
    assert!(!window.shows(&explained.why), "{}", explained.why);
    let details = window.text("error_part.details");
    window.press_node(Role::DisclosureTriangle, &details);
    assert!(window.shows(&explained.why), "{}", explained.why);
    assert!(window.enabled("try_out.ask"));
}

/// If nobody can tell which built-in blocks wrote the checkpoint, the window says exactly that,
/// and the answer comes all the same.
#[test]
fn the_answer_of_a_checkpoint_of_unknown_origin_says_that_it_is_unknown() {
    let chance = TryOutChance {
        id: 0,
        name: text("a", "a"),
        probability: 0.75,
    };
    let piece = TryOutOutput::Token {
        index: 0,
        text: "a".to_owned(),
        best: vec![chance.clone()],
        chosen: chance,
    };
    for language in BOTH {
        let note = TryOutOutput::UnknownBlocks { current: 4 };
        let mut window = Setup::new(FakeTryOut {
            script: Some(vec![
                (10, JobMessage::Output(note)),
                (10, JobMessage::Output(piece.clone())),
                (20, JobMessage::Ended(JobEnd::Finished)),
            ]),
            ..offering(vec![letters("run-1")])
        })
        .language(language)
        .open("try-out-unknown");
        let said = window.format("try_out.answer.unknown_blocks", &[("current", "4")]);
        let args = [("written", "3"), ("current", "4")];
        let earlier = window.format("try_out.answer.earlier_blocks", &args);
        window.click("try_out.ask");
        window.arrive(1);
        assert_eq!(window.count(&said), 1, "{language:?}: {said}");
        window.arrive(1);
        window.expect("try_out.answer.cut");
        assert_eq!(window.count(&said), 1, "{language:?}: {said}");
        assert!(!window.shows(&earlier), "{language:?}: {earlier}");
        assert_eq!(window.bars().len(), 1, "{language:?}");
    }
}

#[test]
fn classes_are_bars_with_a_name_and_a_number_beside_the_right_answer() {
    for (language, names, right) in [
        (Language::En, ["no: ", "yes: "], ": yes"),
        (Language::De, ["nein: ", "ja: "], ": ja"),
    ] {
        let setup = Setup::new(offering(vec![classes("run-1")])).language(language);
        let mut window = setup.open("try-out-classes");
        window.click("try_out.ask");
        window.arrive(2);
        let bars = window.bars();
        assert_eq!(bars.len(), 2, "{bars:?}");
        for name in names {
            let bar = bars.iter().find(|bar| bar.starts_with(name));
            assert!(bar.is_some_and(|bar| bar.ends_with(" %")), "{bars:?}");
        }
        let right = format!("{}{right}", window.text("try_out.answer.right"));
        assert!(window.shows(&right));
        assert!(!window.shows(&window.text("try_out.answer.chances")));
    }
}

#[test]
fn two_checkpoints_answer_beside_each_other_with_the_same_input_and_seed() {
    let mut window =
        Setup::new(offering(vec![letters("run-1"), letters("run-2")])).open("try-out-beside");
    set(&mut window, "try_out.setting.temperature", "0.7");
    set(&mut window, "try_out.setting.seed", "9");
    let beside = window.text("try_out.model.beside");
    window.press_node(Role::CheckBox, &beside);
    window.click("try_out.ask");
    let asked = window.asked();
    let [first, second] = asked.as_slice() else {
        panic!("not two questions: {asked:?}");
    };
    // The newest run is chosen first: its end beside its beginning.
    assert_eq!(
        (first.run.as_str(), second.run.as_str()),
        ("run-2", "run-2")
    );
    let checkpoint = |name: &Option<String>| name.clone().unwrap_or_default();
    assert!(checkpoint(&first.checkpoint).ends_with("step4.safetensors"));
    assert!(checkpoint(&second.checkpoint).ends_with("step2.safetensors"));
    assert_eq!(first.prompt, second.prompt);
    assert_eq!(first.settings, second.settings);
    assert_eq!((first.settings.temperature, first.settings.seed), (0.7, 9));

    window.arrive(100);
    assert_eq!(window.count(&window.text("try_out.answer.cut")), 2);
    assert!(window.shows("run-2, step 4") && window.shows("run-2, step 2"));

    // Another run beside the first one.
    window.choose("try_out.model.run", "run-1");
    window.click("try_out.ask");
    assert_eq!(window.asked()[3].run.as_str(), "run-1");
    // One cancel stops both.
    window.click("action.cancel");
    window.arrive(0);
    assert_eq!(window.core.running_jobs(), 0);
    assert_eq!(window.count(&window.text("try_out.answer.stopped")), 2);
}

/// Two runs of one minute are told apart by their seconds, and not only in the list: the line
/// above it, the answer and what is said about it name the same run in the same way.
#[test]
fn a_run_is_called_the_same_in_the_list_and_everywhere_else() {
    let runs = ["run-20261223-015105", "run-20261223-015148"];
    let mut setup = Setup::new(offering(runs.map(letters).to_vec()));
    setup.names = runs.to_vec();
    let mut window = setup.open("try-out-names");
    let older = "Run of 23 Dec, 01:51:05";
    let newer = "Run of 23 Dec, 01:51:48";
    let now = |window: &TryOut, run: &str| window.format("try_out.model.now", &[("run", run)]);
    assert!(window.shows(&now(&window, newer)), "the newest one answers");
    window.choose("try_out.model.run", older);
    assert!(window.shows(&now(&window, older)));

    window.click("try_out.ask");
    assert_eq!(window.asked()[0].run.as_str(), runs[0]);
    window.arrive(100);
    assert!(window.shows(&format!("{older}, step 4")));
    let said = window.format("try_out.announce.cut", &[("run", older)]);
    assert!(window.shows(&said), "“{said}” is said");
}

#[test]
fn the_line_shown_is_the_command_that_gives_the_same_answer() {
    let mut window = Setup::new(offering(vec![letters("run-1")])).open("try-out-command");
    let folder = window.project.folder.display().to_string();
    window.click("try_out.ask");
    window.arrive(100);
    let start = format!(
        "easylabs try --project {} --run run-1",
        easylabs_workbench::quote_argument(&folder, easylabs_workbench::Shell::native())
    );
    let line = format!("{start} abc");
    assert!(window.shows(&line), "what is the default is left out");

    window.choose("try_out.model.checkpoint", "After step 2");
    set(&mut window, "try_out.setting.top_k", "3");
    set(&mut window, "try_out.setting.length", "5");
    window.click("try_out.ask");
    window.arrive(100);
    let line = format!(
        "{start} --checkpoint checkpoints/part1/step2.safetensors --top-k 3 --length 5 abc"
    );
    assert!(window.shows(&line));
    window.click("try_out.command.copy");
    window.expect("shell.copied");
}

/// A run that goes on writes a later checkpoint: without its name the line would then give the
/// answer of another model.
#[test]
fn the_line_names_the_last_checkpoint_of_a_run_that_can_go_on() {
    let mut setup = Setup::new(offering(vec![letters("run-1")]));
    setup.finished = false;
    let mut window = setup.open("try-out-command-goes-on");
    window.click("try_out.ask");
    window.arrive(100);
    assert!(window.shows("--checkpoint checkpoints/part1/step4.safetensors abc"));
}

#[test]
fn where_the_dataset_names_nothing_numbers_are_taken_and_the_window_says_why() {
    let numbers = TryOutModel {
        input: TryOutInput::Numbers { count: 9 },
        examples: Vec::new(),
        ..letters("run-1")
    };
    for language in BOTH {
        let setup = Setup::new(offering(vec![numbers.clone()])).language(language);
        let mut window = setup.open("try-out-numbers");
        window.expect("try_out.input.numbers_why");
        assert!(window.shows(&window.format("try_out.input.numbers", &[("last", "8")])));
        let input = window.text("try_out.input.label");
        assert_eq!(held(&window, &input), "", "there is no example");
        // How long the input is matters once it nearly fills what the model reads.
        let length = |window: &TryOut, count: &str| {
            let args = [("count", count), ("most", "8")];
            window.shows(&window.format("try_out.input.length", &args))
        };
        write(&mut window, &input, "1, 2 8 1 2 3");
        assert!(!length(&window, "6"));
        write(&mut window, &input, "1, 2 8 1 2 3 4");
        assert!(length(&window, "7"));
        window.click("try_out.ask");
        window.arrive(100);
        window.expect("try_out.answer.finished");
    }
}

#[test]
fn a_setting_that_cannot_be_used_says_its_range_and_nothing_is_asked() {
    let mut window = Setup::new(offering(vec![letters("run-1")])).open("try-out-settings");
    set(&mut window, "try_out.setting.length", "5000");
    let most = TryOutSettings::MAX_LENGTH.to_string();
    assert!(window.shows(&window.format("try_out.setting.length_range", &[("most", &most)])));
    window.expect("try_out.settings.unusable");
    assert!(!window.enabled("try_out.ask"));
    window.click("try_out.settings.defaults");
    assert!(!window.shows(&window.text("try_out.settings.unusable")));
    window.click("try_out.ask");
    assert_eq!(window.asked()[0].settings, TryOutSettings::default());
}

#[test]
fn the_window_works_with_the_keyboard_alone() {
    let mut window = Setup::new(offering(vec![letters("run-1")])).open("try-out-keyboard");
    let tab_to = |window: &mut TryOut, role: Role, label: &str| {
        for _ in 0..600 {
            let reached = window
                .harness
                .query_by_role_and_label(role, label)
                .is_some_and(|node| node.is_focused());
            if reached {
                return;
            }
            window.harness.key_press(Key::Tab);
            window.harness.run();
        }
        panic!("Tab never reached {role:?} “{label}”");
    };
    let input = window.text("try_out.input.label");
    tab_to(&mut window, Role::TextInput, &input);
    window
        .harness
        .get_by_role_and_label(Role::TextInput, &input)
        .type_text("f");
    window.harness.run();
    // Enter in the input asks.
    window.press(Modifiers::NONE, Key::Enter);
    assert_eq!(window.asked().len(), 1);
    assert!(window.asked()[0].prompt.contains('f'));
    window.arrive(2);
    let cancel = window.text("action.cancel");
    tab_to(&mut window, Role::Button, &cancel);
    window.press(Modifiers::NONE, Key::Enter);
    window.arrive(0);
    window.expect("try_out.answer.stopped");
    let ask = window.text("try_out.ask");
    tab_to(&mut window, Role::Button, &ask);
    window.press(Modifiers::NONE, Key::Space);
    assert_eq!(window.asked().len(), 2);
    let next = window.text("try_out.answer.next");
    window.arrive(100);
    tab_to(&mut window, Role::Button, &next);
    window.press(Modifiers::NONE, Key::Enter);
    window.press(Modifiers::NONE, Key::Escape);
    assert!(!window.is_open(), "Escape closes the window");
}

/// Escape leaves the list of models without a choice. It does not take the whole window away
/// with the list.
#[test]
fn escape_closes_an_open_list_and_only_then_the_window() {
    let models = vec![letters("run-1"), letters("run-2")];
    let mut window = Setup::new(offering(models)).open("try-out-escape-list");
    let list = window.text("try_out.model.run");
    let entries = |window: &TryOut| {
        window
            .harness
            .root()
            .query_all_by(|node| {
                node.role() == Role::Button && node.label().as_deref() == Some("run-1")
            })
            .count()
    };
    assert_eq!(entries(&window), 0);
    let field = window.harness.get_by_role_and_label(Role::ComboBox, &list);
    field.focus();
    window.rest();
    window.press(Modifiers::NONE, Key::Enter);
    assert_eq!(entries(&window), 1, "Enter opens the list");

    window.press(Modifiers::NONE, Key::Escape);
    assert_eq!(entries(&window), 0, "Escape closes the list");
    assert!(window.is_open(), "the window stays");
    let field = window.harness.get_by_role_and_label(Role::ComboBox, &list);
    assert!(field.is_focused(), "the list keeps the keyboard");

    window.press(Modifiers::NONE, Key::Escape);
    assert!(!window.is_open(), "the next Escape closes the window");
}

#[test]
fn closing_the_window_stops_the_answer_and_keeps_the_input() {
    let mut window = Setup::new(offering(vec![letters("run-1")])).open("try-out-close");
    let input = window.text("try_out.input.label");
    write(&mut window, &input, "fff");
    window.click("try_out.ask");
    window.arrive(1);
    assert_eq!(window.core.running_jobs(), 1);
    let close = window.text("window_placeholder.close");
    window.press_node(Role::Button, &close);
    assert!(!window.is_open());
    assert_eq!(window.core.running_jobs(), 0, "nobody waits for it");

    window.open();
    assert_eq!(held(&window, &input), "fff");
    window.expect("try_out.answer.stopped");
    assert!(window.enabled("try_out.ask"));
}

#[test]
fn an_answer_that_is_still_being_started_stops_as_well() {
    // The window and the row of the task in the status bar both offer to cancel.
    for last in [false, true] {
        let setup = Setup::new(offering(vec![letters("run-1")]));
        let mut window = setup.open("try-out-starting");
        window.core.hold(CoreMethod::TryOut);
        let ask = window.text("try_out.ask");
        window
            .harness
            .get_by_role_and_label(Role::Button, &ask)
            .click_accesskit();
        let task = "task.try_out_start".to_owned();
        common::settle(&mut window.harness, "the answer is being started", |app| {
            app.running_tasks().contains(&task)
        });
        let cancel = window.text("action.cancel");
        let mut offers = window
            .harness
            .get_all_by_role_and_label(Role::Button, &cancel);
        let offer = if last {
            offers.next_back()
        } else {
            offers.next()
        };
        offer.expect("a way to cancel").click_accesskit();
        drop(offers);
        window.harness.run();
        window.expect("try_out.answer.stopped");
        window.core.release(CoreMethod::TryOut);
        window.rest();
        assert_eq!(window.core.running_jobs(), 0, "a late answer is stopped");
        window.arrive(100);
        window.expect("try_out.answer.stopped");
        assert!(window.bars().is_empty());
    }
}

#[test]
fn closing_the_project_stops_the_answer_and_nothing_of_it_stays() {
    let mut window = Setup::new(offering(vec![letters("run-1")])).open("try-out-project");
    let input = window.text("try_out.input.label");
    write(&mut window, &input, "fff");
    window.click("try_out.ask");
    window.arrive(1);
    window.press(Modifiers::CTRL, Key::K);
    let title = window.text("action_title.close_project");
    window
        .harness
        .get_by_role_and_label(Role::TextInput, &window.text("palette.search"))
        .type_text(&title);
    window.harness.run_steps(2);
    window.press(Modifiers::NONE, Key::Enter);
    assert!(window.harness.state().state().project.is_none());
    assert!(!window.is_open());
    assert_eq!(window.core.running_jobs(), 0);

    common::open_project(&mut window.harness);
    window.open();
    assert_eq!(
        held(&window, &input),
        "abc",
        "the example, not the old input"
    );
    assert!(!window.shows(&window.text("try_out.answer.title")));
}

#[test]
fn closing_the_program_asks_nothing_about_an_answer_and_stops_it() {
    let mut window = Setup::new(offering(vec![letters("run-1")])).open("try-out-exit");
    window.click("try_out.ask");
    window.arrive(1);
    assert_eq!(window.core.running_jobs(), 1);
    window
        .harness
        .input_mut()
        .viewports
        .entry(ViewportId::ROOT)
        .or_default()
        .events
        .push(ViewportEvent::Close);
    window.harness.step();
    let held_back = window
        .harness
        .output()
        .viewport_output
        .get(&ViewportId::ROOT)
        .is_some_and(|viewport| viewport.commands.contains(&ViewportCommand::CancelClose));
    assert!(!held_back, "an answer does not hold the window open");
    let core = std::sync::Arc::clone(&window.core);
    drop(window);
    assert_eq!(core.running_jobs(), 0, "it ends with the window");
}

/// Chooses `run` in the list of the area Train, which is in front, and presses its "Try it".
#[track_caller]
fn hand_over(window: &mut TryOut, run: &str) {
    let row = format!("{run} ");
    window
        .harness
        .get_by(|node| {
            node.role() == Role::Button && node.label().is_some_and(|label| label.starts_with(&row))
        })
        .click_accesskit();
    window.rest();
    // The header has a button of the same name, which hands no run over: the one of the area
    // stands below it.
    let (header, name) = (
        window.text("shell.header"),
        window.text("train.run.try_out"),
    );
    let header = window
        .harness
        .get_by_role_and_label(Role::Region, &header)
        .rect();
    window
        .harness
        .get_all_by_role_and_label(Role::Button, &name)
        .find(|button| button.rect().top() >= header.bottom())
        .expect("the button of the run")
        .click_accesskit();
    window.rest();
}

#[test]
fn train_hands_its_run_over() {
    let models = offering(vec![letters("run-1"), letters("run-2")]);
    let mut window = Setup::new(models).closed("try-out-from-train");
    window.press(Modifiers::CTRL, Key::Num4);
    let area = window.harness.state().state().area;
    assert_eq!(area, easylabs_workbench::Area::Train);
    hand_over(&mut window, "run-1");
    assert!(window.is_open());
    // Who comes from a run wants to see what its model answers: it is asked at once, one time.
    let asked = window.asked();
    let [question] = asked.as_slice() else {
        panic!("not one question: {asked:?}");
    };
    assert_eq!(question.run.as_str(), "run-1", "not the newest one");
    assert_eq!(question.prompt, "abc", "the first example");
    assert_eq!(question.settings, TryOutSettings::default());
    window.arrive(100);
    window.expect("try_out.answer.cut");
    assert_eq!(window.asked().len(), 1);
}

/// The input is the person's own: only they say when a model gets it.
#[test]
fn an_input_the_person_wrote_is_never_asked_by_itself() {
    let models = offering(vec![letters("run-1"), letters("run-2")]);
    let mut window = Setup::new(models).open("try-out-own-input");
    let input = window.text("try_out.input.label");
    write(&mut window, &input, "fff");
    window.press(Modifiers::CTRL, Key::Num4);
    hand_over(&mut window, "run-1");
    assert_eq!(held(&window, &input), "fff");
    assert!(window.asked().is_empty());
    window.click("try_out.ask");
    let asked = window.asked();
    assert_eq!(
        (asked[0].run.as_str(), asked[0].prompt.as_str()),
        ("run-1", "fff")
    );
}

/// A training has the computer for itself, until the person says that a model answers beside it.
#[test]
fn beside_a_training_a_model_is_asked_only_by_a_click() {
    let mut setup = Setup::new(offering(vec![letters("run-1"), letters("run-2")]));
    setup.runs = 1;
    let mut window = setup.closed("try-out-beside-training");
    window.begin_training();
    window.press(Modifiers::CTRL, Key::Num4);
    hand_over(&mut window, "run-1");
    assert!(window.is_open());
    assert!(window.asked().is_empty(), "{:?}", window.asked());
    window.click("try_out.ask");
    assert_eq!(window.asked().len(), 1);
}

/// In the free profile nothing runs that the person did not ask for.
#[test]
fn in_the_free_profile_a_model_is_asked_only_by_a_click() {
    let mut setup = Setup::new(offering(vec![letters("run-1")]));
    setup.profile = SafetyProfile::Free;
    let mut window = setup.closed("try-out-free-profile");
    window.press(Modifiers::CTRL, Key::Num4);
    hand_over(&mut window, "run-1");
    assert!(window.is_open());
    assert!(window.asked().is_empty(), "{:?}", window.asked());
    window.click("try_out.ask");
    assert_eq!(window.asked().len(), 1);
}

/// The window stays open while a training runs. The run made meanwhile is not among those it
/// read when it was opened, and no other run may answer in its place.
#[test]
fn a_run_made_while_the_window_is_open_answers_itself_when_train_hands_it_over() {
    let mut setup = Setup::new(offering(vec![letters("run-1"), letters("run-2")]));
    setup.runs = 1;
    let mut window = setup.open("try-out-made-meanwhile");
    window.train();
    window.press(Modifiers::CTRL, Key::Num4);
    // The window has a button of the same name; the one of the area reads the list of Train.
    let own = window.text("try_out.model.reload");
    let own = place(&window, Role::Button, &own);
    let reload = window.text("train.runs.reload");
    window
        .harness
        .get_all_by_role_and_label(Role::Button, &reload)
        .find(|button| button.rect() != own)
        .expect("the list of the runs can be read again")
        .click_accesskit();
    window.rest();
    assert!(window.is_open(), "the window was open all the time");
    hand_over(&mut window, "run-2");
    let asked = window.asked();
    assert_eq!(asked.len(), 1, "it is asked by itself: {asked:?}");
    assert_eq!(asked[0].run.as_str(), "run-2");
}

/// Who opens the window too early is sent to Train, and the window stays open beside it. Once
/// the training has ended it may not go on saying that there is no model.
#[test]
fn a_window_opened_before_the_first_training_shows_its_model_when_it_has_ended() {
    let mut setup = Setup::new(offering(vec![letters("run-1")]));
    setup.runs = 0;
    let mut window = setup.open("try-out-too-early");
    window.expect("try_out.empty.no_run");
    window.click("try_out.empty.go_to_train");
    window.begin_training();
    window.core.pump();
    window.rest();
    assert!(window.is_open(), "the window was open all the time");
    assert!(!window.shows(&window.text("try_out.empty.no_run")));
    assert!(window.enabled("try_out.ask"));
    window.click("try_out.ask");
    assert_eq!(window.asked()[0].run.as_str(), "run-1");
}

#[test]
fn an_answer_changes_its_language_with_the_window_and_keeps_its_settings() {
    let mut setup = Setup::new(offering(vec![classes("run-1")]));
    setup.settings = Box::new(|settings| {
        settings.workspace.arrangement = Arrangement::Expert;
        settings.workspace.navigation = Navigation::TopBar;
    });
    let mut window = setup.open("try-out-language");
    set(&mut window, "try_out.setting.temperature", "0.7");
    window.click("try_out.ask");
    window.arrive(2);
    assert!(window.bars().iter().any(|bar| bar.starts_with("yes: ")));
    window.press_node(Role::Button, "View");
    window.press_node(Role::Button, "Deutsch");
    let bars = window.bars();
    assert!(bars.iter().any(|bar| bar.starts_with("ja: ")), "{bars:?}");
    let temperature = window.text("try_out.setting.temperature");
    assert_eq!(held(&window, &temperature), "0,7");
}
