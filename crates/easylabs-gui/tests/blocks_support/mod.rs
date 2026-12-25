//! A window that shows the blocks of a project in the area Library, for its tests and its
//! pictures.
#![allow(dead_code)]

use crate::common::{
    FixedFolder, WIDE, create_project_in, fake_core_builder, harness_with, open_project,
    project_folder, save_settings, scratch_folder, services,
};
use crate::library_support::{calm, wait_for_text};
use easylabs_api::{BlockKind, BlockSpec, GradientCheck, Source, SourceFault, ValueCheck};
use easylabs_gui::{App, Areas};
use easylabs_workbench::{Acceptance, AppSettings, BlockInfo, FakeCore, ManualClock, SourcePlace};
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// The source of the accepted block `my.leaky`.
pub const LEAKY: &str = "relu(x) - 0.2 * relu(-x)";

/// A layer of the project, written as a formula.
fn own(id: &str, title: &str, source: &str, acceptance: Acceptance) -> BlockInfo {
    let mut spec = BlockSpec::native(id, BlockKind::Layer, title, "A block of the project.");
    spec.source = Source::Formula(source.to_owned());
    BlockInfo {
        spec,
        texts: None,
        acceptance,
        file: Some(PathBuf::from(format!("blocks/{id}.formula"))),
        refuses_tokens: false,
    }
}

/// A block of the project of the kind `kind`, whose formula passed its check.
pub fn checked(kind: BlockKind, id: &str, title: &str, source: &str) -> BlockInfo {
    let passed = Acceptance::Passed {
        gradient: GradientCheck::Passed { points: 4 },
        values: Some(ValueCheck::Recomputed),
    };
    let mut info = own(id, title, source, passed);
    info.spec.kind = kind;
    info
}

/// A block of the project whose formula is refused for `fault` at the line and column `place`.
pub fn broken(
    id: &str,
    title: &str,
    source: &str,
    place: (u32, u32),
    fault: SourceFault,
) -> BlockInfo {
    let refused = Acceptance::Failed {
        code: "EL-BLOCKS-008".to_owned(),
        message: format!("the formula of the block \"{id}\" is refused"),
        place: Some(SourcePlace {
            file: format!("blocks/{id}.formula"),
            line: Some(place.0),
            column: Some(place.1),
        }),
        fault: Some(fault),
    };
    own(id, title, source, refused)
}

/// A folder that is nowhere, the same on every computer, so that the pictures are too: the
/// header of the window shows the folder of the project. It is written with `/`, which every
/// system reads as the end of a folder name.
const NOWHERE: &str = "Q:/nowhere/demo";

/// A block that is built in: it belongs to the core and not to a project.
fn built_in() -> BlockInfo {
    BlockInfo {
        spec: BlockSpec::native("std.linear", BlockKind::Layer, "Linear", "A layer."),
        texts: None,
        acceptance: Acceptance::Passed {
            gradient: GradientCheck::NotApplicable,
            values: None,
        },
        file: None,
        refuses_tokens: false,
    }
}

/// An accepted and a rejected block of a project.
fn own_blocks() -> [BlockInfo; 2] {
    [
        checked(BlockKind::Layer, "my.leaky", "Leaky rectifier", LEAKY),
        broken(
            "my.broken",
            "Broken",
            "# A comment.\nrelu(x",
            (2, 5),
            SourceFault::new("EL-FORMULA-024"),
        ),
    ]
}

/// A window with the blocks of a project in the area Library.
pub struct Window {
    pub harness: Harness<'static, App>,
    pub core: Arc<FakeCore>,
    pub folder: PathBuf,
    pub clock: Arc<ManualClock>,
}

impl Window {
    /// The window with the settings `change`, whose section is named `section`; `prepare`
    /// may change the core before the project is opened.
    pub fn open(
        test: &str,
        section: &str,
        change: impl FnOnce(&mut AppSettings),
        prepare: impl FnOnce(&FakeCore, &Path),
    ) -> Self {
        let scratch = scratch_folder(test);
        let folder = project_folder(&scratch);
        let areas = Areas::standard();
        Self::open_in(&scratch, folder, section, areas, change, prepare)
    }

    /// The same in English, with `areas` in place of the standard ones.
    pub fn open_among(test: &str, areas: Areas, prepare: impl FnOnce(&FakeCore, &Path)) -> Self {
        let scratch = scratch_folder(test);
        let folder = project_folder(&scratch);
        Self::open_in(&scratch, folder, "Blocks", areas, |_| {}, prepare)
    }

    /// The same with the project in a folder that is nowhere and has the same name on every
    /// computer: for pictures, which show it.
    pub fn open_nowhere(
        test: &str,
        section: &str,
        change: impl FnOnce(&mut AppSettings),
        prepare: impl FnOnce(&FakeCore, &Path),
    ) -> Self {
        let scratch = scratch_folder(test);
        let areas = Areas::standard();
        Self::open_in(&scratch, NOWHERE.into(), section, areas, change, prepare)
    }

    /// The window with the settings in `scratch` and the project in `folder`.
    fn open_in(
        scratch: &Path,
        folder: PathBuf,
        section: &str,
        areas: Areas,
        change: impl FnOnce(&mut AppSettings),
        prepare: impl FnOnce(&FakeCore, &Path),
    ) -> Self {
        save_settings(scratch, change);
        let core = Arc::new(fake_core_builder().block(built_in()).build());
        create_project_in(&core, &folder);
        for info in own_blocks() {
            assert!(core.add_own_block(&folder, info));
        }
        prepare(&core, &folder);
        let clock = Arc::new(ManualClock::new(1_000));
        let services = services(Arc::clone(&core), scratch)
            .with_files(Arc::new(FixedFolder(folder.clone())))
            .with_clock(clock.clone());
        let mut harness = harness_with(services, areas, WIDE);
        open_project(&mut harness);
        show_blocks(&mut harness, section);
        Self {
            harness,
            core,
            folder,
            clock,
        }
    }

    /// Lets the time pass after which the window looks at the files again, and waits until
    /// it shows `text`.
    #[track_caller]
    pub fn look_again(&mut self, text: &str) {
        self.clock.advance(2_000);
        wait_for_text(&mut self.harness, text);
    }

    /// Whether the control named `label` is greyed out.
    pub fn is_disabled(&self, label: &str) -> bool {
        self.harness
            .get_by_label(label)
            .accesskit_node()
            .is_disabled()
    }
}

/// Goes to the area Library and there to the section named `section`.
pub fn show_blocks(harness: &mut Harness<'static, App>, section: &str) {
    harness.key_press_modifiers(Modifiers::CTRL, Key::Num6);
    calm(harness);
    harness.get_by_label(section).click();
    calm(harness);
}
