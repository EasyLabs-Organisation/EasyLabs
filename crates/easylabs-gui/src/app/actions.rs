//! Running an action: whether it can run now, where "Undo" goes, what the window does
//! itself and what it hands to an area, and the command line of the last action.

use super::App;
use crate::UndoTarget;
use crate::saving::{Event, Pending};
use crate::shell::palette::PaletteState;
use crate::shell::status_bar::CommandShown;
use crate::shell::undo_router::{FrontWindow, UndoFacts, UndoRoute, route};
use easylabs_workbench::{
    ActionFacts, ActionId, Area, Arrangement, Availability, CommandHint, Dialog, PaletteTarget,
    SettingsSection, Shell, ShortcutScope, WbError,
};

impl App {
    /// What decides whether actions can run now.
    pub(super) fn facts(&mut self) -> ActionFacts {
        let mut facts = ActionFacts::default();
        if let Some(view) = self.areas.get(self.state.area) {
            view.facts(&mut facts);
        }
        self.graph_facts(&mut facts);
        facts.running_tasks = self
            .tasks
            .active()
            .iter()
            .filter(|task| task.cancellable && !task.cancelling)
            .count();
        facts.last_command = self.command_line().is_some();
        facts.recipe_to_save = self
            .areas
            .get(Area::Train)
            .is_some_and(|view| view.recipe_to_save());
        self.run_facts(&mut facts);
        facts.limits_held = self.run_goes_on();
        let (can_undo, can_redo) = self
            .undo_target(|target| (target.can_undo(), target.can_redo()))
            .unwrap_or((false, false));
        facts.can_undo = can_undo;
        facts.can_redo = can_redo;
        facts
    }

    /// What the graph is like, whichever area is in front: an action for it, run from the
    /// search, shows the area Design first. What is selected there counts only while it is seen.
    fn graph_facts(&self, facts: &mut ActionFacts) {
        let Some(design) = self.areas.get(Area::Design) else {
            return;
        };
        let mut known = ActionFacts::default();
        design.facts(&mut known);
        facts.nodes = known.nodes;
        facts.flows_across = known.flows_across;
        facts.flows_down = known.flows_down;
        facts.in_space = known.in_space;
        facts.arranging = known.arranging;
    }

    fn undo_route(&self) -> UndoRoute {
        route(UndoFacts {
            text_field_focused: self.ctx.text_edit_focused(),
            front: self.ui.front,
            area: self.state.area,
        })
    }

    /// Lets `f` work with the document "Undo" goes to now.
    fn undo_target<R>(&mut self, f: impl FnOnce(&mut dyn UndoTarget) -> R) -> Option<R> {
        match self.undo_route() {
            UndoRoute::TextField => None,
            UndoRoute::Settings => {
                let history = self.ui.history.as_mut()?;
                let mut target = SettingsUndo {
                    history,
                    settings: &mut self.settings,
                    restored: &mut self.ui.restored,
                };
                Some(f(&mut target))
            }
            UndoRoute::TryOut => self.try_out.history().map(f),
            UndoRoute::Area(area) => self.areas.get_mut(area)?.history().map(f),
        }
    }

    /// Runs `action` if it can run now; otherwise says why not.
    pub(super) fn run_action(&mut self, action: ActionId) {
        self.ui.last_word.next_action(action);
        let facts = self.facts();
        if let Availability::Disabled(reason) =
            self.registry.availability(action, &self.state, &facts)
        {
            let title = action.title().render(self.texts.actions());
            let why = self.texts.msg(&reason);
            self.announce(format!("{title}: {why}"));
            return;
        }
        if let Some(recent) = &mut self.ui.recent {
            recent.record(PaletteTarget::Action(action));
        }
        if self
            .registry
            .get(action)
            .and_then(|spec| spec.cli)
            .is_some()
        {
            self.ui.last_command = Some((action, self.command_args()));
        }
        match action {
            ActionId::Undo => {
                self.undo_target(|target| target.undo());
            }
            ActionId::Redo => {
                self.undo_target(|target| target.redo());
            }
            ActionId::OpenPalette => {
                self.ui.palette = PaletteState::opened();
                self.state.open_dialog(Dialog::Palette);
            }
            ActionId::OpenProject => self.leave_step(Event::Wish(Pending::OpenProject)),
            ActionId::CloseProject => self.leave_step(Event::Wish(Pending::CloseProject)),
            ActionId::ChangeLimits => self.ask_to_approve(),
            ActionId::GoTo(area) => self.state.go_to(area),
            ActionId::ToggleArrangement => {
                let arrangement = &mut self.settings.workspace.arrangement;
                *arrangement = match arrangement {
                    Arrangement::Simple => Arrangement::Expert,
                    Arrangement::Expert => Arrangement::Simple,
                };
            }
            ActionId::OpenTryOut => {
                if self.state.open_try_out() {
                    self.ui.about.step_back();
                    self.ui.agents.step_back();
                    self.ui.front = Some(FrontWindow::TryOut);
                }
            }
            ActionId::OpenAbout => {
                self.ui.agents.step_back();
                self.ui.about.open(&self.tasks, &self.services);
                // Chosen in the palette, which is drawn after the windows.
                self.ctx.request_repaint();
            }
            ActionId::OpenSettings => {
                self.ui.about.step_back();
                self.ui.agents.step_back();
                self.state
                    .open_dialog(Dialog::Settings(SettingsSection::Appearance));
                self.ui.front = Some(FrontWindow::Settings);
            }
            ActionId::OpenComponents => {
                self.ui.about.step_back();
                self.ui.agents.step_back();
                // The components are a section of the library.
                self.state.go_to(Area::Library);
                self.with_area(Area::Library, |view, ctx| view.run_action(action, ctx));
            }
            ActionId::CancelJob => {
                let newest = self
                    .tasks
                    .active()
                    .into_iter()
                    .rev()
                    .find(|task| task.cancellable && !task.cancelling);
                if let Some(task) = newest {
                    self.cancel_task(task.id);
                }
            }
            ActionId::CopyCommandLine => self.copy_command(),
            other => self.run_in_area(other),
        }
    }

    /// An action an area does: its area is shown first.
    fn run_in_area(&mut self, action: ActionId) {
        let area = match self.registry.get(action).map(|spec| spec.scope) {
            Some(ShortcutScope::Area(area)) => area,
            Some(ShortcutScope::Canvas) => Area::Design,
            _ => match action {
                ActionId::NewProject | ActionId::TakeOverProject => Area::Start,
                _ => self.state.area,
            },
        };
        self.state.go_to(area);
        let done = self
            .with_area(area, |view, ctx| view.run_action(action, ctx))
            .unwrap_or(false);
        if !done {
            self.not_built(action);
        }
    }

    /// The values the window fills into a command line: the open project.
    fn command_args(&self) -> Vec<(String, String)> {
        self.state
            .project
            .as_ref()
            .map(|project| {
                vec![(
                    "project".to_owned(),
                    project.info.folder.display().to_string(),
                )]
            })
            .unwrap_or_default()
    }

    /// Whether the command shown starts a run of files that lack changes on screen: it reads
    /// the graph and the recipe from their files.
    pub(super) fn command_lacks_changes(&self) -> bool {
        let starts = matches!(self.ui.last_command, Some((ActionId::StartRun, _)));
        let recipe = || {
            let view = self.areas.get(Area::Train);
            view.is_some_and(|view| view.recipe_to_save())
        };
        starts && self.command_line().is_some() && (self.unsaved_graph().is_some() || recipe())
    }

    /// The command line of the last action, or why there is none. Nothing at all while the
    /// command needs something nobody chose yet, such as the folder of a new project: that is
    /// no fault, and the area that knows it later shows the line then.
    pub(super) fn command_shown(&self) -> Option<CommandShown> {
        let (action, args) = self.ui.last_command.as_ref()?;
        let commands = self.work.commands();
        let wanted = self
            .registry
            .get(*action)
            .and_then(|spec| spec.cli)
            .and_then(|cli| commands.iter().find(|spec| spec.id == cli.command));
        let args: Vec<(String, String)> = args
            .iter()
            .filter(|(name, _)| {
                wanted.is_some_and(|spec| spec.arguments.iter().any(|known| known.name == *name))
            })
            .cloned()
            .collect();
        Some(
            match self
                .registry
                .command_hint(*action, commands, &args, Shell::native())
            {
                Ok(CommandHint::Line { text, .. }) => CommandShown::Line(text),
                Ok(hint) => CommandShown::Note(
                    hint.note()
                        .map(|note| self.texts.msg(&note))
                        .unwrap_or_default(),
                ),
                Err(WbError::CliMissingArgument { .. }) => return None,
                Err(error) => CommandShown::Note(format!("{}: {error}", error.code())),
            },
        )
    }
}

/// The settings as a document for "Undo".
struct SettingsUndo<'a> {
    history: &'a mut crate::windows::SettingsHistory,
    settings: &'a mut easylabs_workbench::AppSettings,
    restored: &'a mut bool,
}

impl UndoTarget for SettingsUndo<'_> {
    fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    fn undo(&mut self) -> bool {
        match self.history.undo() {
            Some(values) => {
                values.restore(self.settings);
                *self.restored = true;
                true
            }
            None => false,
        }
    }

    fn redo(&mut self) -> bool {
        match self.history.redo() {
            Some(values) => {
                values.restore(self.settings);
                *self.restored = true;
                true
            }
            None => false,
        }
    }
}
