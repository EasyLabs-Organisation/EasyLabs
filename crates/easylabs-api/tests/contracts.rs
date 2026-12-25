//! The contracts of optimizer and engine, exercised with small implementations.

mod common;

use common::{learning_limits, registry, values};
use easylabs_api::{
    Batch, BlockError, CompileRequest, DeviceInfo, Engine, EngineError, EvalReport, Evaluation,
    HostTensor, Ops, Optimizer, ParamGroup, ParamStep, PlanError, PortTypes, RefOps, Session,
    StepInfo, StepReport, TensorHandle, UseError, plan_graph,
};
use easylabs_ir::{
    BlockId, BlockUse, DeviceChoice, EngineInfo, Graph, NodeId, ParamValue, SCHEMA_VERSION,
    VerifiedFile, fingerprint, verify_file,
};
use std::{fs, path::Path};

fn block_use(id: &str, params: &[(&str, ParamValue)]) -> BlockUse {
    BlockUse {
        id: BlockId::new(id),
        params: values(params),
    }
}

/// Half the sum of the squares of all tensors; its gradient is the tensor itself.
fn half_squared_norm(ops: &mut dyn Ops, at: &[TensorHandle]) -> Result<Evaluation, BlockError> {
    let mut loss = ops.scalar(0.0)?;
    for tensor in at {
        let squares = ops.square(*tensor)?;
        let total = ops.sum(squares)?;
        let half = ops.mul_scalar(total, 0.5)?;
        loss = ops.add(loss, half)?;
    }
    Ok(Evaluation {
        loss,
        gradients: at.to_vec(),
    })
}

#[test]
fn an_optimizer_for_one_tensor_is_applied_to_every_tensor() {
    let mut ops = RefOps::new(0);
    let mut optimizer = registry()
        .optimizer(&block_use(
            "test.momentum",
            &[("momentum", ParamValue::Float(0.5))],
        ))
        .unwrap();
    let values = [
        ops.tensor_f32(&[2], &[1.0, 2.0]).unwrap(),
        ops.scalar(10.0).unwrap(),
    ];
    let gradients = [
        ops.tensor_f32(&[2], &[1.0, -1.0]).unwrap(),
        ops.scalar(4.0).unwrap(),
    ];
    let steps: Vec<ParamStep<'_>> = ["a/weight", "b/bias"]
        .into_iter()
        .zip(values.iter().zip(&gradients))
        .map(|(name, (value, gradient))| ParamStep {
            name,
            group: ParamGroup::Weight,
            value: *value,
            gradient: *gradient,
        })
        .collect();
    let info = StepInfo {
        step: 0,
        learning_rate: 0.5,
    };
    let mut never = |_: &mut dyn Ops, _: &[TensorHandle]| -> Result<Evaluation, BlockError> {
        panic!("an optimizer for one tensor does not evaluate the loss again")
    };

    let renewed = optimizer
        .step_all(&mut ops, &steps, &info, &mut never)
        .unwrap();

    assert_eq!(renewed.len(), 2);
    assert_eq!(ops.read(renewed[0]), Ok(vec![0.5, 2.5]));
    assert_eq!(ops.read(renewed[1]), Ok(vec![8.0]));
    // Each tensor has a velocity of its own under its name.
    let keys: Vec<&str> = ops.state_keys().collect();
    assert_eq!(keys, ["a/weight/velocity", "b/bias/velocity"]);

    // The second step uses the velocity of the first: v = 0.5 * 1 + 1 = 1.5.
    ops.end_step();
    let value = ops.tensor_f32(&[2], &[0.5, 2.5]).unwrap();
    let gradient = ops.tensor_f32(&[2], &[1.0, -1.0]).unwrap();
    let again = ParamStep {
        name: "a/weight",
        group: ParamGroup::Weight,
        value,
        gradient,
    };
    let renewed = optimizer.step(&mut ops, &again, &info).unwrap();
    assert_eq!(ops.read(renewed), Ok(vec![-0.25, 3.25]));
}

/// Gradient descent that halves its step until the loss goes down: it needs all tensors
/// at once and the loss at other points.
struct Backtracking;

impl Optimizer for Backtracking {
    fn step(
        &mut self,
        ops: &mut dyn Ops,
        param: &ParamStep<'_>,
        info: &StepInfo,
    ) -> Result<TensorHandle, BlockError> {
        let change = ops.mul_scalar(param.gradient, info.learning_rate)?;
        Ok(ops.sub(param.value, change)?)
    }

    fn step_all(
        &mut self,
        ops: &mut dyn Ops,
        params: &[ParamStep<'_>],
        info: &StepInfo,
        reevaluate: &mut easylabs_api::Reevaluate<'_>,
    ) -> Result<Vec<TensorHandle>, BlockError> {
        let current: Vec<TensorHandle> = params.iter().map(|param| param.value).collect();
        let before = reevaluate(ops, &current)?;
        let before = ops.item(before.loss)?;
        let mut rate = info.learning_rate;
        loop {
            let trial = StepInfo {
                learning_rate: rate,
                ..*info
            };
            let moved = params
                .iter()
                .map(|param| self.step(ops, param, &trial))
                .collect::<Result<Vec<_>, _>>()?;
            let after = reevaluate(ops, &moved)?;
            if ops.item(after.loss)? < before || rate < 1e-6 {
                return Ok(moved);
            }
            rate *= 0.5;
        }
    }
}

#[test]
fn an_optimizer_for_all_tensors_can_evaluate_the_loss_again() {
    let mut ops = RefOps::new(0);
    let value = ops.tensor_f32(&[2], &[3.0, -4.0]).unwrap();
    let start = half_squared_norm(&mut ops, &[value]).unwrap();
    assert_eq!(ops.item(start.loss), Ok(12.5));
    let steps = [ParamStep {
        name: "w",
        group: ParamGroup::Weight,
        value,
        gradient: start.gradients[0],
    }];
    // A rate of 4 overshoots (x - 4x = -3x); the search halves it twice, to 1.
    let info = StepInfo {
        step: 0,
        learning_rate: 4.0,
    };
    let mut evaluations = 0;
    let mut counted = |ops: &mut dyn Ops, at: &[TensorHandle]| {
        evaluations += 1;
        half_squared_norm(ops, at)
    };

    let renewed = Backtracking
        .step_all(&mut ops, &steps, &info, &mut counted)
        .unwrap();

    assert_eq!(ops.read(renewed[0]), Ok(vec![0.0, 0.0]));
    assert_eq!(
        evaluations, 4,
        "once at the start, then for the rates 4, 2 and 1"
    );
}

/// An engine that checks requests like a real one and trains nothing.
struct CheckingEngine {
    has_gpu: bool,
}

struct IdleSession {
    steps: u64,
}

impl Engine for CheckingEngine {
    fn info(&self) -> EngineInfo {
        EngineInfo {
            name: "checking".to_owned(),
            version: "0".to_owned(),
        }
    }

    fn devices(&self) -> Vec<DeviceInfo> {
        let mut devices = vec![DeviceInfo {
            kind: DeviceChoice::Cpu,
            name: "processor".to_owned(),
            repeats_exactly: true,
        }];
        if self.has_gpu {
            devices.push(DeviceInfo {
                kind: DeviceChoice::Gpu,
                name: "a graphics card".to_owned(),
                repeats_exactly: false,
            });
        }
        devices
    }

    fn compile(&self, request: &CompileRequest<'_>) -> Result<Box<dyn Session>, EngineError> {
        if !self
            .devices()
            .iter()
            .any(|device| device.kind == request.device)
        {
            return Err(EngineError::DeviceUnavailable {
                requested: request.device,
                reason: "this machine lists no graphics adapter".to_owned(),
            });
        }
        plan_graph(
            request.graph,
            request.registry,
            request.limits,
            request.batch,
        )?;
        let recipe = |role, source| EngineError::Recipe { role, source };
        request
            .registry
            .loss(request.loss)
            .map_err(|source| recipe("loss", source))?;
        request
            .registry
            .optimizer(request.optimizer)
            .map_err(|source| recipe("optimizer", source))?;
        request
            .registry
            .schedule(request.schedule)
            .map_err(|source| recipe("schedule", source))?;
        Ok(Box::new(IdleSession { steps: 0 }))
    }
}

impl Session for IdleSession {
    fn steps_done(&self) -> u64 {
        self.steps
    }

    fn train_step(&mut self, batch: &Batch) -> Result<StepReport, EngineError> {
        if !batch.contains_key("ids") {
            return Err(EngineError::Batch {
                field: "ids".to_owned(),
                reason: "is missing".to_owned(),
            });
        }
        let step = self.steps;
        self.steps += 1;
        Ok(StepReport {
            step,
            loss: 1.0,
            learning_rate: 0.5,
        })
    }

    fn eval(&mut self, _batch: &Batch) -> Result<EvalReport, EngineError> {
        Ok(EvalReport {
            loss: None,
            outputs: Vec::new(),
        })
    }

    fn save(&self, path: &Path) -> Result<easylabs_ir::Written, EngineError> {
        Err(EngineError::Checkpoint {
            path: path.display().to_string(),
            reason: "cannot be written: this session keeps nothing".to_owned(),
            cause: None,
        })
    }

    fn load(&mut self, checkpoint: VerifiedFile) -> Result<(), EngineError> {
        Err(EngineError::Checkpoint {
            path: checkpoint.path().display().to_string(),
            reason: "belongs to another model".to_owned(),
            cause: None,
        })
    }
}

fn empty_graph() -> Graph {
    Graph {
        schema_version: SCHEMA_VERSION,
        name: "empty".to_owned(),
        nodes: Vec::new(),
        outputs: Vec::new(),
    }
}

/// Compiles `graph` with the blocks of the test registry on `device`.
fn compile(
    engine: &CheckingEngine,
    graph: &Graph,
    loss: &str,
    device: DeviceChoice,
) -> Result<Box<dyn Session>, EngineError> {
    let rate = [("rate", ParamValue::Float(0.5))];
    engine.compile(&CompileRequest {
        graph,
        registry: &registry(),
        limits: &learning_limits(),
        batch: &PortTypes::new(),
        loss: &block_use(loss, &[]),
        optimizer: &block_use("test.momentum", &[]),
        schedule: &block_use("test.constant", &rate),
        total_steps: 10,
        device,
        seed: 1,
    })
}

#[test]
fn an_engine_is_used_through_the_two_traits() {
    let engine: Box<dyn Engine> = Box::new(CheckingEngine { has_gpu: false });
    assert_eq!(engine.info().name, "checking");
    assert_eq!(engine.devices().len(), 1);

    let engine = CheckingEngine { has_gpu: false };
    let mut session = compile(&engine, &empty_graph(), "test.mse", DeviceChoice::Cpu)
        .ok()
        .unwrap();
    let batch = Batch::from([(
        "ids".to_owned(),
        HostTensor::i64(vec![1, 2], vec![3, 4]).unwrap(),
    )]);
    assert_eq!(session.train_step(&batch).unwrap().step, 0);
    assert_eq!(session.train_step(&batch).unwrap().step, 1);
    assert_eq!(session.steps_done(), 2);
    assert_eq!(session.eval(&batch).unwrap().loss, None);

    let error = session.train_step(&Batch::new()).unwrap_err();
    assert_eq!(error.code(), "EL-API-402");
    assert_eq!(error.to_string(), "the batch field \"ids\" is missing");
    let folder =
        std::env::temp_dir().join(format!("easylabs-api-contracts-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("step-10.safetensors");
    fs::write(&path, b"weights").unwrap();
    let checkpoint = verify_file(&path, &fingerprint(b"weights"), None, 1_024).unwrap();
    let error = session.load(checkpoint).unwrap_err();
    fs::remove_dir_all(&folder).unwrap();
    assert_eq!(error.code(), "EL-API-405");
    assert!(
        error
            .to_string()
            .ends_with("step-10.safetensors\" belongs to another model"),
        "{error}"
    );
    assert_eq!(
        session.save(Path::new("x")).unwrap_err().code(),
        "EL-API-405"
    );
}

#[test]
fn a_missing_graphics_card_is_a_message_that_offers_the_processor() {
    let engine = CheckingEngine { has_gpu: false };
    let error = compile(&engine, &empty_graph(), "test.mse", DeviceChoice::Gpu)
        .err()
        .unwrap();

    assert_eq!(error.code(), "EL-API-401");
    assert!(error.can_fall_back_to_cpu());
    assert_eq!(
        error.to_string(),
        "no usable graphics card was found: this machine lists no graphics adapter. The run \
         can use the processor instead: set the device to \"cpu\""
    );

    let with_card = CheckingEngine { has_gpu: true };
    assert!(compile(&with_card, &empty_graph(), "test.mse", DeviceChoice::Gpu).is_ok());
}

#[test]
fn only_a_missing_graphics_card_offers_the_processor() {
    let no_processor = EngineError::DeviceUnavailable {
        requested: DeviceChoice::Cpu,
        reason: "the processor lacks an instruction".to_owned(),
    };
    assert!(!no_processor.can_fall_back_to_cpu());
    assert!(
        no_processor
            .to_string()
            .starts_with("no usable processor was found")
    );
    let other = EngineError::NonFiniteLoss {
        step: 7,
        loss: f32::NAN,
    };
    assert!(!other.can_fall_back_to_cpu());
}

#[test]
fn faults_of_graph_and_recipe_keep_their_codes_through_the_engine() {
    let engine = CheckingEngine { has_gpu: false };

    let mut graph = empty_graph();
    graph.nodes.push(easylabs_ir::Node {
        id: NodeId::new("first"),
        block: BlockId::new("std.missing"),
        inputs: Default::default(),
        params: Default::default(),
    });
    let error = compile(&engine, &graph, "test.mse", DeviceChoice::Cpu)
        .err()
        .unwrap();
    assert_eq!(error.code(), "EL-API-211");
    assert_eq!(
        error,
        EngineError::Plan(PlanError::Block {
            node: NodeId::new("first"),
            source: UseError::UnknownBlock {
                block: BlockId::new("std.missing")
            },
        })
    );
    assert_eq!(
        error.to_string(),
        "node \"first\": the block \"std.missing\" is not known"
    );

    let error = compile(&engine, &empty_graph(), "test.momentum", DeviceChoice::Cpu)
        .err()
        .unwrap();
    assert_eq!(error.code(), "EL-API-212");
    assert!(
        error
            .to_string()
            .starts_with("the loss of the recipe cannot be used: the block"),
        "{error}"
    );
}

#[test]
fn every_failure_of_a_step_has_its_own_code_and_says_what_to_do() {
    let not_finite = EngineError::NonFiniteLoss {
        step: 12,
        loss: f32::INFINITY,
    };
    assert_eq!(not_finite.code(), "EL-API-404");
    assert_eq!(
        not_finite.to_string(),
        "the loss is inf at step 12; the step was not applied. A smaller learning rate or a \
         look at the data usually helps"
    );

    let in_block = EngineError::Block {
        place: "node \"attn\"".to_owned(),
        source: BlockError::Unsupported {
            what: "second derivatives".to_owned(),
        },
    };
    assert_eq!(in_block.code(), "EL-API-403");
    assert_eq!(
        in_block.to_string(),
        "node \"attn\": the block needs second derivatives, which is not available"
    );

    let unsupported = EngineError::Unsupported {
        what: "second derivatives".to_owned(),
    };
    assert_eq!(unsupported.code(), "EL-API-406");
    let backend = EngineError::Backend {
        reason: "the device was lost".to_owned(),
    };
    assert_eq!(backend.code(), "EL-API-407");
    assert_eq!(
        backend.to_string(),
        "the engine failed: the device was lost"
    );
}

#[test]
fn tensor_operations_without_a_size_of_their_states_refuse_to_guess_it() {
    // Recording operations keep no shapes of states: the default answers that it cannot
    // tell the shape without a copy, and makes none. Before, it copied the state.
    let mut ops = common::recording::RecordingOps::new(0);
    let kept = ops.tensor_f32(&[3], &[1.0, 2.0, 3.0]).unwrap();
    ops.set_state("velocity", kept).unwrap();
    let before = ops.scalar(0.0).unwrap();
    match ops.state_shape("velocity") {
        Err(error @ easylabs_api::OpsError::Unsupported { .. }) => {
            assert!(error.to_string().contains("state_shape"), "{error}");
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    let after = ops.scalar(0.0).unwrap();
    assert_eq!(after.raw(), before.raw() + 1);
}
