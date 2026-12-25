//! Runs the device detection on this computer and prints the result as JSON.
//!
//! ```text
//! cargo run --locked --offline -p easylabs-devices --example detect -- [timeout in ms]
//! ```
//!
//! The output holds the inventory, the verdicts with the standard device, the hardware
//! profile for the components, and the fit of two example runs on the standard device and
//! on the processor. It names no user, computer or folder.

use easylabs_devices::{
    DType, DetectOptions, DeviceRef, FitPolicy, Mode, ModelShape, Optimizer, Rules, RunPlan,
    assess, check_fit, detect, hardware_profile, probes::default_probes, select,
};
use std::process::ExitCode;
use std::time::Duration;

/// The time limit for all probes together when none is given.
const DEFAULT_TIMEOUT_MS: u64 = 20_000;

fn main() -> ExitCode {
    match run() {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("detect: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<String, Box<dyn std::error::Error>> {
    let timeout_ms = match std::env::args().nth(1) {
        Some(text) => text.parse::<u64>()?,
        None => DEFAULT_TIMEOUT_MS,
    };
    let inventory = detect(
        default_probes(),
        &DetectOptions {
            probe_timeout: Duration::from_millis(timeout_ms),
        },
    );
    let rules = Rules::engine_defaults();
    let assessment = assess(&inventory, &rules);
    let selection = select(&inventory, &assessment, None)?;
    let profile = hardware_profile(&inventory).map_err(|error| error.to_string());

    // Two example runs: training a model the size of GPT-2 small, and running a model the
    // size of SmolLM2-135M with a long context.
    let plans = [
        (
            "training, 124M parameters, f32, Adam, batch 8, context 1024",
            RunPlan {
                parameters: 124_439_808,
                dtype: DType::F32,
                batch: 8,
                context: 1024,
                mode: Mode::Training {
                    optimizer: Optimizer::Adam,
                },
                shape: Some(ModelShape {
                    layers: 12,
                    hidden: 768,
                    heads: 12,
                }),
            },
        ),
        (
            "inference, 135M parameters, f16, batch 1, context 2048",
            RunPlan {
                parameters: 135_000_000,
                dtype: DType::F16,
                batch: 1,
                context: 2048,
                mode: Mode::Inference,
                shape: Some(ModelShape {
                    layers: 30,
                    hidden: 576,
                    heads: 9,
                }),
            },
        ),
    ];
    let policy = FitPolicy {
        comfortable_percent: 80,
    };
    let mut targets = vec![assessment.recommendation.device.clone()];
    if !targets.contains(&DeviceRef::Processor) {
        targets.push(DeviceRef::Processor);
    }
    let mut fits = Vec::new();
    for (label, plan) in &plans {
        for device in &targets {
            let report = check_fit(&inventory, &assessment, plan, device, policy)?;
            fits.push(serde_json::json!({ "plan": label, "report": report }));
        }
    }

    let output = serde_json::json!({
        "inventory": inventory,
        "assessment": assessment,
        "selection": selection,
        "hardware_profile": match profile {
            Ok(profile) => serde_json::to_value(profile)?,
            Err(error) => serde_json::Value::String(error),
        },
        "fit_policy": policy,
        "fits": fits,
    });
    Ok(serde_json::to_string_pretty(&output)?)
}
