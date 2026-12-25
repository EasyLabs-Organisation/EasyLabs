//! The detail pane of one device of the computer: whether EasyLabs can compute on it, then what
//! matters about it, and the rest in a fold that experts find open. What nobody reported stands
//! there as unknown.

use super::{
    DeviceItem,
    machine_reasons::{device_name, same_card_names},
    machine_view::{memory_text, routes_part, status_text, verdict_part},
    settings::backend_label,
    shown::visible,
    widgets,
    words::Words,
    work::Machine,
};
use easylabs_devices::{Cpu, DeviceRef, GraphicsKind, Inventory, SystemMemory, Vendor};
use easylabs_egui_kit::page;
use egui::Ui;

fn or_unknown(words: &Words<'_>, value: Option<String>) -> String {
    value.unwrap_or_else(|| words.t("value.unknown"))
}

fn number(words: &Words<'_>, value: Option<u32>) -> String {
    or_unknown(words, value.map(|value| value.to_string()))
}

fn kind_text(words: &Words<'_>, kind: GraphicsKind) -> String {
    words.t(match kind {
        GraphicsKind::Discrete => "graphics.discrete",
        GraphicsKind::Integrated => "graphics.integrated",
        GraphicsKind::Virtual => "graphics.virtual",
        GraphicsKind::Software => "graphics.software",
        GraphicsKind::Other => "graphics.other",
    })
}

fn vendor_text(words: &Words<'_>, vendor: Vendor) -> String {
    match vendor {
        Vendor::Nvidia => "NVIDIA".to_owned(),
        Vendor::Amd => "AMD".to_owned(),
        Vendor::Intel => "Intel".to_owned(),
        Vendor::Apple => "Apple".to_owned(),
        Vendor::Qualcomm => "Qualcomm".to_owned(),
        Vendor::Arm => "Arm".to_owned(),
        Vendor::Microsoft => "Microsoft".to_owned(),
        Vendor::Mesa => "Mesa".to_owned(),
        Vendor::Other => words.t("value.other_vendor"),
    }
}

/// Draws the detail of `item`.
pub(crate) fn show(
    ui: &mut Ui,
    machine: &Machine,
    item: &DeviceItem,
    words: &Words<'_>,
    expert: bool,
) {
    let inventory = &machine.inventory;
    let reference = match item {
        DeviceItem::Processor => DeviceRef::Processor,
        DeviceItem::Memory => {
            let SystemMemory { total, available } = &inventory.memory;
            widgets::details_title(ui, &words.t("device.main_memory"));
            for (name, amount) in [
                ("device.memory_total", total),
                ("device.memory_available", available),
            ] {
                widgets::fact(ui, &words.t(name), &memory_text(words, amount, expert));
            }
            return;
        }
        DeviceItem::Graphics(id) => DeviceRef::Graphics { id: id.clone() },
        DeviceItem::Accelerator(id) => DeviceRef::Accelerator { id: id.clone() },
    };
    widgets::details_title(ui, &device_name(words, inventory, &reference, expert));
    let verdict = machine.assessment.verdict(&reference);
    if let Some(verdict) = verdict {
        verdict_part(ui, verdict, words, expert);
    }
    facts(ui, inventory, &reference, words, expert);
    page::fold(
        ui,
        "easylabs.library.device.more",
        &words.t("device.more"),
        expert,
        |ui| {
            more_facts(ui, inventory, &reference, words);
            if let Some(verdict) = verdict {
                routes_part(ui, verdict, words);
            }
        },
    );
}

/// What matters about `device` for a training.
fn facts(ui: &mut Ui, inventory: &Inventory, device: &DeviceRef, words: &Words<'_>, expert: bool) {
    match device {
        DeviceRef::Processor => {
            let cores = number(words, inventory.cpu.physical_cores);
            widgets::fact(ui, &words.t("device.cores"), &cores);
        }
        DeviceRef::Graphics { id } => {
            let Some(device) = inventory.graphics_device(id) else {
                return;
            };
            widgets::fact(ui, &words.t("device.kind"), &kind_text(words, device.kind));
            let memory = memory_text(words, &device.memory, expert);
            widgets::fact(ui, &words.t("device.memory"), &memory);
            if !device.may_be_same_as.is_empty() {
                let others = same_card_names(words, inventory, device, expert);
                widgets::marked(
                    ui,
                    &words.f("device.maybe_same", &[("others", &others)]),
                    easylabs_egui_kit::Sign::Attention,
                );
                widgets::quiet(ui, &words.t("device.maybe_same_hint"));
            }
        }
        DeviceRef::Accelerator { .. } => {
            widgets::fact(ui, &words.t("device.kind"), &words.t("device.npu"));
        }
    }
}

/// What else is known about `device`: its maker, what a processor can do, the drivers of a card.
fn more_facts(ui: &mut Ui, inventory: &Inventory, device: &DeviceRef, words: &Words<'_>) {
    match device {
        DeviceRef::Processor => processor_facts(ui, &inventory.cpu, words),
        DeviceRef::Graphics { id } => {
            let Some(device) = inventory.graphics_device(id) else {
                return;
            };
            let vendor = vendor_text(words, device.vendor);
            widgets::fact(ui, &words.t("device.vendor"), &vendor);
            let routes: Vec<String> = device
                .routes
                .iter()
                .map(|route| {
                    words.f(
                        "device.route_driver",
                        &[
                            ("route", backend_label(route.backend)),
                            ("driver", &visible(&route.driver, false)),
                            ("info", &visible(&route.driver_info, false)),
                        ],
                    )
                })
                .collect();
            if !routes.is_empty() {
                widgets::fact(ui, &words.t("device.routes"), &routes.join("; "));
            }
        }
        DeviceRef::Accelerator { id } => {
            let Some(device) = inventory.accelerator(id) else {
                return;
            };
            let vendor = vendor_text(words, device.vendor);
            widgets::fact(ui, &words.t("device.vendor"), &vendor);
            let status = status_text(words, &device.status);
            widgets::fact(ui, &words.t("device.status"), &status);
        }
    }
}

fn processor_facts(ui: &mut Ui, cpu: &Cpu, words: &Words<'_>) {
    let shown = |text: Option<&str>| or_unknown(words, text.map(|text| visible(text, false)));
    let sets = &cpu.instruction_sets;
    let present = if sets.checked.is_empty() {
        words.t("value.unknown")
    } else if sets.present.is_empty() {
        words.t("device.none_of_checked")
    } else {
        sets.present.join(", ")
    };
    for (name, value) in [
        ("device.name", shown(cpu.name.as_deref())),
        ("device.vendor", shown(cpu.vendor.as_deref())),
        ("device.logical", number(words, cpu.logical_processors)),
        ("device.threads", number(words, cpu.available_threads)),
        ("device.instruction_sets", present),
    ] {
        widgets::fact(ui, &words.t(name), &value);
    }
    if !sets.checked.is_empty() {
        let checked = sets.checked.join(", ");
        widgets::quiet(ui, &words.f("device.checked_sets", &[("sets", &checked)]));
    }
}
