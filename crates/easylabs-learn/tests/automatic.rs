//! Nothing the program does by itself meets a task. For every kind of condition, from
//! several states (nothing known yet, known and not met, known and already met before the
//! step), the step is opened; then every sequence of up to [`DEPTH`] things the program does
//! without the user happens, and after each of them the task must not be met. The window
//! looks again after each ([`Opened::catch_up`]), as it does in every frame.
//!
//! The things the program does by itself are listed in [`Auto`], and the kinds of
//! conditions in [`every_kind`]; both lists are checked by exhaustive `match`es, so that a
//! new kind or a new automatic action does not compile until it is played here. The
//! program never forgets a command it recorded (its list only grows), as
//! [`easylabs_learn::AppState::recent_commands`] asks; forgetting is not among them.
//!
//! At the end of every sequence the user does the work of the task once: then it must be
//! met, so that the program's actions cannot have made the task impossible either.

mod common;

use common::{FakeApp, graph_of};
use easylabs_ir::BlockId;
use easylabs_learn::{AskedChecks, Condition, ConditionStatus, Opened};

/// How long the sequences of automatic actions are, at most.
const DEPTH: usize = 4;

/// Something the program does without the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Auto {
    /// The program checks the graph by itself (some time after it was opened or changed),
    /// and the check passes or finds a problem.
    CheckByItself { passed: bool },
    /// The program reads the graph of the open project (the project opened, or the graph
    /// was read again): the graph is known.
    GraphRead,
    /// The graph is closed (the project closed): nothing about the graph, its checks or the
    /// runs is known.
    GraphClosed,
    /// The program counts the finished runs of the open project.
    RunsCounted,
    /// Another project is opened: the window forgets what the step recorded of the project
    /// before; the other project has more runs and more nodes than any task asks for, and
    /// its graph passes a check.
    AnotherProject,
    /// The program arranges the nodes: positions change, the graph does not.
    Arranged,
    /// The program saves the graph: nothing the lessons see changes.
    Saved,
}

/// Every automatic action. The `match` fails to compile when one is added.
fn every_auto() -> Vec<Auto> {
    let all = vec![
        Auto::CheckByItself { passed: true },
        Auto::CheckByItself { passed: false },
        Auto::GraphRead,
        Auto::GraphClosed,
        Auto::RunsCounted,
        Auto::AnotherProject,
        Auto::Arranged,
        Auto::Saved,
    ];
    for auto in &all {
        match auto {
            Auto::CheckByItself { .. }
            | Auto::GraphRead
            | Auto::GraphClosed
            | Auto::RunsCounted
            | Auto::AnotherProject
            | Auto::Arranged
            | Auto::Saved => {}
        }
    }
    all
}

/// One condition of each kind, with counts above 1 where a kind has a count. The match
/// fails to compile when a kind is added.
fn every_kind() -> Vec<Condition> {
    let kinds = vec![
        Condition::CommandRan {
            command: "new".to_owned(),
        },
        Condition::RunsFinished { at_least: 1 },
        Condition::RunsFinished { at_least: 3 },
        Condition::GraphHasBlock {
            block: BlockId::new("std.linear"),
            at_least: 1,
        },
        Condition::GraphHasBlock {
            block: BlockId::new("std.linear"),
            at_least: 3,
        },
        Condition::GraphCheck { passes: true },
        Condition::GraphCheck { passes: false },
    ];
    for kind in &kinds {
        match kind {
            Condition::CommandRan { .. }
            | Condition::RunsFinished { .. }
            | Condition::GraphHasBlock { .. }
            | Condition::GraphCheck { .. } => {}
        }
    }
    kinds
}

/// What one project holds, as the program reads it.
#[derive(Debug, Clone)]
struct Project {
    linear: usize,
    runs: u64,
}

/// The app with its projects, as the program sees it.
#[derive(Debug, Clone)]
struct World {
    app: FakeApp,
    projects: [Project; 2],
    open: usize,
    /// The checks the user asked for that ended, in this window: it never goes down.
    asked: u64,
}

impl World {
    fn graph_of(project: &Project) -> easylabs_ir::Graph {
        let mut blocks = vec!["std.input_ids"];
        blocks.extend(std::iter::repeat_n("std.linear", project.linear));
        graph_of(&blocks)
    }

    /// Does `auto`; `opened` hears of another project as the window tells it.
    fn apply(&mut self, auto: Auto, opened: &mut Opened) {
        match auto {
            Auto::CheckByItself { passed } => {
                if self.app.graph.is_some() {
                    self.app.check = Some(passed);
                }
            }
            Auto::GraphRead => {
                let graph = Self::graph_of(&self.projects[self.open]);
                if self.app.graph.as_ref() != Some(&graph) {
                    self.app.graph = Some(graph);
                    self.app.check = None;
                    self.app.asked = Some(AskedChecks {
                        ended: self.asked,
                        last: None,
                    });
                }
            }
            Auto::GraphClosed => {
                self.app.graph = None;
                self.app.check = None;
                self.app.asked = None;
                self.app.finished = None;
            }
            Auto::RunsCounted => self.app.finished = Some(self.projects[self.open].runs),
            Auto::AnotherProject => {
                self.open = 1 - self.open;
                opened.project_changed();
                self.app.graph = None;
                self.app.check = None;
                self.app.asked = None;
                self.app.finished = None;
            }
            Auto::Arranged | Auto::Saved => {}
        }
    }

    /// The user does the work of `condition`, on what is known.
    fn work(&mut self, condition: &Condition) {
        match condition {
            Condition::CommandRan { command } => self.app.commands.push(command.clone()),
            Condition::RunsFinished { at_least } => {
                let project = &mut self.projects[self.open];
                project.runs = (project.runs + 1).max(*at_least);
                self.app.finished = Some(project.runs);
            }
            Condition::GraphHasBlock { at_least, .. } => {
                let project = &mut self.projects[self.open];
                let wanted = usize::try_from(*at_least).unwrap();
                project.linear = (project.linear + 1).max(wanted);
                self.app.graph = Some(Self::graph_of(project));
                self.app.check = None;
                if let Some(asked) = &mut self.app.asked {
                    asked.last = None;
                }
            }
            Condition::GraphCheck { passes } => {
                self.asked += 1;
                self.app.check = Some(*passes);
                self.app.asked = Some(AskedChecks {
                    ended: self.asked,
                    last: Some(*passes),
                });
            }
        }
    }
}

/// The states a step of `condition` may be opened in: nothing known; known and not met;
/// known and met already before the opening.
fn starts(condition: &Condition) -> Vec<World> {
    let other = Project { linear: 5, runs: 9 };
    let fresh = Project { linear: 0, runs: 0 };
    let world = |app: FakeApp, project: Project, asked: u64| World {
        app,
        projects: [project, other.clone()],
        open: 0,
        asked,
    };
    let mut nothing = world(FakeApp::default(), fresh.clone(), 0);
    nothing.app.commands = vec!["other".to_owned()];
    let known = |project: Project, asked: Option<bool>| {
        let graph = World::graph_of(&project);
        let ended = u64::from(asked.is_some());
        world(
            FakeApp {
                graph: Some(graph),
                check: asked,
                asked: Some(AskedChecks { ended, last: asked }),
                finished: Some(project.runs),
                commands: vec!["other".to_owned()],
            },
            project,
            ended,
        )
    };
    let mut met = match condition {
        Condition::CommandRan { .. } | Condition::GraphCheck { .. } => known(fresh.clone(), None),
        Condition::RunsFinished { at_least } => known(
            Project {
                linear: 0,
                runs: at_least + 1,
            },
            None,
        ),
        Condition::GraphHasBlock { at_least, .. } => known(
            Project {
                linear: usize::try_from(*at_least).unwrap() + 1,
                runs: 0,
            },
            None,
        ),
    };
    match condition {
        Condition::CommandRan { command } => met.app.commands.push(command.clone()),
        Condition::GraphCheck { passes } => {
            met.asked = 1;
            met.app.check = Some(*passes);
            met.app.asked = Some(AskedChecks {
                ended: 1,
                last: Some(*passes),
            });
        }
        Condition::RunsFinished { .. } | Condition::GraphHasBlock { .. } => {}
    }
    assert_eq!(
        condition.evaluate(&met.app),
        ConditionStatus::Met,
        "{condition:?}: the start that meets it already"
    );
    vec![nothing, known(fresh, None), met]
}

/// Every sequence of up to `depth` actions out of `autos`.
fn sequences(autos: &[Auto], depth: usize) -> Vec<Vec<Auto>> {
    let mut all = vec![Vec::new()];
    let mut last = vec![Vec::new()];
    for _ in 0..depth {
        let mut next = Vec::new();
        for sequence in &last {
            for auto in autos {
                let mut longer: Vec<Auto> = sequence.clone();
                longer.push(*auto);
                next.push(longer);
            }
        }
        all.extend(next.iter().cloned());
        last = next;
    }
    all
}

#[test]
fn nothing_the_program_does_by_itself_meets_a_task() {
    let autos = every_auto();
    let all = sequences(&autos, DEPTH);
    let mut cases = 0usize;
    for condition in every_kind() {
        for (number, start) in starts(&condition).into_iter().enumerate() {
            for sequence in &all {
                let mut world = start.clone();
                let mut opened = Opened::take(&world.app);
                for (index, auto) in sequence.iter().enumerate() {
                    world.apply(*auto, &mut opened);
                    opened.catch_up(&world.app);
                    assert_ne!(
                        condition.evaluate_since(&world.app, &opened),
                        ConditionStatus::Met,
                        "{condition:?} from start {number}, after {:?}",
                        &sequence[..=index]
                    );
                    cases += 1;
                }
                // The user does the task once what it is about is known: now it counts.
                world.apply(Auto::GraphRead, &mut opened);
                world.apply(Auto::RunsCounted, &mut opened);
                opened.catch_up(&world.app);
                world.work(&condition);
                opened.catch_up(&world.app);
                assert_eq!(
                    condition.evaluate_since(&world.app, &opened),
                    ConditionStatus::Met,
                    "{condition:?} from start {number}: the user's work after {sequence:?}"
                );
            }
        }
    }
    // 7 conditions, 3 starts each, and every sequence of up to 4 of 8 actions: each step
    // of each sequence is one case.
    let steps: usize = (1..=DEPTH)
        .map(|length| length * autos.len().pow(u32::try_from(length).unwrap()))
        .sum();
    assert_eq!(cases, 7 * 3 * steps);
}

#[test]
fn a_check_the_program_starts_by_itself_never_counts_one_the_user_asks_for_does() {
    let condition = Condition::GraphCheck { passes: true };
    let graph = graph_of(&["std.input_ids", "std.linear"]);
    let mut app = FakeApp {
        graph: Some(graph),
        asked: Some(AskedChecks::default()),
        ..FakeApp::default()
    };
    // The step is opened before the program's own check of the graph has ended.
    let mut opened = Opened::take(&app);
    app.check = Some(true);
    opened.catch_up(&app);
    assert_eq!(
        condition.evaluate_since(&app, &opened),
        ConditionStatus::NotMet,
        "the program's own check on the graph as it was"
    );
    app.asked = Some(AskedChecks {
        ended: 1,
        last: Some(true),
    });
    assert_eq!(
        condition.evaluate_since(&app, &opened),
        ConditionStatus::Met,
        "the user asked for a check of the same graph"
    );
}
