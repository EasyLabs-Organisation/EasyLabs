//! Every field of an answer of the system probe, spoiled in the ways a broken or hostile
//! system could write it, judged against the same answer without that field. Both forms of
//! the answer are walked: the JSON of Windows and the system files of Linux.
//!
//! The rule under test: a value that does not pass the checks is unknown, and unknown is
//! never more than nothing. For each case the inventory is built, every device is judged,
//! and three runs are fitted on every device; then the case is held against its reference:
//!
//! - [`Relation::NoMore`]: the reference is the answer with the spoiled field left out (or
//!   set to a value that says nothing). The spoiled answer may know less, never more:
//!   every value it knows is the value the reference knows, every part the reference leaves
//!   undetermined it leaves undetermined too, no device is judged better, and a fit that is
//!   not unknown is the fit of the reference.
//! - [`Relation::Same`]: the reference is the answer as it was. The spoiled answer says the
//!   same in another order, twice, or with invisible characters, and must give the same,
//!   whatever ids the devices get.
//! - [`Relation::Clean`]: only the checks every case passes.
//!
//! Every case passes these: the probe does not fail where the reference does not, every
//! text of the inventory is clean (no control, format or invisible character, at most
//! [`MAX_DETAIL`] characters), and the inventory goes to JSON and back unchanged.

use super::{linux, windows};
use crate::error::{MAX_DETAIL, is_invisible};
use crate::merge::assemble;
use crate::model::{GraphicsDevice, Inventory, Memory, ProbeKind, ProbeOutcome, ProbeReport};
use crate::plausible::{MAX_BYTES, MAX_LISTED, MAX_PROCESSORS};
use crate::{
    DType, DeviceRef, Findings, FitOutcome, FitPolicy, Mode, ModelShape, Optimizer, ProbeError,
    Rules, RunPlan, Usability, check_fit,
};
use easylabs_components::{Arch, Os};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fmt::Debug;
use std::path::{Path, PathBuf};

/// How a spoiled answer must compare with its reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Relation {
    /// It knows no more than the reference.
    NoMore,
    /// It says the same as the reference.
    Same,
    /// Only the checks every case passes.
    Clean,
}

/// One spoiled answer and what it is held against.
struct Case<A> {
    name: String,
    spoiled: A,
    reference: A,
    relation: Relation,
}

/// An inventory with the verdict and the fits of the three runs for every device, in the
/// order of the verdicts.
struct Judged {
    inventory: Inventory,
    devices: Vec<(DeviceRef, Usability, Vec<FitOutcome>)>,
}

const POLICY: FitPolicy = FitPolicy {
    comfortable_percent: 80,
};

fn small_run() -> RunPlan {
    RunPlan {
        parameters: 1_000_000,
        dtype: DType::F32,
        batch: 8,
        context: 16,
        mode: Mode::Training {
            optimizer: Optimizer::Adam,
        },
        shape: Some(ModelShape {
            layers: 2,
            hidden: 64,
            heads: 4,
        }),
    }
}

/// A run of a few GiB, close to what the example computers hold.
fn middle_run() -> RunPlan {
    RunPlan {
        parameters: 4_000_000_000,
        dtype: DType::F16,
        batch: 1,
        context: 2048,
        mode: Mode::Inference,
        shape: Some(ModelShape {
            layers: 32,
            hidden: 3072,
            heads: 24,
        }),
    }
}

fn huge_run() -> RunPlan {
    RunPlan {
        parameters: 400_000_000_000,
        ..small_run()
    }
}

/// The inventory, the verdicts and the fits of what a system probe of `os` found.
fn judge(os: Os, found: Result<Findings, ProbeError>) -> Result<Judged, String> {
    let found = found.map_err(|error| format!("the probe failed: {error}"))?;
    let report = ProbeReport {
        probe: ProbeKind::System,
        outcome: ProbeOutcome::Completed {
            found: u32::try_from(found.device_count()).unwrap_or(u32::MAX),
        },
        elapsed_ms: 1,
    };
    let inventory = assemble(
        Some(os),
        Some(Arch::X86_64),
        vec![(ProbeKind::System, found)],
        vec![report],
    );
    let assessment = crate::assess(&inventory, &Rules::engine_defaults());
    let mut devices = Vec::new();
    for verdict in &assessment.verdicts {
        let mut fits = Vec::new();
        for plan in [small_run(), middle_run(), huge_run()] {
            let report = check_fit(&inventory, &assessment, &plan, &verdict.device, POLICY)
                .map_err(|error| format!("no fit for {}: {error}", verdict.device))?;
            fits.push(report.outcome);
        }
        devices.push((verdict.device.clone(), verdict.usability, fits));
    }
    Ok(Judged { inventory, devices })
}

/// An error unless `spoiled` is unknown (`known` says it is not) or equal to `reference`.
fn no_more<T: PartialEq + Debug>(
    what: &str,
    spoiled: &T,
    reference: &T,
    known: impl Fn(&T) -> bool,
) -> Result<(), String> {
    if known(spoiled) && spoiled != reference {
        return Err(format!(
            "{what}: {spoiled:?}, where the reference knows {reference:?}"
        ));
    }
    Ok(())
}

/// An error unless both are equal.
fn same<T: PartialEq + Debug>(what: &str, spoiled: &T, reference: &T) -> Result<(), String> {
    if spoiled != reference {
        return Err(format!("{what}: {spoiled:?}, the reference {reference:?}"));
    }
    Ok(())
}

/// Whether `spoiled` knows no more than `reference` (see [`Relation::NoMore`]).
fn knows_no_more(spoiled: &Judged, reference: &Judged) -> Result<(), String> {
    let (s, r) = (&spoiled.inventory, &reference.inventory);
    let memory = |memory: &Memory| *memory != Memory::Unknown;
    no_more("total memory", &s.memory.total, &r.memory.total, memory)?;
    no_more(
        "free memory",
        &s.memory.available,
        &r.memory.available,
        memory,
    )?;
    let some = |value: &Option<String>| value.is_some();
    let count = |value: &Option<u32>| value.is_some();
    no_more("processor name", &s.cpu.name, &r.cpu.name, some)?;
    no_more("processor maker", &s.cpu.vendor, &r.cpu.vendor, some)?;
    no_more("cores", &s.cpu.physical_cores, &r.cpu.physical_cores, count)?;
    no_more(
        "logical processors",
        &s.cpu.logical_processors,
        &r.cpu.logical_processors,
        count,
    )?;
    same("graphics devices", &s.graphics.len(), &r.graphics.len())?;
    let text = |value: &String| !value.is_empty();
    let id = |value: &u32| *value != 0;
    for (one, other) in s.graphics.iter().zip(&r.graphics) {
        no_more("graphics name", &one.name, &other.name, text)?;
        no_more("graphics vendor", &one.vendor_id, &other.vendor_id, id)?;
        no_more("graphics device", &one.device_id, &other.device_id, id)?;
        same("graphics kind", &one.kind, &other.kind)?;
        no_more(
            "graphics bus",
            &one.pci_bus_id,
            &other.pci_bus_id,
            Option::is_some,
        )?;
        no_more("graphics memory", &one.memory, &other.memory, memory)?;
        same("graphics routes", &one.routes, &other.routes)?;
        match (&one.listed_by_system, &other.listed_by_system) {
            (None, None) => {}
            (Some(one), Some(other)) => {
                no_more("listed name", &one.name, &other.name, text)?;
                no_more("listed state", &one.status, &other.status, |status| {
                    *status != crate::DeviceStatus::Unknown
                })?;
                no_more(
                    "listed memory",
                    &one.dedicated_memory,
                    &other.dedicated_memory,
                    memory,
                )?;
                no_more(
                    "listed slot",
                    &one.pci_slot,
                    &other.pci_slot,
                    Option::is_some,
                )?;
                same("listed by", &one.found_by, &other.found_by)?;
            }
            (one, other) => same("listing", &one.is_some(), &other.is_some())?,
        }
    }
    same("accelerators", &s.accelerators.len(), &r.accelerators.len())?;
    for (one, other) in s.accelerators.iter().zip(&r.accelerators) {
        no_more("accelerator name", &one.name, &other.name, text)?;
        no_more(
            "accelerator vendor",
            &one.vendor_id,
            &other.vendor_id,
            Option::is_some,
        )?;
        no_more(
            "accelerator device",
            &one.device_id,
            &other.device_id,
            Option::is_some,
        )?;
        no_more("accelerator state", &one.status, &other.status, |status| {
            *status != crate::DeviceStatus::Unknown
        })?;
        same("accelerator kind", &one.kind, &other.kind)?;
    }
    for part in &r.undetermined {
        if !s.undetermined.contains(part) {
            return Err(format!(
                "{part:?} is undetermined in the reference and not in the spoiled answer"
            ));
        }
    }
    same("verdicts", &spoiled.devices.len(), &reference.devices.len())?;
    for ((device, usability, fits), (_, reference_usability, reference_fits)) in
        spoiled.devices.iter().zip(&reference.devices)
    {
        if usability > reference_usability {
            return Err(format!(
                "{device} is judged {usability:?}, the reference {reference_usability:?}"
            ));
        }
        for (fit, reference_fit) in fits.iter().zip(reference_fits) {
            no_more(&format!("fit on {device}"), fit, reference_fit, |fit| {
                *fit != FitOutcome::Unknown
            })?;
        }
    }
    Ok(())
}

/// What an inventory and its judgement say, without the ids of the devices and the order
/// in which they were found.
fn shape(judged: &Judged) -> Vec<String> {
    let inventory = &judged.inventory;
    let plain = |device: &GraphicsDevice| {
        let mut copy = device.clone();
        copy.id.clear();
        copy.may_be_same_as.clear();
        format!("{copy:?}")
    };
    let graphics = |id: &str| inventory.graphics_device(id).map(plain);
    let accelerator = |id: &str| {
        inventory.accelerator(id).map(|found| {
            let mut copy = found.clone();
            copy.id.clear();
            format!("{copy:?}")
        })
    };
    let mut devices: Vec<String> = inventory
        .graphics
        .iter()
        .map(|device| {
            let mut twins: Vec<String> = device
                .may_be_same_as
                .iter()
                .filter_map(|id| graphics(id))
                .collect();
            twins.sort();
            format!("{} may be {twins:?}", plain(device))
        })
        .collect();
    devices.extend(
        inventory
            .accelerators
            .iter()
            .filter_map(|found| accelerator(&found.id)),
    );
    devices.sort();
    let mut verdicts: Vec<String> = judged
        .devices
        .iter()
        .map(|(device, usability, fits)| {
            let which = match device {
                DeviceRef::Processor => Some("the processor".to_owned()),
                DeviceRef::Graphics { id } => graphics(id),
                DeviceRef::Accelerator { id } => accelerator(id),
            };
            format!("{which:?}: {usability:?} {fits:?}")
        })
        .collect();
    verdicts.sort();
    let mut undetermined: Vec<String> = inventory
        .undetermined
        .iter()
        .map(|part| format!("{part:?}"))
        .collect();
    undetermined.sort();
    vec![
        format!("{:?}", inventory.cpu),
        format!("{:?}", inventory.memory),
        format!("{devices:#?}"),
        format!("{verdicts:#?}"),
        format!("{undetermined:?}"),
    ]
}

/// Every text of `inventory`.
fn texts(inventory: &Inventory) -> Vec<&str> {
    let mut texts = Vec::new();
    texts.extend(inventory.cpu.name.as_deref());
    texts.extend(inventory.cpu.vendor.as_deref());
    for device in &inventory.graphics {
        texts.push(device.name.as_str());
        texts.extend(device.pci_bus_id.as_deref());
        for route in &device.routes {
            texts.push(route.driver.as_str());
            texts.push(route.driver_info.as_str());
        }
        if let Some(listed) = &device.listed_by_system {
            texts.push(listed.name.as_str());
            texts.extend(listed.pci_slot.as_deref());
        }
    }
    for found in &inventory.accelerators {
        texts.push(found.name.as_str());
    }
    texts
}

/// The checks every case passes.
fn holds_everywhere(judged: &Judged) -> Result<(), String> {
    for text in texts(&judged.inventory) {
        if text.chars().any(|c| c.is_control() || is_invisible(c)) {
            return Err(format!("the text {text:?} is not clean"));
        }
        if text.chars().count() > MAX_DETAIL {
            return Err(format!("a text of {} characters", text.chars().count()));
        }
    }
    let json = judged
        .inventory
        .to_json()
        .map_err(|error| error.to_string())?;
    let back = Inventory::from_json(&json).map_err(|error| error.to_string())?;
    same("the inventory read back", &back, &judged.inventory)
}

/// Runs every case through `read` and returns the failures and the number of cases.
fn walk<A>(
    os: Os,
    cases: Vec<Case<A>>,
    read: impl Fn(&A) -> Result<Findings, ProbeError>,
) -> (Vec<String>, usize) {
    let mut failures = Vec::new();
    let count = cases.len();
    for case in cases {
        let outcome = (|| {
            let reference = judge(os, read(&case.reference))
                .map_err(|error| format!("the reference: {error}"))?;
            let spoiled = judge(os, read(&case.spoiled))?;
            holds_everywhere(&spoiled)?;
            match case.relation {
                Relation::NoMore => knows_no_more(&spoiled, &reference),
                Relation::Same => same("what is said", &shape(&spoiled), &shape(&reference)),
                Relation::Clean => Ok(()),
            }
        })();
        if let Err(error) = outcome {
            failures.push(format!("{}: {error}", case.name));
        }
    }
    (failures, count)
}

// ---------------------------------------------------------------------------------------
// Windows: the JSON answer of the script.
// ---------------------------------------------------------------------------------------

/// An answer of the script: two sockets, two accelerators (one working, one with a problem
/// code), two graphics adapters on PCI.
fn windows_answer() -> Value {
    json!({
        "total_kib": 33_554_432_u64,
        "free_kib": 25_165_824_u64,
        "processors": [
            {"name": "Example CPU 8", "manufacturer": "ExampleMaker", "cores": 8, "threads": 16},
            {"name": "Example CPU 8", "manufacturer": "ExampleMaker", "cores": 8, "threads": 16}
        ],
        "accelerators": [
            {"name": "Example NPU", "status": "OK", "error_code": 0, "present": true,
             "instance": "PCI\\VEN_8086&DEV_7D1D&SUBSYS_00000000"},
            {"name": "Second NPU", "status": "Error", "error_code": 28, "present": true,
             "instance": "PCI\\VEN_1022&DEV_1502&SUBSYS_00000000"}
        ],
        "graphics": [
            {"name": "Example Graphics A", "status": "OK", "error_code": 0, "present": true,
             "instance": "PCI\\VEN_10DE&DEV_2786&SUBSYS_00000000",
             "bus": 1, "address": 0, "dedicated_bytes": 12_884_901_888_u64},
            {"name": "Example Graphics B", "status": "OK", "error_code": 0, "present": true,
             "instance": "PCI\\VEN_8086&DEV_7D51&SUBSYS_00000000",
             "bus": 0, "address": 131_072, "dedicated_bytes": 134_217_728}
        ],
        "failed": []
    })
}

/// The value at `path` (keys, and numbers for the entries of a list).
fn at<'v>(value: &'v mut Value, path: &[&str]) -> &'v mut Value {
    path.iter().fold(value, |value, step| match value {
        Value::Array(entries) => &mut entries[step.parse::<usize>().unwrap()],
        other => &mut other[*step],
    })
}

/// `answer` with `value` at `path`.
fn set(answer: &Value, path: &[&str], value: Value) -> Value {
    let mut changed = answer.clone();
    *at(&mut changed, path) = value;
    changed
}

/// `answer` without the field or entry at `path`.
fn without(answer: &Value, path: &[&str]) -> Value {
    let mut changed = answer.clone();
    let (last, parent) = path.split_last().unwrap();
    match at(&mut changed, parent) {
        Value::Array(entries) => {
            entries.remove(last.parse::<usize>().unwrap());
        }
        Value::Object(fields) => {
            fields.remove(*last);
        }
        _ => unreachable!(),
    }
    changed
}

/// Values of no kind the script writes for a field: none of them is a value.
fn nonsense() -> Vec<Value> {
    vec![
        Value::Null,
        json!(""),
        json!("   "),
        json!(true),
        json!([]),
        json!({}),
        json!([1]),
        json!(-1),
        json!(1.5),
        json!(i64::MIN),
        json!("16.384,5"),
        json!("\u{202e}7"),
    ]
}

/// What is wrong with an amount of KiB, of bytes or a count, beyond [`nonsense`].
fn wrong_numbers(kind: &str) -> Vec<Value> {
    let mut values = nonsense();
    values.push(json!(0));
    match kind {
        "kib" => values.extend([
            json!(MAX_BYTES / 1024 + 1),
            json!(u64::MAX / 1024 + 1),
            json!(u64::MAX),
            json!("1024"),
        ]),
        "bytes" => values.extend([json!(MAX_BYTES + 1), json!(u64::MAX), json!("1024")]),
        _ => values.extend([
            json!(MAX_PROCESSORS + 1),
            json!(u64::from(u32::MAX) + 1),
            json!(u64::MAX),
            json!("8"),
        ]),
    }
    values
}

/// Characters that show nothing or turn the text around, put into a name.
const INVISIBLE: [&str; 12] = [
    "\u{202e}",
    "\u{202a}",
    "\u{2066}",
    "\u{2069}",
    "\u{200b}",
    "\u{200d}",
    "\u{2060}",
    "\u{feff}",
    "\u{034f}",
    "\u{180e}",
    "\u{fe0f}",
    "\u{e0001}",
];

/// The cases of a text at `path` whose value is `text`.
fn text_cases(answer: &Value, path: &[&str], text: &str, cases: &mut Vec<Case<Value>>) {
    let name = path.join(".");
    let removed = without(answer, path);
    let nothing = [
        Value::Null,
        json!(""),
        json!("   "),
        json!(true),
        json!(5),
        json!(-1),
        json!(1.5),
        json!([]),
        json!(["Example"]),
        json!({}),
        json!("\u{202e}\u{200b}\u{feff}"),
        json!("\u{7}\u{1b}\r\n"),
    ];
    for value in nothing {
        cases.push(Case {
            name: format!("{name} = {value}"),
            spoiled: set(answer, path, value),
            reference: removed.clone(),
            relation: Relation::NoMore,
        });
    }
    let middle = text.len() / 2;
    for invisible in INVISIBLE {
        let spoiled = format!(
            "{}{invisible}{}{invisible}",
            &text[..middle],
            &text[middle..]
        );
        cases.push(Case {
            name: format!("{name} with {invisible:?}"),
            spoiled: set(answer, path, json!(spoiled)),
            reference: answer.clone(),
            relation: Relation::Same,
        });
    }
    cases.push(Case {
        name: format!("{name} between control characters"),
        spoiled: set(answer, path, json!(format!("\u{7}\u{1b}{text}\r\n\u{0}"))),
        reference: answer.clone(),
        relation: Relation::Same,
    });
    cases.push(Case {
        name: format!("{name} very long"),
        spoiled: set(answer, path, json!("N".repeat(10_000))),
        reference: answer.clone(),
        relation: Relation::Clean,
    });
}

/// The cases of the field at `path` that the spoiled `values` give, against `reference`.
fn value_cases(
    answer: &Value,
    path: &[&str],
    values: Vec<Value>,
    reference: &Value,
    cases: &mut Vec<Case<Value>>,
) {
    for value in values {
        cases.push(Case {
            name: format!("{} = {value}", path.join(".")),
            spoiled: set(answer, path, value),
            reference: reference.clone(),
            relation: Relation::NoMore,
        });
    }
}

/// The cases of a device of the list `list` at `index`.
fn device_cases(answer: &Value, list: &str, index: usize, cases: &mut Vec<Case<Value>>) {
    let at_index = index.to_string();
    let path = |field: &'static str| [list, at_index.as_str(), field];
    let mut probe = answer.clone();
    let name = at(&mut probe, &path("name")).as_str().unwrap().to_owned();
    text_cases(answer, &path("name"), &name, cases);
    let removed = |field| without(answer, &path(field));
    let mut status = nonsense();
    status.extend([json!("ok"), json!("OK "), json!("Error"), json!(5)]);
    value_cases(answer, &path("status"), status, &removed("status"), cases);
    let mut code = nonsense();
    code.extend([json!("0"), json!(u64::from(u32::MAX) + 1), json!(u64::MAX)]);
    value_cases(
        answer,
        &path("error_code"),
        code,
        &removed("error_code"),
        cases,
    );
    let mut present = nonsense();
    present.extend([json!("false"), json!("yes"), json!(0), json!(1)]);
    value_cases(
        answer,
        &path("present"),
        present,
        &removed("present"),
        cases,
    );
    let mut instance = nonsense();
    instance.extend([json!(5), json!("garbage"), json!("ROOT\\DISPLAY\\0000")]);
    value_cases(
        answer,
        &path("instance"),
        instance,
        &removed("instance"),
        cases,
    );
    // On PCI, with ids that cannot be read or that PCI gives where no device answers: a
    // device of unknown ids.
    let unknown_ids = set(answer, &path("instance"), json!("PCI\\"));
    value_cases(
        answer,
        &path("instance"),
        vec![
            json!("PCI\\VEN_ZZZZ&DEV_7D1D"),
            json!("PCI\\VEN_FFFF&DEV_FFFF&SUBSYS_00000000"),
            json!("PCI\\VEN_10DE&DEV_2786:x"),
            json!("PCI\\VEN_8086"),
            json!("PCI\\DEV_7D1D"),
            json!("PCI\\VEN_&DEV_"),
            json!("pci\\"),
        ],
        &unknown_ids,
        cases,
    );
    let instance = at(&mut probe, &path("instance"))
        .as_str()
        .unwrap()
        .to_owned();
    cases.push(Case {
        name: format!("{list}.{index}.instance in lower case"),
        spoiled: set(answer, &path("instance"), json!(instance.to_lowercase())),
        reference: answer.clone(),
        relation: Relation::Same,
    });
    // The device listed twice under its instance id, once with one value changed: that
    // value is unknown, and the order of the two entries decides nothing.
    let mut changes = vec![
        ("name", json!("Another Name")),
        ("status", json!("Error")),
        ("error_code", json!(43)),
        ("present", json!(false)),
    ];
    if list == "graphics" {
        changes.extend([
            ("bus", json!(9)),
            ("address", json!(0x3_0000)),
            ("dedicated_bytes", json!(1_u64 << 30)),
        ]);
    }
    let entries = at(&mut probe, &[list]).as_array().unwrap().clone();
    for (field, value) in changes {
        let mut changed = entries[index].clone();
        changed[field] = value;
        let with = |before: bool| {
            let mut twice = entries.clone();
            if before {
                twice.insert(0, changed.clone());
            } else {
                twice.push(changed.clone());
            }
            set(answer, &[list], Value::Array(twice))
        };
        cases.push(Case {
            name: format!("{list}.{index} twice, once with another {field}"),
            spoiled: with(false),
            reference: removed(field),
            relation: Relation::NoMore,
        });
        cases.push(Case {
            name: format!("{list}.{index} twice, once with another {field}, either first"),
            spoiled: with(true),
            reference: with(false),
            relation: Relation::Same,
        });
    }
    if list == "graphics" {
        let mut bus = nonsense();
        bus.extend([json!(256), json!("1"), json!(u64::MAX)]);
        value_cases(answer, &path("bus"), bus, &removed("bus"), cases);
        let mut address = nonsense();
        address.extend([
            json!(0x20_0000),
            json!(8),
            json!(0x1_0008),
            json!("x"),
            json!(u64::MAX),
        ]);
        value_cases(
            answer,
            &path("address"),
            address,
            &removed("address"),
            cases,
        );
        value_cases(
            answer,
            &path("dedicated_bytes"),
            wrong_numbers("bytes"),
            &removed("dedicated_bytes"),
            cases,
        );
        // Bus and address 0: the host bridge, never a graphics adapter; what a system
        // writes where it knows nothing.
        let zero = set(
            &set(answer, &path("bus"), json!(0)),
            &path("address"),
            json!(0),
        );
        cases.push(Case {
            name: format!("{list}.{index} in slot 00:00.0"),
            spoiled: zero,
            reference: without(&removed("bus"), &path("address")),
            relation: Relation::NoMore,
        });
    }
}

/// The cases of the list `list` as a whole.
fn list_cases(answer: &Value, list: &str, cases: &mut Vec<Case<Value>>) {
    let removed = without(answer, &[list]);
    for value in [Value::Null, json!(5), json!("x"), json!(true)] {
        cases.push(Case {
            name: format!("{list} = {value}"),
            spoiled: set(answer, &[list], value),
            reference: removed.clone(),
            relation: Relation::NoMore,
        });
    }
    let mut probe = answer.clone();
    let entries = at(&mut probe, &[list]).as_array().unwrap().clone();
    for stray in [json!(5), json!("x"), Value::Null, json!([]), json!([{}])] {
        let mut longer = entries.clone();
        longer.push(stray.clone());
        cases.push(Case {
            name: format!("{list} with an entry {stray}"),
            spoiled: set(answer, &[list], Value::Array(longer)),
            reference: answer.clone(),
            relation: Relation::NoMore,
        });
    }
    // More entries than any computer has: none of them counts, whichever came first.
    let too_many: Vec<Value> = (0..=MAX_LISTED)
        .map(|number| {
            let mut entry = entries[number % entries.len()].clone();
            if let Some(instance) = entry.get_mut("instance") {
                *instance = json!(format!("{}\\{number}", instance.as_str().unwrap()));
            }
            entry
        })
        .collect();
    cases.push(Case {
        name: format!("{list} with {} entries", too_many.len()),
        spoiled: set(answer, &[list], Value::Array(too_many)),
        reference: removed.clone(),
        relation: Relation::NoMore,
    });
    let mut reversed = entries.clone();
    reversed.reverse();
    cases.push(Case {
        name: format!("{list} in the other order"),
        spoiled: set(answer, &[list], Value::Array(reversed)),
        reference: answer.clone(),
        relation: Relation::Same,
    });
    if list != "processors" {
        for lower in [false, true] {
            let mut twice = entries.clone();
            let mut repeat = entries[0].clone();
            if lower {
                let instance = repeat["instance"].as_str().unwrap().to_lowercase();
                repeat["instance"] = json!(instance);
            }
            twice.push(repeat);
            cases.push(Case {
                name: format!("{list} with the first entry twice (lower case {lower})"),
                spoiled: set(answer, &[list], Value::Array(twice)),
                reference: answer.clone(),
                relation: Relation::Same,
            });
        }
    }
}

/// Every case of the Windows answer.
fn windows_cases() -> Vec<Case<Value>> {
    let answer = windows_answer();
    let mut cases = Vec::new();
    for field in ["total_kib", "free_kib"] {
        value_cases(
            &answer,
            &[field],
            wrong_numbers("kib"),
            &without(&answer, &[field]),
            &mut cases,
        );
    }
    // More free than total memory: one of them is wrong, and nothing says which.
    for field in ["total_kib", "free_kib"] {
        cases.push(Case {
            name: format!("free memory above the total, against no {field}"),
            spoiled: set(&answer, &["free_kib"], json!(33_554_433_u64)),
            reference: without(&answer, &[field]),
            relation: Relation::NoMore,
        });
    }
    for socket in ["0", "1"] {
        for field in ["name", "manufacturer"] {
            let mut probe = answer.clone();
            let text = at(&mut probe, &["processors", socket, field])
                .as_str()
                .unwrap()
                .to_owned();
            text_cases(&answer, &["processors", socket, field], &text, &mut cases);
            // Sockets that disagree: the order would decide.
            cases.push(Case {
                name: format!("processors.{socket}.{field} differs"),
                spoiled: set(&answer, &["processors", socket, field], json!("Other")),
                reference: without(&answer, &["processors", socket, field]),
                relation: Relation::NoMore,
            });
        }
        for field in ["cores", "threads"] {
            let path = ["processors", socket, field];
            value_cases(
                &answer,
                &path,
                wrong_numbers("count"),
                &without(&answer, &path),
                &mut cases,
            );
        }
        // More cores than logical processors.
        cases.push(Case {
            name: format!("processors.{socket} with more cores than threads"),
            spoiled: set(&answer, &["processors", socket, "cores"], json!(17)),
            reference: without(&answer, &["processors", socket, "cores"]),
            relation: Relation::NoMore,
        });
    }
    for list in ["accelerators", "graphics"] {
        for index in 0..2 {
            device_cases(&answer, list, index, &mut cases);
        }
    }
    for list in ["processors", "accelerators", "graphics"] {
        list_cases(&answer, list, &mut cases);
    }
    // A query that failed says nothing, whatever stands in its place.
    for (query, fields) in [
        ("memory", &["total_kib", "free_kib"][..]),
        ("processors", &["processors"][..]),
        ("accelerators", &["accelerators"][..]),
        ("graphics", &["graphics"][..]),
    ] {
        let failed = set(&answer, &["failed"], json!([query]));
        let reference = fields.iter().fold(failed.clone(), |reference, field| {
            without(&reference, &[field])
        });
        cases.push(Case {
            name: format!("failed {query} with values"),
            spoiled: failed,
            reference,
            relation: Relation::NoMore,
        });
    }
    for value in [
        json!(5),
        json!(true),
        json!({}),
        json!(["unknown"]),
        json!([5]),
    ] {
        cases.push(Case {
            name: format!("failed = {value}"),
            spoiled: set(&answer, &["failed"], value),
            reference: answer.clone(),
            relation: Relation::Same,
        });
    }
    cases
}

#[test]
fn every_field_of_a_windows_answer_spoiled_knows_no_more_than_without_it() {
    let read = |answer: &Value| windows::parse(&answer.to_string());
    let (failures, count) = walk(Os::Windows, windows_cases(), read);
    assert!(count > 600, "only {count} cases");
    assert!(
        failures.is_empty(),
        "{} of {count} cases of the Windows answer fail:\n{}",
        failures.len(),
        failures.join("\n")
    );
    eprintln!("Windows answer: {count} cases, all hold");
}

// ---------------------------------------------------------------------------------------
// Linux: the system files below a root folder.
// ---------------------------------------------------------------------------------------

/// The files of a Linux system: relative path and content.
type Tree = BTreeMap<String, String>;

/// Four logical processors on two cores, two accelerators, two graphics adapters and a
/// device of another class.
fn linux_tree() -> Tree {
    let block = |number: u32, core: u32| {
        format!(
            "processor\t: {number}\nvendor_id\t: ExampleMaker\nmodel name\t: Example CPU 4\n\
             physical id\t: 0\ncore id\t\t: {core}\n"
        )
    };
    let cpuinfo = [block(0, 0), block(1, 0), block(2, 1), block(3, 1)].join("\n");
    [
        (
            "proc/meminfo",
            "MemTotal:       32768000 kB\nMemFree:         1000000 kB\nMemAvailable:   24576000 kB\n",
        ),
        ("proc/cpuinfo", cpuinfo.as_str()),
        (
            "sys/class/accel/accel0/device/uevent",
            "DRIVER=intel_vpu\nPCI_ID=8086:7D1D\n",
        ),
        (
            "sys/class/accel/accel1/device/uevent",
            "DRIVER=amdxdna\nPCI_ID=1022:1502\n",
        ),
        (
            "sys/bus/pci/devices/a/uevent",
            "DRIVER=amdgpu\nPCI_CLASS=30000\nPCI_ID=1002:747E\nPCI_SLOT_NAME=0000:03:00.0\n",
        ),
        ("sys/bus/pci/devices/a/mem_info_vram_total", "17163091968\n"),
        (
            "sys/bus/pci/devices/b/uevent",
            "DRIVER=i915\nPCI_CLASS=30000\nPCI_ID=8086:7D51\nPCI_SLOT_NAME=0000:00:02.0\n",
        ),
        (
            "sys/bus/pci/devices/c/uevent",
            "DRIVER=nvme\nPCI_CLASS=10802\nPCI_ID=144D:A80A\nPCI_SLOT_NAME=0000:04:00.0\n",
        ),
    ]
    .into_iter()
    .map(|(path, text)| (path.to_owned(), text.to_owned()))
    .collect()
}

/// A folder of its own below the temporary folder, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "easylabs-devices-answers-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Reads `tree` as the Linux probe reads a system. A path that ends in `/` is a folder.
fn read_tree(tree: &Tree) -> Result<Findings, ProbeError> {
    let scratch = Scratch::new();
    for (relative, text) in tree {
        let path: &Path = &scratch.0.join(relative);
        if let Some(folder) = relative.strip_suffix('/') {
            std::fs::create_dir_all(scratch.0.join(folder)).unwrap();
        } else {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
    }
    linux::read(&scratch.0)
}

/// `tree` with `file` changed by `change`.
fn edit(tree: &Tree, file: &str, change: impl FnOnce(&str) -> String) -> Tree {
    let mut changed = tree.clone();
    let text = changed.get(file).cloned().unwrap_or_default();
    changed.insert(file.to_owned(), change(&text));
    changed
}

/// `text` with the value of every line `key<separator>` replaced by `value`, or without
/// those lines for `None`; in the block `only` of a file of blocks, if given.
fn with_line(
    text: &str,
    key: &str,
    separator: char,
    value: Option<&str>,
    only: Option<usize>,
) -> String {
    let blocks: Vec<String> = text
        .split("\n\n")
        .enumerate()
        .map(|(number, block)| {
            if only.is_some_and(|only| only != number) {
                return block.to_owned();
            }
            block
                .lines()
                .filter_map(|line| {
                    let matches = line
                        .split_once(separator)
                        .is_some_and(|(name, _)| name.trim() == key);
                    if !matches {
                        return Some(line.to_owned());
                    }
                    value.map(|value| format!("{key}{separator} {value}"))
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .collect();
    let joined = blocks.join("\n\n");
    if text.ends_with('\n') && !joined.ends_with('\n') {
        joined + "\n"
    } else {
        joined
    }
}

/// `text` with the line `line` added to the block `block` of a file of blocks (to the
/// whole file for `None`), as its first line or as its last.
fn with_extra(text: &str, block: Option<usize>, line: &str, first: bool) -> String {
    let add = |part: &str| {
        let part = part.trim_end_matches('\n');
        if first {
            format!("{line}\n{part}")
        } else {
            format!("{part}\n{line}")
        }
    };
    let joined = match block {
        None => add(text),
        Some(block) => text
            .split("\n\n")
            .enumerate()
            .map(|(number, part)| {
                if number == block {
                    add(part)
                } else {
                    part.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("\n\n"),
    };
    if text.ends_with('\n') && !joined.ends_with('\n') {
        joined + "\n"
    } else {
        joined
    }
}

/// The cases of the line `key` in `file`, against the file without it.
fn line_cases(
    tree: &Tree,
    file: &str,
    key: &str,
    separator: char,
    values: &[String],
    only: Option<usize>,
    cases: &mut Vec<Case<Tree>>,
) {
    let removed = edit(tree, file, |text| {
        with_line(text, key, separator, None, only)
    });
    for value in values {
        cases.push(Case {
            name: format!("{file} {key} = {value:?} (block {only:?})"),
            spoiled: edit(tree, file, |text| {
                with_line(text, key, separator, Some(value), only)
            }),
            reference: removed.clone(),
            relation: Relation::NoMore,
        });
    }
}

/// The cases of a name in the line `key` of `file`: nothing left after cleaning against
/// the line removed, invisible characters against the name as it was.
fn name_line_cases(
    tree: &Tree,
    file: &str,
    key: &str,
    separator: char,
    name: &str,
    cases: &mut Vec<Case<Tree>>,
) {
    let nothing: Vec<String> = ["", "\u{202e}\u{200b}", "\u{7}\u{1b}", "\u{feff}"]
        .iter()
        .map(|value| (*value).to_owned())
        .collect();
    line_cases(tree, file, key, separator, &nothing, None, cases);
    let middle = name.len() / 2;
    for invisible in INVISIBLE {
        let spoiled = format!(
            "{invisible}{}{invisible}{}",
            &name[..middle],
            &name[middle..]
        );
        cases.push(Case {
            name: format!("{file} {key} with {invisible:?}"),
            spoiled: edit(tree, file, |text| {
                with_line(text, key, separator, Some(&spoiled), None)
            }),
            reference: tree.clone(),
            relation: Relation::Same,
        });
    }
}

/// Texts that are no amount of KiB.
fn wrong_kib() -> Vec<String> {
    [
        "0 kB".to_owned(),
        "-1 kB".to_owned(),
        "abc kB".to_owned(),
        "16.384,5 kB".to_owned(),
        "1.5 kB".to_owned(),
        " kB".to_owned(),
        String::new(),
        "32768000".to_owned(),
        "32768000 MB".to_owned(),
        "99999999999999999999 kB".to_owned(),
        format!("{} kB", u64::MAX / 1024 + 1),
        format!("{} kB", MAX_BYTES / 1024 + 1),
        "\u{202e}1000 kB".to_owned(),
    ]
    .to_vec()
}

/// Texts that are no PCI vendor and device id.
fn wrong_pci_ids() -> Vec<String> {
    [
        "zzzz:7d1d",
        "8086",
        "",
        "ffff:ffff",
        "8086:7d1d:00",
        "-1:5",
        "8086:",
        ":7d1d",
    ]
    .iter()
    .map(|value| (*value).to_owned())
    .collect()
}

/// Every case of the Linux files.
fn linux_cases() -> Vec<Case<Tree>> {
    let tree = linux_tree();
    let mut cases = Vec::new();
    let meminfo = "proc/meminfo";
    for key in ["MemTotal", "MemAvailable"] {
        line_cases(&tree, meminfo, key, ':', &wrong_kib(), None, &mut cases);
        // Written twice with different values: the order would decide.
        cases.push(Case {
            name: format!("{key} twice with different values"),
            spoiled: edit(&tree, meminfo, |text| {
                format!("{text}{key}:        1000 kB\n")
            }),
            reference: edit(&tree, meminfo, |text| with_line(text, key, ':', None, None)),
            relation: Relation::NoMore,
        });
        cases.push(Case {
            name: format!("{key} twice with the same value"),
            spoiled: edit(&tree, meminfo, |text| {
                let line = text
                    .lines()
                    .find(|line| line.starts_with(key))
                    .unwrap()
                    .to_owned();
                format!("{line}\n{text}")
            }),
            reference: tree.clone(),
            relation: Relation::Same,
        });
    }
    for key in ["MemTotal", "MemAvailable"] {
        cases.push(Case {
            name: format!("free memory above the total, against no {key}"),
            spoiled: edit(&tree, meminfo, |text| {
                with_line(text, "MemAvailable", ':', Some("32768001 kB"), None)
            }),
            reference: edit(&tree, meminfo, |text| with_line(text, key, ':', None, None)),
            relation: Relation::NoMore,
        });
    }
    let cpuinfo = "proc/cpuinfo";
    name_line_cases(
        &tree,
        cpuinfo,
        "model name",
        ':',
        "Example CPU 4",
        &mut cases,
    );
    name_line_cases(&tree, cpuinfo, "vendor_id", ':', "ExampleMaker", &mut cases);
    for key in ["model name", "vendor_id"] {
        cases.push(Case {
            name: format!("{key} differs in one block"),
            spoiled: edit(&tree, cpuinfo, |text| {
                with_line(text, key, ':', Some("Other"), Some(2))
            }),
            reference: edit(&tree, cpuinfo, |text| {
                with_line(text, key, ':', None, Some(2))
            }),
            relation: Relation::NoMore,
        });
    }
    let not_numbers: Vec<String> = ["x", "-1", "", "1.5", "99999999999", "\u{202e}1"]
        .iter()
        .map(|value| (*value).to_owned())
        .collect();
    for key in ["processor", "core id", "physical id"] {
        for block in [0, 3] {
            line_cases(
                &tree,
                cpuinfo,
                key,
                ':',
                &not_numbers,
                Some(block),
                &mut cases,
            );
        }
    }
    let blocks: Vec<String> = tree[cpuinfo]
        .trim_end()
        .split("\n\n")
        .map(str::to_owned)
        .collect();
    let mut reversed = blocks.clone();
    reversed.reverse();
    let mut twice = blocks.clone();
    twice.push(blocks[0].clone());
    for (name, order) in [
        ("in the other order", reversed),
        ("with a block twice", twice),
    ] {
        cases.push(Case {
            name: format!("{cpuinfo} {name}"),
            spoiled: edit(&tree, cpuinfo, |_| order.join("\n\n") + "\n"),
            reference: tree.clone(),
            relation: Relation::Same,
        });
    }
    let accel = "sys/class/accel/accel0/device/uevent";
    name_line_cases(&tree, accel, "DRIVER", '=', "intel_vpu", &mut cases);
    line_cases(
        &tree,
        accel,
        "PCI_ID",
        '=',
        &wrong_pci_ids(),
        None,
        &mut cases,
    );
    let gpu = "sys/bus/pci/devices/a/uevent";
    name_line_cases(&tree, gpu, "DRIVER", '=', "amdgpu", &mut cases);
    line_cases(
        &tree,
        gpu,
        "PCI_ID",
        '=',
        &wrong_pci_ids(),
        None,
        &mut cases,
    );
    let classes: Vec<String> = ["zz", "", "-1", "3"]
        .iter()
        .map(|value| (*value).to_owned())
        .collect();
    line_cases(&tree, gpu, "PCI_CLASS", '=', &classes, None, &mut cases);
    let slots: Vec<String> = [
        "0000:00:00.0",
        "00:00.0",
        "garbage",
        "",
        "0000:03:00",
        "0000:03:20.0",
        "03:00.0",
        "0000:0g:00.0",
    ]
    .iter()
    .map(|value| (*value).to_owned())
    .collect();
    line_cases(&tree, gpu, "PCI_SLOT_NAME", '=', &slots, None, &mut cases);
    cases.push(Case {
        name: "the slot in upper case".to_owned(),
        spoiled: edit(&tree, gpu, |text| {
            with_line(text, "PCI_SLOT_NAME", '=', Some("0000:0A:00.0"), None)
        }),
        reference: edit(&tree, gpu, |text| {
            with_line(text, "PCI_SLOT_NAME", '=', Some("0000:0a:00.0"), None)
        }),
        relation: Relation::Same,
    });
    // A key given twice with different values: the value is unknown, and the order of the
    // lines decides nothing.
    for (file, key, separator, other, block) in [
        (gpu, "DRIVER", '=', "radeon", None),
        (gpu, "PCI_ID", '=', "1002:7480", None),
        (gpu, "PCI_SLOT_NAME", '=', "0000:05:00.0", None),
        (gpu, "PCI_CLASS", '=', "30200", None),
        (accel, "DRIVER", '=', "amdxdna", None),
        (accel, "PCI_ID", '=', "1022:1502", None),
        (cpuinfo, "processor", ':', "7", Some(0)),
        (cpuinfo, "processor", ':', "1", Some(0)),
        (cpuinfo, "physical id", ':', "3", Some(0)),
        (cpuinfo, "core id", ':', "5", Some(0)),
        (cpuinfo, "core id", ':', "0", Some(3)),
    ] {
        let line = format!("{key}{separator}{other}");
        let twice = |first: bool| edit(&tree, file, |text| with_extra(text, block, &line, first));
        cases.push(Case {
            name: format!("{file} {key} twice, once as {other:?} (block {block:?})"),
            spoiled: twice(false),
            reference: edit(&tree, file, |text| {
                with_line(text, key, separator, None, block)
            }),
            relation: Relation::NoMore,
        });
        cases.push(Case {
            name: format!("{file} {key} twice, once as {other:?}, either first (block {block:?})"),
            spoiled: twice(true),
            reference: twice(false),
            relation: Relation::Same,
        });
    }
    // A line given twice alike is one line.
    for (file, line, block) in [
        (gpu, "DRIVER=amdgpu", None),
        (gpu, "PCI_SLOT_NAME= 0000:03:00.0", None),
        (accel, "PCI_ID=8086:7d1d", None),
        (cpuinfo, "processor\t: 0", Some(0)),
        (cpuinfo, "core id : 1", Some(3)),
    ] {
        for first in [false, true] {
            cases.push(Case {
                name: format!("{file} {line:?} twice (block {block:?}, first {first})"),
                spoiled: edit(&tree, file, |text| with_extra(text, block, line, first)),
                reference: tree.clone(),
                relation: Relation::Same,
            });
        }
    }
    let vram = "sys/bus/pci/devices/a/mem_info_vram_total";
    let mut without_vram = tree.clone();
    without_vram.remove(vram);
    for value in [
        "0".to_owned(),
        "-1".to_owned(),
        "abc".to_owned(),
        String::new(),
        "1.5".to_owned(),
        "99999999999999999999".to_owned(),
        (MAX_BYTES + 1).to_string(),
        "\u{202e}17163091968".to_owned(),
    ] {
        cases.push(Case {
            name: format!("{vram} = {value:?}"),
            spoiled: edit(&tree, vram, |_| value.clone()),
            reference: without_vram.clone(),
            relation: Relation::NoMore,
        });
    }
    // A folder in place of a file cannot be read: the file says nothing.
    for file in [meminfo, cpuinfo, accel, vram] {
        let mut removed = tree.clone();
        removed.remove(file);
        // The folder of the file stays: an accelerator without its file is still there.
        let parent = &file[..file.rfind('/').unwrap()];
        removed.insert(format!("{parent}/"), String::new());
        let mut folder = removed.clone();
        folder.insert(format!("{file}/"), String::new());
        cases.push(Case {
            name: format!("{file} is a folder"),
            spoiled: folder,
            reference: removed,
            relation: Relation::NoMore,
        });
    }
    // The order of the folders of the graphics adapters, and one listed twice.
    let mut swapped = tree.clone();
    let (first, second) = (
        tree["sys/bus/pci/devices/a/uevent"].clone(),
        tree["sys/bus/pci/devices/b/uevent"].clone(),
    );
    swapped.insert("sys/bus/pci/devices/a/uevent".to_owned(), second);
    swapped.insert("sys/bus/pci/devices/b/uevent".to_owned(), first.clone());
    swapped.remove(vram);
    swapped.insert(
        "sys/bus/pci/devices/b/mem_info_vram_total".to_owned(),
        tree[vram].clone(),
    );
    cases.push(Case {
        name: "the graphics folders in the other order".to_owned(),
        spoiled: swapped,
        reference: tree.clone(),
        relation: Relation::Same,
    });
    let mut twice = tree.clone();
    twice.insert("sys/bus/pci/devices/d/uevent".to_owned(), first);
    twice.insert(
        "sys/bus/pci/devices/d/mem_info_vram_total".to_owned(),
        tree[vram].clone(),
    );
    cases.push(Case {
        name: "a graphics adapter listed twice".to_owned(),
        spoiled: twice,
        reference: tree.clone(),
        relation: Relation::Same,
    });
    // More devices than any computer has: none of them counts.
    for (folder, file, text) in [
        (
            "sys/class/accel",
            "device/uevent",
            "DRIVER=intel_vpu\nPCI_ID=8086:7D1D\n",
        ),
        (
            "sys/bus/pci/devices",
            "uevent",
            "DRIVER=amdgpu\nPCI_CLASS=30000\nPCI_ID=1002:747E\n",
        ),
    ] {
        let removed: Tree = tree
            .iter()
            .filter(|(path, _)| !path.starts_with(folder))
            .map(|(path, text)| (path.clone(), text.clone()))
            .collect();
        let mut many = removed.clone();
        for number in 0..=MAX_LISTED {
            let name = if folder.ends_with("accel") {
                format!("accel{number}")
            } else {
                format!("x{number:03}")
            };
            many.insert(format!("{folder}/{name}/{file}"), text.to_owned());
        }
        cases.push(Case {
            name: format!("{folder} with {} devices", MAX_LISTED + 1),
            spoiled: many,
            reference: removed,
            relation: Relation::NoMore,
        });
    }
    cases
}

#[test]
fn every_line_of_the_linux_files_spoiled_knows_no_more_than_without_it() {
    let (failures, count) = walk(Os::Linux, linux_cases(), read_tree);
    assert!(count > 150, "only {count} cases");
    assert!(
        failures.is_empty(),
        "{} of {count} cases of the Linux files fail:\n{}",
        failures.len(),
        failures.join("\n")
    );
    eprintln!("Linux files: {count} cases, all hold");
}

// ---------------------------------------------------------------------------------------
// The bound of every list.
// ---------------------------------------------------------------------------------------

/// The counts at which a list with the bound `most` is tried: just below, at and just
/// above it.
fn around(most: usize) -> [usize; 3] {
    [most - 1, most, most + 1]
}

/// A Windows answer with `count` entries in the list `list`, the others as the script
/// writes them for a small computer.
fn windows_with_count(list: &str, count: usize) -> String {
    let entries: Vec<Value> = (0..count)
        .map(|number| match list {
            "processors" => json!({"name": "Example CPU", "manufacturer": "ExampleMaker",
                                   "cores": 1, "threads": 2}),
            "accelerators" => json!({"name": "Example NPU", "status": "OK", "error_code": 0,
                                     "present": true,
                                     "instance": format!("PCI\\VEN_8086&DEV_7D1D\\{number}")}),
            "graphics" => json!({"name": "Example Graphics", "status": "OK", "error_code": 0,
                                 "present": true,
                                 "instance": format!("PCI\\VEN_10DE&DEV_2786\\{number}"),
                                 "bus": 1, "address": 0}),
            // One query that failed, and names of no query.
            _ if number == 0 => json!("graphics"),
            _ => json!(format!("no-query-{number}")),
        })
        .collect();
    let mut answer = json!({
        "total_kib": 1_048_576, "free_kib": 524_288,
        "processors": [{"name": "Example CPU", "manufacturer": "ExampleMaker",
                        "cores": 4, "threads": 8}],
        "accelerators": [], "graphics": [], "failed": []
    });
    answer[list] = Value::Array(entries);
    answer.to_string()
}

/// A Linux tree whose device lists hold `count` devices each.
fn linux_with_devices(count: usize) -> Tree {
    let mut tree: Tree = [
        (
            "proc/meminfo",
            "MemTotal: 8000000 kB\nMemAvailable: 4000000 kB\n",
        ),
        (
            "proc/cpuinfo",
            "processor\t: 0\nphysical id\t: 0\ncore id\t: 0\n",
        ),
    ]
    .into_iter()
    .map(|(path, text)| (path.to_owned(), text.to_owned()))
    .collect();
    for number in 0..count {
        tree.insert(
            format!("sys/class/accel/accel{number}/device/uevent"),
            "DRIVER=intel_vpu\nPCI_ID=8086:7D1D\n".to_owned(),
        );
        tree.insert(
            format!("sys/bus/pci/devices/d{number:04}/uevent"),
            "DRIVER=amdgpu\nPCI_CLASS=30000\nPCI_ID=1002:747E\n".to_owned(),
        );
    }
    tree
}

/// Writes a Linux system whose folders `sys/bus/pci/devices`, `sys/class/accel` and
/// `sys/devices/system/cpu` hold `count` entries each, and reads it. Four of the entries
/// of the processors are processors with a topology, the rest empty files.
fn linux_with_entries(count: usize) -> Result<Findings, ProbeError> {
    let scratch = Scratch::new();
    let write = |relative: &str, text: &str| {
        let path = scratch.0.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write("proc/meminfo", "MemTotal: 8000000 kB\n");
    // No core ids: the cores come from the topology.
    write(
        "proc/cpuinfo",
        "processor\t: 0\n\nprocessor\t: 1\n\nprocessor\t: 2\n\nprocessor\t: 3\n",
    );
    for cpu in 0..4 {
        write(
            &format!("sys/devices/system/cpu/cpu{cpu}/topology/core_cpus_list"),
            &format!("{cpu}\n"),
        );
    }
    for number in 0..count {
        write(&format!("sys/bus/pci/devices/e{number:05}"), "");
        write(&format!("sys/class/accel/e{number:05}"), "");
        if number >= 4 {
            write(&format!("sys/devices/system/cpu/e{number:05}"), "");
        }
    }
    linux::read(&scratch.0)
}

/// A finding of each kind, `count` times.
fn findings_with_count(count: usize) -> Findings {
    let adapter = crate::AdapterSighting {
        backend: crate::Backend::Vulkan,
        name: "Example Graphics".to_owned(),
        vendor_id: 0x10DE,
        device_id: 0x2786,
        kind: crate::GraphicsKind::Discrete,
        pci_bus_id: None,
        driver: "driver".to_owned(),
        driver_info: "1".to_owned(),
        capabilities: crate::Capabilities::default(),
        memory: Memory::Unknown,
    };
    let accelerator = crate::AcceleratorSighting {
        kind: crate::AcceleratorKind::ComputeAccelerator,
        name: "Example NPU".to_owned(),
        vendor_id: Some(0x8086),
        device_id: Some(0x7D1D),
        status: crate::DeviceStatus::Working,
        found_by: crate::Discovery::WindowsDeviceClass,
    };
    let listed = crate::ListedAdapter {
        name: "Example Graphics".to_owned(),
        vendor_id: 0x10DE,
        device_id: 0x2786,
        pci_bus_id: None,
        dedicated_memory: Memory::Unknown,
        status: crate::DeviceStatus::Working,
        found_by: crate::Discovery::WindowsDisplayClass,
    };
    Findings {
        adapters: vec![adapter; count],
        accelerators: vec![accelerator; count],
        listed_adapters: vec![listed; count],
        ..Findings::default()
    }
}

/// Every list of every form of answer, just below, at and just above its bound: up to the
/// bound every entry is read and the part is determined; past it nothing of the list is
/// read and its part is undetermined, or, for the list of failed queries, the answer is
/// refused.
#[test]
fn every_list_of_every_answer_is_read_up_to_its_bound_and_not_past_it() {
    use crate::model::SystemPart::{Accelerators, GraphicsListing, MainMemory, Processor};
    let mut failures = Vec::new();
    let mut check = |what: String, holds: bool| {
        if !holds {
            failures.push(what);
        }
    };
    let mut cases = 0;
    for count in around(MAX_LISTED) {
        let within = count <= MAX_LISTED;
        let expected = if within { count } else { 0 };
        // Windows: the lists of devices.
        for (list, part) in [
            ("processors", Processor),
            ("accelerators", Accelerators),
            ("graphics", GraphicsListing),
        ] {
            cases += 1;
            let found = windows::parse(&windows_with_count(list, count));
            let Ok(found) = found else {
                check(format!("Windows {list} {count}: {found:?}"), false);
                continue;
            };
            let read = match list {
                "processors" => found
                    .cpu
                    .as_ref()
                    .and_then(|cpu| cpu.logical_processors)
                    .map_or(0, |threads| threads as usize / 2),
                "accelerators" => found.accelerators.len(),
                _ => found.listed_adapters.len(),
            };
            check(
                format!("Windows {list} {count}: {read} read"),
                read == expected,
            );
            check(
                format!("Windows {list} {count}: {:?}", found.undetermined),
                found.undetermined.contains(&part) != within,
            );
            check(
                format!("Windows {list} {count}: memory {:?}", found.memory),
                found
                    .memory
                    .is_some_and(|memory| memory.total != Memory::Unknown),
            );
        }
        // Windows: the list of failed queries.
        cases += 1;
        let found = windows::parse(&windows_with_count("failed", count));
        match (&found, within) {
            (Ok(found), true) => check(
                format!("Windows failed {count}: {:?}", found.undetermined),
                found.undetermined == vec![GraphicsListing]
                    && found.cpu.as_ref().and_then(|cpu| cpu.logical_processors) == Some(8),
            ),
            (Err(error), false) => check(
                format!("Windows failed {count}: {error}"),
                error.code() == "EL-DEVICES-105",
            ),
            _ => check(format!("Windows failed {count}: {found:?}"), false),
        }
        // Linux: the devices of a kind.
        cases += 2;
        match read_tree(&linux_with_devices(count)) {
            Ok(found) => {
                check(
                    format!("Linux accelerators {count}: {}", found.accelerators.len()),
                    found.accelerators.len() == expected
                        && found.undetermined.contains(&Accelerators) != within,
                );
                check(
                    format!("Linux graphics {count}: {}", found.listed_adapters.len()),
                    found.listed_adapters.len() == expected
                        && found.undetermined.contains(&GraphicsListing) != within,
                );
            }
            Err(error) => check(format!("Linux devices {count}: {error}"), false),
        }
        // The findings of any probe.
        cases += 3;
        let found = crate::plausible::findings(findings_with_count(count));
        for (kind, read, part) in [
            ("adapters", found.adapters.len(), GraphicsListing),
            ("accelerators", found.accelerators.len(), Accelerators),
            (
                "listed adapters",
                found.listed_adapters.len(),
                GraphicsListing,
            ),
        ] {
            check(
                format!("findings {kind} {count}: {read}, {:?}", found.undetermined),
                read == expected && found.undetermined.contains(&part) != within,
            );
        }
    }
    // Linux: the entries of a folder.
    for count in around(linux::MAX_ENTRIES) {
        cases += 3;
        let within = count <= linux::MAX_ENTRIES;
        match linux_with_entries(count) {
            Ok(found) => {
                check(
                    format!("Linux PCI folder {count}: {:?}", found.undetermined),
                    found.undetermined.contains(&GraphicsListing) != within,
                );
                check(
                    format!("Linux accel folder {count}: {:?}", found.undetermined),
                    found.undetermined.contains(&Accelerators) != within,
                );
                let cores = found.cpu.as_ref().and_then(|cpu| cpu.physical_cores);
                check(
                    format!("Linux processor folder {count}: {cores:?}"),
                    cores == within.then_some(4),
                );
                check(
                    format!("Linux {count}: {:?}", found.undetermined),
                    !found.undetermined.contains(&MainMemory),
                );
            }
            Err(error) => check(format!("Linux entries {count}: {error}"), false),
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {cases} lists fail:\n{}",
        failures.len(),
        failures.join("\n")
    );
    eprintln!("{cases} lists at their bounds, all hold");
}

// ---------------------------------------------------------------------------------------
// The order of entries and lines.
// ---------------------------------------------------------------------------------------

/// Every set of at most `most` of `count` entries, as their positions.
fn subsets(count: usize, most: usize) -> Vec<Vec<usize>> {
    let mut all = vec![Vec::new()];
    for position in 0..count {
        let longer: Vec<Vec<usize>> = all
            .iter()
            .filter(|set| set.len() < most)
            .map(|set| {
                let mut longer = set.clone();
                longer.push(position);
                longer
            })
            .collect();
        all.extend(longer);
    }
    all
}

/// Every order of `items`.
fn orders(items: &[usize]) -> Vec<Vec<usize>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut all = Vec::new();
    for (at, first) in items.iter().enumerate() {
        let mut rest = items.to_vec();
        rest.remove(at);
        for mut order in orders(&rest) {
            order.insert(0, *first);
            all.push(order);
        }
    }
    all
}

/// Walks every set of at most `most` of `pool` in every order and returns the sets whose
/// orders do not all give the same as `read` of the first order, and the number of orders.
fn every_order<T: Debug + PartialEq>(
    what: &str,
    pool: &[String],
    most: usize,
    read: impl Fn(&[&str]) -> T,
) -> (Vec<String>, usize) {
    let mut failures = Vec::new();
    let mut runs = 0;
    for set in subsets(pool.len(), most) {
        let mut first: Option<(Vec<usize>, T)> = None;
        for order in orders(&set) {
            runs += 1;
            let given: Vec<&str> = order.iter().map(|&at| pool[at].as_str()).collect();
            let found = read(&given);
            match &first {
                None => first = Some((order, found)),
                Some((first_order, earlier)) if *earlier != found => {
                    failures.push(format!(
                        "{what}: {first_order:?} gives {earlier:?}, {order:?} gives {found:?}"
                    ));
                    break;
                }
                Some(_) => {}
            }
        }
    }
    (failures, runs)
}

/// The JSON texts of `entries`.
fn texts_of(entries: &[Value]) -> Vec<String> {
    entries.iter().map(Value::to_string).collect()
}

/// Whatever order the entries of a list and the lines of a file come in, also entries and
/// lines given twice alike or with contradicting values, the probe says the same: every
/// set of up to three entries of each Windows list (up to four lines of each Linux file)
/// out of a pool, in every order.
#[test]
fn every_order_of_the_entries_and_lines_of_an_answer_says_the_same() {
    let npu = json!({"name": "Example NPU", "status": "OK", "error_code": 0, "present": true,
                     "instance": "PCI\\VEN_8086&DEV_7D1D\\1"});
    let changed = |field: &str, value: Value| {
        let mut entry = npu.clone();
        entry[field] = value;
        entry
    };
    let accelerators = texts_of(&[
        npu.clone(),
        changed("instance", json!("pci\\ven_8086&dev_7d1d\\1")),
        changed("name", json!("Other NPU")),
        changed("error_code", json!(28)),
        changed("present", json!(false)),
        changed("instance", json!("PCI\\VEN_1022&DEV_1502\\2")),
        changed("instance", json!("")),
    ]);
    let card = json!({"name": "Card A", "status": "OK", "error_code": 0, "present": true,
                      "instance": "PCI\\VEN_10DE&DEV_2786\\1", "bus": 1, "address": 0,
                      "dedicated_bytes": 8_u64 << 30});
    let other = |changes: &[(&str, Value)]| {
        let mut entry = card.clone();
        for (field, value) in changes {
            entry[*field] = value.clone();
        }
        entry
    };
    let graphics = texts_of(&[
        card.clone(),
        other(&[
            ("name", json!("Card B")),
            ("status", json!("Error")),
            ("error_code", json!(43)),
            ("bus", json!(2)),
            ("dedicated_bytes", json!(12_u64 << 30)),
        ]),
        other(&[("bus", json!(2))]),
        other(&[("dedicated_bytes", json!(4_u64 << 30))]),
        other(&[("instance", json!("PCI\\VEN_10DE&DEV_2786\\2"))]),
        other(&[("instance", json!("PCI\\VEN_8086&VEN_10DE&DEV_2786\\3"))]),
    ]);
    let mut failures = Vec::new();
    let mut runs = 0;
    for (list, pool) in [("accelerators", &accelerators), ("graphics", &graphics)] {
        let (failed, count) = every_order(list, pool, 3, |given| {
            let text = format!(
                r#"{{"total_kib":1048576,"free_kib":524288,"processors":[],"accelerators":[],"graphics":[],"failed":[],"{list}":[{}]}}"#,
                given.join(",")
            );
            match judge(Os::Windows, windows::parse(&text)) {
                Ok(judged) => Ok(shape(&judged)),
                Err(error) => Err(error),
            }
        });
        failures.extend(failed);
        runs += count;
    }
    // The parts of an instance id.
    let parts: Vec<String> = ["VEN_10DE", "DEV_2786", "SUBSYS_1", "VEN_8086", "DEV_2786"]
        .iter()
        .map(|part| (*part).to_owned())
        .collect();
    let (failed, count) = every_order("instance id", &parts, 5, |given| {
        windows::pci_ids(&format!("PCI\\{}", given.join("&")))
    });
    failures.extend(failed);
    runs += count;
    // The lines of the files of Linux.
    let lines =
        |lines: &[&str]| -> Vec<String> { lines.iter().map(|line| (*line).to_owned()).collect() };
    let accel = lines(&[
        "DRIVER=intel_vpu",
        "DRIVER=amdxdna",
        "PCI_ID=8086:7D1D",
        "PCI_ID=8086:7d1d",
        "PCI_ID=1022:1502",
        "DRIVER= intel_vpu ",
    ]);
    let (failed, count) = every_order("accel uevent", &accel, 4, |given| {
        linux::parse_accel("accel0", &given.join("\n"))
    });
    failures.extend(failed);
    runs += count;
    let pci = lines(&[
        "DRIVER=amdgpu",
        "DRIVER=i915",
        "PCI_CLASS=30000",
        "PCI_CLASS=38000",
        "PCI_ID=1002:747E",
        "PCI_ID=8086:7D51",
        "PCI_SLOT_NAME=0000:03:00.0",
        "PCI_SLOT_NAME=0000:04:00.0",
    ]);
    let (failed, count) = every_order("PCI uevent", &pci, 4, |given| {
        linux::parse_display_controller("0000:05:00.0", &given.join("\n"), || None)
    });
    failures.extend(failed);
    runs += count;
    let block = lines(&[
        "processor\t: 0",
        "processor\t: 1",
        "physical id\t: 0",
        "physical id\t: 1",
        "core id\t: 0",
        "core id\t: 1",
        "model name\t: Example CPU",
        "model name\t: Other CPU",
    ]);
    let (failed, count) = every_order("cpuinfo block", &block, 4, |given| {
        linux::parse_cpuinfo(&given.join("\n"))
    });
    failures.extend(failed);
    runs += count;
    let blocks = lines(&[
        "processor\t: 0\nphysical id\t: 0\ncore id\t: 0",
        "processor\t: 1\nphysical id\t: 0\ncore id\t: 0",
        "processor\t: 0\nphysical id\t: 0\ncore id\t: 1",
        "processor\t: 2\nphysical id\t: 1\ncore id\t: 0\nmodel name\t: Example CPU",
    ]);
    let (failed, count) = every_order("cpuinfo blocks", &blocks, 4, |given| {
        linux::parse_cpuinfo(&given.join("\n\n"))
    });
    failures.extend(failed);
    runs += count;
    let meminfo = lines(&[
        "MemTotal:       1000 kB",
        "MemTotal: 2000 kB",
        "MemTotal: 1000 kB",
        "MemAvailable: 500 kB",
        "MemAvailable: 600 kB",
        "MemFree: 100 kB",
    ]);
    let (failed, count) = every_order("meminfo", &meminfo, 4, |given| {
        linux::parse_meminfo(&given.join("\n")).map_err(|error| error.to_string())
    });
    failures.extend(failed);
    runs += count;
    assert!(
        failures.is_empty(),
        "{} sets give another result in another order:\n{}",
        failures.len(),
        failures.join("\n")
    );
    eprintln!("{runs} orders of entries and lines, all alike");
}
