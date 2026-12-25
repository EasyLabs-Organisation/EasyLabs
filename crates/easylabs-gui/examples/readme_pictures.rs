//! Takes the pictures of the window for the README and the pages in `docs/`.
//!
//! Every picture shows the real window on the real core with the real worker: the projects are
//! made from the templates EasyLabs brings, their models are trained here, and nothing is
//! changed afterwards but for the thin edge a light window gets ([`with_edge`]). The window is
//! drawn as the picture tests of this crate draw it, by the software renderer and with the fonts
//! of the program, but with two pixels per point, so that the pictures stay sharp.
//!
//! A picture shows nothing of the computer it was taken on. [`Stage`] stands between the
//! window and the core and gives every project another folder; and no picture is written while
//! a text of the window holds the name of the user, their folder or the name of the computer.
//! Nor does it show when it was taken: the window calls a run by its day and time, and in the
//! pictures the first run of a project was always made at the same moment ([`picture_time`]).
//!
//! What is written here is English only. The words of a German picture come from where the
//! window has its own: its texts, the templates and the lessons.
//!
//! What a picture is taken for stands in it as a whole, and no line of text in it is cut at the
//! edge of a pane: every picture looks for the height of the window at which that is so
//! ([`cut_no_line`]), and says so if there is none.
//!
//! ```text
//! cargo build --locked -p easylabs-worker
//! cargo run --locked -p easylabs-gui --example readme_pictures
//! ```
//!
//! Names at the end take only these pictures, for example `-- train compare`. The projects and
//! their trained models stay in `readme-pictures` in the target folder, which makes the next
//! call quick; without that folder everything is made anew. The pictures go to `docs/images`.
//!
//! `-- tour` takes one picture of every other place of the window ([`TOUR`]), for whoever looks at
//! the whole of it before a release. They belong to no page: they go to `readme-pictures/tour` in
//! the target folder, in the size a window opens with.

use easylabs_api::{CommandSpec, DeviceInfo};
use easylabs_core::{CoreConfig, WorkerProgram};
use easylabs_egui_kit::testing::{region_rect, renderer, software_renderer_exists};
use easylabs_egui_kit::theme_of;
use easylabs_graph_model::GraphLayout;
use easylabs_graph_view::CanvasTexts;
use easylabs_gui::{
    App, AppOptions, Areas, BundledFonts, CompareArea, CoreDatasets, CoreGraphStore, CoreRunGraphs,
    CoreTemplates, DataArea, DesignArea, FileDialogs, Preset, Services, StartArea, UiTexts,
};
use easylabs_i18n::{Language, Texts};
use easylabs_ir::{BlockId, DeviceChoice, Event, Graph, Hardware, Recipe, SafetyProfile};
use easylabs_learn::{Catalog, StepKind};
use easylabs_live::{LiveCore, TIMES};
use easylabs_theme::Role as ThemeRole;
use easylabs_workbench::{
    ActiveJob, AgentsInfo, AppSettings, BlockInfo, BlockMade, Core, CoreFailure, DatasetAdded,
    DatasetInfo, DatasetPreview, EasyLabsHome, EvaluationChoice, EvaluationInfo, GraphBase,
    GraphCheck, GraphFile, GraphSaved, HoldOut, JobId, JobTicket, LeftBehind, MachineInfo,
    MediaDatasets, NewBlock, NewProject, PreferenceInfo, ProjectInfo, RecipeCheck, RunDetail,
    RunId, RunLog, RunState, RunSummary, SeedGroupId, SeedGroupInfo, StartChoice, TaskContext,
    TemplateInfo, ThemeChoice, TryOutModel, TryOutRequest, UnusableDatasets, VariantDifference,
    VariantInfo, with_learning_rate,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Pos2, Rect, Shape, Vec2, pos2, vec2};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use egui_kittest::{Harness, Node};
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::imageops::replace;
use image::{DynamicImage, Rgba, RgbaImage};
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// The folder every project seems to lie in, whatever computer takes the pictures.
const SHOWN_FOLDER: &str = r"C:\Projects";
/// When the first run of a project seems to be made, in seconds after 1970-01-01 00:00:00 UTC:
/// the last afternoon of a January at 15:45. The guide names a run of this moment, too.
const FIRST_RUN: i64 = 1_769_874_300;
/// How long after it, and after one another, the other runs seem to be made, in seconds.
const BETWEEN_RUNS: i64 = 5 * 60;
/// The graph and the recipe of a project made from a template.
const GRAPH: &str = "graphs/main.json";
const RECIPE: &str = "recipes/default.json";
/// How long one training may take; a debug build computes slowly.
const TRAINING: Duration = Duration::from_secs(60 * 60);
/// How long the window may take for anything else.
const PATIENCE: Duration = Duration::from_secs(5 * 60);
/// How wide the edge around a light window is, in pixels: one point.
const EDGE: u32 = 2;
/// How many heights of the window [`cut_no_line`] tries, two points apart: together they are
/// higher than any line of text with the gap below it.
const HEIGHTS: u8 = 40;
/// How wide the window is that shows an answer: beside the recipe "Try it" has the width it
/// opens with.
const ANSWER_WIDTH: f32 = 1200.0;
/// The size a window opens with.
const FIRST_SIZE: Vec2 = vec2(1280.0, 800.0);

/// The window, drawn without a screen.
type Window = Harness<'static, App>;

/// The language and the colours of a window.
#[derive(Clone, Copy)]
struct Look {
    language: Language,
    theme: ThemeChoice,
}

impl Look {
    const fn new(language: Language, theme: ThemeChoice) -> Self {
        Self { language, theme }
    }

    /// The texts of the window in its language.
    fn texts(self) -> UiTexts {
        UiTexts::new(self.language).expect("the texts of the window")
    }

    /// What the name of a picture in this look ends in.
    fn ending(self) -> String {
        let theme = match self.theme {
            ThemeChoice::Dark => "dark",
            _ => "light",
        };
        match self.language {
            Language::En => format!("-{theme}.png"),
            Language::De => format!("-{theme}.de.png"),
        }
    }
}

const LIGHT: Look = Look::new(Language::En, ThemeChoice::Light);
const DARK: Look = Look::new(Language::En, ThemeChoice::Dark);
const LIGHT_GERMAN: Look = Look::new(Language::De, ThemeChoice::Light);
const DARK_GERMAN: Look = Look::new(Language::De, ThemeChoice::Dark);
/// For the README, whose page is light or dark, in English and in German.
const EVERY_LOOK: &[Look] = &[LIGHT, DARK, LIGHT_GERMAN, DARK_GERMAN];

/// One picture: the name of its files, the looks it is taken in, and what leads to it.
struct Picture {
    name: &'static str,
    looks: &'static [Look],
    window: fn(&Studio, Look) -> Window,
}

const PICTURES: [Picture; 7] = [
    Picture {
        name: "window",
        looks: EVERY_LOOK,
        window: whole_window,
    },
    Picture {
        name: "block",
        looks: EVERY_LOOK,
        window: own_block,
    },
    Picture {
        name: "train",
        looks: EVERY_LOOK,
        window: training,
    },
    Picture {
        name: "compare",
        looks: EVERY_LOOK,
        window: comparison,
    },
    Picture {
        name: "try",
        looks: EVERY_LOOK,
        window: answer,
    },
    Picture {
        name: "learn",
        looks: EVERY_LOOK,
        window: lesson,
    },
    Picture {
        name: "first-steps-start",
        looks: &[LIGHT, LIGHT_GERMAN],
        window: first_start,
    },
];

/// What takes the pictures of [`TOUR`] when it stands alone at the end of the command line.
const TOUR_NAME: &str = "tour";
/// One look in each language, so that both and a dark and a light window are seen.
const TOUR_LOOKS: &[Look] = &[DARK_GERMAN, LIGHT];

/// The places of the window that no page shows, in the order in which a person meets them.
const TOUR: [Picture; 20] = [
    on_the_tour("01-first-question", first_question),
    on_the_tour("02-start", |studio, look| {
        let _ = fs::remove_dir_all(studio.home.join("learning"));
        studio.window(look, FIRST_SIZE, None)
    }),
    on_the_tour("03-new-project", new_project),
    on_the_tour("04-start-again", |studio, look| {
        in_area(studio, look, Key::Num1)
    }),
    on_the_tour("05-design", design),
    on_the_tour("06-design-problem", design_with_a_problem),
    on_the_tour("07-data", |studio, look| in_area(studio, look, Key::Num3)),
    on_the_tour("08-train-ready", ready_to_train),
    on_the_tour("09-train-settings", |studio, look| {
        recipe_settings(studio, look, &["train.recipe.more"])
    }),
    on_the_tour("10-train-every-setting", |studio, look| {
        recipe_settings(
            studio,
            look,
            &["train.recipe.more", "train.recipe.advanced"],
        )
    }),
    on_the_tour("11-training", training_goes_on),
    on_the_tour("12-library", |studio, look| in_library(studio, look, None)),
    on_the_tour("13-library-blocks", |studio, look| {
        in_library(studio, look, Some("section.blocks"))
    }),
    on_the_tour("14-library-computer", |studio, look| {
        in_library(studio, look, Some("section.computer"))
    }),
    on_the_tour("15-view", |studio, look| {
        let mut window = in_area(studio, look, Key::Num1);
        press_text(&mut window, "shell.view");
        window
    }),
    on_the_tour("16-search", |studio, look| {
        let mut window = in_area(studio, look, Key::Num1);
        go_to(&mut window, Key::K);
        window
    }),
    on_the_tour("17-settings", |studio, look| {
        let mut window = in_area(studio, look, Key::Num1);
        go_to(&mut window, Key::Comma);
        window
    }),
    on_the_tour("18-every-setting", every_setting),
    on_the_tour("19-agents", |studio, look| {
        let mut window = every_setting(studio, look);
        press_text(&mut window, "agents.open_window");
        window
    }),
    on_the_tour("20-glossary", |studio, look| {
        let mut window = studio.window(look, FIRST_SIZE, None);
        press_text(&mut window, "lessons.glossary");
        window
    }),
];

const fn on_the_tour(name: &'static str, window: fn(&Studio, Look) -> Window) -> Picture {
    Picture {
        name,
        looks: TOUR_LOOKS,
        window,
    }
}

fn main() -> ExitCode {
    // A debug build draws with deep calls: a thread of its own has room for them everywhere.
    let pictures = std::thread::Builder::new()
        .stack_size(32 << 20)
        .spawn(take_pictures);
    match pictures.map(std::thread::JoinHandle::join) {
        Ok(Ok(code)) => code,
        _ => ExitCode::FAILURE,
    }
}

/// Takes the pictures named on the command line, or all, and says which ones failed.
fn take_pictures() -> ExitCode {
    let mut wanted: Vec<String> = std::env::args().skip(1).collect();
    let is_tour = wanted == [TOUR_NAME];
    let pictures: &[Picture] = if is_tour { &TOUR } else { &PICTURES };
    if is_tour {
        wanted.clear();
    }
    let names: Vec<&str> = pictures.iter().map(|picture| picture.name).collect();
    if let Some(unknown) = wanted.iter().find(|name| !names.contains(&name.as_str())) {
        eprintln!("there is no picture “{unknown}”; there are: {names:?}, or “{TOUR_NAME}” alone");
        return ExitCode::FAILURE;
    }
    if !software_renderer_exists() {
        eprintln!("this computer has no software renderer to draw the pictures with");
        return ExitCode::FAILURE;
    }
    let studio = Studio::open();
    let mut failed = Vec::new();
    let folder = if is_tour {
        &studio.tour
    } else {
        &studio.images
    };
    for picture in pictures {
        if !wanted.is_empty() && !wanted.iter().any(|name| name == picture.name) {
            continue;
        }
        for look in picture.looks {
            let file = format!("{}{}", picture.name, look.ending());
            println!("{file}");
            // What went wrong is on the screen already; the other pictures are taken all the same.
            let taken = catch_unwind(AssertUnwindSafe(|| {
                let mut window = (picture.window)(&studio, *look);
                // The tour shows a window as it opens, whatever its lowest line looks like.
                if !is_tour {
                    cut_no_line(&mut window);
                }
                save(&mut window, *look, &folder.join(&file));
            }));
            if taken.is_err() {
                failed.push(file);
            }
            // A picture of a training that goes on leaves it behind.
            studio.stage.wait_for_jobs(TRAINING);
        }
    }
    if failed.is_empty() {
        return ExitCode::SUCCESS;
    }
    eprintln!("not taken: {failed:?}");
    ExitCode::FAILURE
}

/// Writes what `window` shows in `look` to `file`, unless a text of it is missing or private.
fn save(window: &mut Window, look: Look, file: &Path) {
    window.remove_cursor();
    rest(window);
    let private = private_words();
    for text in texts_of(window) {
        assert!(!text.contains("[missing"), "a text is missing: {text}");
        for word in &private {
            assert!(!holds_word(&text, word), "“{word}” is private: {text}");
        }
    }
    let mut picture = window.render().expect("the window is drawn");
    if look.theme == ThemeChoice::Light {
        let edge = theme_of(&window.ctx).color(ThemeRole::BorderStrong);
        picture = with_edge(&picture, Rgba(edge.to_array()));
    }
    // Everybody who opens the page loads these files, so they are packed as small as they get:
    // without transparency, which the window has none of, and without a filter, which would only
    // break up its many even areas.
    let mut packed = Vec::new();
    let encoder =
        PngEncoder::new_with_quality(&mut packed, CompressionType::Best, FilterType::NoFilter);
    DynamicImage::ImageRgba8(picture)
        .to_rgb8()
        .write_with_encoder(encoder)
        .expect("the picture is packed");
    fs::write(file, packed).expect("the picture is written");
}

/// `picture` with a thin edge of `color` around it. A page is white in its light look, as the
/// window is: without an edge nobody sees where the window ends.
fn with_edge(picture: &RgbaImage, color: Rgba<u8>) -> RgbaImage {
    let (width, height) = picture.dimensions();
    let mut framed = RgbaImage::from_pixel(width + 2 * EDGE, height + 2 * EDGE, color);
    replace(&mut framed, picture, i64::from(EDGE), i64::from(EDGE));
    framed
}

/// What no picture may show: the name of the user, their folder and the name of the computer.
fn private_words() -> Vec<String> {
    let variables: &[&str] = if cfg!(windows) {
        &["USERPROFILE", "USERNAME", "COMPUTERNAME"]
    } else {
        &["HOME", "USER", "LOGNAME", "HOSTNAME"]
    };
    // Linux seldom tells a program the name of the computer; it keeps it in this file.
    let computer = fs::read_to_string("/proc/sys/kernel/hostname");
    variables
        .iter()
        .filter_map(|variable| std::env::var(variable).ok())
        .chain(computer)
        .map(|word| word.trim().to_owned())
        .filter(|word| !word.is_empty())
        .collect()
}

/// Whether `word` stands in `text` by itself, in capitals or not.
fn holds_word(text: &str, word: &str) -> bool {
    let (text, word) = (text.to_lowercase(), word.to_lowercase());
    text.match_indices(&word).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

/// Every text of the window: names, contents and descriptions, also of what is out of sight.
fn texts_of(window: &Window) -> Vec<String> {
    window
        .root()
        .children_recursive()
        .flat_map(|node| {
            let node = node.accesskit_node();
            [node.label(), node.value(), node.description()]
        })
        .flatten()
        .collect()
}

// The scenes.

/// The area Design with a model of four experts, its router chosen. The window is wide enough
/// for the whole model, from the input to the output.
fn whole_window(studio: &Studio, look: Look) -> Window {
    let project = studio.project_from(look, "moe-experts");
    studio.leave_arrangement_to_window(&project);
    let mut window = studio.window(look, vec2(1760.0, 820.0), Some(&project));
    go_to(&mut window, Key::Num2);
    let router = Name::Starts("router ");
    wait_for(&mut window, "the graph is drawn", |window| {
        find(window, Role::Group, router).is_some()
    });
    window.key_press(Key::F7);
    let clean = text(&window, "design.status.clean");
    wait_for(&mut window, &clean, |window| shows(window, &clean));
    let whole = text(&window, "design.toolbar.fit");
    press(&mut window, Role::Button, Name::Is(&whole));
    // The canvas takes the pointer; its nodes have no other way to be chosen.
    find(&window, Role::Group, router)
        .expect("the router is in sight")
        .click();
    idle(&mut window);
    // Where the model begins and where it ends; what is out of sight has no place.
    let words = CanvasTexts::builtin(look.language).expect("the texts of the canvas");
    let output = words.text("graph_view.output_node.name");
    for end in [Name::Starts("ids "), Name::Is(&output)] {
        let at = find(&window, Role::Group, end).map(|node| node.accesskit_node().bounding_box());
        assert!(at.flatten().is_some(), "{end:?} is out of sight");
    }
    window
}

/// The area Library with a loss of the project's own, as "New block…" makes it.
fn own_block(studio: &Studio, look: Look) -> Window {
    let project = studio.first_project(look);
    // The block of the last picture would stand beside the new one.
    let _ = fs::remove_dir_all(studio.stage.real(&project).folder.join("blocks"));
    let mut window = studio.window(look, vec2(1100.0, 700.0), Some(&project));
    go_to(&mut window, Key::Num6);
    let make = text(&window, "naming.make");
    for button in [
        library_text(look, "section.blocks"),
        library_text(look, "new_block.button"),
        make,
    ] {
        press(&mut window, Role::Button, Name::Is(&button));
    }
    wait_for(&mut window, "the source is shown", |window| {
        shows(window, "log_softmax")
    });
    window
}

/// The area Train after the one click of the first page: the first model is trained, and below
/// its curve stands what it writes now. The window shows that only for a run that ended in it,
/// so the click is made anew for every picture.
fn training(studio: &Studio, look: Look) -> Window {
    // Whoever has begun a lesson meets another first page.
    let _ = fs::remove_dir_all(studio.home.join("learning"));
    studio.remove_first_project(look);
    let mut window = studio.window(look, vec2(1100.0, 900.0), None);
    let start = text(&window, "templates.train_now");
    press(&mut window, Role::Button, Name::Is(&start));
    let runs = |window: &Window| {
        let open = window.state().state().project.as_ref();
        open.map_or_else(Vec::new, |open| studio.runs(&open.info))
    };
    wait_for(&mut window, "the run starts", |window| {
        !runs(window).is_empty()
    });
    println!("  training the first model with one click");
    wait_within(TRAINING, &mut window, "the run ends", |window| {
        // The training has the computer for itself: a frame now and then is enough.
        std::thread::sleep(Duration::from_millis(50));
        runs(window).iter().any(|run| {
            let ended_badly = matches!(run.state, RunState::Failed | RunState::Damaged);
            assert!(!ended_badly, "the training failed: {run:?}");
            run.state == RunState::Finished
        })
    });
    let answered = text(&window, "train.first_answer.said");
    wait_for(&mut window, &answered, |window| shows(window, &answered));
    window
}

/// The area Train with `run`, chosen in the list of runs.
fn trained(studio: &Studio, look: Look, project: &ProjectInfo, run: &RunId) -> Window {
    let mut window = studio.window(look, vec2(ANSWER_WIDTH, 800.0), Some(project));
    go_to(&mut window, Key::Num4);
    let row = format!("{} · ", run_name(&window, run));
    press(&mut window, Role::Button, Name::Starts(&row));
    let curve = text(&window, "train.curve.title");
    wait_for(&mut window, &curve, |window| {
        find(window, Role::Image, Name::Is(&curve)).is_some()
    });
    window
}

/// The area Compare with two learning rates, each trained with the same three seeds, so that the
/// runs are compared in pairs.
fn comparison(studio: &Studio, look: Look) -> Window {
    let project = studio.project_from(look, "tiny-transformer");
    for rate in [0.01, 0.001] {
        for seed in 1..=3 {
            studio.train(&project, |recipe| {
                recipe.seed = seed;
                recipe.schedule = with_learning_rate(&recipe.schedule, rate);
            });
        }
    }
    // In a tall window every run is in sight; all six are chosen by themselves.
    let mut window = studio.window(look, vec2(1300.0, 1800.0), Some(&project));
    go_to(&mut window, Key::Num5);
    let texts = window.state().texts();
    let chosen = texts.format("compare.table.status", &[("chosen", "6"), ("total", "6")]);
    let check = texts.text("compare.result.check");
    wait_for(&mut window, &chosen, |window| {
        shows(window, &chosen) && find(window, Role::Button, Name::Is(&check)).is_some()
    });
    // High enough for six runs above, and below them for the curves with their legend, in which
    // the plot is no flat strip.
    window.set_size(vec2(1300.0, 1000.0));
    idle(&mut window);
    window
}

/// The window "Try it" as it opens from the run of the first model: with the input it suggests,
/// and what the model writes on from there.
fn answer(studio: &Studio, look: Look) -> Window {
    let project = studio.first_project(look);
    let run = studio.train(&project, |_| {});
    let mut window = trained(studio, look, &project, &run);
    let label = text(&window, "train.run.try_out");
    // The header has the button as well; that of the run comes after it, and asks at once.
    window
        .query_all_by_role_and_label(Role::Button, &label)
        .next_back()
        .expect("the run can be tried out")
        .click_accesskit();
    let finished = text(&window, "try_out.answer.cut");
    wait_for(&mut window, &finished, |window| shows(window, &finished));
    show_answer(&mut window, &run);
    window
}

/// Puts the window "Try it", in which `run` answers, beside the recipe, over the panes of the
/// run, and makes it as high as all that stands in it; the window of the program gets as high as
/// that takes.
fn show_answer(window: &mut Window, run: &RunId) {
    let called = run_name(window, run);
    let texts = window.state().texts();
    let model = texts.format("try_out.model.now", &[("run", &called)]);
    let [title, answer, closer, run, runs] = [
        "window.try_out",
        "try_out.answer.title",
        "try_out.answer.closer",
        "pane.loss_chart",
        "pane.job_list",
    ]
    .map(|key| texts.text(key));
    // Below the last line come the edge of its card and the gap after the card.
    let after = 2.0 * theme_of(&window.ctx).metrics().gap_m + 2.0;
    // In another size the lines break elsewhere, so what was measured is measured again.
    for _ in 0..3 {
        let now = place(window, Role::Window, &title);
        let first = place(window, Role::DisclosureTriangle, &model).top();
        let last = place(window, Role::DisclosureTriangle, &closer).bottom();
        let page = last + after - first;
        let height = now.height() - view_of(window, &answer).height() + page;
        let corner = region(window, &run).min + vec2(6.0, 4.0);
        let wanted = Rect::from_min_max(corner, pos2(ANSWER_WIDTH - 12.0, corner.y + height));
        // Below the panes stands the status bar.
        let below = window.ctx.content_rect().bottom() - region(window, &runs).bottom();
        let bottom = wanted.bottom() + 8.0 + below;
        window.set_size(vec2(ANSWER_WIDTH, bottom.ceil()));
        idle(window);
        // By the bar with the title to its place, then by its corner to its size.
        let now = place(window, Role::Window, &title);
        let bar = pos2(now.center().x, now.top() + 20.0);
        drag(window, bar, wanted.min - now.min);
        let corner = place(window, Role::Window, &title).max;
        drag(window, corner, wanted.max - corner);
    }
}

/// A question of the first lesson, answered.
fn lesson(studio: &Studio, look: Look) -> Window {
    // Without the progress of the last picture the lesson begins at its first step.
    let _ = fs::remove_dir_all(studio.home.join("learning"));
    let mut window = studio.window(look, vec2(1100.0, 760.0), None);
    let catalog = Catalog::builtin().expect("the lessons");
    let first = catalog.lessons().first().expect("the first lesson");
    // Its question comes after steps to read and to do.
    let (before, question) = first
        .steps
        .iter()
        .enumerate()
        .find_map(|(before, step)| match &step.kind {
            StepKind::Question(question) => Some((before, question)),
            _ => None,
        })
        .expect("a question");
    let answers = &question.answers;
    let right = answers.iter().find(|answer| answer.correct);
    let right = right.expect("a right answer").text.get(look.language);
    let texts = window.state().texts();
    let title = first.title.get(look.language);
    let open = texts.format("lessons.open", &[("title", title)]);
    let next = texts.text("lesson.next");
    let skip = texts.text("lesson.skip");
    let passed = texts.text("lesson.passed");
    press(&mut window, Role::Button, Name::Is(&open));
    for _ in 0..before {
        // Only what is to be done, not only read, can be passed over.
        let read = find(&window, Role::Button, Name::Is(&next)).is_some();
        let on = if read { &next } else { &skip };
        press(&mut window, Role::Button, Name::Is(on));
    }
    press(&mut window, Role::RadioButton, Name::Starts(right));
    wait_for(&mut window, &passed, |window| shows(window, &passed));
    window
}

/// The page a new user sees after choosing a language.
fn first_start(studio: &Studio, look: Look) -> Window {
    let _ = fs::remove_dir_all(studio.home.join("learning"));
    studio.window(look, vec2(1100.0, 720.0), None)
}

// The scenes of the tour.

/// The window at its very first start, which asks for the language.
fn first_question(studio: &Studio, look: Look) -> Window {
    studio.window_with(look, FIRST_SIZE, None, |settings| settings.language = None)
}

/// The first project, in the area with the key `area`.
fn in_area(studio: &Studio, look: Look, area: Key) -> Window {
    let project = studio.first_project(look);
    let mut window = studio.window(look, FIRST_SIZE, Some(&project));
    go_to(&mut window, area);
    window
}

/// The question a template on the first page leads to.
fn new_project(studio: &Studio, look: Look) -> Window {
    let templates = studio.stage.templates().expect("the templates");
    let title = templates[1].title.get(look.language);
    let mut window = studio.window(look, FIRST_SIZE, None);
    let texts = window.state().texts();
    let tile = texts.format("templates.create", &[("title", title)]);
    press(&mut window, Role::Button, Name::Is(&tile));
    window
}

/// The graph of the first project, whole and without a problem.
fn design(studio: &Studio, look: Look) -> Window {
    let project = studio.first_project(look);
    studio.leave_arrangement_to_window(&project);
    let mut window = studio.window(look, FIRST_SIZE, Some(&project));
    go_to(&mut window, Key::Num2);
    wait_for(&mut window, "the graph is drawn", |window| {
        find(window, Role::Group, FEED_FORWARD).is_some()
    });
    window.key_press(Key::F7);
    let clean = text(&window, "design.status.clean");
    wait_for(&mut window, &clean, |window| shows(window, &clean));
    press_text(&mut window, "design.toolbar.fit");
    window
}

/// A block of the first model that others need.
const FEED_FORWARD: Name<'static> = Name::Starts("b1_ffn");

/// The same graph without a block that another one needs.
fn design_with_a_problem(studio: &Studio, look: Look) -> Window {
    let mut window = design(studio, look);
    let clean = text(&window, "design.status.clean");
    find(&window, Role::Group, FEED_FORWARD)
        .expect("the block is in sight")
        .click();
    idle(&mut window);
    window.key_press(Key::Delete);
    window.step();
    window.key_press(Key::F7);
    wait_for(&mut window, "the problem is found", |window| {
        find(window, Role::Group, FEED_FORWARD).is_none() && !shows(window, &clean)
    });
    window
}

/// The area Train before the first run.
fn ready_to_train(studio: &Studio, look: Look) -> Window {
    studio.remove_first_project(look);
    in_area(studio, look, Key::Num4)
}

/// The area Train with the parts of the recipe unfolded whose names begin like the texts `parts`.
fn recipe_settings(studio: &Studio, look: Look, parts: &[&str]) -> Window {
    let mut window = in_area(studio, look, Key::Num4);
    for part in parts {
        let part = text(&window, part);
        press(&mut window, Role::DisclosureTriangle, Name::Starts(&part));
    }
    window
}

/// The area Train while the first model learns.
fn training_goes_on(studio: &Studio, look: Look) -> Window {
    studio.remove_first_project(look);
    let mut window = studio.window(look, FIRST_SIZE, None);
    press_text(&mut window, "templates.train_now");
    let curve = text(&window, "train.curve.title");
    wait_within(TRAINING, &mut window, &curve, |window| {
        find(window, Role::Image, Name::Is(&curve)).is_some()
    });
    window
}

/// The area Library, in the part with the name `section` if one is given.
fn in_library(studio: &Studio, look: Look, section: Option<&str>) -> Window {
    let mut window = in_area(studio, look, Key::Num6);
    if let Some(section) = section {
        let button = library_text(look, section);
        press(&mut window, Role::Button, Name::Is(&button));
    }
    window
}

/// The window "Settings" with all of them.
fn every_setting(studio: &Studio, look: Look) -> Window {
    let mut window = in_area(studio, look, Key::Num1);
    go_to(&mut window, Key::Comma);
    press_text(&mut window, "settings.show_all");
    window
}

// The window.

/// How a control is named.
#[derive(Clone, Copy, Debug)]
enum Name<'a> {
    Is(&'a str),
    Starts(&'a str),
}

impl Name<'_> {
    fn fits(self, label: &str) -> bool {
        match self {
            Self::Is(name) => label == name,
            Self::Starts(start) => label.starts_with(start),
        }
    }
}

/// The first control of the kind `role` called `name` that can be used.
fn find<'w>(window: &'w Window, role: Role, name: Name<'_>) -> Option<Node<'w>> {
    window.query_all_by_role(role).find(|node| {
        let node = node.accesskit_node();
        !node.is_disabled() && node.label().is_some_and(|label| name.fits(&label))
    })
}

/// Whether some text of the window holds `part`.
fn shows(window: &Window, part: &str) -> bool {
    window.query_all_by_label_contains(part).next().is_some()
}

/// The text `key` in the language of the window.
fn text(window: &Window, key: &str) -> String {
    window.state().texts().text(key)
}

/// The text `key` of the area Library, which has a file of its own, in the language of `look`.
fn library_text(look: Look, key: &str) -> String {
    let texts = Texts::from_sources(
        include_str!("../locales/library.en.toml"),
        include_str!("../locales/library.de.toml"),
    );
    let texts = texts.expect("the texts of the Library");
    texts.translator(look.language).text(key)
}

/// Presses the button with the text `key`.
fn press_text(window: &mut Window, key: &str) {
    let button = text(window, key);
    press(window, Role::Button, Name::Is(&button));
}

/// Waits for a control and presses it the way a screen reader does, wherever it stands.
fn press(window: &mut Window, role: Role, name: Name<'_>) {
    wait_for(window, &format!("{name:?}"), |window| {
        find(window, role, name).is_some()
    });
    if let Some(node) = find(window, role, name) {
        node.click_accesskit();
    }
    idle(window);
}

/// What the window calls `run`, by its day and time.
fn run_name(window: &Window, run: &RunId) -> String {
    window.state().texts().run_name(run.as_str())
}

/// Where the control stands, in view or not.
fn place(window: &Window, role: Role, name: &str) -> Rect {
    match find(window, role, Name::Is(name)) {
        Some(node) => node.rect(),
        None => panic!("nothing is called “{name}”: {:?}", texts_of(window)),
    }
}

/// Where the pane `name` stands.
fn region(window: &Window, name: &str) -> Rect {
    region_rect(window, name).unwrap_or_else(|| panic!("there is no pane “{name}”"))
}

/// Drags what stands at `from` by `by`, as a person does with the mouse.
fn drag(window: &mut Window, from: Pos2, by: Vec2) {
    if by.length() < 1.0 {
        return;
    }
    window.hover_at(from);
    window.drag_at(from);
    window.hover_at(from + by);
    window.drop_at(from + by);
    idle(window);
}

/// A line of text the window draws.
struct Line {
    text: String,
    place: Rect,
    /// The part of its pane that is in view.
    view: Rect,
}

impl Line {
    /// Whether the edge of its pane hides a part of its letters, which leave a little of the
    /// height of the line empty, above them more than below.
    fn is_cut(&self) -> bool {
        let (place, view) = (self.place, self.view);
        let letters = place.top() + 3.0..place.bottom() - 1.0;
        let cut = letters.contains(&view.top()) || letters.contains(&view.bottom());
        let beside = place.right() <= view.left() || view.right() <= place.left();
        cut && !beside && !self.text.trim().is_empty()
    }
}

/// The lines of text the window draws, also those something else lies over.
fn lines(window: &Window) -> Vec<Line> {
    let mut shapes: Vec<(&Shape, Rect)> = window
        .output()
        .shapes
        .iter()
        .map(|clipped| (&clipped.shape, clipped.clip_rect))
        .collect();
    let mut lines = Vec::new();
    while let Some((shape, view)) = shapes.pop() {
        match shape {
            Shape::Vec(parts) => shapes.extend(parts.iter().map(|part| (part, view))),
            Shape::Text(text) => {
                for row in &text.galley.rows {
                    lines.push(Line {
                        text: row.text(),
                        place: row.rect().translate(text.pos.to_vec2()),
                        view,
                    });
                }
            }
            _ => {}
        }
    }
    lines
}

/// The part in view of the pane that shows the line `text`.
fn view_of(window: &Window, text: &str) -> Rect {
    let shown = lines(window).into_iter().find(|line| line.text == text);
    match shown {
        Some(line) => line.view,
        None => panic!("“{text}” is not in view"),
    }
}

/// The lines of text that can be read only in part: the edge of their pane hides the rest, or
/// the window "Try it" does.
fn cut_lines(window: &Window) -> Vec<String> {
    let title = text(window, "window.try_out");
    // A little wider, so that what it shows lies in it whatever is rounded.
    let over = find(window, Role::Window, Name::Is(&title)).map(|node| node.rect().expand(1.0));
    lines(window)
        .into_iter()
        .filter(|line| match over {
            // Behind that window a line is hidden as a whole, or not at all.
            Some(over) if !over.contains_rect(line.view) && over.intersects(line.place) => {
                !over.contains_rect(line.place)
            }
            _ => line.is_cut(),
        })
        .map(|line| line.text)
        .collect()
}

/// Makes the window higher, two points at a time, until no line of text is cut. If no height
/// will do, it takes the one that cuts the fewest and says which.
fn cut_no_line(window: &mut Window) {
    let size = window.ctx.content_rect().size();
    let mut best = (usize::MAX, size);
    for more in 0..HEIGHTS {
        let size = size + vec2(0.0, 2.0 * f32::from(more));
        window.set_size(size);
        idle(window);
        let cut = cut_lines(window).len();
        if cut == 0 {
            return;
        }
        if cut < best.0 {
            best = (cut, size);
        }
    }
    window.set_size(best.1);
    idle(window);
    println!("  still cut: {:?}", cut_lines(window));
}

/// Goes to an area with its keys, Ctrl and a number.
fn go_to(window: &mut Window, area: Key) {
    window.key_press_modifiers(Modifiers::CTRL, area);
    idle(window);
}

/// Draws frames until the background work has ended and the window rests.
fn idle(window: &mut Window) {
    window.step();
    wait_for(window, "the background work ends", |_| true);
}

/// Draws frames until `done` holds and no background work is left, then until the window rests.
fn wait_for(window: &mut Window, what: &str, done: impl Fn(&Window) -> bool) {
    wait_within(PATIENCE, window, what, done);
}

/// As [`wait_for`], for what may take as long as `patience`.
fn wait_within(
    patience: Duration,
    window: &mut Window,
    what: &str,
    done: impl Fn(&Window) -> bool,
) {
    let started = Instant::now();
    while window.state().is_busy() || !done(window) {
        assert!(
            started.elapsed() < patience,
            "gave up waiting: {what}; the window shows {:?}",
            texts_of(window)
        );
        std::thread::sleep(Duration::from_millis(5));
        window.step();
    }
    rest(window);
}

/// Draws frames until the window asks for no more.
fn rest(window: &mut Window) {
    let rests = (0..100).any(|_| window.run_ok().is_some());
    assert!(rests, "the window never comes to rest");
}

/// Dialogs that answer at once with one folder.
struct Chosen(PathBuf);

impl FileDialogs for Chosen {
    fn pick_folder(&self, _title: &str) -> Option<PathBuf> {
        Some(self.0.clone())
    }

    fn pick_file(&self, _title: &str, _filters: &[(&str, &[&str])]) -> Option<PathBuf> {
        None
    }
}

// The clock.

/// When the runs of the project in the window were made, the oldest first, in seconds after
/// 1970-01-01 00:00:00 UTC.
static MADE: Mutex<Vec<i64>> = Mutex::new(Vec::new());

fn made() -> MutexGuard<'static, Vec<i64>> {
    MADE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Sets the clock to `runs`, those of the project the next window shows, the oldest first.
fn set_clock(runs: &[RunSummary]) {
    made().clear();
    // The name of a run says when it was made. The texts of the window read that there and ask
    // their zone for the time of that moment, so this zone notes it.
    let reader = LIGHT.texts().with_time_zone(|moment| {
        made().push(moment);
        None
    });
    for run in runs {
        let _ = reader.run_name(run.run.as_str());
    }
}

/// How many seconds the clock of the pictures is ahead of world time at `moment`, when a run
/// was made or a little later. The first run of a project was always made at [`FIRST_RUN`], and
/// every other [`BETWEEN_RUNS`] after the one before it.
fn picture_time(moment: i64) -> Option<i64> {
    let mut made = made();
    if made.is_empty() {
        // The first run of the project, made while the window is open.
        made.push(moment);
    }
    let place = made.iter().rposition(|run| *run <= moment).unwrap_or(0);
    Some(FIRST_RUN + BETWEEN_RUNS * i64::try_from(place).ok()? - made[place])
}

// The projects and the core.

/// The core behind every window, and where everything lies.
struct Studio {
    stage: Arc<Stage>,
    /// The settings of the windows and the progress of the lessons.
    home: PathBuf,
    fonts: PathBuf,
    images: PathBuf,
    /// Where the pictures of [`TOUR`] go.
    tour: PathBuf,
}

impl Studio {
    /// Takes the worker of this build, and the projects of an earlier call if there are any.
    fn open() -> Self {
        let program = std::env::current_exe().expect("the path of this program");
        let build = program
            .parent()
            .and_then(Path::parent)
            .expect("the folder of the build");
        let worker = build.join(format!("easylabs-worker{}", std::env::consts::EXE_SUFFIX));
        assert!(
            worker.is_file(),
            "the worker is missing; build it first: cargo build -p easylabs-worker"
        );
        let work = build.join("readme-pictures");
        let (home, projects) = (work.join("home"), work.join("projects"));
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (images, tour) = (source.join("docs/images"), work.join("tour"));
        for folder in [&home, &projects, &images, &tour] {
            fs::create_dir_all(folder).expect("the folders of the pictures");
        }
        let core = LiveCore::new(CoreConfig {
            settings: home.clone(),
            hardware: Hardware { memory_mib: 8_192 },
            worker: WorkerProgram::new(worker),
            times: TIMES,
        });
        Self {
            stage: Arc::new(Stage { core, projects }),
            home,
            fonts: source.join("assets/fonts"),
            images,
            tour,
        }
    }

    /// A window of `size` points in `look`, wired as the program wires it, with `project` open
    /// if one is given. It has the settings a new user has.
    fn window(&self, look: Look, size: Vec2, project: Option<&ProjectInfo>) -> Window {
        self.window_with(look, size, project, |_| {})
    }

    /// The same with the settings a `change` leaves.
    fn window_with(
        &self,
        look: Look,
        size: Vec2,
        project: Option<&ProjectInfo>,
        change: impl FnOnce(&mut AppSettings),
    ) -> Window {
        let home = EasyLabsHome::at(&self.home);
        let mut settings = AppSettings::default();
        Preset::Balanced.apply(&mut settings);
        settings.language = Some(look.language);
        settings.appearance.theme = look.theme;
        change(&mut settings);
        settings.save(&home).expect("the settings are saved");

        let core: Arc<dyn Core> = self.stage.clone();
        let templates = Arc::new(CoreTemplates::new(Arc::clone(&core)));
        let datasets = Arc::new(CoreDatasets::new(Arc::clone(&core)));
        let graphs = Arc::new(CoreGraphStore::new(Arc::clone(&core)));
        let run_graphs = Arc::new(CoreRunGraphs::new(Arc::clone(&core)));
        let areas = Areas::standard()
            .with(Box::new(StartArea::with_templates(templates)))
            .with(Box::new(DataArea::with_source(datasets)))
            .with(Box::new(DesignArea::with_store(graphs)))
            .with(Box::new(CompareArea::with_graphs(run_graphs)));
        let folder = project.map_or_else(PathBuf::new, |project| project.folder.clone());
        set_clock(&project.map_or_else(Vec::new, |project| self.runs(project)));
        let services = Services::new(core, home)
            .with_files(Arc::new(Chosen(folder)))
            .with_system_language(look.language)
            .with_fonts(Arc::new(BundledFonts::new(&self.fonts)))
            .with_time_zone(picture_time);
        let options = AppOptions {
            reduce_motion: true,
            messages_stay: true,
            task_rows_after: Duration::ZERO,
            ..AppOptions::default()
        };
        let mut window = Harness::builder()
            .with_size(size)
            .with_pixels_per_point(2.0)
            .with_max_steps(16)
            .with_render_cursor(false)
            .renderer(renderer())
            .build_eframe(move |cc| {
                App::with_areas(cc, services, areas, options).expect("the window opens")
            });
        idle(&mut window);
        if project.is_some() {
            window.key_press_modifiers(Modifiers::CTRL, Key::O);
            window.step();
            wait_for(&mut window, "the project opens", |window| {
                window.state().state().project.is_some()
            });
        }
        window
    }

    /// The project `name`, made from `template` in the language of `look`, unless it is there
    /// already. In another language it needs another name.
    fn project(&self, look: Look, name: &str, template: &str) -> ProjectInfo {
        let folder = shown_folder(name);
        if let Ok(project) = self.stage.open_project(&folder) {
            return project;
        }
        let request = NewProject {
            template: template.to_owned(),
            folder,
            name: name.to_owned(),
            profile: SafetyProfile::Learning,
            language: look.language,
        };
        self.stage
            .create_project(&request, &TaskContext::detached())
            .expect("the project is made")
    }

    /// The project from the template `id`. It is called like the template in the language of
    /// `look`, by its title up to where that goes into detail.
    fn project_from(&self, look: Look, id: &str) -> ProjectInfo {
        let templates = self.stage.templates().expect("the templates");
        let template = templates.iter().find(|template| template.id == id);
        let title = template.expect("the template").title.get(look.language);
        let name = title.split([':', '(']).next().unwrap_or(title);
        self.project(look, name.trim(), id)
    }

    /// The project the one click of the first page makes: from the first template, and with the
    /// name the window gives it.
    fn first_project(&self, look: Look) -> ProjectInfo {
        let templates = self.stage.templates().expect("the templates");
        let first = templates.first().expect("the first template");
        self.project(look, &first_name(look), &first.id)
    }

    /// Removes the first project that an earlier picture made. The window makes a project only
    /// in a new folder.
    fn remove_first_project(&self, look: Look) {
        let folder = self.stage.projects.join(first_name(look));
        if folder.exists() {
            fs::remove_dir_all(folder).expect("the project of an earlier picture is removed");
        }
    }

    /// The runs of `project`, the oldest first.
    fn runs(&self, project: &ProjectInfo) -> Vec<RunSummary> {
        self.stage.runs(project).expect("the runs")
    }

    /// The finished run of the recipe of `project`, changed by `change`; trains it unless it is
    /// there already.
    fn train(&self, project: &ProjectInfo, change: impl Fn(&mut Recipe)) -> RunId {
        let core = &self.stage;
        let mut recipe = core.load_recipe(project, RECIPE).expect("the recipe");
        change(&mut recipe);
        let fits = |run: &RunSummary| {
            let detail = core.run_detail(project, &run.run);
            run.state == RunState::Finished && detail.is_ok_and(|detail| detail.recipe == recipe)
        };
        let finished = || {
            let runs = self.runs(project);
            runs.into_iter().find(fits).map(|run| run.run)
        };
        if let Some(run) = finished() {
            return run;
        }
        let (name, seed) = (&project.file.name, recipe.seed);
        println!("  training “{name}” with the seed {seed}");
        core.start_run(project, &recipe, false)
            .expect("the training starts");
        assert!(core.wait_for_jobs(TRAINING), "the training takes too long");
        finished().expect("the training reaches its end")
    }

    /// Lets the window arrange the graph of `project`, as it does for everybody who opens it for
    /// the first time, whatever an earlier call has left there.
    fn leave_arrangement_to_window(&self, project: &ProjectInfo) {
        let core = &self.stage;
        let graph = core.load_graph(project, GRAPH).expect("the graph");
        let empty = GraphLayout::empty();
        core.save_graph_with_layout(project, GRAPH, &graph, &empty, &GraphBase::Any)
            .expect("the graph is saved");
    }
}

/// What the window calls the project of the first click.
fn first_name(look: Look) -> String {
    look.texts().text("templates.first_name")
}

/// The real core, with other names for what belongs to this computer.
///
/// Every project seems to lie in [`SHOWN_FOLDER`], and the only device is the processor, which
/// has the same name everywhere. What no picture asks for, such as an export, is not there.
struct Stage {
    core: LiveCore,
    /// The folder the projects really lie in.
    projects: PathBuf,
}

impl Stage {
    /// The real folder behind the one that is shown, or behind the one in which the window
    /// would make a project.
    fn real_folder(&self, shown: &Path) -> PathBuf {
        let shown = shown.to_string_lossy();
        self.projects
            .join(shown.rsplit(['\\', '/']).next().unwrap_or_default())
    }

    /// `project` as the core knows it.
    fn real(&self, project: &ProjectInfo) -> ProjectInfo {
        ProjectInfo {
            folder: self.real_folder(&project.folder),
            ..project.clone()
        }
    }
}

/// The folder in which the project of the folder `name` seems to lie. Put together as text:
/// where the pictures are taken, the parts of a path may be joined by another sign.
fn shown_folder(name: &str) -> PathBuf {
    PathBuf::from(format!(r"{SHOWN_FOLDER}\{name}"))
}

/// `project` as the window may show it.
fn shown(project: ProjectInfo) -> ProjectInfo {
    let name = project.folder.file_name().unwrap_or_default();
    ProjectInfo {
        folder: shown_folder(&name.to_string_lossy()),
        ..project
    }
}

/// Calls about a project, handed on to the core with the real folder.
macro_rules! about_a_project {
    ($($name:ident($($arg:ident: $kind:ty),*) -> $answer:ty;)*) => {$(
        fn $name(&self, project: &ProjectInfo, $($arg: $kind),*) -> Result<$answer, CoreFailure> {
            self.core.$name(&self.real(project), $($arg),*)
        }
    )*};
}

impl Core for Stage {
    fn templates(&self) -> Result<Vec<TemplateInfo>, CoreFailure> {
        self.core.templates()
    }

    fn create_project(
        &self,
        request: &NewProject,
        task: &TaskContext,
    ) -> Result<ProjectInfo, CoreFailure> {
        let request = NewProject {
            folder: self.real_folder(&request.folder),
            ..request.clone()
        };
        self.core.create_project(&request, task).map(shown)
    }

    fn open_project(&self, folder: &Path) -> Result<ProjectInfo, CoreFailure> {
        self.core.open_project(&self.real_folder(folder)).map(shown)
    }

    fn trust_project(
        &self,
        folder: &Path,
        up_to: SafetyProfile,
    ) -> Result<ProjectInfo, CoreFailure> {
        self.core
            .trust_project(&self.real_folder(folder), up_to)
            .map(shown)
    }

    fn devices(&self, task: &TaskContext) -> Result<Vec<DeviceInfo>, CoreFailure> {
        let mut devices = self.core.devices(task)?;
        devices.retain(|device| device.kind == DeviceChoice::Cpu);
        Ok(devices)
    }

    fn machines(&self, task: &TaskContext) -> Result<Vec<MachineInfo>, CoreFailure> {
        self.core.machines(task)
    }

    fn cancel_job(&self, job: JobId) -> Result<(), CoreFailure> {
        self.core.cancel_job(job)
    }

    fn active_jobs(&self) -> Vec<ActiveJob> {
        self.core.active_jobs()
    }

    fn wait_for_jobs(&self, limit: Duration) -> bool {
        self.core.wait_for_jobs(limit)
    }

    fn take_left_behind(&self) -> Vec<LeftBehind> {
        self.core.take_left_behind()
    }

    fn commands(&self) -> Vec<CommandSpec> {
        self.core.commands()
    }

    fn parse_seeds(&self, text: &str) -> Result<Vec<u64>, CoreFailure> {
        self.core.parse_seeds(text)
    }

    about_a_project! {
        blocks(task: &TaskContext) -> Vec<BlockInfo>;
        blocks_mark() -> String;
        load_graph(path: &str) -> Graph;
        load_recipe(path: &str) -> Recipe;
        save_graph(path: &str, graph: &Graph) -> ();
        save_recipe(path: &str, recipe: &Recipe, base: &GraphBase) -> String;
        load_graph_with_layout(path: &str) -> GraphFile;
        save_graph_with_layout(
            path: &str, graph: &Graph, layout: &GraphLayout, base: &GraphBase
        ) -> GraphSaved;
        check_graph(graph: &Graph, data: Option<&str>, task: &TaskContext) -> GraphCheck;
        datasets(task: &TaskContext) -> Vec<DatasetInfo>;
        import_dataset(
            file: &Path, hold_out: Option<HoldOut>, task: &TaskContext
        ) -> DatasetAdded;
        unusable_datasets(task: &TaskContext) -> UnusableDatasets;
        media_datasets(task: &TaskContext) -> MediaDatasets;
        preview_dataset(dataset: &str, split: &str, items: usize) -> DatasetPreview;
        runs() -> Vec<RunSummary>;
        runs_for(task: &TaskContext) -> Vec<RunSummary>;
        run_detail(run: &RunId) -> RunDetail;
        run_detail_for(run: &RunId, task: &TaskContext) -> RunDetail;
        run_events(run: &RunId, task: &TaskContext, visit: &mut dyn FnMut(&Event)) -> RunLog;
        run_graph(run: &RunId) -> Option<Graph>;
        start_run(recipe: &Recipe, confirm_free: bool) -> JobTicket;
        resume_run(run: &RunId, confirm_free: bool) -> JobTicket;
        create_block(block: &NewBlock) -> BlockMade;
        create_variant(block: &BlockId) -> VariantInfo;
        discard_variant(block: &BlockId) -> ();
        variant_changes(block: &BlockId) -> VariantDifference;
        accept_edited_blocks(task: &TaskContext) -> Vec<BlockId>;
        try_out(request: &TryOutRequest) -> JobTicket;
        try_out_model(run: &RunId, task: &TaskContext) -> TryOutModel;
        start_choices(task: &TaskContext) -> Vec<StartChoice>;
        check_recipe(recipe: &Recipe, task: &TaskContext) -> RecipeCheck;
        preference_datasets(task: &TaskContext) -> Vec<String>;
        describe_preferences(dataset: &str, task: &TaskContext) -> PreferenceInfo;
        seed_groups(task: &TaskContext) -> Vec<SeedGroupId>;
        seed_group(group: &SeedGroupId, task: &TaskContext) -> SeedGroupInfo;
        evaluate_run(
            run: &RunId, choice: &EvaluationChoice, task: &TaskContext
        ) -> EvaluationInfo;
        agents(task: &TaskContext) -> AgentsInfo;
        waiting_agent_proposals() -> Option<usize>;
        broken_off_agent_changes() -> usize;
    }
}

#[cfg(test)]
mod tests {
    use super::{EDGE, with_edge};
    use image::{Rgba, RgbaImage};

    #[test]
    fn the_edge_stands_around_the_picture_and_covers_nothing_of_it() {
        let (white, grey) = (Rgba([255; 4]), Rgba([90, 90, 90, 255]));
        let framed = with_edge(&RgbaImage::from_pixel(5, 3, white), grey);
        assert_eq!(framed.dimensions(), (5 + 2 * EDGE, 3 + 2 * EDGE));
        for (x, y, pixel) in framed.enumerate_pixels() {
            let inside = (EDGE..EDGE + 5).contains(&x) && (EDGE..EDGE + 3).contains(&y);
            assert_eq!(*pixel, if inside { white } else { grey }, "{x}, {y}");
        }
    }
}
