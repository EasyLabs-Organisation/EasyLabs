//! The caller's side of a running script: gives it a thread, calls its functions and runs
//! the tensor operations it asks for.

use crate::ScriptLimits;
use crate::dispatch::{self, Allowance, KeptSizes};
use crate::error::{Fault, Report, ScriptError};
use crate::protocol::{
    Call, Context, Halt, Place, Reply, Request, Spent, ToCaller, ToScript, stopped,
};
use crate::value::Value;
use crate::worker::{self, Thread};
use easylabs_api::{Ops, Reevaluate};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The functions a script defines, with their number of inputs.
type Functions = Vec<(String, usize)>;

/// The most threads that wait for the next host of one script. The acceptance check has two
/// instances of a block at a time at most.
const MOST_WAITING: usize = 2;

/// Checks the length of `source`, starts a thread for it and waits until the script is
/// compiled and its top-level statements ran.
fn load(
    source: &Arc<str>,
    settings: BTreeMap<String, Value>,
    limits: &ScriptLimits,
) -> Result<(Thread, Functions), ScriptError> {
    limits.check()?;
    if source.len() > limits.max_source_bytes {
        return Err(Fault::SourceTooLong.with(Report::new(
            format!(
                "the script is {} bytes long, the limit is {}",
                source.len(),
                limits.max_source_bytes
            ),
            "split the work into smaller scripts or remove unused code; the limit \
             `max_source_bytes` comes from the safety profile of the project",
        )));
    }
    let thread = worker::start(Arc::clone(source), settings, *limits)?;
    match thread.receive()? {
        ToCaller::Loaded(Ok(functions)) => Ok((thread, functions)),
        ToCaller::Loaded(Err(error)) => Err(error),
        ToCaller::Request(..) | ToCaller::Done(..) => Err(stopped()),
    }
}

/// Loads the script `source` once, without settings, and returns the functions it defines.
pub(crate) fn functions(
    source: &Arc<str>,
    limits: &ScriptLimits,
) -> Result<Functions, ScriptError> {
    load(source, BTreeMap::new(), limits).map(|(_, functions)| functions)
}

/// The hosts of one script, which compiled before.
///
/// Building the interpreter and compiling the source takes many times as long as one call of a
/// small script, and the acceptance check builds a block anew for each of its thousands of
/// runs. So the thread of a host that is gone, with the compiled script on it, waits here for
/// the next one. A thread belongs to one host at a time, and nothing of one host reaches the
/// next: a script itself keeps nothing between two calls, and what its host functions know of
/// the block is replaced ([`ToScript::Renew`]).
#[derive(Debug)]
pub(crate) struct Hosts {
    source: Arc<str>,
    limits: ScriptLimits,
    waiting: Mutex<Vec<Thread>>,
}

impl Hosts {
    /// The hosts of the script `source`, which run under `limits`. No thread waits yet.
    pub(crate) fn new(source: Arc<str>, limits: ScriptLimits) -> Self {
        Self {
            source,
            limits,
            waiting: Mutex::new(Vec::new()),
        }
    }

    /// A host with `settings`, on a thread that waits here or, if none does, on a new one.
    /// The thread waits here again once the host is dropped.
    pub(crate) fn host(
        self: &Arc<Self>,
        settings: BTreeMap<String, Value>,
    ) -> Result<Host, ScriptError> {
        let waiting = self.waiting().pop();
        let thread = match waiting {
            Some(thread) => {
                thread.send(ToScript::Renew(settings))?;
                thread
            }
            None => load(&self.source, settings, &self.limits)?.0,
        };
        let (source, limits) = (Arc::clone(&self.source), self.limits);
        Ok(Host::new(thread, source, limits, Some(Arc::clone(self))))
    }

    /// Lets `thread` wait for the next host; one more than [`MOST_WAITING`] ends.
    fn keep(&self, thread: Thread) {
        let mut waiting = self.waiting();
        if waiting.len() < MOST_WAITING {
            waiting.push(thread);
        }
    }

    fn waiting(&self) -> MutexGuard<'_, Vec<Thread>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One loaded script on a thread of its own.
#[derive(Debug)]
pub(crate) struct Host {
    /// The thread; none only while the host is dropped.
    thread: Option<Thread>,
    source: Arc<str>,
    limits: ScriptLimits,
    /// Where the thread waits for the next host once this one is gone; without it, the thread
    /// ends with the host.
    hosts: Option<Arc<Hosts>>,
    /// Whether the thread runs a call. It stays so if the call was broken off, for example by
    /// a panic of the tensor operations: the thread still waits for their answer then.
    calling: Cell<bool>,
    /// The sizes of the states the script kept, from call to call.
    kept: RefCell<KeptSizes>,
    /// Whether a call kept only part of the states it wrote: then no call runs again.
    broken: Cell<bool>,
}

impl Host {
    /// A host for the script `source` with `settings`, on a new thread that ends with it.
    pub(crate) fn start(
        source: Arc<str>,
        settings: BTreeMap<String, Value>,
        limits: ScriptLimits,
    ) -> Result<Self, ScriptError> {
        let (thread, _) = load(&source, settings, &limits)?;
        Ok(Self::new(thread, source, limits, None))
    }

    fn new(
        thread: Thread,
        source: Arc<str>,
        limits: ScriptLimits,
        hosts: Option<Arc<Hosts>>,
    ) -> Self {
        Self {
            thread: Some(thread),
            source,
            limits,
            hosts,
            calling: Cell::new(false),
            kept: RefCell::new(KeptSizes::new()),
            broken: Cell::new(false),
        }
    }

    /// The allowance of one call of a block method: every function of the script it runs
    /// takes from it.
    pub(crate) fn allowance(&self) -> Allowance {
        Allowance::new(&self.limits)
    }

    /// Refuses trainable tensors, by name and shape, that hold more values together than one
    /// call may make.
    pub(crate) fn check_declared<'a>(
        &self,
        declared: impl Iterator<Item = (&'a str, &'a [usize])>,
    ) -> Result<(), ScriptError> {
        dispatch::check_declared(declared, self.limits.max_tensor_values)
            .map_err(Halt::into_plain_error)
    }

    /// Keeps the states a call of a block method wrote, once it succeeded. A call that
    /// keeps only part of them leaves the script broken: it refuses every call after it.
    pub(crate) fn commit(
        &self,
        ops: &mut dyn Ops,
        allowance: Allowance,
    ) -> Result<(), ScriptError> {
        if self.broken.get() {
            return Err(dispatch::broken().into_plain_error());
        }
        allowance
            .commit(ops, &mut self.kept.borrow_mut())
            .map_err(|halt| {
                if halt.kind == Fault::PartialCommit {
                    self.broken.set(true);
                }
                halt.into_plain_error()
            })
    }

    /// Calls `function` of the script and runs the tensor operations it asks for on `ops`,
    /// taking from `allowance`. Without `ops`, every tensor operation is refused.
    pub(crate) fn call(
        &self,
        mut ops: Option<&mut dyn Ops>,
        mut reevaluate: Option<&mut Reevaluate<'_>>,
        function: &'static str,
        args: Vec<Value>,
        (context, allowance): (Context, &mut Allowance),
    ) -> Result<Value, ScriptError> {
        let kept = self.kept.borrow();
        let mut answer = |request, _: Place, allowance: &mut Allowance| match ops.as_deref_mut() {
            Some(ops) => dispatch::run(ops, reevaluate.as_deref_mut(), request, allowance, &kept),
            None => Err(Halt::new(
                Fault::NotAvailable,
                "tensor operations are not available here",
                "this function only describes types",
            )),
        };
        self.exchange(function, args, (context, allowance), &mut answer)
            .map(|(value, _)| value)
    }

    /// Calls `function` of the script and has `answer` answer every tensor operation it
    /// asks for, given the place of the call and what the call may still use. Returns the
    /// value of the function and what it used.
    pub(crate) fn exchange(
        &self,
        function: &'static str,
        args: Vec<Value>,
        (context, allowance): (Context, &mut Allowance),
        answer: &mut dyn FnMut(Request, Place, &mut Allowance) -> Result<Reply, Halt>,
    ) -> Result<(Value, Spent), ScriptError> {
        if self.broken.get() {
            return Err(dispatch::broken().into_plain_error());
        }
        let thread = self.thread.as_ref().ok_or_else(stopped)?;
        let call = Call {
            function,
            args,
            context,
            deadline: allowance.deadline,
            operations: allowance.operations,
        };
        self.calling.set(true);
        thread.send(ToScript::Call(call))?;
        loop {
            match thread.receive()? {
                ToCaller::Request(request, place) => {
                    let reply = answer(request, place, allowance);
                    thread.send(ToScript::Reply(reply))?;
                }
                ToCaller::Done(result, spent) => {
                    self.calling.set(false);
                    allowance.operations = spent.operations;
                    return result.map(|value| (value, spent));
                }
                ToCaller::Loaded(_) => return Err(stopped()),
            }
        }
    }

    /// The limits the script runs under.
    pub(crate) fn limits(&self) -> &ScriptLimits {
        &self.limits
    }

    /// The source of the script.
    pub(crate) fn source(&self) -> &str {
        &self.source
    }
}

impl Drop for Host {
    /// Leaves the thread to the next host. A thread in the middle of a call that was broken
    /// off ends instead.
    fn drop(&mut self) {
        let Some(thread) = self.thread.take() else {
            return;
        };
        if let Some(hosts) = &self.hosts
            && !self.calling.get()
        {
            hosts.keep(thread);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::STACK_BYTES_PER_CALL_LEVEL;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::thread::ThreadId;

    /// Gives its setting `rate`. A run of 0 steps never answers, and one of 1 step asks for a
    /// tensor on the way.
    const RATE: &str = "\
fn learning_rate(step, total_steps) {
    let n = 0;
    while total_steps == 0 { n += 1; }
    if total_steps == 1 { scalar(0.5); }
    setting(\"rate\")
}";

    fn limits() -> ScriptLimits {
        ScriptLimits {
            max_source_bytes: 1_000,
            max_operations: 1_000,
            max_call_depth: 4,
            max_expression_depth: 32,
            max_string_bytes: 1_000,
            max_array_length: 100,
            max_map_entries: 100,
            max_variables: 100,
            max_functions: 10,
            max_tensor_values: 100,
            max_tensor_work: 1_000,
            max_state_values: 100,
            max_call_millis: None,
            stack_bytes: 8 * STACK_BYTES_PER_CALL_LEVEL,
        }
    }

    fn hosts() -> Arc<Hosts> {
        Arc::new(Hosts::new(Arc::from(RATE), limits()))
    }

    /// A host of `hosts` with these settings.
    fn host(hosts: &Arc<Hosts>, settings: &[(&str, f64)]) -> Host {
        let settings = settings
            .iter()
            .map(|(name, value)| ((*name).to_owned(), Value::Float(*value)))
            .collect();
        hosts.host(settings).unwrap()
    }

    /// The thread the script of `host` runs on.
    fn thread_of(host: &Host) -> ThreadId {
        host.thread.as_ref().unwrap().id()
    }

    /// The rate of the first step in a run of `total` steps, or the code of the error.
    fn rate(host: &Host, total: i64) -> Result<Value, &'static str> {
        let args = vec![Value::Int(0), Value::Int(total)];
        let context = Context {
            tensors: true,
            ..Context::default()
        };
        host.call(
            None,
            None,
            "learning_rate",
            args,
            (context, &mut host.allowance()),
        )
        .map_err(|error| error.code())
    }

    #[test]
    fn hosts_that_follow_each_other_share_a_thread_and_nothing_else() {
        let hosts = hosts();
        let first = host(&hosts, &[("rate", 0.5), ("other", 1.0)]);
        let thread = thread_of(&first);
        assert_eq!(rate(&first, 10), Ok(Value::Float(0.5)));
        drop(first);
        let second = host(&hosts, &[("rate", 0.25)]);
        assert_eq!(thread_of(&second), thread);
        assert_eq!(rate(&second, 10), Ok(Value::Float(0.25)));
        drop(second);
        // The settings of the hosts before are gone: this one has none.
        let third = host(&hosts, &[]);
        assert_eq!(thread_of(&third), thread);
        assert_eq!(rate(&third, 10), Err("EL-SCRIPT-005"));
    }

    #[test]
    fn hosts_at_the_same_time_have_threads_of_their_own() {
        let hosts = hosts();
        let all: Vec<Host> = [0.5, 0.25, 0.125]
            .iter()
            .map(|value| host(&hosts, &[("rate", *value)]))
            .collect();
        for (one, value) in all.iter().zip([0.5, 0.25, 0.125]) {
            assert_eq!(rate(one, 10), Ok(Value::Float(value)));
        }
        let threads: Vec<ThreadId> = all.iter().map(thread_of).collect();
        assert!(threads[0] != threads[1] && threads[1] != threads[2] && threads[0] != threads[2]);
        drop(all);
        assert_eq!(hosts.waiting().len(), MOST_WAITING);
    }

    #[test]
    fn a_call_that_failed_leaves_nothing_to_the_next_host() {
        let hosts = hosts();
        let first = host(&hosts, &[("rate", 0.5)]);
        let thread = thread_of(&first);
        // More operations than one call may run, and a tensor nobody makes here.
        assert_eq!(rate(&first, 0), Err("EL-SCRIPT-010"));
        assert_eq!(rate(&first, 1), Err("EL-SCRIPT-021"));
        drop(first);
        let second = host(&hosts, &[("rate", 0.25)]);
        assert_eq!(thread_of(&second), thread);
        assert_eq!(rate(&second, 10), Ok(Value::Float(0.25)));
    }

    #[test]
    fn a_thread_whose_call_was_broken_off_does_not_wait_for_the_next_host() {
        let hosts = hosts();
        let first = host(&hosts, &[("rate", 0.5)]);
        let thread = thread_of(&first);
        let context = Context {
            tensors: true,
            ..Context::default()
        };
        let broken_off = catch_unwind(AssertUnwindSafe(|| {
            first.exchange(
                "learning_rate",
                vec![Value::Int(0), Value::Int(1)],
                (context, &mut first.allowance()),
                &mut |_, _, _| panic!("the tensor operations break off"),
            )
        }));
        assert!(broken_off.is_err());
        drop(first);
        assert!(hosts.waiting().is_empty());
        let second = host(&hosts, &[("rate", 0.25)]);
        assert_ne!(thread_of(&second), thread);
        assert_eq!(rate(&second, 1), Err("EL-SCRIPT-021"));
        assert_eq!(rate(&second, 10), Ok(Value::Float(0.25)));
    }
}
