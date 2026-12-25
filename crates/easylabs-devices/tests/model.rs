//! The data model there and back through JSON.

mod common;

use common::*;
use easylabs_components::Os;
use easylabs_devices::{
    Backend, Cpu, DeviceRef, DeviceStatus, DevicesError, Discovery, FitPolicy,
    INVENTORY_SCHEMA_VERSION, InstructionSets, Inventory, Memory, ProbeError, ProbeKind,
    ProbeOutcome, ProbeReport, Rules, SystemListing, SystemPart, Undetermined, assess, check_fit,
    select,
};

/// An inventory that uses every kind of value of the model.
fn rich_inventory() -> Inventory {
    let mut inventory = inventory(
        Some(Os::Windows),
        vec![
            nvidia(Backend::Vulkan, Some("0000:01:00.0")),
            nvidia(Backend::Dx12, None),
            intel_integrated(Backend::Vulkan),
            warp(),
        ],
        vec![
            npu(DeviceStatus::Working),
            npu(DeviceStatus::Problem { code: 10 }),
        ],
    );
    inventory.cpu = Cpu {
        name: Some("Example CPU".to_owned()),
        vendor: Some("GenuineIntel".to_owned()),
        physical_cores: Some(16),
        logical_processors: Some(16),
        available_threads: Some(6),
        instruction_sets: InstructionSets {
            checked: vec!["avx2".to_owned(), "avx512f".to_owned()],
            present: vec!["avx2".to_owned()],
        },
    };
    inventory.graphics[0].memory = Memory::ReportedByDriver { bytes: 12 * GIB };
    inventory.graphics[1].memory = Memory::Measured { bytes: GIB };
    inventory.graphics[0].listed_by_system = Some(SystemListing {
        name: "NVIDIA GeForce RTX 4070".to_owned(),
        status: DeviceStatus::Problem { code: 12 },
        dedicated_memory: Memory::ReportedByDriver { bytes: 12 * GIB },
        found_by: Discovery::LinuxPciDisplayClass,
        pci_slot: Some("0000:01:00.0".to_owned()),
    });
    inventory.undetermined.push(Undetermined {
        probe: ProbeKind::System,
        part: SystemPart::GraphicsListing,
    });
    inventory.accelerators[1].status = DeviceStatus::Unknown;
    inventory.probes.extend([
        ProbeReport {
            probe: ProbeKind::Graphics {
                backend: Backend::Gl,
            },
            outcome: ProbeOutcome::Failed {
                error: ProbeError::Exit {
                    program: "powershell.exe".to_owned(),
                    status: "exit code: 1".to_owned(),
                    detail: "access denied".to_owned(),
                },
            },
            elapsed_ms: 12,
        },
        ProbeReport {
            probe: ProbeKind::Processor,
            outcome: ProbeOutcome::Panicked,
            elapsed_ms: 3,
        },
        ProbeReport {
            probe: ProbeKind::Graphics {
                backend: Backend::Metal,
            },
            outcome: ProbeOutcome::TimedOut { limit_ms: 900 },
            elapsed_ms: 900,
        },
    ]);
    inventory
}

#[test]
fn an_inventory_goes_there_and_back() {
    let inventory = rich_inventory();
    let text = inventory.to_json().unwrap();
    assert_eq!(Inventory::from_json(&text).unwrap(), inventory);
    assert!(text.contains("\"schema_version\": 3"));
    assert!(text.contains("\"source\": \"reported_by_driver\""));
    assert!(text.contains("\"source\": \"unknown\""));
}

#[test]
fn unknown_fields_and_other_schema_versions_are_refused() {
    let text = rich_inventory().to_json().unwrap();
    let extra = text.replacen(
        "\"schema_version\": 3,",
        "\"schema_version\": 3, \"extra\": 0,",
        1,
    );
    assert_eq!(
        Inventory::from_json(&extra).unwrap_err().code(),
        "EL-DEVICES-001"
    );
    for found in [0, 4, 99] {
        let other = text.replacen(
            "\"schema_version\": 3,",
            &format!("\"schema_version\": {found},"),
            1,
        );
        assert_eq!(
            Inventory::from_json(&other).unwrap_err(),
            DevicesError::UnsupportedSchemaVersion {
                what: "inventory",
                found,
                supported: INVENTORY_SCHEMA_VERSION
            }
        );
    }
    assert_eq!(
        Inventory::from_json("[1, 2").unwrap_err().code(),
        "EL-DEVICES-001"
    );
}

#[test]
fn rules_go_there_and_back() {
    let rules = Rules::engine_defaults();
    let text = rules.to_json().unwrap();
    assert_eq!(Rules::from_json(&text).unwrap(), rules);
    assert!(text.contains("\"why\": \"wrong_results_observed\""));
}

#[test]
fn verdicts_selection_and_fit_go_there_and_back() {
    let inventory = rich_inventory();
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let text = serde_json::to_string(&assessment).unwrap();
    assert_eq!(
        serde_json::from_str::<easylabs_devices::Assessment>(&text).unwrap(),
        assessment
    );

    let selection = select(&inventory, &assessment, None).unwrap();
    let text = serde_json::to_string(&selection).unwrap();
    assert_eq!(
        serde_json::from_str::<easylabs_devices::Selection>(&text).unwrap(),
        selection
    );

    let plan = easylabs_devices::RunPlan {
        parameters: 1_000_000,
        dtype: easylabs_devices::DType::F32,
        batch: 8,
        context: 16,
        mode: easylabs_devices::Mode::Training {
            optimizer: easylabs_devices::Optimizer::Adam,
        },
        shape: None,
    };
    let report = check_fit(
        &inventory,
        &assessment,
        &plan,
        &DeviceRef::Graphics {
            id: "gpu0".to_owned(),
        },
        FitPolicy {
            comfortable_percent: 80,
        },
    )
    .unwrap();
    let text = serde_json::to_string(&report).unwrap();
    assert!(text.contains("\"nature\":\"rough_estimate\""));
    assert_eq!(
        serde_json::from_str::<easylabs_devices::FitReport>(&text).unwrap(),
        report
    );
}

#[test]
fn an_object_written_as_a_list_of_its_values_is_refused() {
    let rules = Rules::engine_defaults().to_json().unwrap();
    let start = rules.find("\"required\":").unwrap();
    let end = rules[start..].find('}').unwrap() + start + 1;
    let positional = format!(
        "{}\"required\": [true, 2, 1]{}",
        &rules[..start],
        &rules[end..]
    );
    let error = Rules::from_json(&positional).unwrap_err();
    assert_eq!(error.code(), "EL-DEVICES-001", "{error}");

    let inventory = rich_inventory().to_json().unwrap();
    let value: serde_json::Value = serde_json::from_str(&inventory).unwrap();
    let mut changed = value.clone();
    let memory = &value["memory"];
    changed["memory"] = serde_json::json!([memory["total"], memory["available"]]);
    let error = Inventory::from_json(&changed.to_string()).unwrap_err();
    assert_eq!(error.code(), "EL-DEVICES-001", "{error}");
    // The named form of the same values is read.
    assert!(Inventory::from_json(&value.to_string()).is_ok());
}

#[test]
fn an_oversized_document_is_refused_before_it_is_read() {
    let rules = Rules::engine_defaults().to_json().unwrap();
    let padded = format!("{rules}{}", " ".repeat(5 << 20));
    let error = Rules::from_json(&padded).unwrap_err();
    assert_eq!(error.code(), "EL-DEVICES-001", "{error}");
}

#[test]
fn an_inventory_written_before_the_device_marks_is_read() {
    let inventory = rich_inventory();
    let mut value: serde_json::Value = serde_json::from_str(&inventory.to_json().unwrap()).unwrap();
    for device in value["graphics"].as_array_mut().unwrap() {
        device.as_object_mut().unwrap().remove("may_be_same_as");
    }
    assert_eq!(Inventory::from_json(&value.to_string()).unwrap(), inventory);
}

/// The fields a graphics device had in schema version 1.
const VERSION_1_DEVICE_FIELDS: [&str; 9] = [
    "id",
    "name",
    "vendor",
    "vendor_id",
    "device_id",
    "kind",
    "pci_bus_id",
    "memory",
    "routes",
];

#[test]
fn a_document_never_claims_a_schema_version_whose_readers_refuse_its_fields() {
    let inventory = rich_inventory();
    let written: serde_json::Value = serde_json::from_str(&inventory.to_json().unwrap()).unwrap();
    let fields_beyond_version_1 = written["graphics"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|device| device.as_object().unwrap().keys())
        .any(|key| !VERSION_1_DEVICE_FIELDS.contains(&key.as_str()));
    assert!(fields_beyond_version_1);
    assert_eq!(written["schema_version"], INVENTORY_SCHEMA_VERSION);
    const { assert!(INVENTORY_SCHEMA_VERSION >= 2) };

    // A document of version 1 is read, and written again as the current version.
    let mut old = written.clone();
    old["schema_version"] = 1.into();
    for device in old["graphics"].as_array_mut().unwrap() {
        device.as_object_mut().unwrap().remove("may_be_same_as");
    }
    let read = Inventory::from_json(&old.to_string()).unwrap();
    assert_eq!(read.schema_version, INVENTORY_SCHEMA_VERSION);
    let again: serde_json::Value = serde_json::from_str(&read.to_json().unwrap()).unwrap();
    assert_eq!(again["schema_version"], INVENTORY_SCHEMA_VERSION);
}

#[test]
fn a_fit_report_of_the_former_total_main_memory_basis_is_read_as_an_upper_bound() {
    let memory = Memory::ReportedBySystem { bytes: 1 << 30 };
    let text = serde_json::json!({"basis": "total_main_memory", "memory": memory}).to_string();
    let read: easylabs_devices::Capacity = serde_json::from_str(&text).unwrap();
    assert_eq!(
        read,
        easylabs_devices::Capacity::AtMostMainMemory { memory }
    );
    assert_eq!(read.known_bytes(), None);
    assert_eq!(read.upper_bound(), Some(1 << 30));
    // Written, it has its current name.
    assert!(
        serde_json::to_string(&read)
            .unwrap()
            .contains("at_most_main_memory")
    );
}

/// The fields a graphics device and an inventory had in schema version 2.
const VERSION_2_DEVICE_FIELDS: [&str; 10] = [
    "id",
    "name",
    "vendor",
    "vendor_id",
    "device_id",
    "kind",
    "pci_bus_id",
    "memory",
    "routes",
    "may_be_same_as",
];
const VERSION_2_INVENTORY_FIELDS: [&str; 8] = [
    "schema_version",
    "os",
    "arch",
    "cpu",
    "memory",
    "graphics",
    "accelerators",
    "probes",
];

#[test]
fn fields_beyond_version_2_claim_version_3_and_a_document_of_version_2_is_read() {
    let inventory = rich_inventory();
    let written: serde_json::Value = serde_json::from_str(&inventory.to_json().unwrap()).unwrap();
    let device_fields_beyond = written["graphics"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|device| device.as_object().unwrap().keys())
        .any(|key| !VERSION_2_DEVICE_FIELDS.contains(&key.as_str()));
    let inventory_fields_beyond = written
        .as_object()
        .unwrap()
        .keys()
        .any(|key| !VERSION_2_INVENTORY_FIELDS.contains(&key.as_str()));
    assert!(device_fields_beyond && inventory_fields_beyond);
    const { assert!(INVENTORY_SCHEMA_VERSION >= 3) };
    assert_eq!(written["schema_version"], INVENTORY_SCHEMA_VERSION);

    // A document of version 2 has none of the new fields; it is read with nothing listed
    // by the system and nothing undetermined, and written again as the current version.
    let mut old = written.clone();
    old["schema_version"] = 2.into();
    old.as_object_mut().unwrap().remove("undetermined");
    for device in old["graphics"].as_array_mut().unwrap() {
        device.as_object_mut().unwrap().remove("listed_by_system");
    }
    let read = Inventory::from_json(&old.to_string()).unwrap();
    assert_eq!(read.schema_version, INVENTORY_SCHEMA_VERSION);
    assert!(read.undetermined.is_empty());
    assert!(
        read.graphics
            .iter()
            .all(|device| device.listed_by_system.is_none())
    );
    let mut expected = inventory;
    expected.undetermined.clear();
    for device in &mut expected.graphics {
        device.listed_by_system = None;
    }
    assert_eq!(read, expected);
}
