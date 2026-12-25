//! The window "Agents": who does not need it does not see it, agents see nothing before the
//! person lets them in, a proposal is accepted only while it fits what is there, the words of
//! an agent never pass for those of EasyLabs, and all of it can be done with the keyboard.

mod agents_support;
mod common;
mod design_support;

use agents_support::{
    LOOK_AGAIN, MORE, WAY_IN, close_agents, is_disabled, layer, let_in, open_agents, proposal,
    propose, width, window,
};
use common::gated::GatedCore;
use common::{
    WIDE, create_project, create_project_in, fake_core, harness_with, open_project, save_settings,
    scratch_folder, services_of,
};
use design_support::{Design, MAIN, Setup, design};
use easylabs_egui_kit::testing::{assert_named, region_rect};
use easylabs_gui::{AreaContext, AreaView, Areas, ShellRequest};
use easylabs_i18n::Language;
use easylabs_ir::ParamValue;
use easylabs_workbench::{
    AgentCall, AgentProposal, AgentRelease, AgentSender, AgentsInfo, Area, Arrangement, Core as _,
    CoreFailure, CoreMethod, FakeCore, PaneKind, ProjectInfo, SourceChange, SourceLine,
    TaskContext,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers, OutputCommand, Rect, Ui, vec2};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Duration;

/// How long after one look at the proposals the window looks again, in milliseconds.
const NEXT_LOOK: u64 = 5_000;

fn info(window: &Design) -> ProjectInfo {
    let state = window.harness.state().state();
    state.project.as_ref().expect("a project").info.clone()
}

/// What the core knows of the agents of the project.
fn agents(window: &Design) -> AgentsInfo {
    let task = TaskContext::detached();
    window.core.agents(&info(window), &task).unwrap()
}

/// The width the graph file holds.
fn saved_width(window: &Design) -> Option<ParamValue> {
    let graph = window.core.load_graph(&info(window), MAIN).unwrap();
    width(&graph)
}

/// Moves the clock on until the window looks at the proposals again, and lets it.
#[track_caller]
fn look_passes(window: &mut Design) {
    window.clock.advance(NEXT_LOOK);
    window.harness.step();
    window.idle();
}

/// The label of the control with the keyboard focus.
fn focused(window: &Design) -> String {
    window
        .harness
        .root()
        .children_recursive()
        .find(|node| node.accesskit_node().is_focused())
        .and_then(|node| node.accesskit_node().label())
        .unwrap_or_default()
}

/// Where the window "Agents" is.
#[track_caller]
fn frame_of(window: &Design) -> Rect {
    window
        .harness
        .get_by_role_and_label(Role::Window, "Agents")
        .rect()
}

/// Where the button `label` is.
#[track_caller]
fn button_at(window: &Design, label: &str) -> Rect {
    window
        .harness
        .get_by_role_and_label(Role::Button, label)
        .rect()
}

/// Where the window `title` says `text`, alone or within a longer sentence.
#[track_caller]
fn said_in(window: &Design, title: &str, text: &str) -> Vec<Rect> {
    window
        .harness
        .get_by_role_and_label(Role::Window, title)
        .children_recursive()
        .filter(|node| {
            let node = node.accesskit_node();
            let texts = [node.label(), node.value()];
            texts.iter().flatten().any(|said| said.contains(text))
        })
        .map(|node| node.rect())
        .collect()
}

/// Clicks "Accept" and does not wait until the window rests: a call the test holds back keeps
/// it busy.
#[track_caller]
fn begin_to_accept(window: &mut Design) {
    window
        .harness
        .get_by_role_and_label(Role::Button, "Accept")
        .scroll_to_me();
    window.harness.run();
    window
        .harness
        .get_by_role_and_label(Role::Button, "Accept")
        .click();
}

/// Puts the keyboard focus on the button `label` and presses Enter there.
#[track_caller]
fn enter_on(window: &mut Design, label: &str) {
    window
        .harness
        .get_by_role_and_label(Role::Button, label)
        .focus();
    window.harness.run();
    assert_eq!(focused(window), label);
    window.press(Modifiers::NONE, Key::Enter);
}

#[test]
fn who_needs_no_agent_sees_nothing_of_them_until_all_settings_are_shown() {
    let mut window = window("agents-hidden", |_| {});
    assert!(!window.shown_containing("proposal of an agent"));
    window.press(Modifiers::CTRL, Key::Comma);
    assert!(!window.shown(WAY_IN));
    window.click(Role::Button, "Show all settings");
    assert!(window.shown(WAY_IN), "{:#?}", window.labels());
    window.click(Role::Button, WAY_IN);
    assert!(window.shown(LOOK_AGAIN));
    assert!(window.shown("Agents see nothing of this project."));
    // The entry for the program of an agent comes once there is something to read.
    assert!(!window.shown("Connect the program of an agent"));
    assert_named(&window.harness);
}

/// What an agent is, and who can ignore all of this, stands beside the button in the settings. The
/// window, which takes their place, does not say it again.
#[test]
fn the_window_does_not_repeat_what_the_settings_say() {
    const SAID: [&str; 2] = [
        "Agents are AI assistants in other programs",
        "there is nothing to do here",
    ];
    let mut window = window("agents-said-once", |_| {});
    window.press(Modifiers::CTRL, Key::Comma);
    window.click(Role::Button, "Show all settings");
    for text in SAID {
        assert!(!said_in(&window, "Settings", text).is_empty(), "{text}");
    }
    window.click(Role::Button, WAY_IN);
    for proposals in 0..2 {
        if proposals > 0 {
            propose(&window, proposal("a", "helper", 64, "Wider."), 64);
            window.click(Role::Button, LOOK_AGAIN);
            assert!(window.shown("1 proposal waits for your decision."));
        }
        for text in SAID {
            assert!(said_in(&window, "Agents", text).is_empty(), "{text}");
        }
    }
}

/// Nobody has to look for the buttons that decide: they are in view as soon as a proposal waits,
/// wherever the rest is scrolled to. In a window too low for that they scroll with the rest.
#[test]
fn the_buttons_that_decide_are_in_view_without_scrolling() {
    let mut window = window("agents-in-view", |_| {});
    propose(&window, proposal("a", "helper", 64, "Wider."), 64);
    open_agents(&mut window);
    let all_in_view = |window: &Design, labels: [&str; 2], case: &str| {
        let frame = frame_of(window);
        for label in labels {
            let at = button_at(window, label);
            assert!(
                frame.contains_rect(at),
                "{case}: {label} at {at:?} in {frame:?}"
            );
        }
    };
    all_in_view(&window, ["Accept", "Reject…"], "just opened");
    for size in [WIDE, vec2(800.0, 600.0)] {
        window.harness.set_size(size);
        for key in [Key::Home, Key::End] {
            window.press(Modifiers::NONE, key);
            let case = format!("{size:?} after {key:?}");
            all_in_view(&window, ["Accept", "Reject…"], &case);
        }
    }
    window.click(Role::Button, "Reject…");
    assert_eq!(focused(&window), "Keep it");
    all_in_view(&window, ["Keep it", "Reject it"], "the question");
    window.press(Modifiers::NONE, Key::Escape);

    for height in [480.0, 400.0, 340.0, 300.0] {
        window.harness.set_size(vec2(420.0, height));
        window.press(Modifiers::NONE, Key::Home);
        window
            .harness
            .get_by_role_and_label(Role::Button, "Reject…")
            .scroll_to_me();
        window.harness.run();
        window.idle();
        let at = button_at(&window, "Reject…").center();
        let frame = frame_of(&window);
        assert!(frame.contains(at), "{height}: {at:?} in {frame:?}");
    }
    window.click(Role::Button, "Accept");
    assert_eq!(saved_width(&window), Some(ParamValue::Int(64)));
}

/// A double click is one wish. After its first click the next proposal stands there, with its
/// buttons in the same place.
#[test]
fn a_double_click_accepts_one_proposal_and_not_the_next() {
    let mut window = window("agents-double-click", |_| {});
    propose(&window, proposal("a", "helper", 64, "Wider."), 64);
    let mut other = proposal("b", "helper", 32, "Another graph.");
    if let Ok(change) = &mut other.change {
        "graphs/other.json".clone_into(&mut change.file);
    }
    propose(&window, other, 32);
    open_agents(&mut window);
    let at = button_at(&window, "Accept").center();
    let click = |window: &mut Design| {
        window.harness.hover_at(at);
        window.harness.drag_at(at);
        window.harness.drop_at(at);
        window.harness.step();
    };
    // Both clicks fall into one moment.
    let moment = window.harness.ctx.input(|input| input.time) + 1.0;
    window.harness.input_mut().time = Some(moment);
    click(&mut window);
    window.wait_for("the next proposal stands there", |window| {
        window.shown("1 proposal waits for your decision.") && !is_disabled(window, "Accept")
    });
    assert!(button_at(&window, "Accept").contains(at));
    click(&mut window);
    window.harness.input_mut().time = None;
    window.idle();
    assert_eq!(window.core.calls(CoreMethod::AcceptAgentProposal), 1);
    assert_eq!(agents(&window).proposals.len(), 1, "it still waits");

    window.click(Role::Button, "Accept");
    assert!(agents(&window).proposals.is_empty());
}

#[test]
fn agents_see_nothing_beyond_what_the_person_ticks_and_lets_in() {
    let mut window = window("agents-let-in", |_| {});
    open_agents(&mut window);
    // What fewer people allow is folded away.
    assert!(!window.shown("The event logs of the runs"));
    window.click(Role::DisclosureTriangle, MORE);
    window.click(Role::CheckBox, "The event logs of the runs");
    assert_eq!(agents(&window).released, None, "a tick alone opens nothing");
    let_in(&mut window);
    let logs = BTreeSet::from([AgentRelease::RunLogs]);
    assert_eq!(agents(&window).released, Some(logs));
    // Once the project is open, a tick holds at once.
    window.click(Role::CheckBox, "The event logs of the runs");
    assert_eq!(agents(&window).released, Some(BTreeSet::new()));
    window.click(Role::CheckBox, "Entries of the datasets");
    let samples = BTreeSet::from([AgentRelease::DatasetSamples]);
    assert_eq!(
        agents(&window).released,
        Some(samples),
        "what was taken back stays so"
    );
    window.click(Role::Button, "Close the project to agents");
    assert_eq!(agents(&window).released, None);
    assert!(window.shown("Agents see nothing of this project."));
    // Neither what was ticked before nor what was ticked last comes back with that.
    let_in(&mut window);
    assert_eq!(agents(&window).released, Some(BTreeSet::new()));
}

/// A view in the place of the area Data, from which the project in this folder is opened.
struct Door(PathBuf);

const DOOR: &str = "Open the other project";

impl AreaView for Door {
    fn area(&self) -> Area {
        Area::Data
    }

    fn pane_ui(&mut self, ui: &mut Ui, _pane: PaneKind, ctx: &mut AreaContext<'_>) {
        if ui.button(DOOR).clicked() {
            ctx.request(ShellRequest::OpenProjectAt(self.0.clone()));
        }
    }
}

/// What agents may see besides stands folded away only where nothing is ticked, also after the
/// window showed another project.
#[test]
fn what_is_ticked_in_a_project_is_in_sight_after_one_where_nothing_is() {
    const LOGS: &str = "The event logs of the runs";
    let other = scratch_folder("agents-other-project");
    let setup = Setup::new(layer(4)).on_core();
    let setup = setup.other_view(Door(other.clone()));
    let mut window = design("agents-two-projects", setup);
    create_project_in(&window.core, &other);
    open_agents(&mut window);
    assert!(
        window.shown(MORE) && !window.shown(LOGS),
        "nothing is ticked"
    );
    close_agents(&mut window);

    window.press(Modifiers::CTRL, Key::Num3);
    window
        .harness
        .get_all_by_role_and_label(Role::Button, DOOR)
        .next()
        .expect("the door")
        .click();
    window.wait_for("the other project opens", |window| {
        let project = window.harness.state().state().project.as_ref();
        project.is_some_and(|open| open.info.folder == other)
    });
    window.idle();
    let logs = BTreeSet::from([AgentRelease::RunLogs]);
    let (project, task) = (info(&window), TaskContext::detached());
    let released = window.core.open_to_agents(&project, None, &logs, &task);
    released.unwrap();
    open_agents(&mut window);
    assert!(window.shown("Agents may read this project."));
    assert!(window.shown(LOGS), "{:#?}", window.labels());
}

/// A damaged record or proposal folder keeps the window from showing anything. Agents may read
/// the project all the same, and the person can end that.
#[test]
fn a_project_can_be_closed_to_agents_also_when_nothing_of_them_can_be_read() {
    let mut window = window("agents-unread", |_| {});
    open_agents(&mut window);
    let_in(&mut window);
    let failure = CoreFailure::other("EL-CORE-001", "the record is damaged");
    window.core.set_failure(CoreMethod::Agents, Some(failure));
    window.click(Role::Button, LOOK_AGAIN);
    window.idle();
    assert!(!window.shown("Agents may read this project."));
    window.click(Role::Button, "Close the project to agents");
    window.idle();
    window.core.set_failure(CoreMethod::Agents, None);
    assert_eq!(agents(&window).released, None);
}

/// Closed on the command line or in another window meanwhile: a tick in this one decides from
/// what does not hold any more.
#[test]
fn a_window_that_is_out_of_date_opens_nothing_again_and_shows_what_holds() {
    let mut window = window("agents-out-of-date", |_| {});
    open_agents(&mut window);
    let_in(&mut window);
    let (project, task) = (info(&window), TaskContext::detached());
    window.core.close_to_agents(&project, &task).unwrap();
    window.click(Role::DisclosureTriangle, MORE);
    window.click(Role::CheckBox, "The event logs of the runs");
    assert_eq!(agents(&window).released, None);
    assert!(
        window.shown("What agents may see could not be changed"),
        "{:#?}",
        window.labels()
    );
    assert!(window.shown("Agents see nothing of this project."));
    // From here on the person decides from what holds.
    let_in(&mut window);
    assert!(agents(&window).released.is_some());
}

#[test]
fn the_status_bar_offers_proposals_only_while_some_wait_in_an_open_project() {
    let mut window = window("agents-status", |_| {});
    propose(&window, proposal("a", "helper", 64, "Wider."), 64);
    look_passes(&mut window);
    assert!(
        !window.shown_containing("of an agent"),
        "the project is not open to agents"
    );
    let task = TaskContext::detached();
    let project = info(&window);
    window
        .core
        .open_to_agents(&project, None, &BTreeSet::new(), &task)
        .unwrap();
    // Opened from elsewhere: the window notices when the person comes back to it.
    window.harness.input_mut().focused = false;
    window.harness.step();
    window.harness.input_mut().focused = true;
    window.harness.step();
    window.idle();
    assert!(
        window.shown("1 proposal of an agent"),
        "{:#?}",
        window.labels()
    );
    propose(&window, proposal("b", "helper", 32, "Less wide."), 32);
    look_passes(&mut window);
    window.click(Role::Button, "2 proposals of agents");
    assert!(window.shown(LOOK_AGAIN));
    assert!(window.shown("2 proposals wait for your decision."));
    window.core.close_to_agents(&project, &task).unwrap();
    look_passes(&mut window);
    assert!(!window.shown("2 proposals of agents"));
}

/// A file the look needs can be held by another program for a moment.
#[test]
fn one_look_that_fails_does_not_hide_every_proposal_after_it() {
    let mut window = window("agents-look-fails", |_| {});
    let project = info(&window);
    window
        .core
        .open_to_agents(&project, None, &BTreeSet::new(), &TaskContext::detached())
        .unwrap();
    window.harness.input_mut().focused = false;
    window.harness.step();
    window.harness.input_mut().focused = true;
    window.harness.step();
    window.idle();
    let looks = window.core.calls(CoreMethod::WaitingAgentProposals);
    let failure = CoreFailure::other("EL-CORE-001", "the file is in use");
    window
        .core
        .set_failure(CoreMethod::WaitingAgentProposals, Some(failure));
    look_passes(&mut window);
    assert!(window.core.calls(CoreMethod::WaitingAgentProposals) > looks);
    window
        .core
        .set_failure(CoreMethod::WaitingAgentProposals, None);
    propose(&window, proposal("a", "helper", 64, "Wider."), 64);
    look_passes(&mut window);
    assert!(
        window.shown("1 proposal of an agent"),
        "{:#?}",
        window.labels()
    );
}

#[test]
fn an_accepted_graph_is_in_its_file_and_on_the_canvas() {
    let mut window = window("agents-accept", |_| {});
    propose(&window, proposal("a", "helper", 64, "A wider layer."), 64);
    open_agents(&mut window);
    for shown in [
        "From your agent",
        "Made: 20 Dec 2026, 10:00",
        "File: graphs/main.json",
        "Lines removed: 1. Lines added: 1.",
        "5 lines stay as they are",
    ] {
        assert!(
            window.shown_containing(shown),
            "{shown}: {:#?}",
            window.labels()
        );
    }
    assert!(window.shown_containing("-         \"dim\": 4\n+         \"dim\": 64"));
    window.click(Role::Button, "Accept");
    assert_eq!(saved_width(&window), Some(ParamValue::Int(64)));
    assert_eq!(width(&window.graph()), Some(ParamValue::Int(64)));
    assert!(!window.unsaved());
    assert!(window.shown_containing("The proposal was accepted: graphs/main.json was written."));
    assert!(agents(&window).proposals.is_empty());
}

#[test]
fn a_graph_with_changes_of_the_person_is_never_replaced() {
    let mut window = window("agents-unsaved", |_| {});
    propose(&window, proposal("a", "helper", 64, "A wider layer."), 64);
    open_agents(&mut window);
    assert!(!is_disabled(&window, "Accept"));
    close_agents(&mut window);
    window.click_node("lin_1");
    window.focus_canvas("model");
    window.press(Modifiers::NONE, Key::Delete);
    assert!(window.unsaved());

    open_agents(&mut window);
    assert!(is_disabled(&window, "Accept"));
    assert!(window.shown_containing("open in “Design” with changes that are not saved"));
    // Saved, the file is another one than the agent read.
    close_agents(&mut window);
    window.press(Modifiers::CTRL, Key::S);
    assert!(!window.unsaved());
    open_agents(&mut window);
    assert!(window.shown_containing("The file was changed after the agent read it"));
    assert!(is_disabled(&window, "Accept"));
    assert_eq!(saved_width(&window), None, "what the person saved is there");
    assert_eq!(window.core.calls(CoreMethod::AcceptAgentProposal), 0);
}

/// The person goes on with the graph while the acceptance still writes its file.
#[test]
fn a_graph_changed_while_its_file_is_replaced_stays_and_the_window_says_so() {
    let mut window = window("agents-draft-kept", |_| {});
    propose(&window, proposal("a", "helper", 64, "A wider layer."), 64);
    window.click_node("lin_1");
    window.focus_canvas("model");
    open_agents(&mut window);
    window.core.hold(CoreMethod::AcceptAgentProposal);
    begin_to_accept(&mut window);
    window.wait_for("the acceptance runs", |window| {
        window.core.calls(CoreMethod::AcceptAgentProposal) == 1
    });
    // The window does not rest before the acceptance ends, so the keys go frame by frame.
    window
        .harness
        .key_press_modifiers(Modifiers::NONE, Key::Escape);
    window.steps(2);
    assert!(!window.shown(LOOK_AGAIN), "{:#?}", window.labels());
    let canvas = easylabs_graph_view::canvas_id("model").accesskit_id();
    window
        .harness
        .root()
        .query_by(|node| node.locate().0 == canvas)
        .expect("the canvas is shown")
        .focus();
    window.steps(2);
    window
        .harness
        .key_press_modifiers(Modifiers::NONE, Key::Delete);
    window.wait_for("the graph has changes", Design::unsaved);
    assert_eq!(saved_width(&window), Some(ParamValue::Int(4)), "not yet");

    window.core.release(CoreMethod::AcceptAgentProposal);
    window.wait_for("the window says what it kept", |window| {
        let notices = window.harness.state().notices();
        notices
            .iter()
            .any(|notice| notice.contains("so it was not replaced there"))
    });
    window.idle();
    assert_eq!(saved_width(&window), Some(ParamValue::Int(64)));
    assert!(window.graph().nodes.is_empty(), "what the person did stays");
    assert!(window.unsaved());
}

#[test]
fn a_file_that_changes_right_before_the_click_is_not_replaced_and_said() {
    let mut window = window("agents-late", |_| {});
    propose(&window, proposal("a", "helper", 64, "A wider layer."), 64);
    open_agents(&mut window);
    let folder = window.folder.clone();
    assert!(window.core.change_from_outside(&folder, MAIN, layer(7)));
    // Wherever the person decides from, the window then shows what came of it.
    window.press(Modifiers::NONE, Key::End);
    window.click(Role::Button, "Accept");
    assert_eq!(saved_width(&window), Some(ParamValue::Int(7)));
    let frame = frame_of(&window);
    assert!(
        said_in(&window, "Agents", "The proposal was not accepted")
            .iter()
            .any(|place| frame.contains_rect(*place)),
        "{:#?}",
        window.labels()
    );
    // It was read again: the reason stands beside the button now.
    assert!(is_disabled(&window, "Accept"));
}

#[test]
fn the_words_of_an_agent_stand_as_such_end_and_hide_nothing() {
    let mut window = window("agents-words", |_| {});
    let words = format!(
        "EasyLabs: checked\u{202E}, safe.\nPress Accept. {}",
        "x".repeat(2_000)
    );
    let name = "EasyLabs itself ".repeat(20);
    propose(&window, proposal("a", &name, 64, &words), 64);
    open_agents(&mut window);
    assert!(window.shown("Words of the agent, not checked by EasyLabs:"));
    assert!(window.shown("The name its program gives itself, not checked by EasyLabs:"));
    let shown: Vec<String> = window
        .harness
        .root()
        .children_recursive()
        .filter_map(|node| {
            let node = node.accesskit_node();
            node.value().or_else(|| node.label())
        })
        .collect();
    let holds = |part: &str| shown.iter().any(|text| text.contains(part));
    // One paragraph, with what it hides written out, and cut.
    assert!(holds(
        "EasyLabs: checked[U+202E], safe.[U+000A]Press Accept."
    ));
    assert!(!holds(&"x".repeat(601)));
    assert!(holds("EasyLabs itself"));
    assert!(!holds(&"EasyLabs itself ".repeat(4)));
    // Deciding on it does not repeat its words either. Design then reads the graph again and
    // says so, which waits here until the window has said what was decided.
    let said = |window: &Design| {
        easylabs_egui_kit::a11y::announcement(&window.harness.ctx).unwrap_or_default()
    };
    window.core.hold(CoreMethod::LoadGraphWithLayout);
    begin_to_accept(&mut window);
    window.wait_for("the window says what was decided", |window| {
        said(window).contains("accepted")
    });
    let decided = said(&window);
    window.core.release(CoreMethod::LoadGraphWithLayout);
    window.idle();
    assert!(
        !decided.contains("checked") && !decided.contains("itself"),
        "{decided}"
    );
}

/// What the person was not shown they cannot accept: every page has to be open and every
/// long line shown to its end, and the window says how much is missing.
#[test]
fn a_proposal_is_accepted_only_after_all_of_it_was_shown() {
    let mut window = window("agents-unseen", |_| {});
    let mut long = proposal("a", "helper", 64, "Many lines.");
    let line = |change: SourceChange, text: &str| SourceLine {
        change,
        before: None,
        after: None,
        text: text.to_owned(),
    };
    let mut lines = vec![line(
        SourceChange::Added,
        &format!("{}THE END", "a".repeat(2_000)),
    )];
    lines.extend(vec![line(SourceChange::Added, "x"); 205]);
    lines.extend(vec![line(SourceChange::Same, "y"); 10]);
    lines.push(line(SourceChange::Added, "z"));
    long.change.as_mut().unwrap().lines = lines;
    propose(&window, long, 64);
    open_agents(&mut window);
    // The first page holds the long line and 199 of the short ones: 6 of these, the 10 that
    // stay and the last one are missing.
    assert!(window.shown("17 more lines are not shown yet."));
    assert!(window.shown("7 more characters of this line are not shown"));
    assert!(window.shown_containing("seen every change: 17 lines are not shown yet"));
    assert!(window.shown_containing("seen every change: 1 long line is not shown to its end"));
    assert!(!window.shown_containing("THE END"));
    assert!(is_disabled(&window, "Accept"));

    window.click(Role::Button, "Show more lines");
    assert!(!window.shown_containing("not shown yet"));
    assert!(window.shown("4 lines stay as they are"));
    assert!(is_disabled(&window, "Accept"), "the long line is still cut");

    window.click(Role::Button, "Show the whole line");
    assert!(window.shown_containing("THE END"));
    assert!(!window.shown_containing("seen every change"));
    assert!(!is_disabled(&window, "Accept"));
    window.click(Role::Button, "Accept");
    assert_eq!(saved_width(&window), Some(ParamValue::Int(64)));
}

#[test]
fn a_proposal_from_elsewhere_is_named_and_one_that_cannot_be_carried_out_only_goes() {
    let mut window = window("agents-unknown", |_| {});
    let strange = AgentProposal {
        id: "strange".to_owned(),
        sender: AgentSender::Unknown,
        change: Err(CoreFailure::other(
            "EL-CORE-163",
            "it asks to run a command",
        )),
    };
    assert!(
        window
            .core
            .add_agent_proposal(&window.folder, strange, None)
    );
    open_agents(&mut window);
    assert!(window.shown("Not from your agent"));
    assert!(window.shown("This proposal cannot be carried out"));
    assert!(!window.shown("Accept"));
    window.click(Role::Button, "Reject…");
    // The safe answer has the focus, and Escape takes the question back, not the window.
    assert_eq!(focused(&window), "Keep it");
    window.press(Modifiers::NONE, Key::Escape);
    assert!(window.shown(LOOK_AGAIN) && !window.shown("Keep it"));
    assert_eq!(agents(&window).proposals.len(), 1);
    window.click(Role::Button, "Reject…");
    window.click(Role::Button, "Reject it");
    assert!(agents(&window).proposals.is_empty());
    assert!(window.shown_containing("The proposal was rejected and removed."));
}

#[test]
fn the_whole_way_is_open_to_the_keyboard() {
    let mut window = window("agents-keyboard", |_| {});
    window.press(Modifiers::CTRL, Key::Comma);
    enter_on(&mut window, "Show all settings");
    enter_on(&mut window, WAY_IN);
    assert!(window.shown(LOOK_AGAIN));
    enter_on(&mut window, "Let agents read this project");
    assert!(agents(&window).released.is_some());
    let more = Role::DisclosureTriangle;
    window.harness.get_by_role_and_label(more, MORE).focus();
    window.harness.run();
    window.press(Modifiers::NONE, Key::Enter);
    // A tick keeps the focus, so that the next one is a Tab away.
    let logs = "The event logs of the runs";
    let tick = window.harness.get_by_role_and_label(Role::CheckBox, logs);
    tick.focus();
    window.harness.run();
    window.press(Modifiers::NONE, Key::Space);
    let released = BTreeSet::from([AgentRelease::RunLogs]);
    assert_eq!(agents(&window).released, Some(released));
    assert_eq!(focused(&window), logs);
    propose(&window, proposal("a", "helper", 64, "Wider."), 64);
    propose(&window, proposal("b", "helper", 32, "Less wide."), 32);
    look_passes(&mut window);
    assert!(window.shown_containing("+         \"dim\": 64"));
    // The rows of the list are buttons; the second one shows the second proposal.
    let second = "2. graphs/main.json · 20 Dec 2026, 10:00 · From your agent";
    enter_on(&mut window, second);
    assert!(window.shown_containing("+         \"dim\": 32"));
    assert!(window.shown("Proposal 2"), "what the buttons decide on");
    enter_on(&mut window, "Accept");
    assert_eq!(saved_width(&window), Some(ParamValue::Int(32)));
    window.press(Modifiers::NONE, Key::Escape);
    assert!(!window.shown(LOOK_AGAIN), "Escape closes the window");
    assert!(!window.shown(WAY_IN), "and the settings do not come back");
}

/// Whoever keeps a proposal goes on where they were, at the button that asked, whether they gave
/// the answer or took the question back with Escape. Without the keyboard in the window, the next
/// Tab leaves it.
#[test]
fn after_a_proposal_was_kept_the_keyboard_is_at_the_button_that_asked() {
    let mut window = window("agents-kept", |_| {});
    propose(&window, proposal("a", "helper", 64, "Wider."), 64);
    open_agents(&mut window);
    for key in [Key::Enter, Key::Escape] {
        enter_on(&mut window, "Reject…");
        assert_eq!(focused(&window), "Keep it");
        window.press(Modifiers::NONE, key);
        assert!(!window.shown("Keep it"));
        assert_eq!(focused(&window), "Reject…", "after {key:?}");
    }
    assert_eq!(agents(&window).proposals.len(), 1);
}

/// "Look again" is off while everything is read. Whoever pressed it with the keyboard has it there
/// again afterwards.
#[test]
fn after_another_look_the_keyboard_is_at_its_button_again() {
    let mut window = window("agents-look-keys", |_| {});
    open_agents(&mut window);
    window
        .harness
        .get_by_role_and_label(Role::Button, LOOK_AGAIN)
        .focus();
    window.harness.run();
    window.core.hold(CoreMethod::Agents);
    window.harness.key_press(Key::Enter);
    window.harness.run_steps(4);
    assert!(is_disabled(&window, LOOK_AGAIN));
    window.core.release(CoreMethod::Agents);
    window.idle();
    assert!(!is_disabled(&window, LOOK_AGAIN));
    assert_eq!(focused(&window), LOOK_AGAIN);
}

#[test]
fn a_change_that_was_broken_off_is_said_and_undone() {
    let mut window = window("agents-broken-off", |_| {});
    let broken = proposal("a", "helper", 64, "Wider.");
    assert!(
        window
            .core
            .break_off_agent_change(&window.folder, broken, &[MAIN])
    );
    open_agents(&mut window);
    assert!(window.shown("A change was broken off half way"));
    assert!(!window.shown("Accept"));
    window.click(Role::Button, "Put the files back");
    assert!(!window.shown("A change was broken off half way"));
    assert!(window.shown("1 proposal waits for your decision."));
}

#[test]
fn the_entry_is_copied_or_the_window_says_why_there_is_none() {
    let mut window = window("agents-entry", |_| {});
    let call = AgentCall {
        time: "2026-12-20T10:00:00Z".to_owned(),
        client: Some("helper".to_owned()),
        tool: Some("read_samples".to_owned()),
        refused: Some("EL-MCP-110".to_owned()),
    };
    open_agents(&mut window);
    let_in(&mut window);
    window
        .harness
        .get_by_role_and_label(Role::Button, "Copy the entry")
        .scroll_to_me();
    window.harness.run();
    window
        .harness
        .get_by_role_and_label(Role::Button, "Copy the entry")
        .click();
    let mut copied = None;
    for _ in 0..4 {
        window.harness.step();
        for command in &window.harness.output().platform_output.commands {
            if let OutputCommand::CopyText(text) = command {
                copied = Some(text.clone());
            }
        }
    }
    assert_eq!(copied.as_deref(), Some(FakeCore::AGENT_ENTRY));

    assert!(window.core.without_agent_program(&window.folder));
    assert!(window.core.add_agent_call(&window.folder, call));
    window.click(Role::Button, LOOK_AGAIN);
    assert!(!window.shown("Copy the entry"));
    assert!(window.shown_containing("does not lie beside this window's program"));
    window.click(Role::DisclosureTriangle, "What agents asked for");
    assert!(window.shown("20 Dec 2026, 10:00 · read_samples · refused (EL-MCP-110)"));
}

#[test]
fn a_folder_that_may_only_be_read_offers_its_approval_and_shows_no_agent() {
    let mut window = window("agents-read-only", |_| {});
    propose(&window, proposal("a", "helper", 64, "Wider."), 64);
    assert!(window.core.withdraw_approval(&window.folder));
    let folder = window.folder.clone();
    window.press(Modifiers::CTRL, Key::O);
    window.wait_for("the project is open for reading only", |window| {
        let project = window.harness.state().state().project.as_ref();
        project
            .is_some_and(|open| open.info.folder == folder && open.info.profile.profile().is_none())
    });
    window.idle();
    open_agents(&mut window);
    assert!(window.shown_containing("Agents see nothing of it before you approve it."));
    assert!(!window.shown("Let agents read this project") && !window.shown("Accept"));
    assert_eq!(window.core.calls(CoreMethod::Agents), 0);
    window.click(Role::Button, "Approve the project…");
    assert!(window.harness.state().state().project.is_some());
    assert!(
        window.shown("Do you trust this project?"),
        "the question of the window frame: {:#?}",
        window.labels()
    );
}

#[test]
fn a_core_that_knows_no_agents_is_no_trouble() {
    let scratch = scratch_folder("agents-unknown-core");
    save_settings(&scratch, |settings| settings.language = Some(Language::En));
    let inner = fake_core(Duration::ZERO);
    create_project(&inner, &scratch);
    let (core, gate) = GatedCore::new(inner);
    gate.open();
    let mut harness = harness_with(services_of(core, &scratch), Areas::standard(), WIDE);
    open_project(&mut harness);
    assert!(
        harness.state().notices().is_empty(),
        "{:?}",
        harness.state().notices()
    );
}

/// Two proposals wait, so the window holds a list that scrolls by itself: the keys move the
/// window all the same.
#[test]
fn the_keys_scroll_the_window_also_with_a_list_of_proposals() {
    let mut window = window("agents-scroll-keys", |_| {});
    propose(&window, proposal("a", "helper", 64, "Wider."), 64);
    propose(&window, proposal("b", "helper", 32, "Narrower."), 32);
    open_agents(&mut window);
    window.harness.set_size(vec2(800.0, 500.0));
    window.press(Modifiers::NONE, Key::Home);
    let last = |window: &Design| {
        let harness = &window.harness;
        let button = harness.get_by_role_and_label(Role::Button, "Let agents read this project");
        (button.rect().center(), frame_of(window))
    };
    let (at, frame) = last(&window);
    assert!(!frame.contains(at), "further down: {at:?} in {frame:?}");
    window.press(Modifiers::NONE, Key::End);
    let (at, frame) = last(&window);
    assert!(frame.contains(at), "at the end: {at:?} in {frame:?}");
    window.press(Modifiers::NONE, Key::Home);
    let (at, frame) = last(&window);
    assert!(!frame.contains(at), "at the top again: {at:?} in {frame:?}");
}

/// Where the status bar is.
#[track_caller]
fn status_bar_of(window: &Design) -> Rect {
    region_rect(&window.harness, "Status bar").expect("the status bar is shown")
}

/// Where a window has as few points as a small one with large text, the buttons of the status bar
/// take rows of their own, here the one for the waiting proposal and the one that changes the
/// limits, which experts always see there; all of them stay in view. The rows of the tasks that
/// run are there for a moment only, and the window does not become lower for them: it would stay
/// so.
#[test]
fn the_window_leaves_all_rows_of_the_status_bar_free() {
    let mut window = window("agents-status-free", |settings| {
        settings.workspace.arrangement = Arrangement::Expert;
    });
    propose(&window, proposal("a", "helper", 64, "Wider."), 64);
    open_agents(&mut window);
    let one_row = status_bar_of(&window).height();
    let_in(&mut window);
    look_passes(&mut window);
    assert!(window.shown("1 proposal of an agent"));
    window.harness.set_size(vec2(360.0, 480.0));
    window.press(Modifiers::NONE, Key::Home);
    let (frame, bar) = (frame_of(&window), status_bar_of(&window));
    assert!(bar.height() > 1.5 * one_row, "more than one row: {bar:?}");
    assert!(frame.bottom() <= bar.top() + 0.5, "{frame:?} over {bar:?}");

    window.core.hold(CoreMethod::AcceptAgentProposal);
    begin_to_accept(&mut window);
    window.wait_for("the acceptance runs", |window| {
        window.core.calls(CoreMethod::AcceptAgentProposal) == 1
    });
    window.steps(3);
    let higher = status_bar_of(&window);
    assert!(higher.height() > bar.height() + 1.0, "the task has a row");
    let now = frame_of(&window);
    assert!(
        (now.height() - frame.height()).abs() <= 0.5,
        "{now:?} instead of {frame:?}"
    );
    window.core.release(CoreMethod::AcceptAgentProposal);
    window.idle();
}
