//! The part "Other machines" of the settings: the machines that can compute runs besides this
//! computer, with a way to enter, check, change and remove one.
//!
//! Only "Check" connects, after a click, and can be cancelled. The list is read each time the
//! settings open, in the background; a core that has no machines shows nothing here. There is
//! no field for a password: the login works with a key, and only the path of its file is kept.

use super::settings::part_line;
use crate::areas::{size_text, visible_line};
use crate::dialogs::typed_path;
use crate::shell::view_controls::hint;
use crate::{Services, UiTexts};
use easylabs_egui_kit::{
    CardContent, FieldResponse, FieldState, FieldView, Severity, Sign, focus, message_card_with,
    page, param_field, primary_button, progress_row, status_line,
};
use easylabs_workbench::{
    CoreFailure, MachineConnection, MachineFacts, MachineInfo, Msg, TaskHandle, TaskId, TaskPoll,
    TaskRunner, WbError,
};
use egui::accesskit::Role;
use egui::{Button, Label, Response, RichText, Ui, WidgetInfo};
use std::path::PathBuf;
use std::sync::Arc;

/// The bytes of one MiB.
const MIB: u64 = 1 << 20;

/// The folder in `home`, the folder of the person, in which SSH keeps keys, if there is one. The
/// dialogs of Linux and macOS hide it, so somebody who had to find it would see no way to their key.
fn folder_of_keys(home: Option<PathBuf>) -> Option<PathBuf> {
    home.map(|home| home.join(".ssh"))
        .filter(|folder| folder.is_dir())
}

/// What the person types about a machine.
#[derive(Debug, Clone, Default)]
struct Form {
    /// The machine that is changed; none while a new one is entered.
    changes: Option<String>,
    name: String,
    host: String,
    user: String,
    /// The port; empty for the usual one.
    port: String,
    /// The file of the key; empty for the keys the SSH program finds.
    key_file: String,
    /// The folder on the machine, once the person typed one; until then it follows the account.
    folder: Option<String>,
    /// Whether "Save" was pressed: then what is missing says so.
    tried: bool,
}

impl Form {
    fn of(connection: &MachineConnection) -> Self {
        let usual = MachineConnection::usual_folder(&connection.user);
        Self {
            changes: Some(connection.name.clone()),
            name: connection.name.clone(),
            host: connection.host.clone(),
            user: connection.user.clone(),
            port: if connection.port == MachineConnection::SSH_PORT {
                String::new()
            } else {
                connection.port.to_string()
            },
            key_file: connection
                .key_file
                .as_ref()
                .map(|file| file.display().to_string())
                .unwrap_or_default(),
            folder: (connection.folder != usual).then(|| connection.folder.clone()),
            tried: false,
        }
    }

    /// The port, if what was typed is one.
    fn port(&self) -> Option<u16> {
        match self.port.trim() {
            "" => Some(MachineConnection::SSH_PORT),
            typed => typed.parse().ok().filter(|port| *port != 0),
        }
    }

    /// The folder on the machine: the one typed, else the usual one of the account.
    fn folder(&self) -> String {
        match (&self.folder, self.user.trim()) {
            (Some(folder), _) => folder.clone(),
            (None, "") => String::new(),
            (None, user) => MachineConnection::usual_folder(user),
        }
    }

    /// The first field that keeps the machine from being entered, by its key: something is missing
    /// there, or the port is none.
    fn refused(&self) -> Option<&'static str> {
        let empty = |text: &str| text.trim().is_empty();
        [
            ("name", empty(&self.name)),
            ("host", empty(&self.host)),
            ("user", empty(&self.user)),
            ("port", self.port().is_none()),
            ("folder", empty(&self.folder())),
        ]
        .into_iter()
        .find_map(|(key, refused)| refused.then_some(key))
    }

    /// The connection, if everything it needs is there. Whether the values can be right is
    /// checked when it is entered.
    fn connection(&self) -> Option<MachineConnection> {
        let filled = |text: &str| (!text.trim().is_empty()).then(|| text.trim().to_owned());
        Some(MachineConnection {
            name: filled(&self.name)?,
            host: filled(&self.host)?,
            port: self.port()?,
            user: filled(&self.user)?,
            key_file: filled(typed_path(&self.key_file)).map(PathBuf::from),
            folder: filled(&self.folder())?,
        })
    }
}

/// A change of the list being written.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Change {
    /// The machine was entered, or how it is reached.
    Entered(String),
    Removed(String),
}

/// Why something did not work, with the title of its card.
#[derive(Debug, Clone)]
struct Problem {
    title: String,
    failure: CoreFailure,
    /// Whether it is about the machine in the form: then the card stands there, and goes with it.
    in_form: bool,
    /// Whether the card was brought into view.
    is_seen: bool,
}

impl Problem {
    fn new(title: String, failure: CoreFailure, in_form: bool) -> Self {
        Self {
            title,
            failure,
            in_form,
            is_seen: false,
        }
    }
}

/// The control that takes the keyboard focus when it is drawn next.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Focus {
    /// "Add a machine".
    Add,
    /// The field of the form with this key.
    Field(&'static str),
    /// "Save", for whoever pressed it with the keyboard.
    Save,
    /// "Check" of a machine.
    Check(String),
    /// The same after the check, for whoever started it with the keyboard.
    Checked(String),
    /// "Keep" in the question whether to remove a machine.
    Keep,
}

/// What the person did in the part this frame.
enum Act {
    ReadAgain,
    Add,
    Change(MachineConnection),
    ChooseKey,
    Save,
    CloseForm,
    Check(String),
    StopCheck,
    AskRemove(String),
    Remove(String),
    Keep(String),
    CloseProblem,
}

/// What the background tasks of the part brought.
#[derive(Debug, Default)]
pub struct MachineEvents {
    /// What to say to a screen reader and in the status bar.
    pub say: Option<String>,
    /// The list changed, or what is known of a machine: who shows it reads it again.
    pub changed: bool,
}

/// The part "Other machines", held by the settings window between frames.
#[derive(Debug, Default)]
pub struct MachinesSection {
    list: Option<Vec<MachineInfo>>,
    reading: Option<TaskHandle<Vec<MachineInfo>>>,
    /// Whether the list was read, or is being read, since the settings opened or it changed.
    fresh: bool,
    /// Whether the part was drawn since the tasks were looked at last.
    drawn: bool,
    /// Whether the core has no machines at all.
    not_offered: bool,
    form: Option<Form>,
    saving: Option<(TaskHandle<()>, Change)>,
    choosing: Option<TaskHandle<PathBuf>>,
    checking: Option<(TaskHandle<MachineInfo>, String)>,
    /// The machine the person is asked about before it is removed.
    removing: Option<String>,
    problem: Option<Problem>,
    focus: Option<Focus>,
    /// Whether the part comes into view when it is drawn next.
    show: bool,
}

/// Whether `failure` says that the core has no machines.
fn is_not_offered(failure: &CoreFailure) -> bool {
    failure.code == WbError::NotAvailable { method: "" }.code()
}

impl MachinesSection {
    /// Brings the part into view when the settings are drawn next, with the focus on "Add a
    /// machine".
    pub fn show(&mut self) {
        self.show = true;
        self.focus = Some(Focus::Add);
    }

    /// Whether a change of the list is being written.
    pub fn writes(&self) -> bool {
        self.saving.is_some()
    }

    /// Cancels the background task `task` if this part started it; `true` if it did.
    pub fn cancel_task(&mut self, task: TaskId) -> bool {
        let check = self.checking.as_ref().map(|(check, _)| check);
        if let Some(check) = check.filter(|check| check.id() == task) {
            check.cancel();
            return true;
        }
        if let Some(choosing) = self.choosing.as_ref().filter(|file| file.id() == task) {
            choosing.cancel();
            return true;
        }
        false
    }

    /// Looks at the tasks of the part, without waiting. Called once per frame before the
    /// window is drawn.
    pub fn poll(&mut self, texts: &UiTexts) -> MachineEvents {
        if !std::mem::take(&mut self.drawn) {
            // The settings are closed or show the short list: next time, the list is read again.
            self.fresh = false;
        }
        let mut events = MachineEvents::default();
        self.poll_reading(texts);
        self.poll_choosing(texts);
        self.poll_saving(texts, &mut events);
        self.poll_checking(texts, &mut events);
        if events.changed {
            self.fresh = false;
        }
        events
    }

    fn poll_reading(&mut self, texts: &UiTexts) {
        let Some(task) = &self.reading else {
            return;
        };
        match task.poll() {
            TaskPoll::Running(_) => return,
            TaskPoll::Done(Ok(list)) => {
                self.list = Some(list);
                self.not_offered = false;
            }
            TaskPoll::Done(Err(failure)) if is_not_offered(&failure) => self.not_offered = true,
            TaskPoll::Done(Err(failure)) => {
                if !failure.is_cancelled() {
                    self.problem = Some(Problem::new(
                        texts.text("machines.problem.read"),
                        failure,
                        false,
                    ));
                }
            }
            TaskPoll::Cancelled | TaskPoll::Collected => {}
        }
        self.reading = None;
    }

    fn poll_choosing(&mut self, texts: &UiTexts) {
        let Some(task) = &self.choosing else {
            return;
        };
        match task.poll() {
            TaskPoll::Running(_) => return,
            TaskPoll::Done(Ok(file)) => {
                if let Some(form) = &mut self.form {
                    form.key_file = file.display().to_string();
                }
            }
            TaskPoll::Done(Err(failure)) => {
                if !failure.is_cancelled() {
                    self.problem = Some(Problem::new(
                        texts.text("machines.problem.key"),
                        failure,
                        true,
                    ));
                }
            }
            TaskPoll::Cancelled | TaskPoll::Collected => {}
        }
        self.choosing = None;
    }

    fn poll_saving(&mut self, texts: &UiTexts, events: &mut MachineEvents) {
        let Some((task, change)) = &self.saving else {
            return;
        };
        let answer = match task.poll() {
            TaskPoll::Running(_) => return,
            TaskPoll::Done(answer) => answer,
            TaskPoll::Cancelled | TaskPoll::Collected => {
                self.saving = None;
                return;
            }
        };
        let change = change.clone();
        self.saving = None;
        let (Change::Entered(name) | Change::Removed(name)) = &change;
        let shown = visible_line(name);
        let entered = matches!(change, Change::Entered(_));
        match answer {
            Ok(()) => {
                events.changed = true;
                self.problem = None;
                let said = if entered {
                    self.form = None;
                    self.focus = Some(Focus::Check(name.clone()));
                    "machines.said.entered"
                } else {
                    self.focus = Some(Focus::Add);
                    "machines.said.removed"
                };
                events.say = Some(texts.format(said, &[("name", &shown)]));
            }
            Err(failure) => {
                let title = if entered {
                    "machines.problem.enter"
                } else {
                    "machines.problem.remove"
                };
                let title = texts.format(title, &[("name", &shown)]);
                events.say = Some(title.clone());
                self.problem = Some(Problem::new(title, failure, entered));
                if entered {
                    self.focus = Some(Focus::Save);
                }
            }
        }
    }

    fn poll_checking(&mut self, texts: &UiTexts, events: &mut MachineEvents) {
        let Some((task, name)) = &self.checking else {
            return;
        };
        let answer = match task.poll() {
            TaskPoll::Running(_) => return,
            TaskPoll::Done(answer) => answer,
            TaskPoll::Cancelled | TaskPoll::Collected => Err(WbError::Cancelled.into()),
        };
        let name = name.clone();
        self.checking = None;
        let shown = visible_line(&name);
        match answer {
            Ok(info) => {
                events.changed = true;
                self.problem = None;
                let mut known = self.list.iter_mut().flatten();
                if let Some(machine) = known.find(|machine| machine.connection.name == name) {
                    *machine = info;
                }
                events.say = Some(texts.format("machines.said.ready", &[("name", &shown)]));
                self.focus = Some(Focus::Checked(name));
            }
            Err(failure) if failure.is_cancelled() => {
                events.say = Some(texts.text("machines.said.check_stopped"));
                self.focus = Some(Focus::Checked(name));
            }
            Err(failure) => {
                // A machine that turned out not to fit lost what was known of it.
                events.changed = true;
                let title = texts.format("machines.problem.check", &[("name", &shown)]);
                events.say = Some(title.clone());
                self.problem = Some(Problem::new(title, failure, false));
            }
        }
    }

    /// Draws the part, below a line that sets it apart; nothing while the core has not
    /// answered yet or has no machines.
    pub fn ui(&mut self, ui: &mut Ui, texts: &UiTexts, tasks: &TaskRunner, services: &Services) {
        self.drawn = true;
        if !self.fresh && self.reading.is_none() {
            self.fresh = true;
            self.read(tasks, services);
        }
        if self.not_offered || (self.list.is_none() && self.problem.is_none()) {
            return;
        }
        let mut acts = Vec::new();
        part_line(ui);
        let title = ui.scope(|ui| page::heading(ui, &texts.text("machines.title")));
        if std::mem::take(&mut self.show) {
            title.response.scroll_to_me(Some(egui::Align::Min));
        }
        hint(ui, &texts.text("machines.intro"));
        // A machine just entered takes the focus once the list read again has it.
        let is_drawn = match &self.focus {
            Some(Focus::Check(name)) => {
                let mut machines = self.list.iter().flatten();
                machines.any(|machine| machine.connection.name == *name)
            }
            _ => true,
        };
        let focus = if is_drawn { self.focus.take() } else { None };
        let problem = self.problem.as_mut();
        problem_card(
            ui,
            problem.filter(|problem| !problem.in_form),
            texts,
            &mut acts,
        );
        match &self.list {
            None => {
                if ui.button(texts.text("machines.read_again")).clicked() {
                    acts.push(Act::ReadAgain);
                }
            }
            Some(list) if list.is_empty() => hint(ui, &texts.text("machines.empty")),
            Some(list) => {
                for machine in list {
                    self.machine_ui(ui, machine, focus.as_ref(), texts, &mut acts);
                }
            }
        }
        self.form_part(ui, focus.as_ref(), texts, &mut acts);
        for act in acts {
            self.act(act, texts, tasks, services);
        }
    }

    /// One machine: where it is, what its last check found, and what can be done with it.
    fn machine_ui(
        &self,
        ui: &mut Ui,
        machine: &MachineInfo,
        focus: Option<&Focus>,
        texts: &UiTexts,
        acts: &mut Vec<Act>,
    ) {
        let connection = &machine.connection;
        let name = visible_line(&connection.name);
        ui.push_id(("easylabs.machine", connection.name.as_str()), |ui| {
            ui.add_space(ui.spacing().item_spacing.y);
            ui.add(Label::new(RichText::new(&name).strong()).wrap());
            let place = [
                ("address", visible_line(&connection.address())),
                ("folder", visible_line(&connection.folder)),
            ];
            let place = place.each_ref().map(|(key, value)| (*key, value.as_str()));
            hint(ui, &texts.format("machines.where", &place));
            match &machine.facts {
                Some(facts) => status_line(ui, Sign::Done, &facts_line(facts, texts)),
                None => status_line(ui, Sign::Hint, &texts.text("machines.not_checked")),
            };
            let facts = machine.facts.as_ref();
            if facts.is_some_and(|facts| facts.silent_driver) {
                status_line(ui, Sign::Attention, &texts.text("machines.silent_driver"));
            }
            if self
                .checking
                .as_ref()
                .is_some_and(|(_, checked)| *checked == connection.name)
            {
                let label = texts.format("machines.checking", &[("name", &name)]);
                if progress_row(ui, &label, None, true) {
                    acts.push(Act::StopCheck);
                }
            } else if self.removing.as_ref() == Some(&connection.name) {
                self.remove_question(ui, &connection.name, focus, texts, acts);
            } else {
                self.machine_buttons(ui, connection, focus, texts, acts);
            }
        });
    }

    fn machine_buttons(
        &self,
        ui: &mut Ui,
        connection: &MachineConnection,
        focus: Option<&Focus>,
        texts: &UiTexts,
        acts: &mut Vec<Act>,
    ) {
        let shown = visible_line(&connection.name);
        let free = self.saving.is_none();
        let named = |key: &str| {
            let title = texts.text(&format!("machines.{key}"));
            let name = texts.format(&format!("machines.{key}_named"), &[("name", &shown)]);
            (title, name)
        };
        ui.horizontal_wrapped(|ui| {
            let (title, name) = named("check");
            let check = named_button(ui, &title, &name, free && self.checking.is_none());
            let is_next = match focus {
                Some(Focus::Check(name)) => *name == connection.name,
                Some(Focus::Checked(name)) => *name == connection.name && keyboard_is_free(ui),
                _ => false,
            };
            if is_next {
                check.request_focus();
            }
            if check.clicked() {
                acts.push(Act::Check(connection.name.clone()));
            }
            let (title, name) = named("change");
            if named_button(ui, &title, &name, free).clicked() {
                acts.push(Act::Change(connection.clone()));
            }
            let (title, name) = named("remove");
            if named_button(ui, &title, &name, free).clicked() {
                acts.push(Act::AskRemove(connection.name.clone()));
            }
        });
    }

    fn remove_question(
        &self,
        ui: &mut Ui,
        machine: &str,
        focus: Option<&Focus>,
        texts: &UiTexts,
        acts: &mut Vec<Act>,
    ) {
        let shown = visible_line(machine);
        let question = texts.format("machines.remove_ask", &[("name", &shown)]);
        status_line(ui, Sign::Attention, &question);
        hint(ui, &texts.text("machines.remove_note"));
        ui.horizontal_wrapped(|ui| {
            let keep = ui.button(texts.text("machines.keep"));
            if focus == Some(&Focus::Keep) {
                keep.request_focus();
            }
            if keep.clicked() {
                acts.push(Act::Keep(machine.to_owned()));
            }
            let title = texts.text("machines.remove");
            let name = texts.format("machines.remove_named", &[("name", &shown)]);
            if named_button(ui, &title, &name, self.saving.is_none()).clicked() {
                acts.push(Act::Remove(machine.to_owned()));
            }
        });
    }

    /// "Add a machine", or the fields of the machine that is entered or changed.
    fn form_part(
        &mut self,
        ui: &mut Ui,
        focus: Option<&Focus>,
        texts: &UiTexts,
        acts: &mut Vec<Act>,
    ) {
        ui.add_space(ui.spacing().item_spacing.y);
        let busy = self.saving.is_some();
        let choosing = self.choosing.is_some();
        let Some(form) = &mut self.form else {
            let add = ui.add_enabled(!busy, Button::new(texts.text("machines.add")));
            if focus == Some(&Focus::Add) {
                add.request_focus();
            }
            if add.clicked() {
                acts.push(Act::Add);
            }
            return;
        };
        let title = match &form.changes {
            Some(name) => texts.format("machines.form.change", &[("name", &visible_line(name))]),
            None => texts.text("machines.form.add"),
        };
        page::subheading(ui, &title);
        ui.add_enabled_ui(!busy, |ui| {
            fields(ui, form, focus, texts);
            if ui
                .add_enabled(!choosing, Button::new(texts.text("machines.form.choose")))
                .clicked()
            {
                acts.push(Act::ChooseKey);
            }
            folder_field(ui, form, focus, texts);
            ui.horizontal_wrapped(|ui| {
                let save = primary_button(ui, &texts.text("machines.form.save"));
                if focus == Some(&Focus::Save) && keyboard_is_free(ui) {
                    save.request_focus();
                }
                if save.clicked() {
                    acts.push(Act::Save);
                }
                if ui.button(texts.text("machines.form.cancel")).clicked() {
                    acts.push(Act::CloseForm);
                }
            });
            hint(ui, &texts.text("machines.form.save_note"));
        });
        let problem = self.problem.as_mut();
        problem_card(ui, problem.filter(|problem| problem.in_form), texts, acts);
    }

    fn read(&mut self, tasks: &TaskRunner, services: &Services) {
        let core = Arc::clone(&services.core);
        let label = Msg::new("machines.task.read");
        self.reading = Some(tasks.spawn(label, false, move |task| core.machines(task)));
    }

    /// Opens `form`, or closes the one that is open. What went wrong with that one goes with it.
    fn set_form(&mut self, form: Option<Form>) {
        self.form = form;
        self.problem.take_if(|problem| problem.in_form);
    }

    fn act(&mut self, act: Act, texts: &UiTexts, tasks: &TaskRunner, services: &Services) {
        match act {
            Act::ReadAgain => {
                self.problem = None;
                self.read(tasks, services);
            }
            Act::Add => {
                self.set_form(Some(Form::default()));
                self.focus = Some(Focus::Field("name"));
            }
            Act::Change(connection) => {
                self.set_form(Some(Form::of(&connection)));
                self.focus = Some(Focus::Field("host"));
            }
            Act::ChooseKey => {
                let files = Arc::clone(&services.files);
                let title = texts.text("machines.form.choose_title");
                let any = texts.text("machines.form.choose_any");
                let label = Msg::new("machines.task.choose");
                self.choosing = Some(tasks.spawn(label, true, move |_| {
                    // Without a filter the dialog offers "All Files", in English in every language.
                    let all = [(any.as_str(), &["*"][..])];
                    let chosen = match folder_of_keys(std::env::home_dir()) {
                        Some(folder) => files.pick_file_in(&title, &all, &folder),
                        None => files.pick_file(&title, &all),
                    };
                    chosen.ok_or_else(|| WbError::Cancelled.into())
                }));
            }
            Act::Save => self.save(tasks, services),
            Act::CloseForm => {
                self.form = None;
                self.problem = None;
                self.focus = Some(Focus::Add);
            }
            Act::Check(name) => {
                self.problem = None;
                let core = Arc::clone(&services.core);
                let label = Msg::new("machines.task.check");
                let wanted = name.clone();
                let task = tasks.spawn(label, true, move |task| core.check_machine(&wanted, task));
                self.checking = Some((task, name));
            }
            Act::StopCheck => {
                if let Some((task, _)) = &self.checking {
                    task.cancel();
                }
            }
            Act::AskRemove(name) => {
                self.removing = Some(name);
                self.focus = Some(Focus::Keep);
            }
            Act::Keep(name) => {
                self.removing = None;
                self.focus = Some(Focus::Check(name));
            }
            Act::Remove(name) => {
                self.removing = None;
                if self
                    .form
                    .as_ref()
                    .is_some_and(|form| form.changes.as_ref() == Some(&name))
                {
                    self.set_form(None);
                }
                let core = Arc::clone(&services.core);
                let label = Msg::new("machines.task.save");
                let wanted = name.clone();
                let task = tasks.spawn_save(label, move |_| core.remove_machine(&wanted));
                self.saving = Some((task, Change::Removed(name)));
            }
            Act::CloseProblem => self.problem = None,
        }
    }

    /// Enters or changes the machine of the form, if everything it needs is there; else the
    /// fields say what is missing.
    fn save(&mut self, tasks: &TaskRunner, services: &Services) {
        let Some(form) = &mut self.form else {
            return;
        };
        form.tried = true;
        let Some(connection) = form.connection() else {
            self.focus = form.refused().map(Focus::Field);
            return;
        };
        self.problem = None;
        let known = form.changes.is_some();
        let name = connection.name.clone();
        let core = Arc::clone(&services.core);
        let task = tasks.spawn_save(Msg::new("machines.task.save"), move |_| {
            if known {
                core.change_machine(&connection)
            } else {
                core.add_machine(&connection)
            }
        });
        self.saving = Some((task, Change::Entered(name)));
    }
}

/// The card for `problem`, if there is one. What was pressed may stand far from it, so it comes
/// into view when it is new.
fn problem_card(ui: &mut Ui, problem: Option<&mut Problem>, texts: &UiTexts, acts: &mut Vec<Act>) {
    let Some(problem) = problem else {
        return;
    };
    let card = failure_card(texts, problem);
    // In the form, "Save" is the main button.
    let main = !problem.in_form;
    let shown = ui.push_id("easylabs.machines.problem", |ui| {
        message_card_with(ui, &card, main)
    });
    if !std::mem::replace(&mut problem.is_seen, true) {
        shown.response.scroll_to_me(None);
    }
    if shown.inner == Some(0) {
        acts.push(Act::CloseProblem);
    }
}

/// Whether the person uses the keyboard and it is nowhere, because what it was at went away or was
/// off while something ran.
fn keyboard_is_free(ui: &Ui) -> bool {
    focus::by_keyboard(ui.ctx()) && ui.memory(|memory| memory.focused().is_none())
}

/// One field of the form; `key` names its texts. It takes the keyboard if `focus` says so.
fn field(
    ui: &mut Ui,
    texts: &UiTexts,
    key: &'static str,
    typed: &mut String,
    refused: Option<&str>,
    focus: Option<&Focus>,
) -> FieldResponse {
    let label = texts.text(&format!("machines.field.{key}"));
    let summary = texts.text(&format!("machines.field_help.{key}"));
    let refused = refused.map(|key| texts.text(key));
    let view = FieldView {
        label: &label,
        summary: &summary,
        hint: "",
        state: refused
            .as_deref()
            .map_or(FieldState::Set, FieldState::Invalid),
    };
    let shown = ui.push_id(key, |ui| param_field(ui, typed, &view)).inner;
    if focus == Some(&Focus::Field(key)) {
        shown.response.request_focus();
    }
    shown
}

/// The fields up to the one of the key.
fn fields(ui: &mut Ui, form: &mut Form, focus: Option<&Focus>, texts: &UiTexts) {
    let tried = form.tried;
    let missing =
        |text: &str| (tried && text.trim().is_empty()).then_some("machines.field_refused.missing");
    // The name of a machine stays: a run finds its machine again by it.
    if form.changes.is_none() {
        let refused = missing(&form.name);
        field(ui, texts, "name", &mut form.name, refused, focus);
    }
    let refused = missing(&form.host);
    field(ui, texts, "host", &mut form.host, refused, focus);
    let refused = missing(&form.user);
    field(ui, texts, "user", &mut form.user, refused, focus);
    let refused = form
        .port()
        .is_none()
        .then_some("machines.field_refused.port");
    field(ui, texts, "port", &mut form.port, refused, focus);
    field(ui, texts, "key_file", &mut form.key_file, None, focus);
}

/// The field of the folder: it shows the usual one of the account until another is typed.
fn folder_field(ui: &mut Ui, form: &mut Form, focus: Option<&Focus>, texts: &UiTexts) {
    let mut shown = form.folder();
    let missing = form.tried && shown.trim().is_empty();
    let refused = missing.then_some("machines.field_refused.missing");
    if field(ui, texts, "folder", &mut shown, refused, focus).changed {
        form.folder = (!shown.trim().is_empty()).then_some(shown);
    }
}

/// What the check of a machine found, on one line.
fn facts_line(facts: &MachineFacts, texts: &UiTexts) -> String {
    let cards: Vec<String> = facts
        .cards
        .iter()
        .map(|card| {
            texts.format(
                "machines.card",
                &[
                    ("name", &visible_line(&card.name)),
                    (
                        "memory",
                        &size_text(card.memory_mib.saturating_mul(MIB), texts),
                    ),
                ],
            )
        })
        .collect();
    let cards = if cards.is_empty() {
        texts.text("machines.no_card")
    } else {
        cards.join(", ")
    };
    texts.format(
        "machines.ready",
        &[
            ("system", &visible_line(&facts.system)),
            ("processor", &visible_line(&facts.architecture)),
            (
                "memory",
                &size_text(facts.memory_mib.saturating_mul(MIB), texts),
            ),
            ("cards", &cards),
        ],
    )
}

/// The card for `problem`, explained from its code where the texts know it.
fn failure_card(texts: &UiTexts, problem: &Problem) -> CardContent {
    let failure = &problem.failure;
    let explained = texts.general().explain(&failure.code, &[]);
    let code = visible_line(&failure.code);
    // A part that needs a value the failure carries only in its message is left out: the
    // technical details show the message.
    let part = |text: String| (explained.known && !text.contains("[missing")).then_some(text);
    let what = part(explained.what)
        .unwrap_or_else(|| texts.format("machines.problem.general", &[("code", &code)]));
    let why = part(explained.why).unwrap_or_default();
    let fix = part(explained.fix).unwrap_or_else(|| texts.text("machines.problem.general_fix"));
    CardContent {
        severity: Severity::Error,
        title: problem.title.clone(),
        what,
        why,
        fix,
        code,
        technical: visible_line(&failure.message),
        actions: vec![texts.text("machines.problem.close")],
    }
}

/// A button showing `text` whose name for assistive technology is the longer `name`.
fn named_button(ui: &mut Ui, text: &str, name: &str, enabled: bool) -> Response {
    let response = ui.add_enabled(enabled, Button::new(text));
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled() -> Form {
        Form {
            name: " Attic ".to_owned(),
            host: "lab.example".to_owned(),
            user: "anna".to_owned(),
            ..Form::default()
        }
    }

    #[test]
    fn what_is_left_empty_gets_the_usual_value() {
        let connection = filled().connection().unwrap();
        assert_eq!(filled().refused(), None);
        assert_eq!(connection.name, "Attic");
        assert_eq!(connection.port, 22);
        assert_eq!(connection.key_file, None);
        assert_eq!(connection.folder, MachineConnection::usual_folder("anna"));
    }

    #[test]
    fn a_machine_without_an_address_or_with_a_wrong_port_is_not_entered() {
        let mut form = filled();
        form.host = "  ".to_owned();
        assert_eq!(form.connection(), None);
        assert_eq!(form.refused(), Some("host"));
        for port in ["0", "70000", "ssh", "-1"] {
            let mut form = filled();
            form.port = port.to_owned();
            assert_eq!(form.connection(), None, "{port}");
            assert_eq!(form.refused(), Some("port"), "{port}");
        }
    }

    #[test]
    fn the_dialog_for_a_key_begins_where_ssh_keeps_keys() {
        let home = std::env::temp_dir().join(format!("easylabs-keys-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        assert_eq!(folder_of_keys(Some(home.clone())), None, "no folder yet");
        std::fs::create_dir(home.join(".ssh")).unwrap();
        assert_eq!(folder_of_keys(Some(home.clone())), Some(home.join(".ssh")));
        assert_eq!(folder_of_keys(None), None);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_key_file_copied_in_the_explorer_is_taken_without_its_quotation_marks() {
        let mut form = filled();
        form.key_file = r#""C:\My keys\attic""#.to_owned();
        let connection = form.connection().unwrap();
        assert_eq!(
            connection.key_file,
            Some(PathBuf::from(r"C:\My keys\attic"))
        );
    }

    #[test]
    fn a_machine_that_is_changed_comes_back_as_it_was() {
        let mut connection = filled().connection().unwrap();
        connection.port = 2222;
        connection.folder = "/srv/runs/easylabs".to_owned();
        connection.key_file = Some(PathBuf::from("key"));
        let form = Form::of(&connection);
        assert_eq!(form.connection(), Some(connection));
    }
}
