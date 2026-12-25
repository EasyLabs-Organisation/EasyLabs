//! Machines: offers, acquiring with a long-running operation, the errors of the Colab API
//! and releasing.

mod common;

use common::{
    fake::{Fake, google_error},
    signed_in,
};
use easylabs_remote::{
    Accelerator, Cancel, MachineId, MachineOffer, MachineRequest, MachineStatus, PlainCode,
    RemoteError, RemoteRuntime, Shape,
};
use serde_json::json;

fn request(accelerator: Accelerator, shape: Shape) -> MachineRequest {
    MachineRequest {
        accelerator,
        shape,
        image_version: None,
    }
}

#[test]
fn offers_list_every_combination_with_its_eligibility() {
    let fake = Fake::start();
    let (mut runtime, _store) = signed_in(&fake);
    let offers = runtime.offers(&Cancel::new()).expect("offers");
    assert_eq!(
        offers,
        vec![
            MachineOffer {
                accelerator: Accelerator::Cpu,
                shape: Shape::Standard,
                eligible: true
            },
            MachineOffer {
                accelerator: Accelerator::Gpu(PlainCode::new("T4").expect("code")),
                shape: Shape::Standard,
                eligible: true
            },
            MachineOffer {
                accelerator: Accelerator::Gpu(PlainCode::new("A100").expect("code")),
                shape: Shape::HighMemory,
                eligible: false
            },
            MachineOffer {
                accelerator: Accelerator::Tpu(PlainCode::new("V6E1").expect("code")),
                shape: Shape::Standard,
                eligible: false
            },
        ]
    );
}

#[test]
fn acquiring_waits_for_the_operation_and_marks_the_machine_as_ours() {
    let fake = Fake::start();
    fake.state().polls_before_done = 3;
    let (mut runtime, _store) = signed_in(&fake);
    let cancel = Cancel::new();
    let mut wanted = request(
        Accelerator::Gpu(PlainCode::new("T4").expect("code")),
        Shape::Standard,
    );
    wanted.image_version = Some("2026.10".into());
    let machine = runtime.acquire(&wanted, &cancel).expect("machine");
    assert_eq!(
        machine.accelerator,
        Accelerator::Gpu(PlainCode::new("T4").expect("code"))
    );
    assert_eq!(machine.shape, Shape::Standard);
    assert_eq!(machine.image_version.as_deref(), Some("2026.10"));
    assert!(machine.created_by_easylabs);
    let state = fake.state();
    let waits = state
        .log
        .iter()
        .filter(|line| line.ends_with(":wait"))
        .count();
    assert_eq!(waits, 4);
    assert!(
        !state
            .log
            .iter()
            .any(|line| line.starts_with("wait without timeout"))
    );
    drop(state);
    let listed = runtime.machines(&cancel).expect("list");
    assert_eq!(listed, vec![machine.clone()]);
    assert_eq!(
        runtime.status(&machine.id, &cancel).expect("status"),
        MachineStatus::Running(machine)
    );
}

#[test]
fn an_offer_the_account_cannot_get_is_refused_before_asking() {
    let fake = Fake::start();
    let (mut runtime, _store) = signed_in(&fake);
    let error = runtime
        .acquire(
            &request(
                Accelerator::Gpu(PlainCode::new("A100").expect("code")),
                Shape::HighMemory,
            ),
            &Cancel::new(),
        )
        .expect_err("not eligible");
    assert!(matches!(error, RemoteError::NotEligible), "{error:?}");
    assert_eq!(error.code(), "EL-REMOTE-010");
    assert!(fake.state().create_request_ids.is_empty());
}

#[test]
fn quota_capacity_and_too_many_machines_are_errors_of_their_own() {
    let cases = [
        ("QUOTA_EXCEEDED", "EL-REMOTE-012"),
        ("NO_CAPACITY", "EL-REMOTE-011"),
        ("TOO_MANY_RUNTIMES", "EL-REMOTE-013"),
        ("SOMETHING_NEW", "EL-REMOTE-014"),
    ];
    for (reason, code) in cases {
        let fake = Fake::start();
        let status = google_error(
            400,
            "FAILED_PRECONDITION",
            "The runtime cannot be created now.",
            Some(reason),
        );
        let mut error = status["error"].clone();
        error["code"] = json!(9);
        fake.state().create_operation_error = Some(error);
        let (mut runtime, _store) = signed_in(&fake);
        let failure = runtime
            .acquire(&request(Accelerator::Cpu, Shape::Standard), &Cancel::new())
            .expect_err("refused");
        assert_eq!(failure.code(), code, "{reason}: {failure:?}");
        assert!(fake.runtime_ids().is_empty());
    }
}

#[test]
fn a_rate_limit_is_retried_and_then_reported() {
    let fake = Fake::start();
    let limited = google_error(
        429,
        "RESOURCE_EXHAUSTED",
        "Quota exceeded for requests per minute.",
        Some("RATE_LIMIT_EXCEEDED"),
    );
    for _ in 0..2 {
        fake.state()
            .create_http_failures
            .push_back((429, limited.clone()));
    }
    let (mut runtime, _store) = signed_in(&fake);
    let cancel = Cancel::new();
    runtime
        .acquire(&request(Accelerator::Cpu, Shape::Standard), &cancel)
        .expect("third attempt works");

    for _ in 0..5 {
        fake.state()
            .create_http_failures
            .push_back((429, limited.clone()));
    }
    let error = runtime
        .acquire(&request(Accelerator::Cpu, Shape::Standard), &cancel)
        .expect_err("still limited");
    assert!(
        matches!(error, RemoteError::RateLimited { .. }),
        "{error:?}"
    );
    assert_eq!(error.code(), "EL-REMOTE-015");
}

#[test]
fn a_deadline_exceeded_repeats_the_same_request() {
    let fake = Fake::start();
    fake.state().create_http_failures.push_back((
        504,
        google_error(504, "DEADLINE_EXCEEDED", "Deadline exceeded.", None),
    ));
    let (mut runtime, _store) = signed_in(&fake);
    runtime
        .acquire(&request(Accelerator::Cpu, Shape::Standard), &Cancel::new())
        .expect("machine");
    let state = fake.state();
    assert_eq!(state.create_request_ids.len(), 2);
    assert_eq!(state.create_request_ids[0], state.create_request_ids[1]);
    assert_eq!(state.runtimes.len(), 1);
}

#[test]
fn a_disabled_api_is_explained() {
    let fake = Fake::start();
    fake.state().create_http_failures.push_back((
        403,
        google_error(
            403,
            "PERMISSION_DENIED",
            "Colab API has not been used in project 0 before or it is disabled.",
            Some("SERVICE_DISABLED"),
        ),
    ));
    let (mut runtime, _store) = signed_in(&fake);
    let error = runtime
        .acquire(&request(Accelerator::Cpu, Shape::Standard), &Cancel::new())
        .expect_err("disabled");
    assert!(
        matches!(&error, RemoteError::PermissionDenied { reason } if reason.as_deref() == Some("SERVICE_DISABLED")),
        "{error:?}"
    );
    assert!(error.to_string().contains("Colab API"), "{error}");
}

#[test]
fn releasing_deletes_the_machine_and_twice_is_fine() {
    let fake = Fake::start();
    let (mut runtime, _store) = signed_in(&fake);
    let cancel = Cancel::new();
    let machine = runtime
        .acquire(&request(Accelerator::Cpu, Shape::Standard), &cancel)
        .expect("machine");
    runtime.release(&machine.id, &cancel).expect("release");
    assert!(fake.runtime_ids().is_empty());
    assert_eq!(
        runtime.status(&machine.id, &cancel).expect("status"),
        MachineStatus::Gone
    );
    runtime
        .release(&machine.id, &cancel)
        .expect("release again");
}

#[test]
fn cancelling_stops_waiting_for_a_machine() {
    let fake = Fake::start();
    fake.state().polls_before_done = 1_000;
    let (mut runtime, _store) = signed_in(&fake);
    let cancel = Cancel::new();
    // The cancel comes while the client waits for the machine: with the second look at
    // the operation (the offers, the request, two looks).
    let at = fake.state().requests + 4;
    fake.state().cancel_at = Some(common::fake::CancelAt {
        at,
        cancel: cancel.clone(),
        cut: false,
    });
    let error = runtime
        .acquire(&request(Accelerator::Cpu, Shape::Standard), &cancel)
        .expect_err("cancelled");
    assert!(cancel.is_cancelled());
    // Cancelled, and the machine it had asked for was released.
    let RemoteError::MachineRequestWithdrawn { cause, machine } = &error else {
        panic!("{error:?}");
    };
    assert_eq!(**cause, RemoteError::Cancelled);
    assert_eq!(fake.state().deletes, vec![machine.to_string()]);
}

/// A runtime keeps how to reach the machines it was asked about, but never more than 1024
/// of them, also when the caller never lists the machines.
#[test]
fn a_runtime_keeps_at_most_1024_machines_in_mind() {
    let fake = Fake::start();
    let (mut runtime, _store) = signed_in(&fake);
    let spec = json!({"variant": "VARIANT_CPU", "accelerator": "NONE", "shape": "SHAPE_STANDARD"});
    {
        let mut state = fake.state();
        for number in 0..1_030 {
            common::fake::new_runtime(&mut state, &format!("other-{number}"), spec.clone(), None);
        }
    }
    let cancel = Cancel::new();
    for number in 0..1_030 {
        let status = runtime
            .status(&MachineId::new(format!("other-{number}")), &cancel)
            .expect("status");
        assert!(matches!(status, MachineStatus::Running(_)));
    }
    let shown = format!("{runtime:?}");
    assert!(shown.contains("machines: 1024"), "{shown}");
}
