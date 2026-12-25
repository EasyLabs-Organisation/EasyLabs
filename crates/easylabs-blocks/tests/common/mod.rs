//! Helpers shared by the integration tests: a project folder that removes itself, limits,
//! and loading with the tensor operations of the reference or of the test double that can
//! derive.
#![allow(dead_code)]

#[path = "../../../easylabs-api/tests/common/recording.rs"]
pub mod recording;
mod script_limits;

pub use script_limits::{MAX_LOAD_MILLIS, script_limits};

use easylabs_api::{
    Block, BlockFactory, BlockKind, BlockSpec, CheckCase, CheckSettings, ExampleInput, Ops,
    OpsError, PREDICTION, ParamKind, RefOps, Registry, TARGET,
};
use easylabs_blocks::{
    BlockLimits, BlocksError, CancelSignal, ExampleFile, NewBlock, ProjectBlocks, Replicas,
    SourceLanguage, Trust, VariantDiff, create_block, load_project, variant_diff,
};
use easylabs_ir::{BlockId, DType, Dim, Hardware, SafetyProfile, TensorType};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

/// The limits of the standard profile on a machine with 8 GiB, plus the script limits.
pub fn limits() -> BlockLimits {
    let limits = SafetyProfile::Standard.limits(&Hardware { memory_mib: 8_192 });
    BlockLimits::new(&limits, script_limits(), MAX_LOAD_MILLIS)
}

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A project folder inside the target folder of the tests; it is removed when dropped.
pub struct TempProject {
    pub root: PathBuf,
}

impl TempProject {
    /// A new, empty project folder.
    pub fn new(name: &str) -> Self {
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("easylabs-blocks-tests")
            .join(format!("{name}-{}-{number}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("the project folder is created");
        Self { root }
    }

    /// The path of a file inside the project.
    pub fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    /// Writes a file inside the project, creating its folder.
    pub fn write(&self, relative: &str, text: &str) {
        let path = self.path(relative);
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).expect("the folder is created");
        }
        fs::write(path, text).expect("the file is written");
    }

    /// Reads a file of the project.
    pub fn read(&self, relative: &str) -> String {
        fs::read_to_string(self.path(relative)).expect("the file is read")
    }

    /// Whether a file of the project exists.
    pub fn exists(&self, relative: &str) -> bool {
        self.path(relative).exists()
    }

    /// Loads the blocks of the project with operations that can derive.
    pub fn load(&self, trust: &Trust) -> ProjectBlocks {
        let mut make_ops = |seed: u64| -> Result<Box<dyn Ops>, OpsError> {
            Ok(Box::new(recording::RecordingOps::new(seed)))
        };
        load_project(
            &self.root,
            &limits(),
            trust,
            &mut make_ops,
            &CheckSettings::default(),
            &CancelSignal::new(),
        )
        .expect("the project is loaded")
    }

    /// Loads the blocks of the project with the reference operations, which cannot derive.
    pub fn load_reference(&self, trust: &Trust) -> ProjectBlocks {
        let mut make_ops =
            |seed: u64| -> Result<Box<dyn Ops>, OpsError> { Ok(Box::new(RefOps::new(seed))) };
        load_project(
            &self.root,
            &limits(),
            trust,
            &mut make_ops,
            &CheckSettings::default(),
            &CancelSignal::new(),
        )
        .expect("the project is loaded")
    }
}

impl Drop for TempProject {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// A new block of the project without parameters, ports or example.
pub fn new_block(id: &str, kind: BlockKind, language: SourceLanguage, source: &str) -> NewBlock {
    NewBlock {
        id: BlockId::new(id),
        kind,
        title: format!("Block {id}"),
        summary: "A block of the tests.".to_owned(),
        language,
        source: source.to_owned(),
        params: Vec::new(),
        inputs: Vec::new(),
        outputs: Vec::new(),
        example: None,
    }
}

/// Creates a block in the project; it has to succeed.
pub fn create(project: &TempProject, block: &NewBlock) {
    let taken = Registry::new();
    if let Err(error) = create_block(&project.root, block, &limits(), &taken) {
        panic!("the block is not created: {} {error}", error.code());
    }
}

/// The type of a tensor of `f32` values of shape `[batch, 4]`.
pub fn batch_by_four() -> TensorType {
    TensorType {
        dtype: DType::F32,
        shape: vec![Dim::Symbol("batch".to_owned()), Dim::Fixed(4)],
    }
}

/// The example of a loss or metric: prediction and target of shape `[batch, 4]`.
pub fn comparison_example() -> ExampleFile {
    let tensor = ExampleInput {
        tensor_type: batch_by_four(),
        low: -2.0,
        high: 2.0,
    };
    ExampleFile::from(&CheckCase {
        params: BTreeMap::new(),
        inputs: BTreeMap::from([
            (PREDICTION.to_owned(), tensor.clone()),
            (TARGET.to_owned(), tensor),
        ]),
        sizes: BTreeMap::from([("batch".to_owned(), 3)]),
        steps: 4,
        learning_rate: 0.1,
    })
}

/// The example of an optimizer: a tensor of shape `[2, 3]`, 4 steps at a rate of 0.1.
pub fn optimizer_example(params: &[(&str, easylabs_ir::ParamValue)]) -> CheckCase {
    CheckCase {
        params: params
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect(),
        inputs: BTreeMap::from([(
            easylabs_api::PARAMETER.to_owned(),
            ExampleInput {
                tensor_type: TensorType {
                    dtype: DType::F32,
                    shape: vec![Dim::Fixed(2), Dim::Fixed(3)],
                },
                low: -1.0,
                high: 1.0,
            },
        )]),
        sizes: BTreeMap::new(),
        steps: 4,
        learning_rate: 0.1,
    }
}

/// A built-in script block, as a library would register it.
pub fn builtin_script(
    id: &str,
    kind: BlockKind,
    source: &str,
    spec_params: Vec<easylabs_api::ParamSpec>,
    example: CheckCase,
) -> Block {
    let spec = BlockSpec {
        params: spec_params,
        ..BlockSpec::native(id, kind, "Built in", "A block that ships with EasyLabs.")
    };
    easylabs_script::compile(source, kind, &script_limits())
        .expect("the built-in script compiles")
        .into_block(spec, example)
        .expect("the built-in script makes a block")
}

/// A float parameter with a default.
pub fn float_param(name: &str, default: f64) -> easylabs_api::ParamSpec {
    easylabs_api::ParamSpec::optional(
        name,
        ParamKind::Float,
        easylabs_ir::ParamValue::Float(default),
        "A number.",
    )
}

/// A native optimizer that does plain gradient descent.
pub fn native_optimizer(id: &str) -> Block {
    struct Plain;
    impl easylabs_api::Optimizer for Plain {
        fn step(
            &mut self,
            ops: &mut dyn Ops,
            param: &easylabs_api::ParamStep<'_>,
            info: &easylabs_api::StepInfo,
        ) -> Result<easylabs_api::TensorHandle, easylabs_api::BlockError> {
            let moved = ops.mul_scalar(param.gradient, info.learning_rate)?;
            Ok(ops.sub(param.value, moved)?)
        }
    }
    Block {
        spec: BlockSpec {
            params: vec![float_param("momentum", 0.9)],
            ..BlockSpec::native(
                id,
                BlockKind::Optimizer,
                "Momentum",
                "Gradient descent with momentum.",
            )
        },
        example: optimizer_example(&[]),
        factory: BlockFactory::optimizer(|_| Ok(Box::new(Plain))),
    }
}

/// Compares the variant `id` with its starting point, with `known` as the registry of the
/// program and without replicas.
pub fn compare(
    project: &TempProject,
    id: &BlockId,
    known: &Registry,
) -> Result<VariantDiff, BlocksError> {
    variant_diff(&project.root, id, &limits(), known, &Replicas::new())
}

/// The version of the block `id` a change names, under `limits`; empty if it cannot be
/// read, so that the change then fails with the fault of reading the block.
pub fn version_in(root: &Path, id: &BlockId, limits: &BlockLimits) -> String {
    easylabs_blocks::block_version(root, id, limits).unwrap_or_default()
}
