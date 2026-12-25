//! `+` of a list and a single value, where the language has no operator of its own.
//!
//! `list += value` appends the value, and `list + list` joins two lists. `list + value`
//! appends the value as well, so that `list = list + value` and `list += value` do the same.
//! Only a text is refused: the language reads `list + text` as text made of the list
//! followed by the text, while `list += text` appends the text to the list.

use crate::error::Fault;
use crate::protocol::Halt;
use crate::worker::link::{Stop, placed, stop};
use rhai::{Array, Dynamic, Engine, NativeCallContext};

/// Registers `+` of a list and a single value.
pub(crate) fn register(engine: &mut Engine) {
    engine.register_fn(
        "+",
        |context: NativeCallContext, list: Array, value: Dynamic| -> Result<Array, Stop> {
            placed(appended(list, value), context.call_position())
        },
    );
}

/// `list` with `value` at its end.
fn appended(mut list: Array, value: Dynamic) -> Result<Array, Stop> {
    if value.is_string() {
        return Err(stop(Halt::new(
            Fault::Ambiguous,
            "`+` of a list and a text can mean two things: the list with the text appended, or \
             the list written as text, followed by the text",
            "write `list += text` or `list.push(text)` to append the text, and \
             `list.to_string() + text` to make a text",
        )));
    }
    list.push(value);
    Ok(list)
}
