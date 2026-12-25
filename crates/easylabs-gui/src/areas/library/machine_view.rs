//! The section "Computer": first the answer whether it can train, then the devices the detection
//! found, with what did not finish and the settings of the area in folds. The details show the
//! recommended device until the person chooses one. Codes, sources and the ids of the devices
//! are for experts. The page says nothing about what a run computes on: the recipe does, in the
//! area Train.

use super::{
    Command, DeviceItem, Library, ViewState,
    machine_reasons::{
        device_name, part_name, reason_text, undetermined_text, usability_word, with_route,
    },
    machine_settings, numbers,
    settings::backend_label,
    shown::visible,
    widgets,
    words::Words,
    work::{Kind, Machine},
};
use easylabs_devices::{
    DeviceRef, DeviceStatus, Memory, Note, ProbeError, ProbeKind, ProbeOutcome, RecommendReason,
    Usability, Verdict,
};
use easylabs_egui_kit::page::fold_header;
use easylabs_egui_kit::{Sign, focus, progress_row, status_line, theme};
use egui::{ScrollArea, Ui};

/// An amount of memory, or "unknown". Experts see where it comes from, too.
pub(crate) fn memory_text(words: &Words<'_>, memory: &Memory, expert: bool) -> String {
    let language = words.language();
    if !expert && let Some(bytes) = memory.bytes() {
        return numbers::size(bytes, language);
    }
    match memory {
        Memory::Measured { bytes } => words.f(
            "memory.measured",
            &[("size", &numbers::size(*bytes, language))],
        ),
        Memory::ReportedByDriver { bytes } => words.f(
            "memory.by_driver",
            &[("size", &numbers::size(*bytes, language))],
        ),
        Memory::ReportedBySystem { bytes } => words.f(
            "memory.by_system",
            &[("size", &numbers::size(*bytes, language))],
        ),
        Memory::Unknown => words.t("memory.unknown"),
    }
}

/// A device that cannot be used is no fault of the computer: the sign is that of a hint.
fn sign_of(usability: Usability) -> Sign {
    match usability {
        Usability::Yes => Sign::Done,
        Usability::Limited => Sign::Attention,
        Usability::No => Sign::Hint,
    }
}

/// The list part of the section. Experts find the folds open.
pub(crate) fn list(
    ui: &mut Ui,
    library: &mut Library,
    words: &Words<'_>,
    commands: &mut Vec<Command>,
    expert: bool,
) {
    let detecting = library.runs(|kind| *kind == Kind::Detect);
    // Once the computer is known, the answer comes first and looking again after it.
    let known = library.machine.is_some() && !detecting;
    if detecting {
        let running = library
            .running
            .iter()
            .find(|running| running.kind == Kind::Detect);
        let label = words.f(
            "machine.detecting_limit",
            &[("seconds", &library.settings.detect_seconds.to_string())],
        );
        if progress_row(ui, &label, None, true)
            && let Some(running) = running
        {
            if focus::by_keyboard(ui.ctx()) {
                library.view.detect_pressed = ui.memory(|memory| memory.focused());
            }
            commands.push(Command::Cancel(running.handle.id()));
        }
    } else if !known {
        detect_again(ui, &mut library.view, words, commands);
    }
    if let Some(failure) = &library.machine_failure {
        widgets::failure_card(ui, words, words.t("machine.failed"), failure);
    }
    let Some(machine) = library.machine.clone() else {
        if !detecting {
            widgets::quiet(ui, &words.t("machine.not_detected"));
        }
        settings_fold(ui, library, words, commands, expert);
        return;
    };
    recommendation(ui, &machine, words, expert);
    widgets::subheading(ui, &words.t("machine.devices"));
    let shown = shown_device(library, &machine);
    for (item, label) in device_rows(&machine, words, expert) {
        let row = ui.selectable_label(shown == item, label);
        if row.clicked() {
            library.view.device = Some(item);
            widgets::show_details(ui, &row, library.own_blocks.in_tabs, commands);
        }
    }
    undetermined_part(ui, &machine, words, expert);
    probes_part(ui, &machine, words, expert);
    if known {
        detect_again(ui, &mut library.view, words, commands);
    }
    settings_fold(ui, library, words, commands, expert);
}

/// Every device of `machine` with its line in the list.
fn device_rows(machine: &Machine, words: &Words<'_>, expert: bool) -> Vec<(DeviceItem, String)> {
    let inventory = &machine.inventory;
    let total = memory_text(words, &inventory.memory.total, expert);
    let mut rows = vec![
        (
            DeviceItem::Processor,
            device_row(words, machine, &DeviceRef::Processor, expert),
        ),
        (
            DeviceItem::Memory,
            words.f("machine.memory_row", &[("total", &total)]),
        ),
    ];
    for device in &inventory.graphics {
        let id = device.id.clone();
        let mut row = device_row(words, machine, &DeviceRef::Graphics { id }, expert);
        if !device.may_be_same_as.is_empty() {
            let others = super::machine_reasons::same_card_names(words, inventory, device, expert);
            row = words.f(
                "machine.maybe_same_row",
                &[("row", &row), ("others", &others)],
            );
        }
        rows.push((DeviceItem::Graphics(device.id.clone()), row));
    }
    for device in &inventory.accelerators {
        let id = device.id.clone();
        let row = device_row(words, machine, &DeviceRef::Accelerator { id }, expert);
        rows.push((DeviceItem::Accelerator(device.id.clone()), row));
    }
    rows
}

/// The device whose details are shown: the one the person chose, as long as it is there, else the
/// recommended one.
fn shown_device(library: &Library, machine: &Machine) -> DeviceItem {
    let inventory = &machine.inventory;
    let is_there = |item: &&DeviceItem| match item {
        DeviceItem::Processor | DeviceItem::Memory => true,
        DeviceItem::Graphics(id) => inventory.graphics_device(id).is_some(),
        DeviceItem::Accelerator(id) => inventory.accelerator(id).is_some(),
    };
    if let Some(chosen) = library.view.device.as_ref().filter(is_there) {
        return chosen.clone();
    }
    match &machine.assessment.recommendation.device {
        DeviceRef::Processor => DeviceItem::Processor,
        DeviceRef::Graphics { id } => DeviceItem::Graphics(id.clone()),
        DeviceRef::Accelerator { id } => DeviceItem::Accelerator(id.clone()),
    }
}

/// The button that detects the computer again. It is gone while that goes on; whoever pressed it
/// with the keyboard has the keyboard there again afterwards, unless they went on elsewhere.
fn detect_again(ui: &mut Ui, view: &mut ViewState, words: &Words<'_>, commands: &mut Vec<Command>) {
    let button = ui.button(words.t("machine.detect_again"));
    if let Some(pressed) = view.detect_pressed.take() {
        let now = ui.memory(|memory| memory.focused());
        if focus::by_keyboard(ui.ctx()) && now.is_none_or(|id| id == pressed) {
            button.request_focus();
        }
    }
    if button.clicked() {
        view.detect_pressed = button.has_focus().then_some(button.id);
        commands.push(Command::Detect);
    }
}

/// The settings of the area in a fold, which stays open while the question about Free is.
fn settings_fold(
    ui: &mut Ui,
    library: &mut Library,
    words: &Words<'_>,
    commands: &mut Vec<Command>,
    expert: bool,
) {
    ui.add_space(theme(ui).metrics().gap_s);
    fold_header(ui, words.t("settings.title"))
        .id_salt("easylabs.library.settings")
        .default_open(expert)
        .open(library.view.wants_free.then_some(true))
        .show(ui, |ui| {
            machine_settings::show(ui, library, words, commands)
        });
}

/// The parts of the computer the detection could not look at, below the list of devices:
/// what is missing there is unknown, not absent. One line names them all; experts see what that
/// means for each, with its code.
fn undetermined_part(ui: &mut Ui, machine: &Machine, words: &Words<'_>, expert: bool) {
    let undetermined = &machine.inventory.undetermined;
    if !expert {
        let mut parts: Vec<String> = Vec::new();
        for entry in undetermined {
            let part = part_name(words, entry.part);
            if !parts.contains(&part) {
                parts.push(part);
            }
        }
        if !parts.is_empty() {
            let line = words.f("machine.unread", &[("parts", &parts.join(", "))]);
            widgets::marked(ui, &line, Sign::Attention);
        }
        return;
    }
    for entry in undetermined {
        widgets::marked(
            ui,
            &words.f(
                "reason.with_code",
                &[
                    ("text", &undetermined_text(words, entry.part)),
                    ("code", entry.code()),
                ],
            ),
            Sign::Attention,
        );
    }
}

/// One line of the list for a device: its name, and whether it can be used.
fn device_row(words: &Words<'_>, machine: &Machine, device: &DeviceRef, expert: bool) -> String {
    let verdict = machine.assessment.verdict(device);
    let usable = words.t(match verdict.map(|verdict| verdict.usability) {
        Some(Usability::Yes) => "usable.yes",
        Some(Usability::Limited) => "usable.limited",
        Some(Usability::No) => "usable.no",
        None => "usable.unknown",
    });
    let name = device_name(words, &machine.inventory, device, expert);
    words.f(
        "machine.device_row",
        &[("name", &name), ("verdict", &usable)],
    )
}

/// The answer first: the computer can train, and what makes larger models faster. Where the
/// search for a graphics card did not finish, it says what helps. Then where the device of a run
/// is chosen, if there is a choice. Experts see why this device is recommended.
fn recommendation(ui: &mut Ui, machine: &Machine, words: &Words<'_>, expert: bool) {
    let recommendation = &machine.assessment.recommendation;
    let graphics = match &recommendation.device {
        DeviceRef::Graphics { id } => machine.inventory.graphics_device(id),
        _ => None,
    };
    let answer = match graphics {
        Some(device) => words.f(
            "machine.verdict_graphics",
            &[("name", &visible(&device.name, false))],
        ),
        None => words.t("machine.verdict_processor"),
    };
    status_line(ui, Sign::Done, &answer);
    let unchecked = machine
        .assessment
        .problems
        .iter()
        .any(|problem| matches!(problem.probe, ProbeKind::Graphics { .. }));
    if graphics.is_none() && unchecked {
        let button = words.t("machine.detect_again");
        let hint = words.f("machine.graphics_unchecked", &[("button", &button)]);
        status_line(ui, Sign::Attention, &hint);
    }
    if expert {
        recommended_part(ui, machine, words);
    }
    if expert || graphics.is_some() {
        widgets::quiet(ui, &words.t("machine.device_of_a_run"));
    }
}

/// The recommended device, with the interface it is reached through and the reason.
fn recommended_part(ui: &mut Ui, machine: &Machine, words: &Words<'_>) {
    let recommendation = &machine.assessment.recommendation;
    let because = words.t(match recommendation.because {
        RecommendReason::Preferred { preference } => match preference {
            easylabs_devices::Preference::DiscreteGpu => "recommend.discrete",
            easylabs_devices::Preference::IntegratedGpu => "recommend.integrated",
            easylabs_devices::Preference::VirtualGpu => "recommend.virtual",
            easylabs_devices::Preference::Processor => "recommend.fallback",
        },
        RecommendReason::ProcessorFallback => "recommend.fallback",
    });
    let name = device_name(words, &machine.inventory, &recommendation.device, true);
    let name = with_route(words, &name, recommendation.backend);
    widgets::fact(
        ui,
        &words.t("machine.recommended"),
        &words.f(
            "machine.device_with_route",
            &[("name", &name), ("because", &because)],
        ),
    );
}

/// The checks that did not finish, in a fold that starts open for experts.
fn probes_part(ui: &mut Ui, machine: &Machine, words: &Words<'_>, expert: bool) {
    if machine.assessment.problems.is_empty() {
        return;
    }
    fold_header(ui, words.t("machine.probe_problems"))
        .id_salt("easylabs.library.probes")
        .default_open(expert)
        .show(ui, |ui| probe_lines(ui, machine, words));
}

fn probe_lines(ui: &mut Ui, machine: &Machine, words: &Words<'_>) {
    for problem in &machine.assessment.problems {
        let outcome = match &problem.outcome {
            ProbeOutcome::Failed { error } => {
                let said = words.explain(error.code(), &values_of(error));
                words.f(
                    "probe.failed",
                    &[
                        ("code", error.code()),
                        ("what", &said.what),
                        ("fix", &said.fix),
                    ],
                )
            }
            ProbeOutcome::TimedOut { limit_ms } => words.f(
                "probe.timed_out",
                &[("ms", &numbers::grouped(*limit_ms, words.language()))],
            ),
            ProbeOutcome::Panicked => words.t("probe.panicked"),
            ProbeOutcome::Completed { .. } => continue,
        };
        widgets::marked(
            ui,
            &words.f(
                "probe.line",
                &[
                    (
                        "probe",
                        &super::machine_reasons::probe_name(words, &problem.probe),
                    ),
                    ("outcome", &outcome),
                    ("code", problem.code()),
                ],
            ),
            Sign::Attention,
        );
        if let ProbeOutcome::Failed { error } = &problem.outcome {
            widgets::quiet(ui, &visible(&error.to_string(), false));
        }
    }
}

/// The values that the explanation of `error` names.
fn values_of(error: &ProbeError) -> Vec<(&str, &str)> {
    match error {
        ProbeError::Start { program, .. } | ProbeError::Deadline { program } => {
            vec![("program", program.as_str())]
        }
        ProbeError::Exit {
            program, status, ..
        } => vec![("program", program.as_str()), ("status", status.as_str())],
        ProbeError::File { file, .. } => vec![("file", file.as_str())],
        _ => Vec::new(),
    }
}

/// The detail pane of the section.
pub(crate) fn show(ui: &mut Ui, library: &Library, words: &Words<'_>) {
    let expert = library.models.view.expert;
    let machine = library.machine.as_ref();
    let item = machine.map(|machine| shown_device(library, machine));
    ScrollArea::vertical()
        // Each device starts at its top.
        .id_salt(("easylabs.library.device", format!("{item:?}")))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let (Some(machine), Some(item)) = (machine, &item) else {
                easylabs_egui_kit::state_view(
                    ui,
                    easylabs_egui_kit::ViewState::Empty {
                        title: &words.t("device.none_title"),
                        hint: &words.t("device.none_hint"),
                        action: None,
                    },
                );
                return;
            };
            super::machine_detail::show(ui, machine, item, words, expert);
        });
}

/// Whether EasyLabs can compute on a device, and why not or not fully; for experts with codes.
/// Nobody should have to open a fold to learn that such a card was never tried; experts read it
/// there for each interface.
pub(crate) fn verdict_part(ui: &mut Ui, verdict: &Verdict, words: &Words<'_>, expert: bool) {
    let answer = words.t(match verdict.usability {
        Usability::Yes => "device.can",
        Usability::Limited => "device.can_limited",
        Usability::No => "device.cannot",
    });
    widgets::marked(ui, &answer, sign_of(verdict.usability));
    for reason in &verdict.reasons {
        ui.label(reason_text(words, reason, expert));
    }
    let untried = verdict.routes.iter().any(|route| {
        verdict.best_backend == Some(route.backend)
            && (route.notes.iter())
                .any(|note| matches!(note, Note::NotVerifiedOnSuchHardware { .. }))
    });
    if untried && !expert {
        ui.label(words.t("device.untried"));
    }
}

/// The same for each interface the device is reached through.
pub(crate) fn routes_part(ui: &mut Ui, verdict: &Verdict, words: &Words<'_>) {
    for route in &verdict.routes {
        let line = words.f(
            "device.route",
            &[
                ("route", backend_label(route.backend)),
                ("verdict", &usability_word(words, route.usability)),
            ],
        );
        widgets::marked(ui, &line, sign_of(route.usability));
        for reason in &route.reasons {
            ui.label(reason_text(words, reason, true));
        }
        for note in &route.notes {
            widgets::quiet(ui, &super::machine_reasons::note_text(words, note));
        }
    }
}

/// What the operating system says about an accelerator.
pub(crate) fn status_text(words: &Words<'_>, status: &DeviceStatus) -> String {
    match status {
        DeviceStatus::Working => words.t("device.status_working"),
        DeviceStatus::Problem { code } => {
            words.f("device.status_problem", &[("code", &code.to_string())])
        }
        DeviceStatus::Unknown => words.t("device.status_unknown"),
    }
}
