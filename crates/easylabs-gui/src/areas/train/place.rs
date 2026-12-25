//! Where a run computes: on this computer, unless the person chooses another machine of the
//! settings.
//!
//! For another machine the part says before the start what goes there and where to, read from
//! the project in the background; nothing connects before the start. As long as that is not
//! known, or the machine was not checked, the start is off and says why; and what was read before
//! a file of the project was written does not count any more. While such a run goes
//! on, the part shows what the machine does and uses; of a run on screen it says on which
//! machine it is or was, and whether it may still be there.

use super::chart::{failure_card, side_card};
use super::dataset::Reading;
use super::parts::TrainPart;
use super::recipe::note;
use super::spot::{Spot, WantedSpot};
use super::state::{Away, TrainState, project_of};
use super::text;
use crate::areas::part::AreaPart;
use crate::areas::size_text;
use crate::{AreaContext, ShellRequest, UiTexts};
use easylabs_api::DeviceInfo;
use easylabs_egui_kit::{Severity, Sign, page, progress_row, status_line, theme};
use easylabs_ir::{DeviceChoice, Recipe};
use easylabs_workbench::{
    ActionId, AgreedStart, Area, CoreFailure, LeftThere, MachineInfo, MachineNews, MachineUse, Msg,
    SentFile, SentKind, TaskId, WbError,
};
use egui::{Label, RadioButton, Ui};

/// The most files of a run that are named one by one.
const MOST_NAMED: usize = 200;
/// The bytes of one MiB.
const MIB: u64 = 1 << 20;

/// What goes to another machine for a run of `recipe`.
struct Sent {
    recipe: Recipe,
    files: Vec<SentFile>,
}

/// The files of one kind together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Sum {
    kind: SentKind,
    count: u64,
    bytes: u64,
}

/// What the person did in the section this frame.
enum Act {
    /// Compute on this machine; none for this computer.
    Choose(Option<String>),
    SetUp,
    ReadMachines,
    ReadFiles,
}

/// The choice of the place. It stands above the choice of the device.
#[derive(Default)]
pub(super) struct PlacePart {
    /// Whether the area was in front in the last frame.
    in_front: bool,
    /// How often the machines of the settings had changed when they were read last.
    seen: Option<u64>,
    machines: Reading<Vec<MachineInfo>>,
    /// The name of the machine chosen; none for this computer.
    chosen: Option<String>,
    files: Reading<Sent>,
    /// The recipe the files were asked for last.
    asked_for: Option<Recipe>,
}

/// Whether `failure` says that the core has no machines.
fn is_not_offered(failure: &CoreFailure) -> bool {
    failure.code == WbError::NotAvailable { method: "" }.code()
}

/// Whether runs of the two recipes need the same files, as far as the recipes say.
fn same_files(one: &Recipe, other: &Recipe) -> bool {
    let blocks = |recipe: &Recipe| {
        [&recipe.loss, &recipe.optimizer, &recipe.schedule].map(|block| block.id.clone())
    };
    one.graph == other.graph
        && one.data == other.data
        && one.start == other.start
        && one.adapter == other.adapter
        && one.preference == other.preference
        && blocks(one) == blocks(other)
}

/// How many files of each kind there are and how large they are, in the order of the kinds.
fn sums(files: &[SentFile]) -> Vec<Sum> {
    let mut sums: Vec<Sum> = Vec::new();
    for file in files {
        match sums.iter_mut().find(|sum| sum.kind == file.kind) {
            Some(sum) => {
                sum.count += 1;
                sum.bytes = sum.bytes.saturating_add(file.bytes);
            }
            None => sums.push(Sum {
                kind: file.kind,
                count: 1,
                bytes: file.bytes,
            }),
        }
    }
    sums.sort_by_key(|sum| sum.kind);
    sums
}

/// The key of the line about the files of `kind`.
fn kind_key(kind: SentKind) -> &'static str {
    match kind {
        SentKind::Worker => "train_place.kind.program",
        SentKind::Run => "train_place.kind.run",
        SentKind::Data => "train_place.kind.data",
        SentKind::Weights => "train_place.kind.weights",
        SentKind::Checkpoint => "train_place.kind.checkpoint",
    }
}

/// So many files, in words.
fn files_text(count: u64, texts: &UiTexts) -> String {
    texts.general().plural("sent_files", count, &[])
}

impl PlacePart {
    /// The machine chosen for the next new run; none for this computer.
    pub(super) fn machine(&self) -> Option<&str> {
        self.chosen.as_deref()
    }

    /// What the window shows about a start on the machine chosen; none while that is not known.
    pub(super) fn agreed(&self) -> Option<AgreedStart> {
        let machine = self.ready()?;
        let sent = self.files.value.as_ref()?;
        Some(AgreedStart {
            machine: machine.connection.name.clone(),
            connection: machine.id.clone(),
            files: sent.files.clone(),
        })
    }

    /// The machine chosen, if it can compute a run: it is in the settings and was checked.
    fn ready(&self) -> Option<&MachineInfo> {
        let chosen = self.chosen.as_ref()?;
        self.machines
            .value
            .iter()
            .flatten()
            .find(|machine| machine.connection.name == *chosen)
            .filter(|machine| machine.facts.is_some())
    }

    /// The graphics cards of the machine chosen, as devices of a run; none while the run
    /// computes on this computer.
    pub(super) fn cards(&self) -> Option<Vec<DeviceInfo>> {
        self.chosen.as_ref()?;
        let facts = self.ready().and_then(|machine| machine.facts.as_ref());
        let cards = facts.iter().flat_map(|facts| &facts.cards);
        Some(
            cards
                .map(|card| DeviceInfo {
                    kind: DeviceChoice::Gpu,
                    name: card.name.clone(),
                    repeats_exactly: false,
                })
                .collect(),
        )
    }

    /// What a start would send and where to, in one line for the place of the start button;
    /// none for a run on this computer, or while it is not known.
    pub(super) fn sends_line(&self, texts: &UiTexts) -> Option<String> {
        let machine = self.ready()?;
        let sent = self.files.value.as_ref()?;
        let bytes = sent
            .files
            .iter()
            .fold(0_u64, |sum, file| sum.saturating_add(file.bytes));
        let count = u64::try_from(sent.files.len()).unwrap_or(u64::MAX);
        Some(texts.format(
            "train_place.sends",
            &[
                ("files", &files_text(count, texts)),
                ("size", &size_text(bytes, texts)),
                ("machine", &text::visible_line(&machine.connection.name)),
                (
                    "address",
                    &text::visible_line(&machine.connection.address()),
                ),
            ],
        ))
    }

    fn read_machines(&mut self, state: &mut TrainState, ctx: &AreaContext<'_>) {
        self.seen = Some(ctx.state.machines_changed);
        let source = state.source(ctx);
        self.machines.start(
            ctx.tasks
                .spawn(Msg::new("machines.task.read"), true, move |task| {
                    source.machines(task)
                }),
        );
    }

    /// Reads what a run of the recipe would send to the machine chosen, once for each recipe.
    fn read_files(&mut self, state: &mut TrainState, ctx: &AreaContext<'_>) {
        if !self.in_front || self.ready().is_none() {
            return;
        }
        let Some(recipe) = state.setup.as_ref().map(|setup| setup.form.recipe()) else {
            return;
        };
        // Without a dataset there is no run yet, and the start says so.
        if self.asked_for.as_ref() == Some(recipe) || recipe.data.trim().is_empty() {
            return;
        }
        let Some(project) = project_of(ctx) else {
            return;
        };
        let recipe = recipe.clone();
        self.asked_for = Some(recipe.clone());
        let source = state.source(ctx);
        self.files.start(
            ctx.tasks
                .spawn(Msg::new("train_place.task.files"), true, move |task| {
                    let files = source.files_to_send(&project, &recipe, task)?;
                    Ok(Sent { recipe, files })
                }),
        );
    }

    /// The machines of the settings may have changed: they are read again.
    pub(super) fn read_machines_again(&mut self) {
        self.seen = None;
    }

    /// A file of the project may have changed since the files were read: what was known of them
    /// does not count any more, and they are read again.
    pub(super) fn read_files_again(&mut self) {
        self.asked_for = None;
        self.files.cancel();
        self.files = Reading::default();
    }

    fn act(&mut self, act: Act, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
        match act {
            Act::Choose(machine) => {
                self.chosen = machine;
                self.read_files_again();
            }
            Act::SetUp => {
                ctx.state.show_machines = true;
                ctx.request(ShellRequest::Run(ActionId::OpenSettings));
            }
            Act::ReadMachines => self.read_machines(state, ctx),
            Act::ReadFiles => {
                self.asked_for = None;
                self.files.failure = None;
            }
        }
    }

    /// The places to choose from, and what a start would send.
    fn places(
        &self,
        ui: &mut Ui,
        machines: &[MachineInfo],
        show: &WantedSpot,
        texts: &UiTexts,
        acts: &mut Vec<Act>,
    ) {
        let here = RadioButton::new(self.chosen.is_none(), texts.text("train_place.here"));
        let here = ui.add(here);
        if self.chosen.is_none() {
            show.at(Spot::Place, ui, &here);
        }
        if here.clicked() {
            acts.push(Act::Choose(None));
        }
        for machine in machines {
            let connection = &machine.connection;
            let label = texts.format(
                "train_place.there",
                &[
                    ("machine", &text::visible_line(&connection.name)),
                    ("address", &text::visible_line(&connection.address())),
                ],
            );
            let is_chosen = self.chosen.as_ref() == Some(&connection.name);
            let is_checked = machine.facts.is_some();
            let there = RadioButton::new(is_chosen, label);
            let there = ui.add_enabled(is_checked || is_chosen, there);
            if is_chosen {
                show.at(Spot::Place, ui, &there);
            }
            if there.clicked() {
                acts.push(Act::Choose(Some(connection.name.clone())));
            }
            if !is_checked {
                note(ui, &texts.text("train_place.not_checked"));
            }
        }
        let set_up = ui.button(texts.text("train_place.set_up"));
        // A machine that is gone from the settings has no line of its own.
        let is_gone = self.chosen.as_ref().is_some_and(|chosen| {
            let mut names = machines.iter().map(|machine| &machine.connection.name);
            names.all(|name| name != chosen)
        });
        if is_gone {
            show.at(Spot::Place, ui, &set_up);
        }
        if set_up.clicked() {
            acts.push(Act::SetUp);
        }
        if self.chosen.is_none() {
            return;
        }
        ui.add_space(theme(ui).metrics().gap_s);
        match self.ready() {
            Some(machine) => self.sent_ui(ui, machine, texts, acts),
            None => {
                let reason = texts.text("train_place.blocked.machine");
                status_line(ui, Sign::Attention, &reason);
            }
        }
    }

    /// What goes to `machine` when the run starts, and what happens to it there.
    fn sent_ui(&self, ui: &mut Ui, machine: &MachineInfo, texts: &UiTexts, acts: &mut Vec<Act>) {
        page::subheading(ui, &texts.text("train_place.what_goes"));
        if let Some(failure) = &self.files.failure {
            let card = failure_card(
                texts,
                Severity::Error,
                texts.text("train_place.files_failed"),
                failure,
                vec![texts.text("train_place.read_again")],
            );
            if side_card(ui, &card) == Some(0) {
                acts.push(Act::ReadFiles);
            }
            return;
        }
        let Some(sent) = &self.files.value else {
            if self.files.is_running() || self.asked_for.is_none() {
                note(ui, &texts.text("train_place.reading"));
            } else if ui.button(texts.text("train_place.read_again")).clicked() {
                acts.push(Act::ReadFiles);
            }
            return;
        };
        for sum in sums(&sent.files) {
            let line = texts.format(
                kind_key(sum.kind),
                &[
                    ("files", &files_text(sum.count, texts)),
                    ("size", &size_text(sum.bytes, texts)),
                ],
            );
            ui.add(Label::new(line).wrap());
        }
        let folder = text::visible_line(&machine.connection.folder);
        note(
            ui,
            &texts.format("train_place.folder", &[("folder", &folder)]),
        );
        page::fold(
            ui,
            "train_place.files",
            &texts.text("train_place.every_file"),
            false,
            |ui| file_list(ui, &sent.files, texts),
        );
        note(ui, &texts.text("train_place.order"));
        note(ui, &texts.text("train_place.not_before"));
    }
}

/// The files of the project that are sent, one by one, as far as they fit a list.
fn file_list(ui: &mut Ui, files: &[SentFile], texts: &UiTexts) {
    // The program has no path in the project; it has a line of its own above.
    let named: Vec<&SentFile> = files.iter().filter(|file| !file.file.is_empty()).collect();
    for file in named.iter().take(MOST_NAMED) {
        let name = text::visible_line(&file.file);
        let size = size_text(file.bytes, texts);
        ui.add(Label::new(format!("{name} · {size}")).wrap());
    }
    let more = u64::try_from(named.len().saturating_sub(MOST_NAMED)).unwrap_or(u64::MAX);
    if more > 0 {
        let files = files_text(more, texts);
        note(ui, &texts.format("train_place.more", &[("files", &files)]));
    }
}

/// How far `done` of `total` is.
fn fraction(done: u64, total: u64) -> Option<f32> {
    (total > 0).then(|| done as f32 / total as f32)
}

/// What the machine that computes the running run does now, and what it uses.
fn away_ui(ui: &mut Ui, away: &Away, texts: &UiTexts) {
    let machine = text::visible_line(&away.machine);
    let on = |key: &str| texts.format(key, &[("machine", &machine)]);
    match &away.news {
        None | Some(MachineNews::Connecting) => {
            progress_row(ui, &on("train_place.news.connecting"), None, false);
        }
        Some(MachineNews::Sending { done, total }) => {
            let line = texts.format(
                "train_place.news.sending",
                &[
                    ("machine", &machine),
                    ("done", &size_text(*done, texts)),
                    ("total", &size_text(*total, texts)),
                ],
            );
            progress_row(ui, &line, fraction(*done, *total), false);
        }
        Some(MachineNews::Starting) => {
            progress_row(ui, &on("train_place.news.starting"), None, false);
        }
        Some(MachineNews::Computing) => {
            status_line(ui, Sign::Done, &on("train_place.news.computing"));
        }
        Some(MachineNews::Reconnecting { attempt }) => {
            let line = texts.format(
                "train_place.news.reconnecting",
                &[("machine", &machine), ("attempt", &attempt.to_string())],
            );
            status_line(ui, Sign::Attention, &line);
        }
        Some(MachineNews::Fetching { done, total }) => {
            let share = total.and_then(|total| fraction(*done, total));
            let line = texts.format(
                "train_place.news.fetching",
                &[("machine", &machine), ("done", &size_text(*done, texts))],
            );
            progress_row(ui, &line, share, false);
        }
        Some(MachineNews::Stopping) => {
            progress_row(ui, &on("train_place.news.stopping"), None, false);
        }
        Some(MachineNews::Clearing) => {
            progress_row(ui, &on("train_place.news.clearing"), None, false);
        }
    }
    if let Some(uses) = &away.uses {
        note(ui, &use_line(uses, texts));
    }
}

/// What a machine uses of what it has, on one line.
fn use_line(uses: &MachineUse, texts: &UiTexts) -> String {
    let percent = |key: &str, value: u8| texts.format(key, &[("percent", &value.to_string())]);
    let memory = |key: &str, used: u64, total: u64| {
        let size = |mib: u64| size_text(mib.saturating_mul(MIB), texts);
        texts.format(key, &[("used", &size(used)), ("total", &size(total))])
    };
    let mut parts = Vec::new();
    parts.extend(
        uses.cpu_percent
            .map(|value| percent("train_place.use.processor", value)),
    );
    parts.push(memory(
        "train_place.use.memory",
        uses.memory_used_mib,
        uses.memory_total_mib,
    ));
    parts.extend(
        uses.cards_percent
            .map(|value| percent("train_place.use.card", value)),
    );
    if uses.cards_total_mib > 0 {
        parts.push(memory(
            "train_place.use.card_memory",
            uses.cards_used_mib,
            uses.cards_total_mib,
        ));
    }
    parts.join(" · ")
}

impl AreaPart<TrainState> for PlacePart {
    fn forget(&mut self) {
        self.machines.cancel();
        self.files.cancel();
        *self = Self::default();
    }

    fn update(&mut self, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
        self.machines.poll();
        self.files.poll();
        let in_front = ctx.state.area == Area::Train;
        let came = in_front && !self.in_front;
        self.in_front = in_front;
        if came || (in_front && self.seen != Some(ctx.state.machines_changed)) {
            self.read_machines(state, ctx);
        }
        if came {
            // Files of the project may have changed in another area.
            self.read_files_again();
        }
        self.read_files(state, ctx);
    }

    fn cancel_task(&mut self, task: TaskId) -> bool {
        self.machines.cancel_if(task) || self.files.cancel_if(task)
    }

    fn is_busy(&self) -> bool {
        self.machines.is_running() || self.files.is_running()
    }
}

impl TrainPart for PlacePart {
    fn recipe_ui(&mut self, ui: &mut Ui, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
        let texts = ctx.texts;
        let mut acts = Vec::new();
        let title = texts.text("train_place.title");
        let intro = texts.text("train_place.intro");
        match (&self.machines.value, &self.machines.failure) {
            (Some(machines), _) => {
                page::section(ui, "place", &title, Some(&intro), |ui| {
                    self.places(ui, machines, &state.show, texts, &mut acts);
                });
            }
            (None, Some(failure)) if !is_not_offered(failure) => {
                page::section(ui, "place", &title, None, |ui| {
                    let card = failure_card(
                        texts,
                        Severity::Warning,
                        texts.text("train_place.machines_failed"),
                        failure,
                        vec![texts.text("train_place.read_again")],
                    );
                    if side_card(ui, &card) == Some(0) {
                        acts.push(Act::ReadMachines);
                    }
                });
            }
            // Not read yet, or a core that computes on this computer only.
            (None, _) => {}
        }
        for act in acts {
            self.act(act, state, ctx);
        }
    }

    fn run_ui(&mut self, ui: &mut Ui, state: &TrainState, ctx: &AreaContext<'_>) {
        let texts = ctx.texts;
        if let Some(job) = &state.job {
            if let Some(away) = &job.away {
                away_ui(ui, away, texts);
            }
            return;
        }
        let run = state.run_on_screen();
        if let Some(given_up) = &state.given_up
            && run == Some(&given_up.run)
        {
            let line = texts.format(
                "train_place.given_up",
                &[
                    ("machine", &text::visible_line(&given_up.machine)),
                    ("folder", &text::visible_line(&given_up.folder)),
                ],
            );
            status_line(ui, Sign::Hint, &line);
            return;
        }
        let Some(place) = run.and_then(|run| state.place_of(run)) else {
            return;
        };
        if place.machine.is_none() {
            status_line(
                ui,
                Sign::Attention,
                &texts.text("train_place.unknown_there"),
            );
            return;
        }
        let machine = text::machine(place, texts);
        let on = |key: &str| texts.format(key, &[("machine", &machine)]);
        match place.left {
            LeftThere::Nothing => note(ui, &on("train_place.was_there")),
            LeftThere::Files => {
                status_line(ui, Sign::Hint, &on("train_place.files_there"));
            }
            LeftThere::Run => {
                status_line(ui, Sign::Attention, &on("train_place.run_there"));
            }
        }
    }

    fn start_blocked(&self, state: &TrainState, _ctx: &AreaContext<'_>) -> Option<&'static str> {
        self.chosen.as_ref()?;
        if state.parts.seeds.is_on() {
            return Some("train_place.blocked.seeds");
        }
        if self.ready().is_none() {
            return Some("train_place.blocked.machine");
        }
        if self.files.failure.is_some() {
            return Some("train_place.blocked.files");
        }
        let recipe = state.setup.as_ref().map(|setup| setup.form.recipe());
        let is_known = self
            .files
            .value
            .as_ref()
            .zip(recipe)
            .is_some_and(|(sent, recipe)| same_files(&sent.recipe, recipe));
        // From another area nobody sees what is sent, and it may have changed there.
        (!is_known || !self.in_front).then_some("train_place.blocked.reading")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(kind: SentKind, bytes: u64) -> SentFile {
        SentFile {
            kind,
            file: format!("{kind:?}/{bytes}"),
            bytes,
        }
    }

    #[test]
    fn the_files_are_counted_by_their_kind() {
        let files = [
            file(SentKind::Worker, 5),
            file(SentKind::Data, 10),
            file(SentKind::Run, 1),
            file(SentKind::Data, u64::MAX),
        ];
        let sums = sums(&files);
        let kinds: Vec<SentKind> = sums.iter().map(|sum| sum.kind).collect();
        assert_eq!(kinds, [SentKind::Worker, SentKind::Run, SentKind::Data]);
        assert_eq!(sums[2].count, 2);
        assert_eq!(sums[2].bytes, u64::MAX, "a sum too large stays at the end");
    }

    #[test]
    fn nothing_to_send_has_no_share() {
        assert_eq!(fraction(0, 0), None);
        assert_eq!(fraction(1, 2), Some(0.5));
    }
}
