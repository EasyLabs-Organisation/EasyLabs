//! The thread a script runs on.
//!
//! The thread owns the interpreter and the compiled script. It waits for calls, runs them
//! and asks the caller for every tensor operation (see [`crate::protocol`]). It serves one
//! instance of a block after the other and ends when the caller says so or is gone.

mod bindings;
mod engine;
mod link;
mod lists;
mod numbers;
mod rounding;

pub(crate) use bindings::{dtype_from_name, dtype_name, group_name};

use crate::ScriptLimits;
use crate::error::{Fault, Report, ScriptError};
use crate::explain::{Sources, parse_error, run_error};
use crate::protocol::{Call, ToCaller, ToScript, stopped};
use crate::value::Value;
use link::Link;
use rhai::{AST, CallFnOptions, Dynamic, Engine, Scope};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

/// The caller's end of a script thread. The thread ends when this is dropped.
#[derive(Debug)]
pub(crate) struct Thread {
    /// Messages to the script; none only while the thread ends.
    to_script: Option<Sender<ToScript>>,
    /// Messages from the script.
    from_script: Receiver<ToCaller>,
    /// The thread itself; none only while it ends.
    handle: Option<JoinHandle<()>>,
}

impl Thread {
    /// Sends a message to the script; an error if the thread is gone.
    pub(crate) fn send(&self, message: ToScript) -> Result<(), ScriptError> {
        self.to_script
            .as_ref()
            .and_then(|to_script| to_script.send(message).ok())
            .ok_or_else(stopped)
    }

    /// Waits for the next message of the script; an error if the thread is gone.
    pub(crate) fn receive(&self) -> Result<ToCaller, ScriptError> {
        self.from_script.recv().map_err(|_| stopped())
    }

    /// Which thread this is.
    #[cfg(test)]
    pub(crate) fn id(&self) -> thread::ThreadId {
        self.handle.as_ref().unwrap().thread().id()
    }
}

impl Drop for Thread {
    /// Ends the thread and waits for it.
    fn drop(&mut self) {
        if let Some(to_script) = self.to_script.take() {
            // A closed channel ends the thread as well, also one that waits for an answer in
            // the middle of a call; the message only makes it quicker.
            let _ = to_script.send(ToScript::Quit);
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
thread_local! {
    /// How many script threads the current thread started.
    static STARTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many script threads the current thread started so far.
#[cfg(test)]
pub(crate) fn started() -> usize {
    STARTED.get()
}

/// Starts a thread that compiles `source` and then waits for calls. Its first message is
/// [`ToCaller::Loaded`].
pub(crate) fn start(
    source: Arc<str>,
    settings: BTreeMap<String, Value>,
    limits: ScriptLimits,
) -> Result<Thread, ScriptError> {
    let (to_script, inbox) = mpsc::channel();
    let (outbox, from_script) = mpsc::channel();
    let handle = thread::Builder::new()
        .name("easylabs-script".to_owned())
        .stack_size(limits.stack_bytes)
        .spawn(move || run(&source, Link::new(outbox, inbox, settings, limits)))
        .map_err(|error| {
            Fault::HostStopped.with(
                Report::new(
                    "the thread for the script could not be started",
                    "the machine may be short of memory; try again with fewer scripts at once",
                )
                .with_detail(error.to_string()),
            )
        })?;
    #[cfg(test)]
    STARTED.set(STARTED.get() + 1);
    Ok(Thread {
        to_script: Some(to_script),
        from_script,
        handle: Some(handle),
    })
}

fn run(source: &str, link: Link) {
    // The mark some editors and tools of Windows put in front of a text ("UTF-8 with BOM") is
    // no part of the script: nobody sees it, so nobody could remove it.
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let link = Rc::new(link);
    let limits = *link.limits();
    let engine = engine::build(&link);
    let (ast, functions) = match load(&engine, source, &link) {
        Ok(loaded) => loaded,
        Err(error) => {
            link.send(ToCaller::Loaded(Err(error)));
            return;
        }
    };
    if !link.send(ToCaller::Loaded(Ok(functions.clone()))) {
        return;
    }
    let sources = Sources {
        source,
        functions: &functions,
        limits: &limits,
        reference: false,
    };
    while let Some(message) = link.receive() {
        match message {
            ToScript::Call(call) => {
                let result = invoke(&engine, &ast, &link, call, &sources);
                if !link.send(ToCaller::Done(result, link.spent())) {
                    return;
                }
            }
            ToScript::Renew(settings) => link.renew(settings),
            ToScript::Reply(_) => {}
            ToScript::Quit => return,
        }
    }
}

/// Compiles the script and runs its top-level statements once, both within the time limit of
/// one call. Compiling cannot be stopped on the way; it only reads the source, whose length
/// is limited, and works nothing out.
fn load(
    engine: &Engine,
    source: &str,
    link: &Link,
) -> Result<(AST, Vec<(String, usize)>), ScriptError> {
    let limits = link.limits();
    let unread = Sources {
        source,
        functions: &[],
        limits,
        reference: false,
    };
    let late = || link.out_of_time().into_error(source, None, None);
    link.begin_loading();
    let ast = engine
        .compile(source)
        .map_err(|error| parse_error(&error, &unread))?;
    if link.time_is_up() {
        return Err(late());
    }
    let functions: Vec<(String, usize)> = ast
        .iter_functions()
        .map(|function| (function.name.to_owned(), function.params.len()))
        .collect();
    let sources = Sources {
        functions: &functions,
        ..unread
    };
    engine
        .run_ast_with_scope(&mut Scope::new(), &ast)
        .map_err(|error| run_error(&error, &sources))?;
    // The script may end between two looks at the clock.
    if link.time_is_up() {
        return Err(late());
    }
    Ok((ast, functions))
}

/// Runs one call of a function of the script.
fn invoke(
    engine: &Engine,
    ast: &AST,
    link: &Link,
    call: Call,
    sources: &Sources<'_>,
) -> Result<Value, ScriptError> {
    let sources = &Sources {
        reference: call.context.reference,
        ..*sources
    };
    link.begin(call.context, call.deadline, call.operations);
    let args: Vec<Dynamic> = call.args.into_iter().map(Value::into_dynamic).collect();
    let options = CallFnOptions::new().eval_ast(false).rewind_scope(true);
    let returned = engine
        .call_fn_with_options::<Dynamic>(options, &mut Scope::new(), ast, call.function, args)
        .map_err(|error| {
            let mut error = run_error(&error, sources);
            let report = error.report_mut();
            if report.line.is_none() {
                // Without a position, at least the function that ran is known.
                report.what = format!("{} while `{}` ran", report.what, call.function);
            }
            error
        })?;
    // The script ends between two looks at the clock; a result that comes too late is
    // not passed on.
    if link.time_is_up() {
        let mut error = link.out_of_time().into_error(sources.source, None, None);
        let report = error.report_mut();
        report.what = format!("{} while `{}` ran", report.what, call.function);
        return Err(error);
    }
    Value::from_dynamic(returned, link.limits().max_expression_depth).map_err(|type_name| {
        Fault::WrongResult.with(Report::new(
            format!(
                "`{}` returned a value of the type {type_name}, which a block cannot use",
                call.function
            ),
            "return tensors, numbers, texts, lists or maps",
        ))
    })
}
