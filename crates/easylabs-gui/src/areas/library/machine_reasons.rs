//! The words for what the detection found: names of devices, verdicts, reasons and notes,
//! each reason with its code.

use super::{settings::backend_label, shown::visible, words::Words};
use easylabs_devices::{
    BlockReason, DeviceRef, Inventory, LimitReason, Note, ProbeKind, Reason, SoftwareRule,
    SystemPart, Usability,
};

/// "yes", "limited" or "no".
pub(crate) fn usability_word(words: &Words<'_>, usability: Usability) -> String {
    words.t(match usability {
        Usability::Yes => "verdict.yes",
        Usability::Limited => "verdict.limited",
        Usability::No => "verdict.no",
    })
}

/// The name of a device for people, as its driver reports it; experts see its id before it.
pub(crate) fn device_name(
    words: &Words<'_>,
    inventory: &Inventory,
    device: &DeviceRef,
    expert: bool,
) -> String {
    let (id, name, with_id) = match device {
        DeviceRef::Processor => {
            return match &inventory.cpu.name {
                Some(name) => words.f("device.processor_named", &[("name", &visible(name, false))]),
                None => words.t("device.processor"),
            };
        }
        DeviceRef::Graphics { id } => {
            let device = inventory.graphics_device(id);
            (
                id,
                device.map(|device| &device.name),
                "device.graphics_named",
            )
        }
        DeviceRef::Accelerator { id } => {
            let device = inventory.accelerator(id);
            (
                id,
                device.map(|device| &device.name),
                "device.accelerator_named",
            )
        }
    };
    let name = name.map_or_else(|| words.t("value.unknown"), |name| visible(name, false));
    if expert {
        words.f(with_id, &[("id", id), ("name", &name)])
    } else {
        name
    }
}

/// The names of the graphics adapters that the detection could not tell apart from
/// `device`: it may have seen one card twice.
pub(crate) fn same_card_names(
    words: &Words<'_>,
    inventory: &Inventory,
    device: &easylabs_devices::GraphicsDevice,
    expert: bool,
) -> String {
    let name = |id: &String| {
        let other = DeviceRef::Graphics { id: id.clone() };
        device_name(words, inventory, &other, expert)
    };
    let names: Vec<String> = device.may_be_same_as.iter().map(name).collect();
    names.join(", ")
}

/// The name of a device, with the interface it is reached through if there is one.
pub(crate) fn with_route(
    words: &Words<'_>,
    name: &str,
    backend: Option<easylabs_devices::Backend>,
) -> String {
    match backend {
        Some(backend) => words.f(
            "device.name_route",
            &[("name", name), ("route", backend_label(backend))],
        ),
        None => name.to_owned(),
    }
}

/// One reason of a verdict, `with_code` for experts.
pub(crate) fn reason_text(words: &Words<'_>, reason: &Reason, with_code: bool) -> String {
    let text = match reason {
        Reason::RouteBlocked { backend, os, why } => words.f(
            match why {
                BlockReason::WrongResultsObserved => "reason.blocked_wrong_results",
                BlockReason::NotUsedByEngine => "reason.blocked_not_used",
            },
            &[("route", backend_label(*backend)), ("os", &os.to_string())],
        ),
        Reason::RouteNotListed { backend, os } => words.f(
            "reason.not_listed",
            &[("route", backend_label(*backend)), ("os", &os.to_string())],
        ),
        Reason::RouteLimited { backend, why } => words.f(
            match why {
                LimitReason::Fallback => "reason.limited_fallback",
            },
            &[("route", backend_label(*backend))],
        ),
        Reason::SoftwareAdapter { rule } => words.t(match rule {
            SoftwareRule::TestsOnly => "reason.software_tests_only",
            SoftwareRule::Refused => "reason.software_refused",
        }),
        Reason::NoComputeShaders { backend } => words.f(
            "reason.no_compute_shaders",
            &[("route", backend_label(*backend))],
        ),
        Reason::TooFewStorageBuffers {
            backend,
            found,
            needed,
        } => words.f(
            "reason.too_few_buffers",
            &[
                ("route", backend_label(*backend)),
                ("found", &found.to_string()),
                ("needed", &needed.to_string()),
            ],
        ),
        Reason::TooFewComputeInvocations {
            backend,
            found,
            needed,
        } => words.f(
            "reason.too_few_invocations",
            &[
                ("route", backend_label(*backend)),
                ("found", &found.to_string()),
                ("needed", &needed.to_string()),
            ],
        ),
        Reason::NoComputePath => words.t("reason.no_compute_path"),
        Reason::DeviceProblem { code } => {
            words.f("reason.device_problem", &[("code", &code.to_string())])
        }
        Reason::UnknownSystem => words.t("reason.unknown_system"),
        Reason::NotReachedByInterface => words.t("reason.not_reached"),
    };
    if !with_code {
        return text;
    }
    words.f(
        "reason.with_code",
        &[("text", &text), ("code", reason.code())],
    )
}

/// A note that does not change a verdict, with its code.
pub(crate) fn note_text(words: &Words<'_>, note: &Note) -> String {
    let text = match note {
        Note::NotVerifiedOnSuchHardware { backend, .. } => {
            words.f("note.not_verified", &[("route", backend_label(*backend))])
        }
    };
    words.f(
        "reason.with_code",
        &[("text", &text), ("code", note.code())],
    )
}

/// What the detection could not look at, and what that means for the list of devices.
pub(crate) fn undetermined_text(words: &Words<'_>, part: SystemPart) -> String {
    words.t(match part {
        SystemPart::MainMemory => "undetermined.memory",
        SystemPart::Processor => "undetermined.processor",
        SystemPart::Accelerators => "undetermined.accelerators",
        SystemPart::GraphicsListing => "undetermined.graphics",
    })
}

/// What a part of the computer is called.
pub(crate) fn part_name(words: &Words<'_>, part: SystemPart) -> String {
    words.t(match part {
        SystemPart::MainMemory => "part.memory",
        SystemPart::Processor => "part.processor",
        SystemPart::Accelerators => "part.accelerators",
        SystemPart::GraphicsListing => "part.graphics",
    })
}

/// The name of a probe.
pub(crate) fn probe_name(words: &Words<'_>, probe: &ProbeKind) -> String {
    match probe {
        ProbeKind::Processor => words.t("probe.processor"),
        ProbeKind::System => words.t("probe.system"),
        ProbeKind::Graphics { backend } => {
            words.f("probe.graphics", &[("route", backend_label(*backend))])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::UiTexts;
    use easylabs_i18n::Language;

    #[test]
    fn a_card_no_interface_reaches_is_said_in_words_and_to_experts_with_its_code() {
        for language in [Language::En, Language::De] {
            let window = UiTexts::new(language).unwrap();
            let words = Words::new(&window).unwrap();
            let reason = &Reason::NotReachedByInterface;
            let text = reason_text(&words, reason, true);
            assert!(text.ends_with("(EL-DEVICES-212)"), "{text}");
            assert_eq!(
                text,
                format!("{} (EL-DEVICES-212)", reason_text(&words, reason, false))
            );
            assert!(
                !text.contains("reason."),
                "the key instead of a text: {text}"
            );
        }
    }
}
