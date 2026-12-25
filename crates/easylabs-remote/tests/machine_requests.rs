//! A machine request that is given up after it was sent (cancelled, timed out, or its
//! answer lost) releases the machine it asked for, and says whether that worked: a machine
//! of a paid account is never left running unnoticed.

mod common;

use common::{fake::Fake, signed_in};
use easylabs_remote::{Accelerator, Cancel, MachineRequest, RemoteError, RemoteRuntime, Shape};

fn request() -> MachineRequest {
    MachineRequest {
        accelerator: Accelerator::Cpu,
        shape: Shape::Standard,
        image_version: None,
    }
}

#[test]
fn a_cancelled_wait_for_a_machine_releases_the_machine_it_asked_for() {
    let fake = Fake::start();
    fake.state().polls_before_done = 1_000;
    let (mut runtime, _store) = signed_in(&fake);
    let cancel = Cancel::new();
    // The cancel comes with the first look at the operation, after the machine was asked
    // for: the offers, the request, then the look.
    let at = fake.state().requests + 3;
    fake.state().cancel_at = Some(common::fake::CancelAt {
        at,
        cancel: cancel.clone(),
        cut: false,
    });
    let error = runtime.acquire(&request(), &cancel).expect_err("cancelled");
    assert!(
        fake.state()
            .log
            .iter()
            .any(|entry| entry.starts_with("GET /v1beta/operations/")),
        "{:?}",
        fake.state().log
    );
    let RemoteError::MachineRequestWithdrawn { cause, machine } = &error else {
        panic!("{error:?}");
    };
    assert_eq!(**cause, RemoteError::Cancelled);
    assert!(machine.starts_with("easylabs-"), "{machine}");
    assert_eq!(fake.state().deletes, vec![machine.to_string()]);
    assert_eq!(error.code(), "EL-REMOTE-055");
}

#[test]
fn a_machine_whose_answer_was_lost_is_released() {
    let fake = Fake::start();
    fake.state().lose_create_answers = 3;
    let (mut runtime, _store) = signed_in(&fake);
    let error = runtime
        .acquire(&request(), &Cancel::new())
        .expect_err("answers lost");
    let RemoteError::MachineRequestWithdrawn { cause, machine } = &error else {
        panic!("{error:?}");
    };
    assert!(cause.is_connection_problem(), "{cause:?}");
    assert_eq!(fake.state().deletes, vec![machine.to_string()]);
    assert!(
        fake.state().runtimes.is_empty(),
        "the machine Colab made is gone"
    );
}

#[test]
fn a_release_that_fails_says_the_machine_may_exist() {
    let fake = Fake::start();
    {
        let mut state = fake.state();
        state.lose_create_answers = 3;
        state.fail_deletes = 3;
    }
    let (mut runtime, _store) = signed_in(&fake);
    let error = runtime
        .acquire(&request(), &Cancel::new())
        .expect_err("answers lost");
    let RemoteError::MachineMayExist {
        cause,
        machine,
        release,
    } = &error
    else {
        panic!("{error:?}");
    };
    assert!(cause.is_connection_problem(), "{cause:?}");
    assert!(
        matches!(**release, RemoteError::Unavailable { .. }),
        "{release:?}"
    );
    assert_eq!(error.code(), "EL-REMOTE-056");
    assert!(error.to_string().contains(machine.as_str()), "{error}");
    assert_eq!(
        fake.state().runtimes.len(),
        1,
        "the machine is in fact there"
    );
}

#[test]
fn a_refused_request_makes_no_machine_and_releases_nothing() {
    let fake = Fake::start();
    fake.state().create_http_failures.push_back((
        429,
        common::fake::google_error(429, "RESOURCE_EXHAUSTED", "Quota.", Some("QUOTA_EXCEEDED")),
    ));
    let (runtime, store) = signed_in(&fake);
    let mut limits = *runtime.limits();
    limits.retry.attempts = 1;
    let mut runtime = common::colab_with(&fake, &store, limits);
    let error = runtime
        .acquire(&request(), &Cancel::new())
        .expect_err("refused");
    assert!(
        !matches!(
            error,
            RemoteError::MachineRequestWithdrawn { .. } | RemoteError::MachineMayExist { .. }
        ),
        "{error:?}"
    );
    assert!(fake.state().deletes.is_empty());
}
