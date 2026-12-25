//! Unit tests of `machines.rs`.

use super::{accelerator_from, parse_runtime, spec_of};
use crate::{Accelerator, PlainCode, Shape};
use serde_json::json;

#[test]
fn specs_and_runtimes_are_read() {
    for accelerator in [
        Accelerator::Cpu,
        Accelerator::Gpu(PlainCode::new("T4").expect("code")),
        Accelerator::Tpu(PlainCode::new("V6E1").expect("code")),
    ] {
        let spec = spec_of(&accelerator, Shape::HighMemory);
        assert_eq!(accelerator_from(&spec), Some(accelerator));
    }
    let (machine, connection) = parse_runtime(&json!({
        "name": "runtimes/easylabs-1", "version": "2026.10",
        "runtimeSpec": {"variant": "VARIANT_GPU", "accelerator": "L4", "shape": "SHAPE_STANDARD"},
        "connectionInfo": {"url": "https://example.invalid/rt", "token": "t", "expireTime": "1970-01-01T00:01:00Z"}
    }))
    .expect("runtime");
    assert!(machine.created_by_easylabs);
    assert_eq!(machine.image_version.as_deref(), Some("2026.10"));
    assert_eq!(connection.map(|c| c.expires_unix), Some(60));
    assert!(parse_runtime(&json!({"name": "runtimes/../x"})).is_err());
}
