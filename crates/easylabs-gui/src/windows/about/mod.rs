//! The window "About EasyLabs": the name, the version and the licence of EasyLabs, and the
//! work of others that comes with it, with its licence texts.
//!
//! The licence texts stand in `THIRD-PARTY-LICENSES.txt` beside the program. The file is
//! read once, in the background, when the window is opened for the first time; it is read
//! again only when the person asks for that. Without the file (a build from source) the
//! window says so and shows the short list of `THIRD-PARTY-NOTICES.md`, which is built into
//! the program; a file that is damaged or not one of EasyLabs is refused as a whole.
//!
//! The list and a long licence text are drawn only where they are in view. Nothing in the
//! window opens an address; addresses can be copied.
//!
//! # Keys
//!
//! In the search field, Down goes to the first entry and Enter opens it. On an entry, Up,
//! Down, Page Up, Page Down, Home and End move the focus and Enter opens it. In an entry,
//! the arrow keys scroll its licence text while the text has the focus, and Page Up, Page
//! Down, Home and End scroll the window. Escape goes from an entry back to the list, empties
//! a search, and closes the window. A click beside the window closes it at once.

mod licences;
mod source;

pub use licences::{Component, Components, FILE_NAME, Kind, Origin, Reference, Rejected};
pub use licences::{parse as parse_licences, short_list};
pub use source::{LicenceError, LicenceFile, LicenceStore, MAX_LICENCE_FILE_BYTES, NoLicenceFile};

use crate::windows::{dim_behind, window_room};
use crate::{Services, UiTexts};
use easylabs_egui_kit::{
    CardContent, Severity, ViewState, a11y, focus::place_of, line_field, message_card, page,
    state_view, window_head,
};
use easylabs_workbench::{Msg, TaskHandle, TaskPoll, TaskRunner};
use egui::accesskit::Role;
use egui::{
    Align2, Context, FontId, Id, Key, Label, LayerId, Modifiers, Rect, Response, RichText,
    ScrollArea, Sense, TextStyle, TextWrapMode, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2,
};
use std::collections::BTreeSet;
use std::sync::Arc;

/// The licence of EasyLabs, built into the program.
const OWN_LICENCE: &str = include_str!("../../../../../LICENSE");

/// The notices of EasyLabs, built into the program for the short list.
const NOTICES: &str = include_str!("../../../../../THIRD-PARTY-NOTICES.md");

/// The command that writes the licence file, run in the top folder of the source. The programs of
/// each system hold other packages, and a shell of Linux or macOS reads `\` as something else.
pub const BUNDLE_COMMAND: &str = if cfg!(target_os = "linux") {
    "cargo run --locked --offline -p easylabs-publish-check -- bundle --for linux --out target/licence-bundle/THIRD-PARTY-LICENSES.txt"
} else if cfg!(target_os = "macos") {
    "cargo run --locked --offline -p easylabs-publish-check -- bundle --for macos --out target/licence-bundle/THIRD-PARTY-LICENSES.txt"
} else {
    "cargo run --locked --offline -p easylabs-publish-check -- bundle --out target\\licence-bundle\\THIRD-PARTY-LICENSES.txt"
};

/// The most width of the window's content.
const WIDTH: f32 = 640.0;

/// The most height of the window's content.
const HEIGHT: f32 = 560.0;

/// The height of the head and margins before the window was drawn once and measured.
const CHROME_GUESS: f32 = 60.0;

/// What the file and the short list gave.
#[derive(Debug)]
struct Loaded {
    components: Components,
    origin: Source,
    /// What the search looks at, one line per component, in small letters.
    search: Vec<String>,
}

/// Where the list comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Source {
    /// The licence file beside the program.
    File,
    /// The short list: there is no file.
    Missing,
    /// The short list: the file was refused.
    Refused(LicenceError),
}

/// Reads the licence file of `store`, or else the short list. Runs in the background.
fn load(store: &dyn LicenceStore) -> Loaded {
    let read = store.read().and_then(|bytes| {
        bytes
            .map(|bytes| {
                licences::parse(&bytes)
                    .map_err(|Rejected(part)| LicenceError::NotRecognised { part })
            })
            .transpose()
    });
    match read {
        Ok(Some(components)) => with_search(components, Source::File),
        Ok(None) => with_search(short_list(NOTICES), Source::Missing),
        Err(error) => with_search(short_list(NOTICES), Source::Refused(error)),
    }
}

fn with_search(components: Components, origin: Source) -> Loaded {
    let search = components
        .list
        .iter()
        .map(|one| format!("{} {} {}", one.name, one.version, one.licence).to_lowercase())
        .collect();
    Loaded {
        components,
        origin,
        search,
    }
}

/// How far the licence file is.
#[derive(Debug, Default)]
enum Load {
    /// Not asked for yet.
    #[default]
    NotAsked,
    /// Being read.
    Reading(TaskHandle<Arc<Loaded>>),
    /// Read, or found missing or unusable.
    Done(Arc<Loaded>),
}

/// The page shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Page {
    /// EasyLabs and its licence.
    #[default]
    Overview,
    /// The list of the work of others.
    List,
    /// One thing of the list, by its place in [`Components::list`].
    Detail(usize),
}

/// What takes the keyboard focus next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    /// The button of the page shown, or of the list.
    Tab,
    /// The search field.
    Search,
    /// The entry of this component in the list.
    Row(usize),
    /// The button that goes back to the list.
    Back,
}

/// What the focused widget was when the keys of this frame are looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focused {
    Search,
    /// An entry, by its component.
    Row(usize),
    /// A licence text.
    Text,
    Other,
}

/// How to scroll the page.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Scroll {
    By(f32),
    Top,
    Bottom,
}

/// The lines of the licence texts of one component, cut to the width of the window.
#[derive(Debug)]
struct Wrapped {
    component: usize,
    columns: usize,
    language: easylabs_i18n::Language,
    /// Each line, and whether it names where the text below comes from.
    lines: Vec<(bool, String)>,
}

/// The window "About EasyLabs", held by the window frame between frames.
#[derive(Debug, Default)]
pub struct AboutWindow {
    open: bool,
    /// Whether the person worked in this window last: it takes Escape, and the keys of the
    /// area behind it do nothing.
    front: bool,
    page: Page,
    /// The version of EasyLabs, from [`open`](Self::open) on.
    version: String,
    load: Load,
    query: String,
    /// The components the search finds, and the search they are for.
    found: Vec<usize>,
    found_for: Option<String>,
    focus: Option<Focus>,
    wrapped: Option<Wrapped>,
    /// The layer of the window, as last drawn.
    layer: Option<LayerId>,
    /// Whether the window moves in front of the others in the next frame.
    raise: bool,
    /// The widget that had the keyboard focus when it was last looked at.
    last_focus: Option<Id>,
    /// The height of the window besides its content, as last drawn.
    chrome: Option<f32>,
    /// The size the window was last told.
    told: Option<Vec2>,
    /// The height of the parts that stay above the scrolling part, as last drawn.
    header: f32,
    /// What the window still has to say to a screen reader.
    say: Option<String>,
}

/// The id of the window.
fn window_id() -> Id {
    Id::unique("easylabs.about")
}

fn search_id() -> Id {
    Id::unique("easylabs.about.search")
}

fn row_id(component: usize) -> Id {
    Id::unique(("easylabs.about.row", component))
}

fn text_id() -> Id {
    Id::unique("easylabs.about.text")
}

impl AboutWindow {
    /// Shows the window, and reads the licence file if it was not read yet.
    pub fn open(&mut self, tasks: &TaskRunner, services: &Services) {
        if !self.open {
            self.page = Page::Overview;
            self.query.clear();
        }
        self.open = true;
        self.front = true;
        self.raise = true;
        self.focus = Some(Focus::Tab);
        self.version = services.version.to_string();
        if matches!(self.load, Load::NotAsked) {
            self.read(tasks, services);
        }
    }

    fn read(&mut self, tasks: &TaskRunner, services: &Services) {
        let store = Arc::clone(&services.licences);
        self.found_for = None;
        self.wrapped = None;
        self.load = Load::Reading(
            tasks.spawn(Msg::new("task.read_licences"), false, move |_| {
                Ok(Arc::new(load(store.as_ref())))
            }),
        );
    }

    /// Whether the window is shown.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Whether the window is shown and the person worked in it last.
    pub fn is_front(&self) -> bool {
        self.open && self.front
    }

    /// Another window was opened over this one: this one no longer takes the keys.
    pub fn step_back(&mut self) {
        self.front = false;
    }

    /// The window over this one was closed with Escape: this one takes the keys again.
    pub fn come_forward(&mut self) {
        self.front = true;
    }

    /// The Escape key: from an entry back to the list, empties a search, else closes.
    pub fn escape(&mut self) {
        match self.page {
            Page::Detail(component) => {
                self.page = Page::List;
                self.focus = Some(Focus::Row(component));
            }
            Page::List if !self.query.is_empty() => {
                self.query.clear();
                self.focus = Some(Focus::Search);
            }
            Page::List | Page::Overview => self.open = false,
        }
    }

    /// Takes what the background task read.
    fn poll(&mut self, texts: &UiTexts) {
        let Load::Reading(task) = &self.load else {
            return;
        };
        let loaded = match task.poll() {
            TaskPoll::Running(_) => return,
            TaskPoll::Done(Ok(loaded)) => loaded,
            TaskPoll::Done(Err(failure)) => Arc::new(with_search(
                short_list(NOTICES),
                Source::Refused(LicenceError::Unreadable {
                    reason: failure.code,
                }),
            )),
            TaskPoll::Cancelled | TaskPoll::Collected => {
                self.load = Load::NotAsked;
                return;
            }
        };
        // The first page says nothing of the list: how many entries it has would be a riddle there.
        if self.open && !matches!(self.page, Page::Overview) {
            let count = loaded.components.list.len().to_string();
            let listed = texts.format("about.count_all", &[("count", count.as_str())]);
            self.say = Some(match &loaded.origin {
                Source::File => listed,
                Source::Missing => format!("{} {listed}", texts.text("about.missing_title")),
                Source::Refused(error) => {
                    let code = error.code();
                    let what = texts.general().explain(code, &[]).what;
                    format!("{what} {listed}")
                }
            });
        }
        self.load = Load::Done(loaded);
    }

    /// Draws the window, if it is open. Returns what to announce to a screen reader.
    pub fn ui(
        &mut self,
        ctx: &Context,
        texts: &UiTexts,
        tasks: &TaskRunner,
        services: &Services,
    ) -> Option<String> {
        self.poll(texts);
        if !self.open {
            return self.say.take();
        }
        let scroll = self.keys(ctx);
        let title = texts.text("about.title");
        let screen = ctx.content_rect().size();
        let size = self.size(ctx);
        let whole = self.whole(ctx, size);
        // Where the source and help are: the page of the project, above its list of releases.
        let project_page = services.updates.source.as_ref().ok().map(|source| {
            let releases = source.releases_page();
            releases
                .strip_suffix("/releases")
                .unwrap_or(&releases)
                .to_owned()
        });
        let close = texts.text("about.close");
        let mut closed = false;
        let mut reread = false;
        let mut content = 0.0;
        // A window stands in the middle by the size it had in the frame before: after its size
        // changed, one more frame puts it there.
        if self.told.replace(whole) != Some(whole) {
            ctx.request_repaint();
        }
        let beside = dim_behind(ctx, window_id());
        let shown = egui::Window::new(title.as_str())
            .id(window_id())
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .constrain_to(window_room(ctx))
            .fixed_size(whole)
            .show(ctx, |ui| {
                a11y::named_scope(ui, Role::Group, &title, None, |ui| {
                    ui.set_max_width(size.x);
                    closed = window_head(ui, &title, &close).clicked();
                    // What the head takes belongs to the window, not to what it holds.
                    let top = ui.cursor().top();
                    ui.set_min_size(size);
                    reread = self.content(ui, texts, size, scroll, project_page.as_deref());
                    content = ui.min_rect().bottom() - top;
                });
            });
        if closed || beside {
            self.open = false;
            ctx.request_repaint();
        }
        if let Some(window) = shown {
            let rect = window.response.rect;
            self.layer = Some(window.response.layer_id);
            let chrome = (rect.height() - content).max(0.0).min(screen.y / 2.0);
            if self.chrome.is_none_or(|known| (known - chrome).abs() > 0.5) {
                self.chrome = Some(chrome);
                ctx.request_repaint();
            }
            if std::mem::take(&mut self.raise) {
                ctx.move_to_top(window.response.layer_id);
                ctx.request_repaint();
            }
        }
        self.track_front(ctx);
        if reread {
            self.read(tasks, services);
        }
        self.say.take()
    }

    /// The size of the content of the window on this screen: inside the room every window
    /// over the areas stays in.
    fn size(&self, ctx: &Context) -> Vec2 {
        let room = window_room(ctx).size() - self.around(ctx);
        vec2(WIDTH, HEIGHT).min(room).max(vec2(1.0, 1.0))
    }

    /// The size of the whole window around a content of `size`, which the window is told.
    fn whole(&self, ctx: &Context, size: Vec2) -> Vec2 {
        size + self.around(ctx)
    }

    /// What the window takes besides its content: the margins and the outline at its sides, and
    /// with them the head in the height.
    fn around(&self, ctx: &Context) -> Vec2 {
        let style = ctx.global_style();
        let outline = 2.0 * style.visuals.window_stroke.width;
        vec2(
            style.spacing.window_margin.sum().x + outline,
            self.chrome.unwrap_or(CHROME_GUESS),
        )
    }

    /// Whether the person worked in this window last: where the last press was, or where
    /// the keyboard focus last moved to. A focus that stays where it is says nothing: a
    /// window opened over this one leaves it here.
    fn track_front(&mut self, ctx: &Context) {
        let Some(layer) = self.layer else {
            return;
        };
        let pressed = ctx.input(|input| {
            input
                .pointer
                .any_pressed()
                .then(|| input.pointer.interact_pos())
                .flatten()
        });
        let focus = ctx.memory(|memory| memory.focused());
        let moved = focus != self.last_focus;
        self.last_focus = focus;
        if let Some(at) = pressed {
            self.front = ctx.layer_id_at(at) == Some(layer);
        } else if moved && let Some((of_focus, _)) = focus.and_then(|id| place_of(ctx, id)) {
            self.front = of_focus == layer;
        }
    }

    /// The keys of the list and the texts, taken before the widgets see them. Returns how
    /// the page scrolls.
    fn keys(&mut self, ctx: &Context) -> Option<Scroll> {
        if !self.front {
            return None;
        }
        let focused = ctx.memory(|memory| memory.focused());
        let kind = match focused {
            Some(id) if id == search_id() => Focused::Search,
            Some(id) if id == text_id() => Focused::Text,
            Some(id) => self
                .found
                .iter()
                .find(|component| row_id(**component) == id)
                .map_or(Focused::Other, |component| Focused::Row(*component)),
            None => Focused::Other,
        };
        // A text field elsewhere keeps its keys.
        if kind == Focused::Other && ctx.text_edit_focused() {
            return None;
        }
        let screen = ctx.content_rect().height();
        let line = ctx.global_style().spacing.interact_size.y;
        let page = (screen.min(HEIGHT) / 2.0).max(line);
        let pressed = |key| ctx.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        match kind {
            Focused::Search => {
                if pressed(Key::ArrowDown)
                    && let Some(first) = self.found.first()
                {
                    self.focus = Some(Focus::Row(*first));
                }
                None
            }
            Focused::Row(component) => {
                let at = self.found.iter().position(|one| *one == component)?;
                let last = self.found.len() - 1;
                let step = 8;
                let to = if pressed(Key::ArrowUp) {
                    at.checked_sub(1)
                } else if pressed(Key::ArrowDown) {
                    Some((at + 1).min(last))
                } else if pressed(Key::PageUp) {
                    Some(at.saturating_sub(step))
                } else if pressed(Key::PageDown) {
                    Some((at + step).min(last))
                } else if pressed(Key::Home) {
                    Some(0)
                } else if pressed(Key::End) {
                    Some(last)
                } else {
                    return None;
                };
                // Up from the first entry goes back to the search field.
                self.focus = Some(to.map_or(Focus::Search, |to| Focus::Row(self.found[to])));
                None
            }
            Focused::Text | Focused::Other => {
                let lines = kind == Focused::Text;
                if lines && pressed(Key::ArrowUp) {
                    Some(Scroll::By(-line))
                } else if lines && pressed(Key::ArrowDown) {
                    Some(Scroll::By(line))
                } else if pressed(Key::PageUp) {
                    Some(Scroll::By(-page))
                } else if pressed(Key::PageDown) {
                    Some(Scroll::By(page))
                } else if pressed(Key::Home) {
                    Some(Scroll::Top)
                } else if pressed(Key::End) {
                    Some(Scroll::Bottom)
                } else {
                    None
                }
            }
        }
    }

    /// Everything inside the window. `true` if the file is to be read again.
    ///
    /// The buttons of the pages and the search field stay above the part that scrolls. On a
    /// screen too low for that everything scrolls.
    fn content(
        &mut self,
        ui: &mut Ui,
        texts: &UiTexts,
        size: Vec2,
        scroll: Option<Scroll>,
        project_page: Option<&str>,
    ) -> bool {
        let row = ui.spacing().interact_size.y;
        let cramped = self.header + 3.0 * row > size.y;
        if !cramped {
            self.header(ui, texts);
        }
        let page = match self.page {
            Page::Overview => Id::unique("easylabs.about.overview"),
            Page::List => Id::unique("easylabs.about.list"),
            Page::Detail(component) => Id::unique(("easylabs.about.detail", component)),
        };
        let height = ui.available_height();
        let mut reread = false;
        ScrollArea::vertical()
            .id_salt(page)
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if let Some(scroll) = scroll {
                    let distance = match scroll {
                        Scroll::By(distance) => distance,
                        Scroll::Top => -1.0e9,
                        Scroll::Bottom => 1.0e9,
                    };
                    ui.scroll_with_delta(vec2(0.0, -distance));
                }
                if cramped {
                    self.header(ui, texts);
                }
                match self.page {
                    Page::Overview => overview(ui, texts, &self.version, project_page),
                    Page::List => reread = self.list(ui, texts),
                    Page::Detail(component) => self.detail(ui, texts, component),
                }
            });
        reread
    }

    /// The buttons of the pages, and on the list the search field.
    fn header(&mut self, ui: &mut Ui, texts: &UiTexts) {
        let top = ui.cursor().top();
        let focus = self.focus == Some(Focus::Tab);
        ui.horizontal_wrapped(|ui| {
            ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
            let tabs = [
                (Page::Overview, "app.name", self.page == Page::Overview),
                (Page::List, "about.tab_others", self.page != Page::Overview),
            ];
            for (page, key, chosen) in tabs {
                let response = ui.add(egui::Button::selectable(chosen, texts.text(key)));
                if focus && chosen {
                    response.request_focus();
                    self.focus = None;
                }
                if response.clicked() && self.page != page {
                    self.page = page;
                    if page == Page::List {
                        self.focus = Some(Focus::Search);
                    }
                    ui.ctx().request_repaint();
                }
            }
        });
        if self.page == Page::List {
            let hint = texts.text("about.search");
            let response = ui.add(
                line_field(&mut self.query)
                    .id(search_id())
                    .hint_text(hint.clone())
                    .desired_width(f32::INFINITY),
            );
            a11y::name(ui.ctx(), response.id, &hint, None);
            if self.focus == Some(Focus::Search) {
                response.request_focus();
                self.focus = None;
            }
            self.search(texts, response.changed());
            // Enter in the field opens the first entry found.
            if response.lost_focus()
                && ui.input(|input| input.key_pressed(Key::Enter))
                && let Some(first) = self.found.first().copied()
            {
                self.show(first);
                ui.ctx().request_repaint();
            }
        }
        ui.separator();
        self.header = ui.cursor().top() - top;
    }

    /// Brings `found` in line with the search; says how many were found when the person
    /// changed it.
    fn search(&mut self, texts: &UiTexts, changed: bool) {
        let Load::Done(loaded) = &self.load else {
            self.found.clear();
            self.found_for = None;
            return;
        };
        if self.found_for.as_deref() == Some(self.query.as_str()) {
            return;
        }
        let query = self.query.to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        self.found = loaded
            .search
            .iter()
            .enumerate()
            .filter(|(_, line)| words.iter().all(|word| line.contains(word)))
            .map(|(index, _)| index)
            .collect();
        self.found_for = Some(self.query.clone());
        if changed {
            self.say = Some(count_line(texts, self.found.len(), loaded.search.len()));
        }
    }

    /// Shows the entry of `component`.
    fn show(&mut self, component: usize) {
        self.page = Page::Detail(component);
        self.focus = Some(Focus::Back);
    }

    /// The list; `true` if the file is to be read again.
    fn list(&mut self, ui: &mut Ui, texts: &UiTexts) -> bool {
        let loaded = match &self.load {
            Load::Done(loaded) => Arc::clone(loaded),
            Load::NotAsked | Load::Reading(_) => {
                let label = texts.text("about.reading");
                state_view(
                    ui,
                    ViewState::Loading {
                        label: &label,
                        progress: None,
                        cancel: false,
                    },
                );
                return false;
            }
        };
        self.search(texts, false);
        let reread = notice(ui, texts, &loaded.origin);
        let count = count_line(texts, self.found.len(), loaded.components.list.len());
        ui.add(Label::new(RichText::new(count).weak()).wrap());
        if self.found.is_empty() {
            let query = self.query.trim();
            let line = texts.format("about.nothing", &[("query", query)]);
            ui.add(Label::new(line).wrap());
            return reread;
        }
        self.rows(ui, texts, &loaded.components);
        reread
    }

    /// The entries found: each is two lines, name and version above the licence. Only those
    /// in view are drawn, and the one with the focus, each with its neighbours.
    fn rows(&mut self, ui: &mut Ui, texts: &UiTexts, components: &Components) {
        let body = ui.text_style_height(&TextStyle::Body);
        let gap = ui.spacing().item_spacing.y;
        let padding = ui.spacing().button_padding.y;
        let height = (2.0 * body + 2.0 * padding).max(ui.spacing().interact_size.y) + gap;
        let width = ui.available_width();
        let count = self.found.len();
        let (_, space) = ui.allocate_space(vec2(width, height * count as f32));
        let clip = ui.clip_rect();
        let row_at = |y: f32| ((y - space.top()) / height).floor().max(0.0) as usize;
        // Tab goes from one entry to the next only among those that are drawn. A list that
        // scrolled to an entry ends right below it, so the next one has to be there already.
        let first = row_at(clip.top()).saturating_sub(1);
        let last = (row_at(clip.bottom()) + 2).min(count);
        let wanted = match self.focus {
            Some(Focus::Row(component)) => self.found.iter().position(|one| *one == component),
            _ => None,
        };
        // The entry that is to take the focus, or has it, is drawn wherever it is: egui takes the
        // focus from what is missing in a frame, also while the list still scrolls towards it.
        let focused = ui.memory(|memory| memory.focused());
        let held = wanted.or_else(|| {
            let has_it = |one: &usize| Some(row_id(*one)) == focused;
            self.found.iter().position(has_it)
        });
        let around = held.map_or(0..0, |at| at.saturating_sub(1)..(at + 2).min(count));
        let rows: BTreeSet<usize> = (first..last).chain(around).collect();
        for at in rows {
            let component = self.found[at];
            let top = space.top() + height * at as f32;
            let rect = Rect::from_min_size(pos2(space.left(), top), vec2(width, height - gap));
            let Some(one) = components.list.get(component) else {
                continue;
            };
            let response = row(ui, texts, one, row_id(component), rect);
            if wanted == Some(at) {
                response.request_focus();
                ui.scroll_to_rect(rect, None);
                self.focus = None;
                ui.ctx().request_repaint();
            } else if response.gained_focus() {
                // Reached with Tab. One more frame, in which the arrows are kept for the list.
                ui.ctx().request_repaint();
            }
            if response.has_focus() {
                // The arrows move between the entries, not to other widgets.
                ui.memory_mut(|memory| {
                    memory.set_focus_lock_filter(response.id, arrows_stay());
                });
            }
            if response.clicked() {
                self.show(component);
                ui.ctx().request_repaint();
            }
        }
    }

    /// One thing of the list with its licence texts.
    fn detail(&mut self, ui: &mut Ui, texts: &UiTexts, component: usize) {
        let loaded = match &self.load {
            Load::Done(loaded) => Arc::clone(loaded),
            Load::NotAsked | Load::Reading(_) => return,
        };
        let Some(one) = loaded.components.list.get(component) else {
            self.page = Page::List;
            return;
        };
        // The button has an id of its own, whatever stands above it: Enter in the search field
        // turns to an entry in a frame that has drawn the field already. The button takes the
        // focus in that frame and keeps it only if it is the same one in the next, which has
        // no field.
        let own_id = UiBuilder::new().scope_id(Id::unique("easylabs.about.back"));
        let back = ui
            .scope_builder(own_id, |ui| ui.button(texts.text("about.back")))
            .inner;
        if self.focus == Some(Focus::Back) {
            back.request_focus();
            ui.scroll_to_rect(back.rect, None);
            self.focus = None;
            self.say = Some(spoken(texts, one));
        }
        if back.clicked() {
            self.page = Page::List;
            self.focus = Some(Focus::Row(component));
            ui.ctx().request_repaint();
        }
        page::heading(ui, &title(texts, one));
        let licence = licence_of(texts, one);
        let line = texts.format("about.licence", &[("licence", licence.as_str())]);
        ui.add(Label::new(RichText::new(line).strong()).wrap());
        address(
            ui,
            texts,
            "about.source",
            "about.copy_source",
            one.source.as_deref(),
        );
        address(
            ui,
            texts,
            "about.repository",
            "about.copy_repository",
            one.repository.as_deref(),
        );
        if let Some(authors) = &one.authors {
            let key = if one.kind == Kind::Font {
                "about.copyright"
            } else {
                "about.authors"
            };
            ui.add(Label::new(texts.format(key, &[("names", authors.as_str())])).wrap());
        }
        for note in &one.notes {
            ui.add(Label::new(note.as_str()).wrap());
        }
        if one.source.is_some() || one.repository.is_some() {
            ui.add(Label::new(RichText::new(texts.text("about.no_opening")).weak()).wrap());
        }
        ui.separator();
        if one.texts.is_empty() {
            ui.add(Label::new(texts.text("about.no_text")).wrap());
            return;
        }
        let copy = ui.button(texts.text("about.copy_licence"));
        if copy.clicked() {
            let mut all = String::new();
            for reference in &one.texts {
                all.push_str(&origin_line(texts, &reference.origin));
                all.push_str("\n\n");
                all.push_str(loaded.components.text(reference.text));
                all.push('\n');
            }
            self.copy(ui.ctx(), texts, all);
        }
        self.licence_text(ui, texts, component, &loaded.components);
    }

    /// The licence texts of `component`, in a fixed width font, cut to the width of the
    /// window; only the lines in view are drawn.
    fn licence_text(
        &mut self,
        ui: &mut Ui,
        texts: &UiTexts,
        component: usize,
        components: &Components,
    ) {
        let font = TextStyle::Monospace.resolve(ui.style());
        let width = ui.available_width();
        let columns = columns(ui.ctx(), &font, width);
        let language = texts.language();
        let current = self.wrapped.as_ref().is_some_and(|wrapped| {
            wrapped.component == component
                && wrapped.columns == columns
                && wrapped.language == language
        });
        if !current {
            let mut lines = Vec::new();
            for reference in components
                .list
                .get(component)
                .map(|one| one.texts.as_slice())
                .unwrap_or_default()
            {
                for line in wrap(&origin_line(texts, &reference.origin), columns) {
                    lines.push((true, line));
                }
                lines.push((false, String::new()));
                for line in components.text(reference.text).lines() {
                    lines.extend(wrap(line, columns).into_iter().map(|line| (false, line)));
                }
                lines.push((false, String::new()));
            }
            self.wrapped = Some(Wrapped {
                component,
                columns,
                language,
                lines,
            });
        }
        let Some(wrapped) = &self.wrapped else {
            return;
        };
        let name = components.list.get(component).map(|one| one.name.clone());
        let name = name.filter(|name| !name.is_empty());
        let name = name.unwrap_or_else(|| texts.text("about.taken_over"));
        let label = texts.format("about.text_label", &[("name", name.as_str())]);
        text_block(ui, &label, &font, &wrapped.lines);
    }

    fn copy(&mut self, ctx: &Context, texts: &UiTexts, text: String) {
        ctx.copy_text(text);
        self.say = Some(texts.text("shell.copied"));
    }
}

/// The focus filter of a widget that uses Up and Down itself.
fn arrows_stay() -> egui::EventFilter {
    egui::EventFilter {
        vertical_arrows: true,
        ..Default::default()
    }
}

fn count_line(texts: &UiTexts, shown: usize, all: usize) -> String {
    let count = all.to_string();
    if shown == all {
        texts.format("about.count_all", &[("count", count.as_str())])
    } else {
        let shown = shown.to_string();
        texts.format(
            "about.count_some",
            &[("shown", shown.as_str()), ("count", count.as_str())],
        )
    }
}

/// Name and version of a component.
fn title(texts: &UiTexts, one: &Component) -> String {
    match one.kind {
        Kind::TakenOver => texts.text("about.taken_over"),
        Kind::Package => format!("{} {}", one.name, one.version),
        Kind::Font => {
            let font = format!("{} {}", one.name, one.version);
            texts.format("about.font", &[("name", font.trim_end())])
        }
    }
}

fn licence_of(texts: &UiTexts, one: &Component) -> String {
    if one.licence.is_empty() {
        texts.text("about.see_text")
    } else {
        one.licence.clone()
    }
}

/// What a screen reader hears for a component.
fn spoken(texts: &UiTexts, one: &Component) -> String {
    let title = title(texts, one);
    let licence = licence_of(texts, one);
    let licence = texts.format("about.licence", &[("licence", licence.as_str())]);
    format!("{title}, {licence}")
}

/// Where a text comes from, as the line above it says.
fn origin_line(texts: &UiTexts, origin: &Origin) -> String {
    match origin {
        Origin::File(file) => texts.format("about.from_file", &[("file", file.as_str())]),
        Origin::Standard(licence) => {
            texts.format("about.standard", &[("licence", licence.as_str())])
        }
        Origin::Notices => texts.text("about.from_notices"),
    }
}

/// One entry of the list at `rect`: two lines, each cut where it is too long.
fn row(ui: &mut Ui, texts: &UiTexts, one: &Component, id: Id, rect: Rect) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    let label = spoken(texts, one);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label.as_str()));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let visuals = *ui.style().interact(&response);
    let padding = ui.spacing().button_padding;
    if response.hovered() || response.has_focus() || response.is_pointer_button_down_on() {
        ui.painter()
            .rect_filled(rect, visuals.corner_radius, visuals.weak_bg_fill);
    }
    ui.painter().hline(
        rect.x_range(),
        rect.bottom(),
        ui.visuals().widgets.noninteractive.bg_stroke,
    );
    let inner = rect.shrink2(padding);
    let body = ui.text_style_height(&TextStyle::Body);
    let lines = [
        (title(texts, one), ui.visuals().text_color()),
        (licence_of(texts, one), ui.visuals().weak_text_color()),
    ];
    let font = TextStyle::Body.resolve(ui.style());
    for (number, (text, color)) in lines.into_iter().enumerate() {
        let mut job = egui::text::LayoutJob::simple_singleline(text, font.clone(), color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(inner.width());
        let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
        let at = pos2(inner.left(), inner.top() + body * number as f32);
        ui.painter().galley(at, galley, color);
    }
    response
}

/// What the window says above the list when it shows the short list. `true` if the file is
/// to be read again.
fn notice(ui: &mut Ui, texts: &UiTexts, origin: &Source) -> bool {
    match origin {
        Source::File => return false,
        Source::Missing => {
            page::subheading(ui, &texts.text("about.missing_title"));
            ui.add(Label::new(texts.text("about.missing_text")).wrap());
            ui.add(Label::new(texts.text("about.missing_how")).wrap());
            ui.add(Label::new(RichText::new(BUNDLE_COMMAND).monospace()).wrap());
            let copy = ui.button(texts.text("about.copy_command"));
            if copy.clicked() {
                ui.ctx().copy_text(BUNDLE_COMMAND.to_owned());
                a11y::announce(ui.ctx(), texts.text("shell.copied"));
            }
        }
        Source::Refused(error) => {
            let code = error.code();
            let limit = match error {
                LicenceError::TooLarge { limit } => limit.to_string(),
                _ => String::new(),
            };
            let explanation = texts.general().explain(code, &[("limit", limit.as_str())]);
            message_card(
                ui,
                &CardContent {
                    severity: Severity::Warning,
                    title: texts.text("about.refused_title"),
                    what: explanation.what,
                    why: explanation.why,
                    fix: explanation.fix,
                    code: code.to_owned(),
                    technical: error.to_string(),
                    actions: Vec::new(),
                },
            );
            ui.add(Label::new(texts.text("about.refused_note")).wrap());
        }
    }
    let again = ui.button(texts.text("about.read_again"));
    ui.separator();
    again.clicked()
}

/// An address as plain text with a button that copies it.
fn address(ui: &mut Ui, texts: &UiTexts, key: &str, copy_key: &str, value: Option<&str>) {
    let Some(value) = value else {
        return;
    };
    page::subheading(ui, &texts.text(key));
    ui.add(Label::new(RichText::new(value).monospace()).wrap());
    let copy = ui.button(texts.text(copy_key));
    if copy.clicked() {
        ui.ctx().copy_text(value.to_owned());
        a11y::announce(ui.ctx(), texts.text("shell.copied"));
    }
}

/// The first page: EasyLabs and its version, what to send with a report of a fault, where the
/// source and help are, and the licence, folded away.
fn overview(ui: &mut Ui, texts: &UiTexts, version: &str, project_page: Option<&str>) {
    let name = texts.text("app.name");
    page::heading(ui, &name);
    let shown = texts.format("shell.version", &[("version", version)]);
    ui.add(Label::new(shown).wrap());
    ui.add(Label::new(texts.text("about.what")).wrap());
    if ui.button(texts.text("about.copy_report")).clicked() {
        // The program and the system in general words: no path and no name.
        let report = format!(
            "EasyLabs {version} · {} {}",
            std::env::consts::OS,
            std::env::consts::ARCH
        );
        ui.ctx().copy_text(report);
        a11y::announce(ui.ctx(), texts.text("shell.copied"));
    }
    address(
        ui,
        texts,
        "about.project_page",
        "about.copy_project_page",
        project_page,
    );
    ui.separator();
    let title = texts.text("about.own_licence");
    page::fold(ui, "easylabs.about.licence", &title, false, |ui| {
        let copy = ui.button(texts.text("about.copy_licence"));
        if copy.clicked() {
            ui.ctx().copy_text(OWN_LICENCE.to_owned());
            a11y::announce(ui.ctx(), texts.text("shell.copied"));
        }
        // The lines of the file are cut at 80 columns; here each paragraph wraps at the width of
        // the window.
        let label = texts.format("about.text_label", &[("name", &name)]);
        let response = ui
            .scope(|ui| {
                for paragraph in paragraphs(OWN_LICENCE) {
                    ui.add(Label::new(paragraph).wrap());
                }
            })
            .response;
        focusable_text(ui, response.rect, &label);
    });
}

/// Gives the text at `rect` the keyboard focus, so that the arrow keys scroll it; `label`
/// names it for a screen reader, which reads its lines from the labels inside.
fn focusable_text(ui: &mut Ui, rect: Rect, label: &str) {
    let response = ui.interact(rect, text_id(), Sense::focusable_noninteractive());
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(Role::Document);
        node.set_label(label);
    });
    if response.gained_focus() {
        // One more frame, in which the arrows are kept for scrolling.
        ui.ctx().request_repaint();
    }
    if response.has_focus() {
        ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, arrows_stay()));
    }
}

/// The paragraphs of a text whose lines are cut at a fixed width.
fn paragraphs(text: &str) -> Vec<String> {
    text.split("\n\n")
        .map(|paragraph| paragraph.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|paragraph| !paragraph.is_empty())
        .collect()
}

/// How many characters of the fixed width font fit into `width`.
fn columns(ctx: &Context, font: &FontId, width: f32) -> usize {
    let glyph = ctx.fonts_mut(|fonts| fonts.glyph_width(font, 'm')).max(1.0);
    ((width / glyph).floor() as usize).max(8)
}

/// `line` cut into pieces of at most `columns` characters, after a space where there is one.
fn wrap(line: &str, columns: usize) -> Vec<String> {
    let columns = columns.max(1);
    let line = line.replace('\t', "    ");
    let mut rest = line.trim_end();
    let mut pieces = Vec::new();
    loop {
        // Where the first character that no longer fits starts.
        let Some((end, next)) = rest.char_indices().nth(columns) else {
            pieces.push(rest.to_owned());
            return pieces;
        };
        let cut = if next == ' ' {
            end
        } else {
            match rest[..end].rfind(' ') {
                // Not at a space of the indentation: that would leave an empty line.
                Some(space) if !rest[..space].trim().is_empty() => space,
                _ => end,
            }
        };
        pieces.push(rest[..cut].trim_end().to_owned());
        rest = rest[cut..].trim_start();
    }
}

/// The lines of the licence texts, one row each; only those in view are drawn. The whole
/// takes the keyboard focus, so that the arrow keys scroll it.
fn text_block(ui: &mut Ui, label: &str, font: &FontId, lines: &[(bool, String)]) {
    let height = ui.fonts_mut(|fonts| fonts.row_height(font));
    let width = ui.available_width();
    let (_, space) = ui.allocate_space(vec2(width, height * lines.len() as f32));
    let clip = ui.clip_rect();
    let row_at = |y: f32| ((y - space.top()) / height).floor().max(0.0) as usize;
    let first = row_at(clip.top()).min(lines.len());
    let last = (row_at(clip.bottom()) + 1).min(lines.len());
    focusable_text(ui, space, label);
    for (at, (names, line)) in lines.iter().enumerate().take(last).skip(first) {
        let top = space.top() + height * at as f32;
        let rect = Rect::from_min_size(pos2(space.left(), top), vec2(width, height));
        let mut row = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(("line", at)));
        let mut text = RichText::new(line.as_str()).font(font.clone());
        if *names {
            text = text.strong();
        }
        row.add(Label::new(text).extend());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_cut_at_spaces_and_lose_no_word() {
        assert_eq!(wrap("short", 10), vec!["short"]);
        assert_eq!(wrap("", 10), vec![""]);
        assert_eq!(
            wrap("one two three four", 9),
            vec!["one two", "three", "four"]
        );
        assert_eq!(wrap("exactly ten", 7), vec!["exactly", "ten"]);
        // No space to cut at: cut inside the word, at a character, never inside one.
        assert_eq!(wrap("äöüäöü", 4), vec!["äöüä", "öü"]);
        assert_eq!(
            wrap("    indented words", 10),
            vec!["    indent", "ed words"]
        );
    }

    #[test]
    fn a_very_narrow_width_still_ends() {
        let pieces = wrap("a b c d", 1);
        assert_eq!(pieces, vec!["a", "b", "c", "d"]);
    }

    #[test]
    fn the_own_licence_is_whole_in_its_paragraphs() {
        let joined = paragraphs(OWN_LICENCE).join(" ");
        assert!(joined.starts_with("MIT License"));
        assert!(joined.ends_with("DEALINGS IN THE SOFTWARE."));
        let words: Vec<&str> = OWN_LICENCE.split_whitespace().collect();
        assert_eq!(joined.split_whitespace().collect::<Vec<_>>(), words);
    }
}
