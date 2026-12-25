//! The messages between the thread of the caller, which holds the tensor operations, and
//! the thread of the script, which holds the script language.
//!
//! A script needs [`Ops`](easylabs_api::Ops) while it runs, but the caller lends them only
//! for the duration of one block method, and the script language accepts only functions
//! that live as long as it does. So the script runs on a thread of its own and asks the
//! caller for every tensor operation; the caller answers until the script is done. No
//! tensor operation ever runs on the thread of the script.

use crate::error::{Fault, Report, ScriptError};
use crate::value::Value;
use easylabs_api::{Binary, Comparison, Distribution, ParamGroup, Reduction, TensorHandle, Unary};
use easylabs_ir::DType;
use std::collections::BTreeMap;
use std::time::Instant;

/// What the caller sends to the script.
#[derive(Debug)]
pub(crate) enum ToScript {
    /// Call a function of the script.
    Call(Call),
    /// The answer to the last request of the script.
    Reply(Result<Reply, Halt>),
    /// Forget the instance served so far: the calls from now on are those of another one, with
    /// these settings.
    Renew(BTreeMap<String, Value>),
    /// End the thread.
    Quit,
}

/// What the script sends to the caller.
#[derive(Debug)]
pub(crate) enum ToCaller {
    /// The script was compiled and its top-level statements ran: the names and numbers of
    /// inputs of its functions, or why it failed.
    Loaded(Result<Vec<(String, usize)>, ScriptError>),
    /// A tensor operation the caller has to run.
    /// It comes with the place of the call in the source.
    Request(Request, Place),
    /// The call ended.
    Done(Result<Value, ScriptError>, Spent),
}

/// What a call of a function used.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Spent {
    /// The operations of the script language, counted from the start of the call of the
    /// block method.
    pub operations: u64,
    /// Whether a plain number was rounded; known for [`Numbers::Noted`] only.
    pub rounded: bool,
}

/// A call of one function of the script.
#[derive(Debug)]
pub(crate) struct Call {
    /// The name of the function.
    pub function: &'static str,
    /// The values it is called with.
    pub args: Vec<Value>,
    /// What the host functions can tell the script during this call.
    pub context: Context,
    /// When the time of the call of the block method is up.
    pub deadline: Option<Instant>,
    /// The operations of the script language the call of the block method used before
    /// this function: they count against the same limit.
    pub operations: u64,
}

/// What the host functions can tell the script during one call.
#[derive(Debug, Clone, Default)]
pub(crate) struct Context {
    /// The number of the training step, for `step_number()`.
    pub step: Option<u64>,
    /// The trainable tensor an optimizer changes, for `param_name()`, `param_group()` and
    /// the state of that tensor.
    pub param: Option<(String, ParamGroup)>,
    /// Whether a layer runs as part of a training step, for `training()`.
    pub training: Option<bool>,
    /// Whether `reevaluate` is available.
    pub reevaluate: bool,
    /// Whether tensor operations are available. A layer that only describes types has none.
    pub tensors: bool,
    /// Whether the function that runs is `reference` of the script, which computes with
    /// plain numbers only.
    pub reference: bool,
    /// How plain numbers with a point are computed.
    pub numbers: Numbers,
}

/// How the script language computes plain numbers with a point during one call. Every way
/// gives the nearest `f64` first; the other two exist to compute a call once more and see
/// what its roundings do to its result.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Numbers {
    /// Every result is the nearest `f64`.
    #[default]
    Plain,
    /// As `Plain`, and the thread notes whether anything was rounded and how every
    /// comparison, `floor` and the like came out.
    Noted,
    /// Every rounded result is moved to a neighbouring `f64`, up or down at random from
    /// this seed; comparisons and the like come out as in the last `Noted` call.
    Nudged(u64),
}

/// Line and column in the source, counted from 1, as far as they are known.
pub(crate) type Place = (Option<u32>, Option<u32>);

/// A tensor operation the script asks the caller to run. A plain number crosses as the
/// `f64` it is; it has passed [`crate::exact`], so it becomes the `f32` of a tensor by one
/// rounding.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Request {
    TensorF32(Vec<usize>, Vec<f64>),
    TensorI64(Vec<usize>, Vec<i64>),
    Scalar(f64),
    Full(Vec<usize>, f64),
    Shape(TensorHandle),
    DType(TensorHandle),
    Item(TensorHandle),
    Unary(Unary, TensorHandle),
    Binary(Binary, TensorHandle, TensorHandle),
    Compare(Comparison, TensorHandle, TensorHandle),
    Where(TensorHandle, TensorHandle, TensorHandle),
    Cast(TensorHandle, DType),
    Matmul(TensorHandle, TensorHandle),
    Transpose(TensorHandle, usize, usize),
    Reshape(TensorHandle, Vec<usize>),
    Slice(TensorHandle, usize, usize, usize),
    Select(TensorHandle, usize, TensorHandle),
    Gather(TensorHandle, usize, TensorHandle),
    Reduce(Reduction, TensorHandle, Option<usize>),
    Argmax(TensorHandle, usize),
    Softmax(TensorHandle, usize),
    LogSoftmax(TensorHandle, usize),
    Random(Distribution, Vec<usize>),
    Detach(TensorHandle),
    Norm(TensorHandle),
    LayerNorm(TensorHandle, TensorHandle, TensorHandle, f64),
    RmsNorm(TensorHandle, TensorHandle, f64),
    State(String),
    SetState(String, TensorHandle),
    Reevaluate(Vec<TensorHandle>),
}

/// The answer of the caller to a [`Request`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Reply {
    Tensor(TensorHandle),
    Shape(Vec<usize>),
    DType(DType),
    Number(f64),
    MaybeTensor(Option<TensorHandle>),
    Unit,
    Evaluation(TensorHandle, Vec<TensorHandle>),
}

/// A reason the host stops a script in the middle of a call. The script cannot catch it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Halt {
    /// The kind of error the call ends with.
    pub kind: Fault,
    /// What happened.
    pub what: String,
    /// What to do.
    pub hint: String,
    /// The technical message, such as the error of the tensor operations.
    pub detail: Option<String>,
    /// Line and column of the call of the host function that stopped, once known. The
    /// script language replaces the position of a halt with that of the outermost call on
    /// its way out, so the host function notes it here.
    pub place: Option<Place>,
}

impl Halt {
    /// A halt of this kind.
    pub(crate) fn new(kind: Fault, what: impl Into<String>, hint: impl Into<String>) -> Self {
        Self {
            kind,
            what: what.into(),
            hint: hint.into(),
            detail: None,
            place: None,
        }
    }

    /// The same halt at this line and column, unless it has a place already.
    pub(crate) fn placed(self, line: Option<u32>, column: Option<u32>) -> Self {
        Self {
            place: self.place.or(Some((line, column))),
            ..self
        }
    }

    /// The same halt with a technical message.
    pub(crate) fn with_detail(self, detail: impl Into<String>) -> Self {
        Self {
            detail: Some(detail.into()),
            ..self
        }
    }

    /// The error this halt ends the call with, placed at a position of `source`.
    pub(crate) fn into_error(
        self,
        source: &str,
        line: Option<u32>,
        column: Option<u32>,
    ) -> ScriptError {
        let (line, column) = self.place.unwrap_or((line, column));
        let mut report = Report::new(self.what, self.hint).at(source, line, column);
        report.detail = self.detail;
        self.kind.with(report)
    }
}

/// The halt for a call whose time of `millis` milliseconds is up.
pub(crate) fn out_of_time(millis: u64) -> Halt {
    Halt::new(
        Fault::TimeLimit,
        format!("one call of the script took longer than {millis} ms and was stopped"),
        "compute on whole tensors instead of single numbers, use smaller tensors in large \
         operations such as `matmul`, and check for endless loops; the limit \
         `max_call_millis` comes from the safety profile of the project",
    )
}

/// The halt for a call that ran more operations of the script language than `limit`.
pub(crate) fn too_many_operations(limit: u64) -> Halt {
    Halt::new(
        Fault::TooManyOperations,
        format!(
            "the script ran more than {limit} operations in one call; all functions a call \
             runs share this limit"
        ),
        "look for a loop that does not end, or compute on whole tensors instead of single \
         numbers; the limit `max_operations` comes from the safety profile of the project",
    )
}

impl Halt {
    /// The error of this halt, without a place in the source.
    pub(crate) fn into_plain_error(self) -> ScriptError {
        let mut report = Report::new(self.what, self.hint);
        report.detail = self.detail;
        self.kind.with(report)
    }
}

/// The error for a thread of the script that is gone.
pub(crate) fn stopped() -> ScriptError {
    Fault::HostStopped.with(Report::new(
        "the thread that runs the script ended unexpectedly",
        "this is a fault of EasyLabs, not of the script; please report it with the script",
    ))
}
