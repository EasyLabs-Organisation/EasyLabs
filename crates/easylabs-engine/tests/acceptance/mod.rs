//! The acceptance check of every standard block on the processor, one test per block: they
//! run side by side, and each says for itself how it ended.

use crate::common::say;
use easylabs_api::{CheckSettings, GradientCheck, Ops, OpsError, ValueCheck, check_block};
use easylabs_engine::{BurnEngine, standard_registry};
use easylabs_ir::{BlockId, DeviceChoice};
use std::{ops::Range, time::Instant};

/// What the check has to say about a standard block besides that it is accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Promise {
    /// Its gradient agrees with its values at every random point, and its values agree with
    /// a reference.
    Derived,
    /// It has no gradient to check, as token ids and schedules have none; its values agree
    /// with a reference.
    Computed,
    /// It is an optimizer, which has no gradient to check and states no reference: its steps
    /// are held to the rules of the check and to the fixed examples in `recipe_blocks.rs`.
    Consistent,
}

/// Makes the module it stands in one of tests: one for every standard block, with the probe
/// points of the seeds given, and one that no block is left out.
macro_rules! every_standard_block {
    ($seeds:expr) => {
        $crate::acceptance::every_standard_block! { $seeds;
            adamw: "std.adamw" is Consistent;
            add: "std.add" is Derived;
            attention: "std.attention" is Derived;
            constant: "std.constant" is Computed;
            cosine: "std.cosine" is Computed;
            cross_entropy: "std.cross_entropy" is Derived;
            embedding: "std.embedding" is Derived;
            ffn: "std.ffn" is Derived;
            gelu: "std.gelu" is Derived;
            grouped_attention: "std.grouped_attention" is Derived;
            head: "std.head" is Derived;
            input_ids: "std.input_ids" is Computed;
            layernorm: "std.layernorm" is Derived;
            linear: "std.linear" is Derived;
            moe_router: "std.moe_router" is Derived;
            moe_scale: "std.moe_scale" is Derived;
            position: "std.position" is Derived;
            rmsnorm: "std.rmsnorm" is Derived;
            rope: "std.rope" is Derived;
            sgd: "std.sgd" is Consistent;
            swiglu: "std.swiglu" is Derived;
            tied_embedding: "std.tied_embedding" is Derived;
            tied_head: "std.tied_head" is Derived;
        }
    };
    ($seeds:expr; $($test:ident: $id:literal is $promise:ident;)+) => {
        $(
            #[test]
            fn $test() {
                $crate::acceptance::passes(
                    $id,
                    $seeds,
                    $crate::acceptance::Promise::$promise,
                );
            }
        )+

        #[test]
        fn no_block_is_left_out() {
            $crate::acceptance::are_all_standard_blocks(&[$($id),+]);
        }
    };
}
pub(crate) use every_standard_block;

/// Checks the standard block `id` with the probe points of every seed of `seeds` and
/// requires what is promised of it. Every seed is checked, and all at which the block does
/// not keep the promise are named together.
pub fn passes(id: &str, seeds: Range<u64>, promise: Promise) {
    let registry = standard_registry().unwrap();
    let block = registry.get(&BlockId::new(id)).unwrap();
    let mut runs = 0usize;
    let mut cpu_ops = |seed: u64| -> Result<Box<dyn Ops>, OpsError> {
        runs += 1;
        BurnEngine::new().ops(DeviceChoice::Cpu, seed)
    };
    let started = Instant::now();
    let mut broken = Vec::new();
    for seed in seeds.clone() {
        let settings = CheckSettings {
            seed,
            ..CheckSettings::default()
        };
        let report = match check_block(block, &mut cpu_ops, &settings) {
            Ok(report) => report,
            Err(error) => {
                broken.push(format!("seed {seed}: {error}"));
                continue;
            }
        };
        let gradient = match promise {
            Promise::Derived => GradientCheck::Passed {
                points: settings.points,
            },
            Promise::Computed | Promise::Consistent => GradientCheck::NotApplicable,
        };
        let values = match promise {
            Promise::Derived | Promise::Computed => ValueCheck::Reference,
            Promise::Consistent => ValueCheck::ConsistentOnly,
        };
        let promised = (promise != Promise::Consistent, values, gradient);
        let found = (report.is_verified(), report.values, report.gradient);
        if found != promised {
            broken.push(format!(
                "seed {seed}: verified, values and gradient are {found:?}, promised {promised:?}"
            ));
        }
    }
    say(&format!(
        "{id}, seeds {seeds:?}: {runs} runs of the block in {:.1?}, {} seeds not as promised",
        started.elapsed(),
        broken.len()
    ));
    assert!(broken.is_empty(), "{id}: {broken:#?}");
}

/// Requires `ids` to be the ids of all standard blocks.
pub fn are_all_standard_blocks(ids: &[&str]) {
    let registry = standard_registry().unwrap();
    let all: Vec<&str> = registry.specs().map(|spec| spec.id.as_str()).collect();
    assert_eq!(ids, all);
}
