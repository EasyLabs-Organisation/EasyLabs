//! What the host functions on the thread of the script share: the way to the caller, the
//! settings of the block and the context of the current call.

use crate::ScriptLimits;
use crate::error::Fault;
use crate::exact;
use crate::protocol::{
    Context, Halt, Place, Reply, Request, Spent, ToCaller, ToScript, out_of_time,
};
use crate::value::{ScriptTensor, Value};
use crate::worker::rounding::Rounding;
use easylabs_api::TensorHandle;
use rhai::{Array, Dynamic, EvalAltResult, INT, Position};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

/// The error type of a host function.
pub(crate) type Stop = Box<EvalAltResult>;

/// Ends the current call with `halt`; a script cannot catch it.
pub(crate) fn stop(halt: Halt) -> Stop {
    Box::new(EvalAltResult::ErrorTerminated(
        Dynamic::from(halt),
        Position::NONE,
    ))
}

/// Notes the position of the call of a host function in the halt it stopped with.
pub(crate) fn placed<T>(result: Result<T, Stop>, position: Position) -> Result<T, Stop> {
    result.map_err(|stop| match *stop {
        EvalAltResult::ErrorTerminated(token, at) => {
            let token = match token.clone().try_cast::<Halt>() {
                Some(halt) => {
                    let (line, column) = crate::explain::place(position);
                    Dynamic::from(halt.placed(line, column))
                }
                None => token,
            };
            Box::new(EvalAltResult::ErrorTerminated(token, at))
        }
        other => Box::new(other),
    })
}

/// The halt for a value of the wrong kind given to a host function.
pub(crate) fn wrong_value(function: &str, needed: &str, given: &Dynamic) -> Stop {
    let words = describe(given);
    let hint = if given.is_unit() {
        "the value is `()` (nothing): a variable that was never given a value, a misspelled \
         name in `state(...)`, or `state(...)` on the first step, before anything was kept; \
         check with `if x == () { ... }`"
            .to_owned()
    } else if given.is::<ScriptTensor>() {
        "to combine two tensors use `+ - * /` or `mul`; `item(x)` reads the number of a tensor \
         that holds one value"
            .to_owned()
    } else {
        match crate::catalog::lookup(function) {
            Some(entry) => format!("it is called as `{}`", entry.signature),
            None => "check the value given here".to_owned(),
        }
    };
    stop(Halt::new(
        Fault::WrongArguments,
        format!("`{function}` needs {needed}, but it was given {words}"),
        hint,
    ))
}

/// A value of the script language in words.
pub(crate) fn describe(value: &Dynamic) -> &'static str {
    if value.is::<ScriptTensor>() {
        "a tensor"
    } else if value.is_unit() {
        "nothing (`()`)"
    } else if value.is_float() {
        "a number"
    } else if value.is_int() {
        "a whole number"
    } else if value.is_string() {
        "text"
    } else if value.is_array() {
        "a list"
    } else if value.is_map() {
        "a map"
    } else if value.is_bool() {
        "true or false"
    } else {
        "a value of another type"
    }
}

/// The shared part of all host functions of one script.
pub(crate) struct Link {
    outbox: Sender<ToCaller>,
    inbox: Receiver<ToScript>,
    settings: RefCell<BTreeMap<String, Value>>,
    context: RefCell<Context>,
    deadline: Cell<Option<Instant>>,
    /// The operations of the script language the call of the block method used so far, over
    /// all functions it ran.
    operations: Cell<u64>,
    /// How plain numbers with a point are computed in the current call.
    rounding: Rounding,
    /// The place of the last call of a host function.
    place: Cell<Place>,
    limits: ScriptLimits,
}

impl Link {
    /// A link over these channels.
    pub(crate) fn new(
        outbox: Sender<ToCaller>,
        inbox: Receiver<ToScript>,
        settings: BTreeMap<String, Value>,
        limits: ScriptLimits,
    ) -> Self {
        Self {
            outbox,
            inbox,
            settings: RefCell::new(settings),
            context: RefCell::new(Context::default()),
            deadline: Cell::new(None),
            operations: Cell::new(0),
            rounding: Rounding::default(),
            place: Cell::new((None, None)),
            limits,
        }
    }

    /// Sends a message to the caller; `false` if the caller is gone.
    pub(crate) fn send(&self, message: ToCaller) -> bool {
        self.outbox.send(message).is_ok()
    }

    /// The next message of the caller, or `None` if the caller is gone.
    pub(crate) fn receive(&self) -> Option<ToScript> {
        self.inbox.recv().ok()
    }

    /// The limits of the script.
    pub(crate) fn limits(&self) -> &ScriptLimits {
        &self.limits
    }

    /// Serves another instance of the block from now on, with these settings. Nothing the
    /// instance before it left stays.
    pub(crate) fn renew(&self, settings: BTreeMap<String, Value>) {
        *self.settings.borrow_mut() = settings;
        self.rounding.forget();
        self.begin(Context::default(), None, 0);
    }

    /// Starts loading the script; the time limit starts now.
    pub(crate) fn begin_loading(&self) {
        let deadline = self
            .limits
            .max_call_millis
            .and_then(|millis| Instant::now().checked_add(Duration::from_millis(millis)));
        self.begin(Context::default(), deadline, 0);
    }

    /// Starts a function with this context, the deadline of the call of the block method
    /// and the operations that call used before.
    pub(crate) fn begin(&self, context: Context, deadline: Option<Instant>, operations: u64) {
        self.rounding.begin(context.numbers);
        self.place.set((None, None));
        *self.context.borrow_mut() = context;
        self.deadline.set(deadline);
        self.operations.set(operations);
    }

    /// Notes one more operation of the script language, and returns how many the call of the
    /// block method used so far.
    pub(crate) fn count_operation(&self) -> u64 {
        let total = self.operations.get().saturating_add(1);
        self.operations.set(total);
        total
    }

    /// What the call used so far.
    pub(crate) fn spent(&self) -> Spent {
        Spent {
            operations: self.operations.get(),
            rounded: self.rounding.rounded(),
        }
    }

    /// How plain numbers with a point are computed.
    pub(crate) fn rounding(&self) -> &Rounding {
        &self.rounding
    }

    /// Notes the place of the call of a host function, for the requests it sends.
    pub(crate) fn at(&self, position: Position) {
        self.place.set(crate::explain::place(position));
    }

    /// Whether the time of the current call is up.
    pub(crate) fn time_is_up(&self) -> bool {
        self.deadline
            .get()
            .is_some_and(|deadline| Instant::now() > deadline)
    }

    /// The halt for a call whose time is up.
    pub(crate) fn out_of_time(&self) -> Halt {
        out_of_time(self.limits.max_call_millis.unwrap_or_default())
    }

    /// The context of the current call.
    pub(crate) fn context(&self) -> Context {
        self.context.borrow().clone()
    }

    /// The value of the setting `name`.
    pub(crate) fn setting(&self, name: &str) -> Result<Dynamic, Stop> {
        let settings = self.settings.borrow();
        match settings.get(name) {
            Some(value) => Ok(value.clone().into_dynamic()),
            None => {
                let names: Vec<&str> = settings.keys().map(String::as_str).collect();
                let hint = match crate::similar::closest(name, names.iter().copied()) {
                    Some(close) => format!("did you mean `{close}`?"),
                    None if names.is_empty() => "this block has no settings; they are declared \
                                                 with the parameters of the block"
                        .to_owned(),
                    None => format!("the settings of this block are: {}", names.join(", ")),
                };
                Err(stop(Halt::new(
                    Fault::WrongArguments,
                    format!("the block has no setting `{name}`"),
                    hint,
                )))
            }
        }
    }

    /// Asks the caller to run a tensor operation and waits for the answer.
    pub(crate) fn ask(&self, request: Request) -> Result<Reply, Stop> {
        if self.context.borrow().reference {
            return Err(stop(Halt::new(
                Fault::NotAvailable,
                "`reference` computes with plain numbers, not with tensors",
                "its inputs are lists of numbers: go through them with `for` and add up with \
                 `+=`; so it computes the result on a way of its own, which is what makes it \
                 worth comparing with",
            )));
        }
        if !self.context.borrow().tensors {
            return Err(stop(Halt::new(
                Fault::NotAvailable,
                "tensor operations are not available here",
                "code outside functions runs once while the script is loaded, and `infer` and \
                 `params` of a layer only describe types; compute with tensors inside the \
                 functions that receive tensors",
            )));
        }
        // A tensor operation cannot be stopped while it runs, so the clock is read before
        // one starts and after it ends: none starts once the time is up, and the answer of
        // one that ended too late is not used.
        if self.time_is_up() {
            return Err(stop(self.out_of_time()));
        }
        if !self.send(ToCaller::Request(request, self.place.get())) {
            return Err(stop(gone()));
        }
        match self.receive() {
            Some(ToScript::Reply(Ok(_))) if self.time_is_up() => Err(stop(self.out_of_time())),
            Some(ToScript::Reply(Ok(reply))) => Ok(reply),
            Some(ToScript::Reply(Err(halt))) => Err(stop(halt)),
            _ => Err(stop(gone())),
        }
    }

    /// Runs a request that answers with a new tensor.
    pub(crate) fn tensor(&self, request: Request) -> Result<ScriptTensor, Stop> {
        match self.ask(request)? {
            Reply::Tensor(tensor) => Ok(ScriptTensor(tensor)),
            other => Err(stop(unexpected(&other))),
        }
    }

    /// A tensor or number as a tensor; a number becomes a tensor without axes.
    pub(crate) fn operand(&self, value: Dynamic, function: &str) -> Result<TensorHandle, Stop> {
        if let Some(tensor) = value.clone().try_cast::<ScriptTensor>() {
            return Ok(tensor.0);
        }
        let number = number(&value, function, "a tensor or a number")?;
        Ok(self.tensor(Request::Scalar(number))?.0)
    }

    /// The shape of a tensor.
    pub(crate) fn shape(&self, tensor: TensorHandle) -> Result<Vec<usize>, Stop> {
        match self.ask(Request::Shape(tensor))? {
            Reply::Shape(shape) => Ok(shape),
            other => Err(stop(unexpected(&other))),
        }
    }

    /// An axis of `tensor`; a negative axis counts from the end, `-1` is the last.
    pub(crate) fn axis(
        &self,
        tensor: TensorHandle,
        axis: INT,
        function: &str,
    ) -> Result<usize, Stop> {
        if let Ok(axis) = usize::try_from(axis) {
            return Ok(axis);
        }
        let rank = self.shape(tensor)?.len();
        let counted = i64::try_from(rank)
            .ok()
            .and_then(|rank| rank.checked_add(axis))
            .and_then(|axis| usize::try_from(axis).ok());
        counted.ok_or_else(|| {
            stop(Halt::new(
                Fault::WrongArguments,
                format!("`{function}` was given the axis {axis}, but the tensor has {rank} axes"),
                "axes are counted from 0; `-1` is the last axis",
            ))
        })
    }
}

/// A number given to a host function that an `f32` holds up to rounding: it becomes the
/// nearest `f32` where it meets a tensor. One that would change by more than that, see
/// [`exact::float_as_f32`], is refused.
pub(crate) fn number(value: &Dynamic, function: &str, needed: &str) -> Result<f64, Stop> {
    if let Ok(number) = value.as_float() {
        return exact::float_as_f32(number)
            .map(|_| number)
            .ok_or_else(|| not_f32(function, &format!("{number:?}"), number as f32));
    }
    if let Ok(whole) = value.as_int() {
        return exact::int_as_f32(whole)
            .map(f64::from)
            .ok_or_else(|| not_f32(function, &whole.to_string(), whole as f32));
    }
    Err(wrong_value(function, needed, value))
}

/// The halt for a number that an `f32` cannot hold, and what it would have become.
fn not_f32(function: &str, given: &str, became: f32) -> Stop {
    stop(Halt::new(
        Fault::Inexact,
        format!(
            "`{function}` was given {given}, which the f32 values of a tensor cannot hold: \
             it would become {became:?}"
        ),
        "an f32 holds every whole number up to 16777216 and numbers from about 1.2e-38 to \
         3.4e38 in size, rounded to 24 bits (about 7 digits); keep larger whole numbers, \
         such as token ids, in `tensor_int`, and scale other numbers into that range",
    ))
}

/// A list of lengths given to a host function.
pub(crate) fn lengths(list: &Array, function: &str) -> Result<Vec<usize>, Stop> {
    list.iter()
        .map(|item| {
            item.as_int()
                .ok()
                .and_then(|length| usize::try_from(length).ok())
                .ok_or_else(|| {
                    wrong_value(
                        function,
                        "a shape: a list of whole numbers of at least 0",
                        item,
                    )
                })
        })
        .collect()
}

/// The halt for a caller that is gone.
fn gone() -> Halt {
    Halt::new(
        Fault::HostStopped,
        "the caller of the script is gone",
        "this is a fault of EasyLabs, not of the script",
    )
}

/// The error for an answer that does not fit the request.
pub(crate) fn unexpected_reply(reply: &Reply) -> Stop {
    stop(unexpected(reply))
}

/// The halt for an answer that does not fit the request.
fn unexpected(reply: &Reply) -> Halt {
    Halt::new(
        Fault::HostStopped,
        "the caller answered a tensor operation with something unexpected",
        "this is a fault of EasyLabs, not of the script",
    )
    .with_detail(format!("{reply:?}"))
}
