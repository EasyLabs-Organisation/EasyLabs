//! The worker process of EasyLabs: started by the core, one order on its input, the answer
//! on its output. See the library `easylabs_worker` for the protocol. With `remote` as its first
//! argument it is one of the commands of a run on another machine instead, and with
//! `--version` alone it only says its version.

use std::{
    ffi::OsString,
    io::{stdin, stdout},
    process::ExitCode,
};

fn main() -> ExitCode {
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    if arguments == ["--version"] {
        println!("easylabs-worker {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if let Some((first, rest)) = arguments.split_first()
        && first == "remote"
    {
        return ExitCode::from(easylabs_worker::remote::run(rest, &mut stdout().lock()));
    }
    let outcome = easylabs_worker::run(stdin(), stdout().lock());
    ExitCode::from(outcome.exit_code())
}
