//! After a cancel, a stop or a silence, no `ssh` process and no thread reading one is
//! left on this computer. One test only: the count of reader threads is shared by every
//! test of a program.

mod common;

use common::ssh::Lab;
use easylabs_remote::{
    Cancel, Flow, Lane, RemoteCommand, RemoteLimits, RemoteRuntime, ssh_reader_threads,
};
use std::{thread, time::Duration};

fn command(program: &str, args: &[&str]) -> RemoteCommand {
    RemoteCommand {
        program: program.to_owned(),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        lane: Lane::Control,
    }
}

/// Whether every `ssh` the lab started has ended: each holds a lock on its file while it
/// lives.
fn every_client_ended(lab: &Lab) -> Vec<String> {
    let mut alive = Vec::new();
    for entry in std::fs::read_dir(lab.home.join("alive"))
        .expect("lock folder")
        .flatten()
    {
        let file = std::fs::File::open(entry.path()).expect("lock file");
        if file.try_lock().is_err() {
            alive.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    alive
}

#[test]
fn no_client_and_no_reader_thread_is_left_behind() {
    let lab = Lab::new("cleanup");
    let limits = RemoteLimits {
        output_idle_timeout: Duration::from_millis(400),
        ..common::limits()
    };
    let mut runtime = lab.runtime_with(limits);
    let machine = runtime.machine_id().clone();

    // A silence that runs out on the clock of the lab. First, so that the helper that
    // moves the clock sees only this silence.
    let keeper = lab.keep_silence(limits.output_idle_timeout);
    let result = runtime.execute(
        &machine,
        &command("hang", &[]),
        &mut |_| Flow::Continue,
        &Cancel::new(),
    );
    assert_eq!(keeper.stop(), 1);
    assert!(result.is_err());
    assert_eq!(ssh_reader_threads(), 0, "after a silence");
    assert_eq!(
        every_client_ended(&lab),
        Vec::<String>::new(),
        "after a silence"
    );

    // A cancel while the machine is silent.
    let cancel = Cancel::new();
    let signal = cancel.clone();
    let result = thread::scope(|scope| {
        scope.spawn(|| {
            lab.wait_for_silences(2);
            signal.cancel();
        });
        runtime.execute(
            &machine,
            &command("hang", &[]),
            &mut |_| Flow::Continue,
            &cancel,
        )
    });
    assert!(result.is_err());
    assert_eq!(ssh_reader_threads(), 0, "after a cancel");
    assert_eq!(
        every_client_ended(&lab),
        Vec::<String>::new(),
        "after a cancel"
    );

    // The reader stops a command that prints a lot.
    let mut seen = 0;
    runtime
        .execute(
            &machine,
            &command("count", &["500"]),
            &mut |_| {
                seen += 1;
                if seen == 2 {
                    Flow::Stop
                } else {
                    Flow::Continue
                }
            },
            &Cancel::new(),
        )
        .expect("stopped");
    assert_eq!(ssh_reader_threads(), 0, "after a stop");
    assert_eq!(
        every_client_ended(&lab),
        Vec::<String>::new(),
        "after a stop"
    );

    // A command that ends by itself.
    runtime
        .execute(
            &machine,
            &command("count", &["3"]),
            &mut |_| Flow::Continue,
            &Cancel::new(),
        )
        .expect("ended");
    assert_eq!(ssh_reader_threads(), 0, "after a normal end");
    // The four commands and, before the first, the check of the shell.
    assert_eq!(lab.calls().len(), 5);
}
