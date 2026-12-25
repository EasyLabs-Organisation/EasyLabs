//! Pane arrangements: the default ones, the expert ones and the ones a user saves.

use easylabs_workbench::{
    AppSettings, Area, Arrangement, DockLayout, PaneKind, SettingsSection, SplitDir,
};
use serde_json::json;

fn split(dir: SplitDir, children: Vec<(DockLayout, f32)>) -> DockLayout {
    DockLayout::Split { dir, children }
}

fn pane(kind: PaneKind) -> DockLayout {
    DockLayout::Pane(kind)
}

#[test]
fn a_layout_reads_back_the_same() {
    let layout = split(
        SplitDir::Horizontal,
        vec![
            (pane(PaneKind::Graph), 0.7),
            (
                DockLayout::Tabs {
                    children: vec![pane(PaneKind::Inspector), pane(PaneKind::Source)],
                    active: 1,
                },
                0.3,
            ),
        ],
    );
    let text = serde_json::to_string(&layout).unwrap();
    let read: DockLayout = serde_json::from_str(&text).unwrap();
    assert_eq!(read, layout);
    assert!(read.validate().is_ok());
    assert_eq!(
        serde_json::to_value(pane(PaneKind::BlockSearch)).unwrap(),
        json!({ "pane": "block_search" })
    );
}

#[test]
fn a_pane_may_appear_only_once() {
    let layout = split(
        SplitDir::Vertical,
        vec![(pane(PaneKind::Graph), 0.5), (pane(PaneKind::Graph), 0.5)],
    );
    let error = layout.validate().unwrap_err();
    assert_eq!(error.code(), "EL-WB-020");
    assert!(error.to_string().contains("graph"));
}

#[test]
fn shares_must_be_positive_numbers() {
    for share in [0.0, -0.5, f32::NAN, f32::INFINITY] {
        let layout = split(
            SplitDir::Vertical,
            vec![
                (pane(PaneKind::Graph), share),
                (pane(PaneKind::Inspector), 0.5),
            ],
        );
        assert_eq!(
            layout.validate().unwrap_err().code(),
            "EL-WB-021",
            "{share}"
        );
    }
}

#[test]
fn groups_must_hold_something_and_name_a_real_tab() {
    let empty = split(SplitDir::Vertical, Vec::new());
    assert_eq!(empty.validate().unwrap_err().code(), "EL-WB-022");
    let no_tabs = DockLayout::Tabs {
        children: Vec::new(),
        active: 0,
    };
    assert_eq!(no_tabs.validate().unwrap_err().code(), "EL-WB-022");
    let wrong_tab = DockLayout::Tabs {
        children: vec![pane(PaneKind::Graph)],
        active: 1,
    };
    assert_eq!(wrong_tab.validate().unwrap_err().code(), "EL-WB-023");
}

#[test]
fn every_default_layout_is_valid_and_holds_only_panes_of_its_area() {
    for area in Area::ALL {
        for arrangement in [Arrangement::Simple, Arrangement::Expert] {
            let layout = DockLayout::default_for(area, arrangement);
            layout.validate_for(area).unwrap();
            assert!(!layout.panes().is_empty(), "{area:?} {arrangement:?}");
            for kind in layout.panes() {
                assert_eq!(kind.area(), area, "{kind:?}");
            }
        }
    }
    // The outline is for experts only.
    assert!(
        !DockLayout::default_for(Area::Design, Arrangement::Simple)
            .panes()
            .contains(&PaneKind::Outline)
    );
    assert!(
        DockLayout::default_for(Area::Design, Arrangement::Expert)
            .panes()
            .contains(&PaneKind::Outline)
    );
}

#[test]
fn every_pane_belongs_to_exactly_one_area() {
    for kind in PaneKind::ALL {
        assert!(Area::ALL.contains(&kind.area()));
    }
    assert_eq!(PaneKind::ALL.len(), 17);
}

#[test]
fn a_pane_of_another_area_is_refused() {
    let layout = split(
        SplitDir::Horizontal,
        vec![
            (pane(PaneKind::Graph), 0.5),
            (pane(PaneKind::LossChart), 0.5),
        ],
    );
    assert!(layout.validate().is_ok());
    let error = layout.validate_for(Area::Design).unwrap_err();
    assert_eq!(error.code(), "EL-WB-024");
}

#[test]
fn the_simple_arrangement_is_fixed_and_the_expert_one_is_saved() {
    let mut settings = AppSettings::default();
    let mine = split(
        SplitDir::Vertical,
        vec![
            (pane(PaneKind::Inspector), 1.0),
            (pane(PaneKind::Graph), 2.0),
        ],
    );
    settings
        .layouts
        .set_expert(Area::Design, mine.clone())
        .unwrap();
    assert_eq!(
        settings
            .layouts
            .layout_for(Area::Design, Arrangement::Expert),
        mine
    );
    assert_eq!(
        settings
            .layouts
            .layout_for(Area::Design, Arrangement::Simple),
        DockLayout::default_for(Area::Design, Arrangement::Simple)
    );
    assert_eq!(
        settings
            .layouts
            .layout_for(Area::Train, Arrangement::Expert),
        DockLayout::default_for(Area::Train, Arrangement::Expert)
    );
    let bad = pane(PaneKind::RunTable);
    assert_eq!(
        settings
            .layouts
            .set_expert(Area::Design, bad)
            .unwrap_err()
            .code(),
        "EL-WB-024"
    );

    let read = AppSettings::from_json(&settings.to_json().unwrap()).unwrap();
    assert_eq!(read, settings);
}

#[test]
fn a_user_keeps_named_layouts_of_their_own() {
    let mut settings = AppSettings::default();
    let wide = split(
        SplitDir::Horizontal,
        vec![
            (pane(PaneKind::Graph), 3.0),
            (pane(PaneKind::Inspector), 1.0),
        ],
    );
    settings
        .layouts
        .save_custom("Wide graph", Area::Design, wide.clone())
        .unwrap();
    settings
        .layouts
        .save_custom("Wide graph", Area::Train, pane(PaneKind::LossChart))
        .unwrap();
    // Saving under a taken name of the same area replaces it.
    let wider = split(
        SplitDir::Horizontal,
        vec![
            (pane(PaneKind::Graph), 5.0),
            (pane(PaneKind::Inspector), 1.0),
        ],
    );
    settings
        .layouts
        .save_custom("Wide graph", Area::Design, wider.clone())
        .unwrap();
    let names: Vec<&str> = settings
        .layouts
        .custom_for(Area::Design)
        .map(|saved| saved.name.as_str())
        .collect();
    assert_eq!(names, ["Wide graph"]);

    settings
        .layouts
        .use_custom(Area::Design, "Wide graph")
        .unwrap();
    assert_eq!(
        settings
            .layouts
            .layout_for(Area::Design, Arrangement::Expert),
        wider
    );

    settings
        .layouts
        .rename_custom(Area::Design, "Wide graph", "Focus")
        .unwrap();
    assert_eq!(
        settings
            .layouts
            .use_custom(Area::Design, "Wide graph")
            .unwrap_err()
            .code(),
        "EL-WB-026"
    );
    settings
        .layouts
        .save_custom("Other", Area::Design, wide)
        .unwrap();
    assert_eq!(
        settings
            .layouts
            .rename_custom(Area::Design, "Other", "Focus")
            .unwrap_err()
            .code(),
        "EL-WB-025"
    );
    for bad_name in ["", "   ", "tab\tname"] {
        assert_eq!(
            settings
                .layouts
                .save_custom(bad_name, Area::Design, pane(PaneKind::Graph))
                .unwrap_err()
                .code(),
            "EL-WB-025",
            "{bad_name:?}"
        );
    }
    assert!(settings.layouts.remove_custom(Area::Design, "Focus"));
    assert!(!settings.layouts.remove_custom(Area::Design, "Focus"));

    let read = AppSettings::from_json(&settings.to_json().unwrap()).unwrap();
    assert_eq!(read, settings);
}

#[test]
fn a_damaged_layout_in_the_file_is_refused() {
    let mut value = serde_json::to_value(AppSettings::default()).unwrap();
    value["layouts"]["expert"] = json!({
        "design": { "split": { "dir": "vertical", "children": [
            [{ "pane": "graph" }, 0.5], [{ "pane": "graph" }, 0.5]
        ] } }
    });
    let error = AppSettings::from_json(&serde_json::to_vec(&value).unwrap()).unwrap_err();
    assert_eq!(error.code(), "EL-WB-007");
    assert!(
        error.to_string().contains("layouts.expert.design"),
        "{error}"
    );
}

#[test]
fn reset_of_the_layouts_drops_expert_and_custom_layouts() {
    let mut settings = AppSettings::default();
    settings
        .layouts
        .save_custom("Mine", Area::Data, pane(PaneKind::DatasetList))
        .unwrap();
    settings
        .layouts
        .set_expert(Area::Data, pane(PaneKind::DatasetDetail))
        .unwrap();
    settings.reset_to(SettingsSection::Layouts, AppSettings::default());
    assert_eq!(settings.layouts, AppSettings::default().layouts);
}
