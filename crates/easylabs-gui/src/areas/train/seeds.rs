//! Repeating a recipe with several seeds, as a group of runs one after another.
//!
//! The switch in the recipe, for experts the number of runs, turns the start into the start of a
//! group: the core makes the group, then its runs are started one by one, each in the ordinary
//! display of a run. When a run has finished, the next one starts; when it was stopped or failed,
//! the group waits and goes on later with "Continue". In the free profile the person is asked once
//! for each start or "Continue" of a group; the answer counts for the runs of that group until it
//! stops.
//!
//! The groups of the project stand above the list of runs, each seed with its state. They are
//! read in the background when the area comes to the front and when something changed.

use super::chart::{explained_card, side_card};
use super::dataset::Reading;
use super::parts::TrainPart;
use super::source::RunPhase;
use super::spot::{Spot, WantedSpot};
use super::state::{
    Closing, JobOutcome, StartWhat, Starting, TrainState, in_free_profile, project_of, show_command,
};
use super::text;
use crate::areas::part::AreaPart;
use crate::dialogs::{FreeProfileAskId, FreeProfileGroup, FreeProfileQuestion, FreeProfileReply};
use crate::{AreaContext, ShellRequest, UiTexts};
use easylabs_egui_kit::{
    FieldState, FieldView, Severity, Sign, a11y, page, param_field, status_line, theme,
};
use easylabs_ir::{Recipe, SafetyProfile};
use easylabs_workbench::{
    ActionFacts, ActionId, Area, Arrangement, Core, CoreFailure, Milestone, Msg, ProjectInfo,
    RunId, SeedGroupId, SeedGroupInfo, SeedMember, TaskContext, TaskHandle, TaskId, TaskPoll,
    WbError,
};
use egui::{DragValue, Key, Label, Response, Ui};
use std::sync::Arc;

/// How many seeds the switch repeats with, unless the person asks for more or fewer: the fewest
/// that show a spread.
const USUAL_SEEDS: usize = 3;
/// How many milliseconds a minute of the time limit has.
const MINUTE_MS: u64 = 60_000;

/// What the part refuses itself, each with a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
enum SeedsError {
    /// The run asked for was finished by somebody else meanwhile.
    #[error("no run of the group \"{group}\" is left to start; another program finished it")]
    NothingLeft {
        /// The group.
        group: String,
    },
}

impl SeedsError {
    fn code(&self) -> &'static str {
        match self {
            Self::NothingLeft { .. } => "EL-GUI-130",
        }
    }
}

impl From<SeedsError> for CoreFailure {
    fn from(error: SeedsError) -> Self {
        CoreFailure::other(error.code(), error.to_string())
    }
}

/// Why the seeds typed make no group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refused {
    /// None or a single one, which repeats nothing.
    TooFew,
    TooMany(usize),
    Twice,
    NotNumbers,
}

impl Refused {
    fn text(self, texts: &UiTexts) -> String {
        match self {
            Self::TooFew => texts.text("seed_group.window.seeds_few"),
            Self::TooMany(most) => texts.format(
                "seed_group.window.seeds_many",
                &[("most", &most.to_string())],
            ),
            Self::Twice => texts.text("seed_group.window.seeds_twice"),
            Self::NotNumbers => texts.text("seed_group.window.seeds_text"),
        }
    }
}

/// A group of the project, as far as it can be read.
struct Listed {
    group: SeedGroupId,
    read: Result<SeedGroupInfo, CoreFailure>,
}

/// Where the group being computed is.
enum Phase {
    /// The person is asked about the free profile before the group is made.
    AskingNew {
        id: FreeProfileAskId,
        recipe: Box<Recipe>,
        seeds: Vec<u64>,
    },
    /// The core makes the group.
    Creating(TaskHandle<SeedGroupInfo>),
    /// The group is read to find its next run.
    Checking(TaskHandle<SeedGroupInfo>),
    /// The person is asked about the free profile before a group goes on.
    Asking {
        id: FreeProfileAskId,
        info: Box<SeedGroupInfo>,
    },
    /// The area starts the next run ([`TrainState::starting`]).
    Starting,
    /// The run goes on as the job of the area.
    Running(RunId),
}

/// The group being computed.
struct Going {
    phase: Phase,
    /// The group, once it is made.
    group: Option<SeedGroupId>,
    /// "2 of 3" and the seed of the run that goes on or comes next, once known.
    place: Option<Place>,
    /// The answer "yes" about the free profile, for the runs of this group. It is gone with
    /// this value as soon as the group stops, fails or is finished.
    confirmed: bool,
    /// The moment after which no further run starts.
    until_ms: Option<u64>,
}

/// Which run of a group goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    number: usize,
    count: usize,
    seed: u64,
    steps: u64,
}

/// How the last group ended here, until the next one starts.
enum Ended {
    Finished { group: SeedGroupId, count: usize },
    Stopped(SeedGroupId),
    TimeLimit(SeedGroupId),
    Failed(SeedGroupId),
}

/// What the person did in the part this frame.
enum Act {
    Continue(SeedGroupId),
    ReadAgain,
    CloseProblem,
}

/// Groups of seeds. Its place in the recipe is below the basic settings; in the pane of
/// the runs it stands above the list.
#[derive(Default)]
pub(super) struct SeedsPart {
    /// Whether the next start repeats the recipe.
    on: bool,
    /// How many runs an expert asked for, while no seeds are typed.
    wanted: Option<usize>,
    /// The number of runs an expert is typing, which counts once its field is left or a run is
    /// started.
    typing: Option<usize>,
    /// The seeds as typed; the usual ones while nothing was typed.
    typed: Option<String>,
    /// The most minutes of the group, as typed; empty for no limit.
    minutes: String,
    /// Whether another area turned the switch on, for the runs it misses: once their group is
    /// over, the switch goes off by itself.
    for_once: bool,
    /// Whether the area was in front in the last frame.
    in_front: bool,
    groups: Reading<Vec<Listed>>,
    going: Option<Going>,
    ended: Option<Ended>,
    /// Why a group was not made or not read, with the name of the group if there is one.
    problem: Option<(CoreFailure, String)>,
}

/// What the person set about repeating the next start, as far as it is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SeedsPlan {
    /// The number of runs asked for, and the seeds and the minutes as typed; none if the start is
    /// not repeated.
    set: Option<(Option<usize>, Option<String>, String)>,
}

/// The group the next start makes, as a command line names it.
pub(super) struct NextGroup {
    /// Its seeds, with commas.
    pub(super) seeds: String,
    /// The minutes after which no further run starts, if there is such a limit.
    pub(super) minutes: Option<String>,
}

/// The seeds a recipe with `seed` is repeated with unless others are named: its own and the
/// next ones, `count` in all.
fn usual_seeds(seed: u64, count: usize) -> Vec<u64> {
    let further = u64::try_from(count.saturating_sub(1)).unwrap_or(u64::MAX);
    let first = seed.min(u64::MAX - further);
    (first..=first + further).collect()
}

/// As many of `seeds` as `count`, and where that is more, the numbers that follow them.
fn resized(seeds: &[u64], count: usize) -> Vec<u64> {
    let mut resized: Vec<u64> = seeds.iter().copied().take(count).collect();
    let last = resized.iter().copied().max().unwrap_or_default();
    // After the last number there is come those before it: no seed occurs twice.
    let others = (last..=u64::MAX).chain(0..last);
    let further: Vec<u64> = others
        .filter(|seed| !resized.contains(seed))
        .take(count - resized.len())
        .collect();
    resized.extend(further);
    resized
}

/// `seeds` as a person writes them.
fn written(seeds: &[u64]) -> String {
    joined(seeds, ", ")
}

/// `seeds` with `between` between them.
fn joined(seeds: &[u64], between: &str) -> String {
    let seeds: Vec<String> = seeds.iter().map(ToString::to_string).collect();
    seeds.join(between)
}

/// The most seeds a new group of the open project may have.
fn most_seeds(ctx: &AreaContext<'_>) -> usize {
    ctx.state
        .project
        .as_ref()
        .and_then(|project| project.info.profile.profile())
        .unwrap_or(SafetyProfile::Learning)
        .beginner_bounds()
        .max_seeds
}

/// The groups of `project`; one that cannot be read keeps its place with the reason.
fn read_groups(
    core: &dyn Core,
    project: &ProjectInfo,
    task: &TaskContext,
) -> Result<Vec<Listed>, CoreFailure> {
    let names = core.seed_groups(project, task)?;
    let mut groups = Vec::with_capacity(names.len());
    for group in names {
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        let read = core.seed_group(project, &group, task);
        groups.push(Listed { group, read });
    }
    Ok(groups)
}

/// Whether `failure` says that the core has no groups at all.
fn is_not_offered(failure: &CoreFailure) -> bool {
    failure.code == WbError::NotAvailable { method: "" }.code()
}

/// The first member of `info` whose run is not finished, with its number from 1.
fn next_member(info: &SeedGroupInfo) -> Option<(usize, &SeedMember)> {
    info.members
        .iter()
        .enumerate()
        .find(|(_, member)| !member.finished)
        .map(|(index, member)| (index + 1, member))
}

impl SeedsPart {
    /// Whether the next start repeats the recipe with several seeds.
    pub(super) fn is_on(&self) -> bool {
        self.on
    }

    /// The next start is that of `seeds`, which another area asks for: a group, or one ordinary
    /// run if there is no second one.
    pub(super) fn repeat_once(&mut self, seeds: &[u64]) {
        self.on = seeds.len() > 1;
        self.typing = None;
        self.typed = self.on.then(|| written(seeds));
        self.for_once = self.on;
    }

    /// What is set about repeating the next start.
    pub(super) fn plan(&self) -> SeedsPlan {
        let set = || (self.wanted, self.typed.clone(), self.minutes.clone());
        SeedsPlan {
            set: self.on.then(set),
        }
    }

    /// Whether a group is computed, also while it is between two of its runs.
    pub(super) fn goes_on(&self) -> bool {
        self.going.is_some()
    }

    /// Whether the core has groups, as far as it has answered.
    fn is_offered(&self) -> bool {
        self.groups.value.is_some()
            || self
                .groups
                .failure
                .as_ref()
                .is_some_and(|failure| !is_not_offered(failure))
    }

    /// The groups that wait to go on, the newest first.
    fn open_groups(&self) -> impl Iterator<Item = &SeedGroupInfo> {
        let going = self.going.as_ref().and_then(|going| going.group.as_ref());
        self.groups
            .value
            .iter()
            .flatten()
            .rev()
            .filter_map(|listed| listed.read.as_ref().ok())
            .filter(move |info| !info.is_finished() && Some(&info.group) != going)
    }

    fn read(&mut self, ctx: &AreaContext<'_>) {
        let Some(project) = project_of(ctx) else {
            return;
        };
        let core = Arc::clone(&ctx.services.core);
        let task = ctx
            .tasks
            .spawn(Msg::new("seed_group.window.task_read"), true, move |task| {
                read_groups(core.as_ref(), &project, task)
            });
        self.groups.start(task);
    }

    /// The seeds of the next group while none are typed: that of the recipe, which is `seed`, and
    /// the next ones.
    fn untyped(&self, seed: u64, ctx: &AreaContext<'_>) -> Vec<u64> {
        let count = self.wanted.unwrap_or(USUAL_SEEDS);
        usual_seeds(seed, count.min(most_seeds(ctx)))
    }

    /// The seeds the next group of a recipe with `seed` gets, or why there is none.
    fn seeds(&self, seed: u64, ctx: &AreaContext<'_>) -> Result<Vec<u64>, Refused> {
        let most = most_seeds(ctx);
        let Some(typed) = &self.typed else {
            return Ok(self.untyped(seed, ctx));
        };
        let seeds = ctx.services.core.parse_seeds(typed).map_err(|failure| {
            match failure.code.as_str() {
                "EL-CORE-101" => Refused::TooFew,
                "EL-CORE-102" => Refused::TooMany(most),
                "EL-CORE-103" => Refused::Twice,
                _ => Refused::NotNumbers,
            }
        })?;
        match seeds.len() {
            0 | 1 => Err(Refused::TooFew),
            count if count > most => Err(Refused::TooMany(most)),
            _ => Ok(seeds),
        }
    }

    /// The time limit typed, in minutes; `Err` if it is no whole number of them.
    fn limit(&self) -> Result<Option<u64>, ()> {
        let typed = self.minutes.trim();
        if typed.is_empty() {
            return Ok(None);
        }
        match typed.parse::<u64>() {
            Ok(minutes) if minutes > 0 => Ok(Some(minutes)),
            _ => Err(()),
        }
    }

    /// The moment the time limit passes for a group that starts now.
    fn until_ms(&self, ctx: &AreaContext<'_>) -> Option<u64> {
        let minutes = self.limit().ok().flatten()?;
        let limit = minutes.saturating_mul(MINUTE_MS);
        Some(ctx.services.clock.now_ms().saturating_add(limit))
    }

    /// How many runs the next start of a recipe with `seed` makes, if it makes several. As long as
    /// the seeds typed make no group, it is the number without them.
    pub(super) fn count(&self, seed: u64, ctx: &AreaContext<'_>) -> Option<usize> {
        let seeds = self.on.then(|| self.seeds(seed, ctx))?;
        Some(seeds.unwrap_or_else(|_| self.untyped(seed, ctx)).len())
    }

    /// The next start makes `count` runs. Seeds that were typed stay, as many as there are runs;
    /// typed ones that make no group go.
    fn set_count(&mut self, count: usize, seed: u64, ctx: &AreaContext<'_>) {
        self.for_once = false;
        self.on = count > 1;
        if self.on {
            let typed = self.typed.as_ref();
            let typed = typed.and_then(|_| self.seeds(seed, ctx).ok());
            self.typed = typed.map(|seeds| written(&resized(&seeds, count)));
            self.wanted = Some(count);
        }
    }

    /// Takes the number of runs being typed, while its field still has the keyboard.
    pub(super) fn flush_count(&mut self, seed: u64, ctx: &AreaContext<'_>) {
        if let Some(count) = self.typing.take() {
            self.set_count(count, seed, ctx);
        }
    }

    /// The group a start of a recipe with `seed` makes now; none if what is typed makes none.
    pub(super) fn next_group(&self, seed: u64, ctx: &AreaContext<'_>) -> Option<NextGroup> {
        let seeds = self.seeds(seed, ctx).ok()?;
        let minutes = self.limit().ok()?;
        Some(NextGroup {
            seeds: joined(&seeds, ","),
            minutes: minutes.map(|minutes| minutes.to_string()),
        })
    }

    /// Shows the command line that goes on with `group` as "Continue" does.
    fn show_continue_command(&self, group: &SeedGroupId, ctx: &mut AreaContext<'_>) {
        let Some(project) = project_of(ctx) else {
            return;
        };
        let limit = self.limit().ok().flatten();
        let minutes = limit.map(|minutes| minutes.to_string());
        let more = [
            ("group", Some(group.as_str())),
            ("time-limit", minutes.as_deref()),
        ];
        show_command(ActionId::ResumeSeedGroup, &project, &more, ctx);
    }

    /// The person starts or continues a group: what was said about the last one goes, and so
    /// does an earlier answer to close the window without waiting.
    fn clear(&mut self, state: &mut TrainState) {
        self.ended = None;
        self.problem = None;
        state.problem = None;
        if state.closing == Closing::Released {
            state.closing = Closing::Open;
        }
    }

    /// Asks once whether the group `name` of runs with `graph`, or a new one, may use the free
    /// profile for the `runs` it may still start.
    fn ask(
        graph: &str,
        name: Option<&SeedGroupId>,
        runs: usize,
        ctx: &mut AreaContext<'_>,
    ) -> FreeProfileAskId {
        let project = ctx
            .state
            .project
            .as_ref()
            .map(|session| session.info.file.name.clone())
            .unwrap_or_default();
        let question = FreeProfileQuestion {
            area: Area::Train,
            project,
            recipe: text::visible_line(graph),
            resume: None,
        };
        let group = FreeProfileGroup {
            name: name.map(|name| text::visible_line(name.as_str())),
            runs,
        };
        ctx.ask_free_profile_for_group(question, group)
    }

    /// Lets the core make the group of `recipe` with `seeds`.
    fn create(&mut self, going: Going, recipe: Recipe, seeds: Vec<u64>, ctx: &AreaContext<'_>) {
        let Some(project) = project_of(ctx) else {
            return;
        };
        let core = Arc::clone(&ctx.services.core);
        let task = ctx.tasks.spawn(
            Msg::new("seed_group.window.task_make"),
            false,
            move |task| core.create_seed_group(&project, &recipe, &seeds, task),
        );
        self.going = Some(Going {
            phase: Phase::Creating(task),
            ..going
        });
    }

    /// Reads `group` to find its next run.
    fn check(&mut self, going: Going, group: SeedGroupId, ctx: &AreaContext<'_>) {
        let Some(project) = project_of(ctx) else {
            return;
        };
        let core = Arc::clone(&ctx.services.core);
        let wanted = group.clone();
        let task = ctx
            .tasks
            .spawn(Msg::new("seed_group.window.task_next"), true, move |task| {
                core.seed_group(&project, &wanted, task)
            });
        self.going = Some(Going {
            phase: Phase::Checking(task),
            group: Some(group),
            ..going
        });
    }

    /// Goes on with the group read as `info`: its next run, the question before it, or its
    /// end.
    fn go_on(
        &mut self,
        mut going: Going,
        info: SeedGroupInfo,
        state: &mut TrainState,
        ctx: &mut AreaContext<'_>,
    ) {
        let group = info.group.clone();
        let Some((number, member)) = next_member(&info) else {
            ctx.state.reach(Milestone::RanASeedGroup);
            self.end(
                Ended::Finished {
                    group,
                    count: info.members.len(),
                },
                ctx,
            );
            return;
        };
        // The window waits to close, or the person started something else meanwhile: the
        // group waits for "Continue".
        if state.closing != Closing::Open || state.job.is_some() || state.starting.is_some() {
            self.end(Ended::Stopped(group), ctx);
            return;
        }
        if going
            .until_ms
            .is_some_and(|until| ctx.services.clock.now_ms() >= until)
        {
            self.end(Ended::TimeLimit(group), ctx);
            return;
        }
        going.group = Some(group);
        going.place = Some(Place {
            number,
            count: info.members.len(),
            seed: member.seed,
            steps: info.steps,
        });
        if in_free_profile(ctx) && !going.confirmed {
            let left = info.members.iter().filter(|member| !member.finished);
            let id = Self::ask(&info.graph, Some(&info.group), left.count(), ctx);
            going.phase = Phase::Asking {
                id,
                info: Box::new(info),
            };
            self.going = Some(going);
            return;
        }
        self.start_next(going, &info, state, ctx);
    }

    /// Hands the start of the next run of `info` to the area, which shows it as any other.
    fn start_next(
        &mut self,
        mut going: Going,
        info: &SeedGroupInfo,
        state: &mut TrainState,
        ctx: &mut AreaContext<'_>,
    ) {
        let (Some(project), Some((_, member))) = (project_of(ctx), next_member(info)) else {
            return;
        };
        let confirmed = going.confirmed;
        let what = match &member.run {
            Some(run) => StartWhat::Resume(run.run.clone()),
            None => StartWhat::New { total: info.steps },
        };
        if let StartWhat::Resume(run) = &what {
            // Its view goes on from what it did before, also if it was not on screen.
            state.select(run.clone(), ctx);
        }
        let core = Arc::clone(&ctx.services.core);
        let group = info.group.clone();
        state.problem = None;
        state.starting = Some(Starting {
            task: ctx
                .tasks
                .spawn(Msg::new("seed_group.window.task_run"), false, move |_| {
                    core.next_seed_group_run(&project, &group, confirmed)?
                        .map(|next| next.ticket)
                        .ok_or_else(|| {
                            SeedsError::NothingLeft {
                                group: group.as_str().to_owned(),
                            }
                            .into()
                        })
                }),
            what,
            machine: None,
        });
        going.phase = Phase::Starting;
        self.going = Some(going);
    }

    /// The group is not computed here any more, for the reason `ended`.
    fn end(&mut self, ended: Ended, ctx: &mut AreaContext<'_>) {
        self.going = None;
        if std::mem::take(&mut self.for_once) {
            self.on = false;
            self.typed = None;
        }
        let (_, line) = ended_line(&ended, ctx.texts);
        ctx.request(ShellRequest::Announce(line));
        self.ended = Some(ended);
        self.read(ctx);
    }

    /// The group `group`, if it was made already, could not be made or read.
    fn fail(
        &mut self,
        failure: CoreFailure,
        group: Option<&SeedGroupId>,
        ctx: &mut AreaContext<'_>,
    ) {
        self.going = None;
        if failure.is_cancelled() {
            return;
        }
        ctx.request(ShellRequest::Announce(
            ctx.texts.text("seed_group.window.failed"),
        ));
        let name = group.map(|group| text::visible_line(group.as_str()));
        self.problem = Some((failure, name.unwrap_or_default()));
        self.read(ctx);
    }

    /// Looks how far the group being computed is, once per frame.
    fn follow(&mut self, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
        let Some(mut going) = self.going.take() else {
            return;
        };
        match &going.phase {
            Phase::Creating(task) => match task.poll() {
                TaskPoll::Running(_) => self.going = Some(going),
                TaskPoll::Done(Ok(info)) => {
                    self.read(ctx);
                    self.go_on(going, info, state, ctx);
                }
                TaskPoll::Done(Err(failure)) => self.fail(failure, None, ctx),
                TaskPoll::Cancelled | TaskPoll::Collected => {}
            },
            Phase::Checking(task) => match task.poll() {
                TaskPoll::Running(_) => self.going = Some(going),
                TaskPoll::Done(Ok(info)) => self.go_on(going, info, state, ctx),
                TaskPoll::Done(Err(failure)) => self.fail(failure, going.group.as_ref(), ctx),
                TaskPoll::Cancelled | TaskPoll::Collected => {}
            },
            Phase::Starting => {
                if let Some(job) = &mut state.job {
                    if let Some(place) = going.place {
                        // A run that goes on does not say how many steps it has in all.
                        job.live.read_to_the_end(false, Some(place.steps));
                    }
                    going.phase = Phase::Running(job.run.clone());
                    self.going = Some(going);
                } else if state.starting.is_some() {
                    self.going = Some(going);
                } else {
                    // It did not start; the area shows why.
                    self.read(ctx);
                }
            }
            Phase::AskingNew { .. } | Phase::Asking { .. } | Phase::Running(_) => {
                self.going = Some(going);
            }
        }
    }

    /// Why no group may be started or continued now, as the key of the reason.
    fn blocked(&self, state: &TrainState, ctx: &AreaContext<'_>) -> Option<&'static str> {
        let project = ctx.state.project.as_ref()?;
        if project.info.profile.profile().is_none() {
            return Some("train.blocked.read_only");
        }
        if state.job.is_some() || state.starting.is_some() {
            return Some("train.blocked.running");
        }
        self.going.is_some().then_some("seed_group.window.going_on")
    }

    /// Continues `group` with its next run that is not finished.
    fn resume(&mut self, group: SeedGroupId, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
        self.show_continue_command(&group, ctx);
        if let Some(reason) = self.blocked(state, ctx) {
            ctx.request(ShellRequest::Announce(ctx.texts.text(reason)));
            return;
        }
        self.clear(state);
        let going = Going {
            phase: Phase::Starting,
            group: None,
            place: None,
            confirmed: false,
            until_ms: self.until_ms(ctx),
        };
        self.check(going, group, ctx);
    }

    /// How many runs the recipe is trained in: for experts a number, for everybody else a switch.
    /// With several, which seeds they get and for how long.
    fn setup_ui(&mut self, ui: &mut Ui, seed: u64, show: &WantedSpot, ctx: &AreaContext<'_>) {
        let texts = ctx.texts;
        let expert = ctx.settings.workspace.arrangement == Arrangement::Expert;
        let choice = if expert {
            self.count_ui(ui, seed, ctx)
        } else {
            self.switch_ui(ui, seed, ctx)
        };
        show.at(Spot::Seeds, ui, &choice);
        if !self.on {
            return;
        }
        // The line that changes stands below the fields, so that nothing moves a field the
        // person types in.
        let seeds = self.seeds(seed, ctx);
        let refused = seeds.as_ref().err().copied();
        if expert {
            self.fields_ui(ui, seed, refused, ctx);
        } else {
            let more = texts.text("seed_group.window.more");
            page::fold(ui, "train.seeds.more", &more, false, |ui| {
                self.fields_ui(ui, seed, refused, ctx);
            });
        }
        match &seeds {
            Ok(seeds) if self.limit().is_ok() => {
                let count = seeds.len().to_string();
                let line = texts.format(
                    "seed_group.window.seeds_line",
                    &[("seeds", &written(seeds)), ("count", &count)],
                );
                page::hint(ui, &line);
            }
            _ => {
                status_line(
                    ui,
                    Sign::Attention,
                    &texts.text("seed_group.window.blocked"),
                );
            }
        }
    }

    /// The switch that repeats the recipe. Returns it.
    fn switch_ui(&mut self, ui: &mut Ui, seed: u64, ctx: &AreaContext<'_>) -> Response {
        let texts = ctx.texts;
        let seeds = self.seeds(seed, ctx);
        let seeds = seeds.unwrap_or_else(|_| self.untyped(seed, ctx));
        let count = seeds.len().to_string();
        let label = texts.format("seed_group.window.repeat", &[("count", &count)]);
        let switch = ui.checkbox(&mut self.on, label.as_str());
        if switch.changed() {
            self.for_once = false;
        }
        let about = texts.text("seed_group.window.repeat_help");
        a11y::name(ui.ctx(), switch.id, &label, Some(&about));
        switch
    }

    /// The number of runs, each with a seed of its own. Returns its field.
    fn count_ui(&mut self, ui: &mut Ui, seed: u64, ctx: &AreaContext<'_>) -> Response {
        let texts = ctx.texts;
        let now = self.count(seed, ctx).unwrap_or(1);
        let mut count = self.typing.unwrap_or(now);
        let name = texts.text("seed_group.window.count");
        let (steps, given_up) = ui.input(|input| {
            let steps = input.key_pressed(Key::ArrowUp) || input.key_pressed(Key::ArrowDown);
            (steps, input.key_pressed(Key::Escape))
        });
        let field = page::button_row(ui, |ui| {
            ui.add(Label::new(name.as_str()).selectable(false));
            ui.add(DragValue::new(&mut count).range(1..=most_seeds(ctx)))
        });
        let about = texts.text("seed_group.window.repeat_help");
        a11y::name(ui.ctx(), field.id, &name, Some(&about));
        // A number counts once it is typed: on the way to 12 the 1 would drop the seeds.
        let types = field.has_focus() && !steps;
        self.typing = (types && count != now).then_some(count);
        if !types && !given_up && count != now {
            self.set_count(count, seed, ctx);
        }
        field
    }

    /// Which seeds the runs get, and how long the group may start further ones.
    fn fields_ui(
        &mut self,
        ui: &mut Ui,
        seed: u64,
        refused: Option<Refused>,
        ctx: &AreaContext<'_>,
    ) {
        let texts = ctx.texts;
        let usual = written(&self.untyped(seed, ctx));
        let refused = refused.map(|refused| refused.text(texts));
        let mut typed = self.typed.clone().unwrap_or_else(|| usual.clone());
        let seeds = param_field(
            ui,
            &mut typed,
            &FieldView {
                label: &texts.text("seed_group.window.seeds"),
                summary: &texts.text("seed_group.window.seeds_help"),
                hint: "",
                state: match &refused {
                    Some(refused) => FieldState::Invalid(refused),
                    None if self.typed.is_some() => FieldState::Set,
                    None => FieldState::Default,
                },
            },
        );
        if seeds.changed {
            self.typed = (typed != usual).then_some(typed);
            self.for_once = false;
        }
        let refused = self
            .limit()
            .is_err()
            .then(|| texts.text("seed_group.window.minutes_text"));
        param_field(
            ui,
            &mut self.minutes,
            &FieldView {
                label: &texts.text("seed_group.window.minutes"),
                summary: &texts.text("seed_group.window.minutes_help"),
                hint: &texts.text("seed_group.window.minutes_none"),
                state: refused
                    .as_deref()
                    .map_or(FieldState::Default, FieldState::Invalid),
            },
        );
    }

    /// The groups of the project, the newest first.
    fn list_ui(&self, ui: &mut Ui, state: &TrainState, ctx: &AreaContext<'_>, acts: &mut Vec<Act>) {
        let Some(groups) = self
            .groups
            .value
            .as_ref()
            .filter(|groups| !groups.is_empty())
        else {
            return;
        };
        let texts = ctx.texts;
        let blocked = self.blocked(state, ctx);
        // Open as long as there is something to do or to see; a person may still close it.
        let all_done = groups
            .iter()
            .all(|listed| listed.read.as_ref().is_ok_and(SeedGroupInfo::is_finished));
        let open = !all_done || self.going.is_some() || self.ended.is_some();
        let title = texts.format(
            "seed_group.window.list",
            &[("count", &groups.len().to_string())],
        );
        page::fold(ui, "train.seeds.groups", &title, open, |ui| {
            for listed in groups.iter().rev() {
                ui.push_id(("train.seeds.group", listed.group.as_str()), |ui| {
                    if self.group_ui(ui, listed, state, blocked, texts) {
                        acts.push(Act::Continue(listed.group.clone()));
                    }
                });
            }
        });
    }

    /// One group: how far it is, the state of each seed, and the way on. `true` when it is to
    /// be continued.
    fn group_ui(
        &self,
        ui: &mut Ui,
        listed: &Listed,
        state: &TrainState,
        blocked: Option<&'static str>,
        texts: &UiTexts,
    ) -> bool {
        let name = text::visible_line(listed.group.as_str());
        let info = match &listed.read {
            Ok(info) => info,
            Err(failure) => {
                let line = texts.format(
                    "seed_group.window.unreadable",
                    &[
                        ("group", &name),
                        ("code", &text::visible_line(&failure.code)),
                    ],
                );
                status_line(ui, Sign::Problem, &line);
                return false;
            }
        };
        let line = texts.format(
            "seed_group.window.progress",
            &[
                ("group", &name),
                ("done", &info.finished_runs().to_string()),
                ("count", &info.members.len().to_string()),
            ],
        );
        let goes_on = self
            .going
            .as_ref()
            .is_some_and(|going| going.group.as_ref() == Some(&listed.group));
        let mut chosen = false;
        page::button_row(ui, |ui| {
            if info.is_finished() {
                status_line(ui, Sign::Done, &line);
            } else {
                ui.add(Label::new(line.as_str()).wrap());
            }
            if !info.is_finished() && !goes_on {
                let label = texts.format("seed_group.window.continue", &[("group", &name)]);
                let button = ui
                    .add_enabled_ui(blocked.is_none(), |ui| ui.button(label.as_str()))
                    .inner;
                let why = blocked.map(|reason| texts.text(reason));
                a11y::name(ui.ctx(), button.id, &label, why.as_deref());
                chosen = button.clicked();
            }
        });
        let running = state.job.as_ref().map(|job| &job.run);
        let members: Vec<String> = info
            .members
            .iter()
            .map(|member| {
                let phase = match &member.run {
                    Some(run) if Some(&run.run) == running => RunPhase::Running.key(),
                    Some(run) => RunPhase::from(run.state).key(),
                    None => "seed_group.window.not_started",
                };
                texts.format(
                    "seed_group.window.member",
                    &[
                        ("seed", &member.seed.to_string()),
                        ("state", &texts.text(phase)),
                    ],
                )
            })
            .collect();
        page::hint(ui, &members.join(" · "));
        ui.add_space(theme(ui).metrics().gap_xs);
        chosen
    }
}

/// What the part says about the group being computed.
fn going_line(going: &Going, texts: &UiTexts) -> String {
    match (&going.phase, going.place) {
        (Phase::AskingNew { .. } | Phase::Asking { .. }, _) => {
            texts.text("seed_group.window.asking")
        }
        (Phase::Creating(_), _) => texts.text("seed_group.window.making"),
        (Phase::Starting | Phase::Running(_), Some(place)) => texts.format(
            "seed_group.window.running",
            &[
                ("number", &place.number.to_string()),
                ("count", &place.count.to_string()),
                ("seed", &place.seed.to_string()),
            ],
        ),
        _ => texts.text("seed_group.window.next"),
    }
}

/// What the part says about a group that ended here.
fn ended_line(ended: &Ended, texts: &UiTexts) -> (Sign, String) {
    let about = |key: &str, group: &SeedGroupId| {
        texts.format(key, &[("group", &text::visible_line(group.as_str()))])
    };
    match ended {
        Ended::Finished { group, count } => (
            Sign::Done,
            texts.format(
                "seed_group.window.finished",
                &[
                    ("group", &text::visible_line(group.as_str())),
                    ("count", &count.to_string()),
                ],
            ),
        ),
        Ended::Stopped(group) => (Sign::Hint, about("seed_group.window.stopped", group)),
        Ended::TimeLimit(group) => (Sign::Hint, about("seed_group.window.time_up", group)),
        Ended::Failed(group) => (Sign::Problem, about("seed_group.window.run_failed", group)),
    }
}

impl AreaPart<TrainState> for SeedsPart {
    fn forget(&mut self) {
        self.groups.cancel();
        if let Some(Going {
            phase: Phase::Checking(task),
            ..
        }) = &self.going
        {
            task.cancel();
        }
        *self = Self::default();
    }

    fn update(&mut self, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
        self.groups.poll();
        let in_front = ctx.state.area == Area::Train;
        let came = in_front && !self.in_front;
        self.in_front = in_front;
        if came {
            self.read(ctx);
        }
        self.follow(state, ctx);
    }

    fn run_action(
        &mut self,
        action: ActionId,
        state: &mut TrainState,
        ctx: &mut AreaContext<'_>,
    ) -> bool {
        match action {
            // The switch is turned on and shown; "Start training" then starts the group.
            ActionId::StartSeedGroup => {
                self.on = true;
                self.for_once = false;
                state.show.ask(Spot::Seeds);
                ctx.request(ShellRequest::Announce(
                    ctx.texts.text("seed_group.window.turned_on"),
                ));
                true
            }
            ActionId::ResumeSeedGroup => {
                let newest = self.open_groups().next().map(|info| info.group.clone());
                if let Some(group) = newest {
                    self.resume(group, state, ctx);
                }
                true
            }
            _ => false,
        }
    }

    fn facts(&self, _state: &TrainState, facts: &mut ActionFacts) {
        if self.is_offered() {
            facts.open_seed_groups = Some(self.open_groups().count());
        }
    }

    fn runs_removed(&mut self, gone: &[RunId], _state: &mut TrainState, ctx: &mut AreaContext<'_>) {
        let loses_one = |listed: &Listed| {
            let members = listed.read.iter().flat_map(|info| &info.members);
            let mut runs = members.filter_map(|member| member.run.as_ref());
            runs.any(|run| gone.contains(&run.run))
        };
        let groups = self.groups.value.as_deref().unwrap_or_default();
        // Without a group none has lost a run. Another program may have made one.
        if groups.is_empty() && !gone.is_empty() {
            return;
        }
        if groups.iter().any(loses_one) {
            // It may say that every run of the group is done.
            self.ended = None;
        }
        self.read(ctx);
    }

    fn cancel_task(&mut self, id: TaskId) -> bool {
        if self.groups.cancel_if(id) {
            return true;
        }
        match &self.going {
            Some(Going {
                phase: Phase::Checking(task),
                ..
            }) if task.id() == id => {
                task.cancel();
                self.going = None;
                true
            }
            _ => false,
        }
    }

    fn is_busy(&self) -> bool {
        self.groups.is_running()
            || self
                .going
                .as_ref()
                .is_some_and(|going| matches!(going.phase, Phase::Creating(_) | Phase::Checking(_)))
    }

    fn is_saving(&self) -> bool {
        self.going
            .as_ref()
            .is_some_and(|going| matches!(going.phase, Phase::Creating(_)))
    }

    fn free_profile_answer(
        &mut self,
        reply: FreeProfileReply,
        state: &mut TrainState,
        ctx: &mut AreaContext<'_>,
    ) -> Option<FreeProfileReply> {
        let ours = match self.going.as_ref().map(|going| &going.phase) {
            Some(Phase::AskingNew { id, .. } | Phase::Asking { id, .. }) => *id == reply.id(),
            _ => false,
        };
        if !ours {
            return Some(reply);
        }
        let Some(mut going) = self.going.take() else {
            return Some(reply);
        };
        if !reply.into_confirmed() {
            match going.group {
                Some(group) => self.end(Ended::Stopped(group), ctx),
                None => ctx.request(ShellRequest::Announce(
                    ctx.texts.text("train.announce.not_confirmed"),
                )),
            }
            return None;
        }
        going.confirmed = true;
        match std::mem::replace(&mut going.phase, Phase::Starting) {
            Phase::AskingNew { recipe, seeds, .. } => self.create(going, *recipe, seeds, ctx),
            Phase::Asking { info, .. } => self.go_on(going, *info, state, ctx),
            _ => {}
        }
        None
    }
}

impl TrainPart for SeedsPart {
    fn recipe_ui(&mut self, ui: &mut Ui, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
        let Some(seed) = state.setup.as_ref().map(|setup| setup.form.recipe().seed) else {
            return;
        };
        if !self.is_offered() {
            return;
        }
        let texts = ctx.texts;
        let hint = texts.text("seed_group.why_seeds");
        let explain = ctx.settings.workspace.explanations;
        page::section(
            ui,
            "seeds",
            &texts.text("seed_group.window.title"),
            explain.then_some(hint.as_str()),
            |ui| self.setup_ui(ui, seed, &state.show, ctx),
        );
    }

    fn runs_ui(&mut self, ui: &mut Ui, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
        if !self.is_offered() {
            return;
        }
        let texts = ctx.texts;
        let mut acts = Vec::new();
        if let Some(going) = &self.going {
            status_line(ui, Sign::Hint, &going_line(going, texts));
        }
        if let Some(ended) = &self.ended {
            let (sign, line) = ended_line(ended, texts);
            status_line(ui, sign, &line);
        }
        if let Some((failure, group)) = &self.problem {
            let mut fields = Vec::new();
            if !group.is_empty() {
                fields.push(("group", group.as_str()));
            }
            let content = explained_card(
                texts,
                Severity::Error,
                texts.text("seed_group.window.failed"),
                failure,
                &fields,
                vec![texts.text("seed_group.window.close")],
            );
            if side_card(ui, &content).is_some() {
                acts.push(Act::CloseProblem);
            }
        }
        if let Some(failure) = &self.groups.failure {
            let content = explained_card(
                texts,
                Severity::Error,
                texts.text("seed_group.window.list_failed"),
                failure,
                &[],
                vec![texts.text("seed_group.window.read_again")],
            );
            if side_card(ui, &content).is_some() {
                acts.push(Act::ReadAgain);
            }
        }
        self.list_ui(ui, state, ctx, &mut acts);
        for act in acts {
            match act {
                Act::Continue(group) => self.resume(group, state, ctx),
                Act::ReadAgain => self.read(ctx),
                Act::CloseProblem => self.problem = None,
            }
        }
    }

    fn start_blocked(&self, state: &TrainState, ctx: &AreaContext<'_>) -> Option<&'static str> {
        if self.going.is_some() {
            return Some("seed_group.window.going_on");
        }
        let seed = state.setup.as_ref()?.form.recipe().seed;
        let refused = self.on && (self.seeds(seed, ctx).is_err() || self.limit().is_err());
        refused.then_some("seed_group.window.blocked")
    }

    fn takes_start(
        &mut self,
        recipe: &Recipe,
        state: &mut TrainState,
        ctx: &mut AreaContext<'_>,
    ) -> bool {
        if !self.on {
            return false;
        }
        let Ok(seeds) = self.seeds(recipe.seed, ctx) else {
            return false;
        };
        self.clear(state);
        let going = Going {
            phase: Phase::Starting,
            group: None,
            place: None,
            confirmed: false,
            until_ms: self.until_ms(ctx),
        };
        if in_free_profile(ctx) {
            let id = Self::ask(&recipe.graph, None, seeds.len(), ctx);
            self.going = Some(Going {
                phase: Phase::AskingNew {
                    id,
                    recipe: Box::new(recipe.clone()),
                    seeds,
                },
                ..going
            });
        } else {
            self.create(going, recipe.clone(), seeds, ctx);
        }
        true
    }

    fn job_ended(
        &mut self,
        run: &RunId,
        outcome: &JobOutcome,
        _state: &mut TrainState,
        ctx: &mut AreaContext<'_>,
    ) {
        let ours = match self.going.as_ref().map(|going| &going.phase) {
            // The run started and ended within one frame.
            Some(Phase::Starting) => true,
            Some(Phase::Running(going)) => going == run,
            _ => false,
        };
        let going = if ours { self.going.take() } else { None };
        let Some(Going {
            group: Some(group), ..
        }) = &going
        else {
            // A run of a group may go on alone too.
            if self
                .groups
                .value
                .as_ref()
                .is_some_and(|all| !all.is_empty())
            {
                self.read(ctx);
            }
            return;
        };
        let group = group.clone();
        match (outcome, going) {
            (JobOutcome::Finished, Some(going)) => {
                self.read(ctx);
                self.check(going, group, ctx);
            }
            (JobOutcome::Stopped(_), _) => self.end(Ended::Stopped(group), ctx),
            _ => self.end(Ended::Failed(group), ctx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::without_a_project;
    use super::*;

    /// Between two runs of a group none is computed for a moment, and the group goes on all the
    /// same: whoever closes the project then is asked as well.
    #[test]
    fn a_group_goes_on_between_two_of_its_runs() {
        without_a_project(|state, _| {
            assert!(!state.is_in_project());
            state.parts.seeds.going = Some(Going {
                phase: Phase::Starting,
                group: None,
                place: None,
                confirmed: false,
                until_ms: None,
            });
            assert!(state.is_in_project());
        });
    }

    #[test]
    fn a_recipe_is_repeated_with_its_seed_and_the_next_ones() {
        assert_eq!(usual_seeds(1, 3), [1, 2, 3]);
        assert_eq!(usual_seeds(0, 1), [0]);
        // At the end of the range they stay different and in it.
        assert_eq!(
            usual_seeds(u64::MAX, 3),
            [u64::MAX - 2, u64::MAX - 1, u64::MAX]
        );
        assert_eq!(written(&[4, 5]), "4, 5");
    }

    #[test]
    fn typed_seeds_stay_when_there_are_more_or_fewer_runs() {
        assert_eq!(resized(&[8, 4, 5], 2), [8, 4]);
        assert_eq!(resized(&[8, 4, 5], 3), [8, 4, 5]);
        assert_eq!(resized(&[8, 4, 5], 5), [8, 4, 5, 9, 10]);
        // At the end of the range they stay different and in it.
        assert_eq!(resized(&[u64::MAX, 0], 4), [u64::MAX, 0, 1, 2]);
    }
}
