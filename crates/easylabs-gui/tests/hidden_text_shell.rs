//! Names and folders of a project are shown without characters that are hidden, break the
//! line or turn the text around.

mod common;

use common::{WIDE, fake_core, harness, home, open_project, save_settings, scratch_folder};
use easylabs_gui::{NoFonts, Services};
use easylabs_i18n::Language;
use easylabs_ir::SafetyProfile;
use easylabs_workbench::{Core, NewProject, TaskContext};
use egui::Shape;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::sync::Arc;
use std::time::Duration;

fn texts_in(shape: &Shape, found: &mut Vec<String>) {
    match shape {
        Shape::Text(text) => found.push(text.galley.text().to_owned()),
        Shape::Vec(shapes) => {
            for inner in shapes {
                texts_in(inner, found);
            }
        }
        _ => {}
    }
}

fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
        )
}

#[test]
fn the_header_writes_out_the_hidden_characters_of_name_and_folder() {
    let scratch = scratch_folder("hidden-header");
    save_settings(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    let folder = scratch.join("pro\u{202E}ject\u{200B}");
    let request = NewProject {
        template: "tiny".to_owned(),
        folder: folder.clone(),
        name: "Demo\u{202E}txt.exe".to_owned(),
        profile: SafetyProfile::Learning,
        language: Language::En,
    };
    core.create_project(&request, &TaskContext::detached())
        .unwrap();
    let core: Arc<dyn Core> = core;
    let services = Services::new(core, home(&scratch))
        .with_files(Arc::new(common::FixedFolder(folder)))
        .with_fonts(Arc::new(NoFonts));
    let mut harness = harness(services, WIDE);
    open_project(&mut harness);
    harness.run();

    let mut painted = Vec::new();
    for clipped in &harness.output().shapes {
        texts_in(&clipped.shape, &mut painted);
    }
    assert!(
        painted
            .iter()
            .any(|text| text.contains("Demo[U+202E]txt.exe")),
        "{painted:?}"
    );
    assert!(
        !painted.iter().any(|text| text.chars().any(hidden)),
        "{painted:?}"
    );
    // The folder stands under the name of the project, for the pointer and for a screen reader.
    let name = harness.get_by_label("Project Demo[U+202E]txt.exe");
    let folder = name.accesskit_node().description().unwrap_or_default();
    assert!(folder.ends_with("pro[U+202E]ject[U+200B]"), "{folder:?}");
}
