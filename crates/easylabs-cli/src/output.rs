//! What the command line says, on its standard output and its error output.
//!
//! Whoever reads the output may stop reading: `easylabs show ... | head` closes it after ten
//! lines. The macros of the standard library end the program with an internal error then, and a
//! run that is being computed would end with it. The macros here have the same names and take
//! their place in this program: they say what somebody still hears and let the command go on.

use std::{
    fmt,
    io::{self, ErrorKind, Write},
    sync::atomic::{AtomicBool, Ordering},
};

/// Whether something could not be written although somebody may still want to read it, for
/// example into a file on a full disk.
static LOST: AtomicBool = AtomicBool::new(false);

/// Writes `text` to the standard output.
pub fn say(text: fmt::Arguments<'_>) {
    // If nobody reads any more, nobody misses anything.
    if let Err(error) = io::stdout().write_fmt(text)
        && error.kind() != ErrorKind::BrokenPipe
    {
        LOST.store(true, Ordering::Relaxed);
    }
}

/// Writes `text` as a line to the error output. Where that fails, there is no other place to
/// say so.
pub fn say_error(text: fmt::Arguments<'_>) {
    let _ = io::stderr().write_fmt(format_args!("{text}\n"));
}

/// Whether part of what was said on the standard output is missing where it was to go.
pub fn is_incomplete() -> bool {
    LOST.load(Ordering::Relaxed)
}

/// Writes to the standard output, without a line break of its own.
macro_rules! print {
    ($($text:tt)*) => {
        $crate::output::say(format_args!($($text)*))
    };
}

/// Writes a line to the standard output.
macro_rules! println {
    () => {
        $crate::output::say(format_args!("\n"))
    };
    ($($text:tt)*) => {
        $crate::output::say(format_args!("{}\n", format_args!($($text)*)))
    };
}

/// Writes a line to the error output.
macro_rules! eprintln {
    ($($text:tt)*) => {
        $crate::output::say_error(format_args!($($text)*))
    };
}
