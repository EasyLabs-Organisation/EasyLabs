//! The state of the window without a window, and the undo list of forms.

use easylabs_ir::{
    EffectiveProfile, Hardware, Limits, ProjectFile, ProjectTrust, RequestedProfile, SafetyProfile,
};
use easylabs_workbench::{
    AppState, Area, AreaContent, Arrangement, Dialog, Milestone, ProjectInfo, ProjectSession,
    SettingsSection, SnapshotHistory,
};
use std::{collections::BTreeSet, path::PathBuf};

fn limits() -> Limits {
    SafetyProfile::Learning.limits(&Hardware { memory_mib: 16_384 })
}

/// The profile in effect for a project made in the window with the Learning profile.
fn profile() -> EffectiveProfile {
    EffectiveProfile::decide(
        RequestedProfile::new(SafetyProfile::Learning),
        ProjectTrust::Approved {
            up_to: SafetyProfile::Learning,
        },
    )
}

fn session() -> ProjectSession {
    ProjectSession::new(ProjectInfo {
        folder: PathBuf::from("tiny"),
        file: ProjectFile::new("tiny"),
        profile: profile(),
        limits: limits(),
        graphs: vec!["graphs/main.json".to_owned()],
        recipes: vec!["recipes/train.json".to_owned()],
    })
}

#[test]
fn without_a_project_only_start_and_library_have_content() {
    let state = AppState::new(Arrangement::Simple);
    assert_eq!(state.area, Area::Start);
    for area in Area::ALL {
        let expected = match area {
            Area::Start | Area::Library => AreaContent::Ready,
            _ => AreaContent::NeedsProject,
        };
        assert_eq!(state.content_of(area), expected, "{area:?}");
    }
}

#[test]
fn with_a_project_every_area_has_content() {
    let mut state = AppState::new(Arrangement::Expert);
    state.open_project(session());
    for area in Area::ALL {
        assert_eq!(state.content_of(area), AreaContent::Ready, "{area:?}");
    }
    let closed = state.close_project().unwrap();
    assert_eq!(closed.info.folder, PathBuf::from("tiny"));
    assert_eq!(state.content_of(Area::Train), AreaContent::NeedsProject);
}

#[test]
fn a_new_project_starts_without_unsaved_changes_and_on_its_first_graph() {
    let session = session();
    assert!(!session.unsaved);
    assert_eq!(session.graph.as_deref(), Some("graphs/main.json"));
}

#[test]
fn areas_are_reached_in_any_order() {
    let mut state = AppState::new(Arrangement::Simple);
    for area in Area::ALL.into_iter().rev() {
        state.go_to(area);
        assert_eq!(state.area, area);
    }
}

#[test]
fn try_it_opens_from_every_area_once_a_project_is_open() {
    let mut state = AppState::new(Arrangement::Simple);
    for area in Area::ALL {
        state.go_to(area);
        assert!(!state.open_try_out(), "{area:?}");
        assert!(!state.try_out_open, "{area:?}");
    }
    state.open_project(session());
    for area in Area::ALL {
        state.go_to(area);
        state.try_out_open = false;
        assert!(state.open_try_out(), "{area:?}");
        assert!(state.try_out_open, "{area:?}");
    }
}

#[test]
fn dialogs_stack_without_doubles() {
    let mut state = AppState::new(Arrangement::Simple);
    assert_eq!(state.top_dialog(), None);
    state.open_dialog(Dialog::FirstStart);
    state.open_dialog(Dialog::Settings(SettingsSection::Appearance));
    state.open_dialog(Dialog::FirstStart);
    assert_eq!(
        state.dialogs,
        [
            Dialog::Settings(SettingsSection::Appearance),
            Dialog::FirstStart
        ],
        "opening a dialog again brings it to the top"
    );
    assert_eq!(state.close_top_dialog(), Some(Dialog::FirstStart));
    assert_eq!(
        state.top_dialog(),
        Some(&Dialog::Settings(SettingsSection::Appearance))
    );
    assert!(state.close_dialog(&Dialog::Settings(SettingsSection::Appearance)));
    assert!(!state.close_dialog(&Dialog::Settings(SettingsSection::Appearance)));
    assert_eq!(state.close_top_dialog(), None);
}

#[test]
fn closing_with_unsaved_changes_asks_first() {
    let mut state = AppState::new(Arrangement::Simple);
    assert!(state.request_close(), "nothing to lose: close at once");
    let mut project = session();
    project.unsaved = true;
    state.open_project(project);
    assert!(!state.request_close());
    assert_eq!(state.top_dialog(), Some(&Dialog::UnsavedChanges));
}

#[test]
fn a_snapshot_history_undoes_and_redoes() {
    let mut history = SnapshotHistory::new(100);
    assert!(!history.can_undo());
    history.commit(1, 2, None);
    history.commit(2, 3, None);
    assert_eq!(history.undo(), Some(2));
    assert_eq!(history.undo(), Some(1));
    assert_eq!(history.undo(), None);
    assert_eq!(history.redo(), Some(2));
    assert_eq!(history.redo(), Some(3));
    assert_eq!(history.redo(), None);
}

#[test]
fn a_change_that_changes_nothing_is_not_a_step() {
    let mut history = SnapshotHistory::new(100);
    history.commit("a", "a", None);
    assert!(!history.can_undo());
}

#[test]
fn edits_with_the_same_key_are_one_step() {
    let mut history = SnapshotHistory::new(100);
    history.commit(String::new(), "1".to_owned(), Some(7));
    history.commit("1".to_owned(), "12".to_owned(), Some(7));
    history.commit("12".to_owned(), "123".to_owned(), Some(7));
    history.commit("123".to_owned(), "1234".to_owned(), Some(8));
    assert_eq!(history.undo(), Some("123".to_owned()));
    assert_eq!(history.undo(), Some(String::new()));
    assert!(!history.can_undo());
}

#[test]
fn merged_edits_that_return_to_the_start_leave_no_step() {
    let mut history = SnapshotHistory::new(100);
    history.commit(1, 2, Some(1));
    history.commit(2, 1, Some(1));
    assert!(!history.can_undo());
}

#[test]
fn a_new_change_drops_what_could_be_redone() {
    let mut history = SnapshotHistory::new(100);
    history.commit(1, 2, None);
    history.undo();
    assert!(history.can_redo());
    history.commit(1, 5, None);
    assert!(!history.can_redo());
    assert_eq!(history.undo(), Some(1));
}

#[test]
fn the_oldest_steps_go_when_the_list_is_full() {
    let mut history = SnapshotHistory::new(2);
    history.commit(0, 1, None);
    history.commit(1, 2, None);
    history.commit(2, 3, None);
    assert_eq!(history.len(), 2);
    assert_eq!(history.undo(), Some(2));
    assert_eq!(history.undo(), Some(1));
    assert_eq!(history.undo(), None);
}

#[test]
fn a_merge_after_an_undo_does_not_join_the_undone_step() {
    let mut history = SnapshotHistory::new(10);
    history.commit(0, 1, Some(3));
    history.undo();
    history.commit(0, 9, Some(3));
    assert_eq!(history.undo(), Some(0));
    assert!(!history.can_undo());

    let mut history = SnapshotHistory::new(10);
    history.commit(0, 1, Some(1));
    history.commit(1, 2, Some(2));
    assert_eq!(history.undo(), Some(1));
    history.commit(1, 5, Some(1));
    assert_eq!(
        history.len(),
        2,
        "the step below the undone one stays apart"
    );
    assert_eq!(history.undo(), Some(1));
    assert_eq!(history.undo(), Some(0));
}

#[test]
fn what_a_person_got_done_is_remembered_across_projects() {
    let mut state = AppState::new(Arrangement::Simple);
    assert!(state.milestones.is_empty());
    state.reach(Milestone::ExportedARun);
    state.reach(Milestone::ExportedARun);
    state.close_project();
    assert_eq!(state.milestones.len(), 1);
    let names: BTreeSet<&str> = Milestone::ALL.iter().map(|known| known.name()).collect();
    assert_eq!(names.len(), Milestone::ALL.len(), "two share a name");
}
