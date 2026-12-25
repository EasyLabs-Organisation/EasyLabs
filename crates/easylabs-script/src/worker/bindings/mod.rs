//! The host functions a script can call. Each one asks the caller for tensor operations;
//! none of them computes numbers itself.

mod compare;
mod context;
mod elementwise;
mod layout;
mod make;

pub(crate) use context::group_name;
pub(crate) use make::{dtype_from_name, dtype_name};

use super::link::{Link, Stop};
use crate::value::ScriptTensor;
use rhai::Engine;
use std::rc::Rc;

/// What a host function that makes a tensor returns.
type Made = Result<ScriptTensor, Stop>;

/// Registers a host function that shares the [`Link`] of the script. The requests it sends
/// and a halt it stops with note the position of the call.
///
/// Written as `host_fn! { engine, link, "name", |x: Type| -> Output { body } }`; the braces
/// keep rustfmt from rewrapping the closure.
macro_rules! host_fn {
    ($engine:ident, $link:ident, $name:literal, |$($arg:ident : $type:ty),*| -> $output:ty $body:block) => {{
        let $link = ::std::rc::Rc::clone(&$link);
        $engine.register_fn(
            $name,
            move |context: ::rhai::NativeCallContext, $($arg: $type),*| -> $output {
                $link.at(context.call_position());
                // The closure gives `?` in the body a function to return from.
                #[allow(clippy::redundant_closure_call)]
                let result = (|| -> $output { $body })();
                $crate::worker::link::placed(result, context.call_position())
            },
        );
    }};
}
pub(crate) use host_fn;

/// Registers every host function.
pub(crate) fn register(engine: &mut Engine, link: &Rc<Link>) {
    make::register(engine, link);
    elementwise::register(engine, link);
    layout::register(engine, link);
    context::register(engine, link);
    compare::register(engine);
}
