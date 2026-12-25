//! The folder about to be taken in: what is not possible with it yet, how much it holds and
//! how much the safety profile allows, its name, its labels and how deep it is looked
//! through. All of it stands there before anything is copied.

use super::{Act, Counted, Draft, Focus, MediaPart, card};
use crate::areas::data::DataArea;
use crate::areas::data::in_front::title_id;
use crate::areas::data::safe_text::own_name;
use crate::areas::data::view::{name_problem, whole};
use crate::dialogs::{profile_key, profiles_up_to};
use crate::{AreaContext, UiTexts};
use easylabs_egui_kit::{
    FieldState, FieldView, Sign, a11y, message_card, page, param_field, primary_button,
    status_line, theme,
};
use easylabs_ir::SafetyProfile;
use easylabs_workbench::{Arrangement, MediaFolder, MediaLabels, ProjectInfo};
use egui::accesskit::Role as A11yRole;
use egui::{ComboBox, ScrollArea, Ui};

/// The depths the form offers besides "all subfolders": none, one, two and three.
const DEPTHS: [usize; 4] = [0, 1, 2, 3];

/// What helps with a folder that is too large, besides spreading its files over several.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    /// The person can choose the profile "Standard", and the folder fits then.
    Standard,
    /// The same, but the files have to be spread over fewer folders even then.
    StandardFewer,
    /// The person can choose the profile "Free", the only one that allows more.
    Free,
    /// "Standard" would be enough, but the project itself asks for less, so that it cannot
    /// be chosen before its file says otherwise.
    ProjectFile,
}

/// What helps with `found` in `project`, if any profile does. The free profile is named only
/// where "Standard" holds already.
fn way(found: &MediaFolder, project: &ProjectInfo) -> Option<Way> {
    let most = SafetyProfile::Standard.max_media_entries() as u64;
    let enough = !found.more && found.entries <= most;
    let offered = profiles_up_to(project.file.safety_profile.wish());
    match project.profile.profile()? {
        SafetyProfile::Learning if offered.contains(&SafetyProfile::Standard) => Some(if enough {
            Way::Standard
        } else {
            Way::StandardFewer
        }),
        SafetyProfile::Learning => enough.then_some(Way::ProjectFile),
        SafetyProfile::Standard if offered.contains(&SafetyProfile::Free) => Some(Way::Free),
        SafetyProfile::Standard | SafetyProfile::Free => None,
    }
}

/// `way` in words, with the entry of the menu of the project as it is called there.
fn way_text(way: Way, texts: &UiTexts) -> String {
    let (key, profile) = match way {
        Way::Standard => ("media.window.raise", SafetyProfile::Standard),
        Way::StandardFewer => ("media.window.raise_fewer", SafetyProfile::Standard),
        Way::Free => ("media.window.raise_free", SafetyProfile::Free),
        Way::ProjectFile => ("media.window.raise_file", SafetyProfile::Standard),
    };
    texts.format(
        key,
        &[
            ("profile", &texts.text(profile_key(profile))),
            ("most", &whole(profile.max_media_entries() as u64, texts)),
            ("button", &texts.text("approve.change_button")),
        ],
    )
}

/// `count`, or "at least" that many where not everything was counted.
fn counted_text(count: u64, found: &MediaFolder, texts: &UiTexts) -> String {
    let count = whole(count, texts);
    if found.more {
        texts.format("media.window.at_least", &[("count", &count)])
    } else {
        count
    }
}

/// Whether the folder fits, in one sentence: what a screen reader hears when it is counted.
pub(super) fn verdict(found: &MediaFolder, texts: &UiTexts) -> String {
    if found.files == 0 {
        return texts.text("media.window.no_files");
    }
    match found.most.filter(|_| !found.fits()) {
        None => texts.text("media.window.fits"),
        Some(most) => texts.format(
            "media.window.too_many",
            &[
                ("entries", &counted_text(found.entries, found, texts)),
                ("most", &whole(most, texts)),
            ],
        ),
    }
}

fn depth_text(depth: Option<usize>, texts: &UiTexts) -> String {
    match depth {
        None => texts.text("media.window.depth_all"),
        Some(0) => texts.text("media.window.depth_none"),
        Some(1) => texts.text("media.window.depth_one"),
        Some(depth) => texts.format("media.window.depth_some", &[("depth", &depth.to_string())]),
    }
}

impl MediaPart {
    /// Draws the form of the folder chosen.
    pub(super) fn form_ui(
        &mut self,
        ui: &mut Ui,
        area: &DataArea,
        ctx: &AreaContext<'_>,
    ) -> Option<Act> {
        let texts = ctx.texts;
        let importing = self.is_importing();
        let idle = self.is_idle();
        let name = self.draft.as_ref()?.name.clone();
        // The import that runs makes its own name appear in the project.
        let problem = if importing {
            None
        } else {
            name_problem(&name, area.is_taken(&name), ctx)
        };
        let focus = self
            .focus
            .take_if(|focus| !importing && matches!(focus, Focus::Name | Focus::OtherFolder));
        let project = ctx.state.project.as_ref().map(|session| &session.info);
        let draft = self.draft.as_mut()?;
        if let (Counted::Known(found), Some(project)) = (&draft.counted, project)
            && found.files > 0
            && !found.fits()
            && way(found, project).is_some_and(|way| way != Way::ProjectFile)
        {
            ctx.meet_limits();
        }
        ScrollArea::vertical()
            .id_salt("data.media.form")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                page::details_title(ui, title_id(), &texts.text("media.window.form_title"));
                status_line(ui, Sign::Attention, &texts.text("media.window.before"));
                page::hint(ui, &texts.text("media.window.before_use"));
                ui.add_space(theme(ui).metrics().gap_m);

                let folder = own_name(&draft.folder);
                let mut act = page::section(
                    ui,
                    "media.folder",
                    &texts.format("media.window.folder", &[("folder", &folder)]),
                    None,
                    |ui| folder_ui(ui, draft, &folder, project, texts),
                );
                page::hint(ui, &texts.text("media.privacy_hint"));
                ui.add_space(theme(ui).metrics().gap_m);
                let expert = ctx.state.arrangement == Arrangement::Expert;
                let set = page::section(
                    ui,
                    "media.settings",
                    &texts.text("media.window.settings"),
                    None,
                    |ui| {
                        ui.add_enabled_ui(!importing, |ui| {
                            let name = focus == Some(Focus::Name);
                            settings_ui(ui, draft, problem.as_deref(), name, expert, texts)
                        })
                        .inner
                    },
                );
                act = act.or(set);
                act = act.or(failure_ui(ui, draft, &folder, texts));
                let reason = if importing {
                    Some("media.window.wait_import")
                } else if problem.is_some() {
                    Some("media.window.wait_name")
                } else if draft.fits() {
                    None
                } else if matches!(draft.counted, Counted::Waiting) {
                    Some("media.window.wait_count")
                } else {
                    Some("media.window.wait_folder")
                };
                let other = focus == Some(Focus::OtherFolder);
                act.or(buttons_ui(ui, idle, importing, reason, other, texts))
            })
            .inner
    }
}

/// The buttons of the form, and why nothing can be taken in if so.
fn buttons_ui(
    ui: &mut Ui,
    idle: bool,
    importing: bool,
    reason: Option<&str>,
    focus_other: bool,
    texts: &UiTexts,
) -> Option<Act> {
    let mut act = None;
    if let Some(reason) = reason {
        status_line(ui, Sign::Hint, &texts.text(reason));
    }
    page::button_row(ui, |ui| {
        let take = texts.text("media.window.import");
        let button = ui
            .add_enabled_ui(idle && reason.is_none(), |ui| primary_button(ui, &take))
            .inner;
        if button.clicked() {
            act = Some(Act::Import);
        }
        ui.add_enabled_ui(!importing, |ui| {
            let other = ui.button(texts.text("media.window.other_folder"));
            if focus_other {
                other.request_focus();
            }
            if other.clicked() {
                act = Some(Act::Choose);
            }
            if ui.button(texts.text("media.window.discard")).clicked() {
                act = Some(Act::CloseForm);
            }
        });
    });
    act
}

/// How much the folder holds and whether that may be taken in.
fn folder_ui(
    ui: &mut Ui,
    draft: &Draft,
    folder: &str,
    project: Option<&ProjectInfo>,
    texts: &UiTexts,
) -> Option<Act> {
    let again = texts.text("media.window.count_again");
    match &draft.counted {
        Counted::Waiting => {
            status_line(ui, Sign::Hint, &texts.text("media.window.counting"));
            None
        }
        Counted::Stopped => {
            status_line(ui, Sign::Attention, &texts.text("media.window.not_counted"));
            ui.button(again).clicked().then_some(Act::Count)
        }
        Counted::Failed(failure) => {
            let title = texts.text("media.window.count_failed");
            let known = [("folder", folder)];
            let content = card(failure, title, &known, texts, vec![again]);
            message_card(ui, &content).map(|_| Act::Count)
        }
        Counted::Known(found) => {
            counted_ui(ui, found, project, texts);
            None
        }
    }
}

/// The numbers of the folder beside the one the safety profile allows, and what to do if it
/// allows too little. The refusal comes first: it is what a person has to see.
fn counted_ui(ui: &mut Ui, found: &MediaFolder, project: Option<&ProjectInfo>, texts: &UiTexts) {
    let fits = found.files > 0 && found.fits();
    let sign = if fits { Sign::Done } else { Sign::Problem };
    status_line(ui, sign, &verdict(found, texts));
    let profile = project
        .and_then(|project| project.profile.profile())
        .map_or_else(String::new, |profile| texts.text(profile_key(profile)));
    match found.most {
        Some(most) if found.files > 0 && !fits => {
            let parts = found.entries.div_ceil(most.max(1)).max(2);
            page::hint(
                ui,
                &texts.format(
                    "media.window.split",
                    &[
                        ("parts", &whole(parts, texts)),
                        ("most", &whole(most, texts)),
                    ],
                ),
            );
            if let Some(way) = project.and_then(|project| way(found, project)) {
                page::hint(ui, &way_text(way, texts));
            }
            page::hint(
                ui,
                &texts.format("media.window.too_many_why", &[("profile", &profile)]),
            );
        }
        _ if fits => page::hint(ui, &texts.text("media.window.fits_hint")),
        _ => {}
    }
    ui.add_space(theme(ui).metrics().gap_s);
    let allowed = found.most.map_or_else(
        || texts.text("media.window.no_limit"),
        |most| whole(most, texts),
    );
    for (name, value) in [
        (
            texts.text("media.window.files"),
            counted_text(found.files, found, texts),
        ),
        (
            texts.text("media.window.entries"),
            counted_text(found.entries, found, texts),
        ),
        (
            texts.format("media.window.allowed", &[("profile", &profile)]),
            allowed,
        ),
    ] {
        page::fact(ui, &name, &value, false);
    }
}

/// The name, the labels and, behind a fold, how deep the folder is looked through.
fn settings_ui(
    ui: &mut Ui,
    draft: &mut Draft,
    problem: Option<&str>,
    focus: bool,
    expert: bool,
    texts: &UiTexts,
) -> Option<Act> {
    let gap = theme(ui).metrics().gap_s;
    let field = param_field(
        ui,
        &mut draft.name,
        &FieldView {
            label: &texts.text("media.window.name"),
            summary: &texts.text("media.window.name_hint"),
            hint: "",
            state: problem.map_or(FieldState::Default, FieldState::Invalid),
        },
    );
    if focus {
        field.response.request_focus();
    }
    ui.add_space(gap);
    let labels = texts.text("media.window.labels");
    let hint = texts.text("media.window.labels_hint");
    a11y::named_scope(ui, A11yRole::RadioGroup, &labels, Some(&hint), |ui| {
        page::hint(ui, &labels);
        ui.radio_value(
            &mut draft.labels,
            MediaLabels::FirstFolder,
            texts.text("media.window.labels_folder"),
        );
        ui.radio_value(
            &mut draft.labels,
            MediaLabels::None,
            texts.text("media.window.labels_none"),
        );
        page::hint(ui, &hint);
    });
    ui.add_space(gap);
    let before = draft.depth;
    page::fold(
        ui,
        "media.advanced",
        &texts.text("media.window.advanced"),
        expert,
        |ui| {
            ComboBox::new("media.depth", texts.text("media.window.depth"))
                .selected_text(depth_text(draft.depth, texts))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut draft.depth, None, depth_text(None, texts));
                    for depth in DEPTHS {
                        let text = depth_text(Some(depth), texts);
                        ui.selectable_value(&mut draft.depth, Some(depth), text);
                    }
                });
            page::hint(ui, &texts.text("media.window.depth_hint"));
        },
    );
    // Another depth looks at another number of files.
    (draft.depth != before).then_some(Act::Count)
}

/// Why the last import of the folder failed. What a stopped import of the same name left can
/// be removed here.
fn failure_ui(ui: &mut Ui, draft: &Draft, folder: &str, texts: &UiTexts) -> Option<Act> {
    let failure = draft.failure.as_ref()?;
    let most = match &draft.counted {
        Counted::Known(found) => found.most.map(|most| whole(most, texts)),
        _ => None,
    };
    let mut known = vec![("folder", folder), ("dataset", draft.name.as_str())];
    if let Some(most) = &most {
        known.push(("limit", most));
    }
    let stopped = failure.code == "EL-DATA-019";
    let mut actions = Vec::new();
    if stopped {
        actions.push(texts.format("media.window.clean", &[("name", &draft.name)]));
    }
    actions.push(texts.text("media.window.close"));
    let title = texts.text("media.window.import_failed");
    let content = card(failure, title, &known, texts, actions);
    let chosen = message_card(ui, &content);
    ui.add_space(theme(ui).metrics().gap_s);
    match chosen? {
        0 if stopped => Some(Act::Clean(vec![draft.name.clone()])),
        _ => Some(Act::CloseImportFailure),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_i18n::Language;
    use easylabs_ir::{EffectiveProfile, Hardware, ProjectFile, ProjectTrust, RequestedProfile};

    /// A project whose file asks for `wish`, approved up to `up_to`.
    fn project(wish: SafetyProfile, up_to: SafetyProfile) -> ProjectInfo {
        let mut file = ProjectFile::new("Demo".to_owned());
        file.safety_profile = RequestedProfile::new(wish);
        ProjectInfo {
            folder: "lab".into(),
            profile: EffectiveProfile::decide(
                file.safety_profile,
                ProjectTrust::Approved { up_to },
            ),
            file,
            limits: up_to.limits(&Hardware { memory_mib: 8_192 }),
            graphs: Vec::new(),
            recipes: Vec::new(),
        }
    }

    fn folder(entries: u64, profile: SafetyProfile) -> MediaFolder {
        MediaFolder {
            files: entries,
            entries,
            more: false,
            most: Some(profile.max_media_entries() as u64),
        }
    }

    #[test]
    fn only_a_way_the_person_can_go_is_named() {
        use SafetyProfile::{Free, Learning, Standard};
        for (entries, wish, up_to, expected) in [
            (3_000, Standard, Learning, Some(Way::Standard)),
            (5_000, Standard, Learning, Some(Way::StandardFewer)),
            // The approval alone changes nothing in a project that asks for less itself.
            (3_000, Learning, Learning, Some(Way::ProjectFile)),
            (5_000, Learning, Learning, None),
            (5_000, Standard, Standard, None),
            (5_000, Free, Standard, Some(Way::Free)),
        ] {
            let found = folder(entries, up_to);
            let project = project(wish, up_to);
            assert_eq!(way(&found, &project), expected, "{entries} {wish:?}");
        }
        // How much there really is was not counted, so nobody can say that it fits.
        let endless = MediaFolder {
            more: true,
            ..folder(3_000, Learning)
        };
        let project = project(Standard, Learning);
        assert_eq!(way(&endless, &project), Some(Way::StandardFewer));
    }

    #[test]
    fn every_way_is_said_in_full_in_both_languages() {
        for language in easylabs_i18n::LANGUAGES {
            let texts = UiTexts::new(language).unwrap();
            let button = texts.text("approve.change_button");
            for way in [
                Way::Standard,
                Way::StandardFewer,
                Way::Free,
                Way::ProjectFile,
            ] {
                let text = way_text(way, &texts);
                assert!(text.contains(&button), "{way:?}: {text}");
                assert!(!text.contains("[missing"), "{way:?}: {text}");
            }
        }
        let german = UiTexts::new(Language::De).unwrap();
        let said = verdict(&folder(5_000, SafetyProfile::Learning), &german);
        assert!(said.contains("5.000") && said.contains("2.000"), "{said}");
    }
}
