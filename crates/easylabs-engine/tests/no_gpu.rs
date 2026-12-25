//! A graphics card that is not there is reported, and the processor still computes.
//!
//! The test asks for a discrete card with a number no machine has. It lives in a test
//! program of its own, because a graphics runtime is set up once per process.

mod common;

use common::{Setup, Task, mlp, train};
use easylabs_api::{Engine, EngineError};
use easylabs_engine::{BurnEngine, GpuPreference};
use easylabs_ir::DeviceChoice;

#[test]
fn a_missing_graphics_card_is_reported_and_the_processor_still_trains() {
    let mut setup = Setup::new(mlp());
    setup.engine = BurnEngine::with_gpu(GpuPreference::Discrete(63));

    for attempt in 0..2 {
        let error = match setup.compile(DeviceChoice::Gpu) {
            Ok(_) => panic!("attempt {attempt}: a sixty-fourth graphics card was found"),
            Err(error) => error,
        };
        assert_eq!(error.code(), "EL-API-401");
        assert!(error.can_fall_back_to_cpu());
        assert!(matches!(
            error,
            EngineError::DeviceUnavailable {
                requested: DeviceChoice::Gpu,
                ..
            }
        ));
        let message = error.to_string();
        assert!(
            message.starts_with("no usable graphics card was found: "),
            "{message}"
        );
        assert!(message.ends_with("set the device to \"cpu\""), "{message}");
        assert!(message.contains("(EL-ENGINE-101)"), "{message}");
    }

    let devices = setup.engine.devices();
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].kind, DeviceChoice::Cpu);
    let ops = setup.engine.ops(DeviceChoice::Gpu, 0);
    assert_eq!(ops.err().map(|error| error.code()), Some("EL-API-007"));

    let mut session = setup.cpu();
    let reports = train(session.as_mut(), &mut Task::new(setup.seed), 10);
    assert!(reports[9].loss < reports[0].loss);
}
