//! The commands for other machines that compute runs. Only `machine-check`, `reconnect`, `pause`
//! and a run with `--on` connect to one.

use crate::{
    args::Invocation,
    commands::{
        follow_there, in_quotes, options, project, resume_hint, shown, shown_path, typed_project,
        with_consent,
    },
};
use easylabs_core::{
    Agreed, AwayError, Core, CoreError, Elsewhere, Failure, JobHandle, Left, MachineNews, PartKind,
    PartSize, Project, RemotePlace,
};
use easylabs_ir::{Event, Recipe};
use easylabs_remote::{
    Cancel, MachineError, MachineList, RemoteMachine, SavedMachine, check_machine,
    worker_for_machines, worker_size,
};
use std::path;

/// The port of an SSH server unless its owner chose another one.
const SSH_PORT: u64 = 22;

/// An error of a machine, as the command line reports errors.
fn refused(error: &MachineError) -> CoreError {
    CoreError::Worker(Failure::from(error))
}

fn machines(core: &Core) -> MachineList {
    MachineList::new(&core.config().settings)
}

/// The machine named `name` of the settings.
fn saved(core: &Core, name: &str) -> Result<SavedMachine, CoreError> {
    machines(core).get(name).map_err(|error| refused(&error))
}

/// Lists the machines of the settings.
pub fn list(core: &Core) -> Result<(), CoreError> {
    let machines = machines(core).all().map_err(|error| refused(&error))?;
    if machines.is_empty() {
        println!(
            "no other machine is entered; add one with: easylabs machine-add --name <name> \
             --host <address> --user <account>"
        );
    }
    for machine in &machines {
        println!("{}  {}", shown(&machine.name), place(machine));
        println!("    {}", found(machine));
        if let Some(key) = &machine.key_file {
            println!("    key {}", shown_path(key));
        }
    }
    Ok(())
}

/// Where `machine` is, and the folder there.
fn place(machine: &SavedMachine) -> String {
    let port = if u64::from(machine.port) == SSH_PORT {
        String::new()
    } else {
        format!(" port {}", machine.port)
    };
    format!(
        "{}@{}{port}  {}",
        shown(&machine.user),
        shown(&machine.host),
        shown(&machine.work_dir)
    )
}

/// What the last check of `machine` found.
fn found(machine: &SavedMachine) -> String {
    let Some(check) = &machine.check else {
        return format!(
            "not checked yet; check it with: easylabs machine-check --name {}",
            typed(&machine.name)
        );
    };
    let mut text = format!(
        "{} on {}, {} MiB of memory",
        shown(&check.system),
        shown(&check.architecture),
        check.memory_mib
    );
    for card in &check.cards {
        text.push_str(&format!(
            ", {} with {} MiB",
            shown(&card.name),
            card.memory_mib
        ));
    }
    if check.silent_driver {
        text.push_str(", no graphics card: the NVIDIA driver there does not answer or finds none");
    }
    text
}

/// `name` ready to be typed, in quotes if it needs them.
fn typed(name: &str) -> String {
    in_quotes(shown(name))
}

/// Enters a machine. Connects to nothing.
pub fn add(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let user = invocation.text("user", "");
    let home = if user == "root" {
        "/root/easylabs".to_owned()
    } else {
        format!("/home/{user}/easylabs")
    };
    let port = invocation.count("port").unwrap_or(SSH_PORT);
    let invalid = |what: &str, reason: String| CoreError::Invalid {
        what: what.to_owned(),
        reason,
    };
    let key_file = match invocation.path("key") {
        Some(key) => {
            Some(path::absolute(key).map_err(|error| invalid("--key", error.kind().to_string()))?)
        }
        None => None,
    };
    let machine = SavedMachine {
        name: invocation.text("name", "").to_owned(),
        // The list gives it.
        id: String::new(),
        host: invocation.text("host", "").to_owned(),
        port: u16::try_from(port)
            .map_err(|_| invalid("--port", "a port is a number from 1 to 65535".to_owned()))?,
        user: user.to_owned(),
        key_file,
        work_dir: invocation.text("folder", &home).to_owned(),
        check: None,
    };
    machines(core)
        .add(&machine)
        .map_err(|error| refused(&error))?;
    println!("entered {}: {}", shown(&machine.name), place(&machine));
    println!("{}", found(&machine));
    Ok(())
}

/// Connects to a machine, checks it and keeps what was found.
pub fn check(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let machine = saved(core, invocation.text("name", ""))?;
    println!(
        "connecting to {}: {}",
        shown(&machine.name),
        place(&machine)
    );
    let list = machines(core);
    match check_machine(&machine, &Cancel::new()) {
        Ok(check) => {
            list.note_check(&machine, Some(check.clone()))
                .map_err(|error| refused(&error))?;
            let machine = SavedMachine {
                check: Some(check),
                ..machine
            };
            println!(
                "{} can compute runs: {}",
                shown(&machine.name),
                found(&machine)
            );
            Ok(())
        }
        Err(error) => {
            // A machine that was not reached is still what it was.
            if matches!(error, MachineError::Unfit { .. }) {
                list.note_check(&machine, None)
                    .map_err(|error| refused(&error))?;
            }
            Err(refused(&error))
        }
    }
}

/// Removes a machine from the settings.
pub fn remove(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let name = invocation.text("name", "");
    machines(core)
        .remove(name)
        .map_err(|error| refused(&error))?;
    println!("removed {} from the settings", shown(name));
    println!(
        "nothing on the machine changes, and a run that computes there goes on; to connect to \
         such a run later, enter the machine again under the same name and with the same connection"
    );
    Ok(())
}

/// The machine the argument `--on` names, ready to compute, after everything that goes there
/// was written out.
fn chosen(
    core: &Core,
    invocation: &Invocation,
    parts: &[PartSize],
) -> Result<Box<dyn Elsewhere>, CoreError> {
    let saved = saved(core, invocation.text("on", ""))?;
    let ready = || {
        let worker = worker_for_machines()?;
        let machine = RemoteMachine::of(&saved, worker.clone())?;
        Ok((machine, worker_size(&worker)?))
    };
    let (machine, worker) = ready().map_err(|error: MachineError| refused(&error))?;
    println!("to {}, {}:", shown(&saved.name), place(&saved));
    println!("  {worker} bytes  the program that computes the run there");
    for part in parts {
        println!(
            "  {} bytes  {}{}",
            part.bytes,
            shown(&part.file),
            match part.kind {
                PartKind::Run => "",
                PartKind::Data => "  (data)",
                PartKind::Weights => "  (weights the run starts from)",
                PartKind::Checkpoint => "  (what the run continues from)",
            }
        );
    }
    println!(
        "  and an order with the limits, checksums and names of the run; it names no folder of \
         this computer"
    );
    println!(
        "  in all {} bytes; EasyLabs removes them there once the run is over",
        parts
            .iter()
            .fold(worker, |sum, part| sum.saturating_add(part.bytes))
    );
    Ok(Box::new(machine))
}

/// Starts a run of `recipe` on the machine `--on` names.
pub fn start(
    core: &Core,
    invocation: &Invocation,
    project: &Project,
    recipe: &Recipe,
) -> Result<(), CoreError> {
    let files = core.files_to_send(project, recipe)?;
    let machine = chosen(core, invocation, &files)?;
    let agreed = Agreed {
        files,
        connection: machine.connection().to_owned(),
    };
    let job = core.start_run_on(project, recipe, options(invocation), machine, &agreed)?;
    watch(core, invocation, project, &job, Aim::Follow)
}

/// Continues a run on the machine `--on` names.
pub fn resume(core: &Core, invocation: &Invocation, project: &Project) -> Result<(), CoreError> {
    let run_id = invocation.text("run", "");
    let files = core
        .files_to_send_again(project, run_id)
        .map_err(|error| with_way_back(error, invocation, run_id))?;
    let hint = resume_there(project, invocation, run_id, invocation.text("on", ""));
    let explained = |error| with_consent(error, &hint);
    if !invocation.switch("allow-other-device") {
        refuse_other_card(core, invocation, project, run_id).map_err(explained)?;
    }
    let machine = chosen(core, invocation, &files)?;
    let agreed = Agreed {
        files,
        connection: machine.connection().to_owned(),
    };
    let job = core.resume_run_on(project, run_id, options(invocation), machine, &agreed)?;
    watch(core, invocation, project, &job, Aim::Follow).map_err(explained)
}

/// The command that continues the run `run_id` on `machine`.
fn resume_there(project: &Project, invocation: &Invocation, run_id: &str, machine: &str) -> String {
    format!(
        "{} --on {}",
        resume_hint(project, invocation, run_id),
        typed(machine)
    )
}

/// Says how the run `run_id`, which is about to continue on this computer, would go on on the
/// machine that computed it last. Nothing if it was this computer, if the machine is not entered
/// any more, or if the run does not go on at all.
pub fn tell_way_there(core: &Core, invocation: &Invocation, project: &Project, run_id: &str) {
    let summary = core
        .run_detail(project, run_id)
        .map(|detail| detail.summary)
        .ok()
        .filter(|summary| summary.resumable);
    let Some(machine) = summary
        .and_then(|summary| summary.remote)
        .and_then(|place| place.machine)
    else {
        return;
    };
    let entered = machines(core).all().unwrap_or_default();
    if let Some(saved) = entered.iter().find(|saved| shown(&saved.name) == machine) {
        println!(
            "{} was last computed on {machine} and goes on on this computer now; to continue it \
             on {machine} instead: {}",
            shown(run_id),
            resume_there(project, invocation, run_id, &saved.name)
        );
    }
}

/// The device a continuation of the run `run_id` is held to: the one that computed its last
/// checkpoint, or without one the device the run was made on.
fn last_device(core: &Core, project: &Project, run_id: &str) -> Result<String, CoreError> {
    let mut segment: Option<String> = None;
    let mut checkpoint: Option<String> = None;
    core.run_events(project, run_id, &mut |event| match event {
        Event::Started { device, .. } => segment = Some(device.clone()),
        Event::Checkpoint { .. } => checkpoint.clone_from(&segment),
        _ => {}
    })?;
    match checkpoint {
        Some(device) => Ok(device),
        None => Ok(core.run_detail(project, run_id)?.manifest.device),
    }
}

/// Refuses to continue a run that was last computed on a graphics card on a machine that has no
/// such card: the core would refuse it too, but only after everything was sent.
fn refuse_other_card(
    core: &Core,
    invocation: &Invocation,
    project: &Project,
    run_id: &str,
) -> Result<(), CoreError> {
    let recorded = last_device(core, project, run_id)?;
    // A machine that was not checked is refused for that.
    let Some(check) = saved(core, invocation.text("on", ""))?.check else {
        return Ok(());
    };
    let known = recorded.to_lowercase();
    if known.starts_with("cpu")
        || check
            .cards
            .iter()
            .any(|card| known.contains(&card.name.to_lowercase()))
    {
        return Ok(());
    }
    let names: Vec<String> = check.cards.iter().map(|card| shown(&card.name)).collect();
    Err(CoreError::DeviceChanged {
        recorded: shown(&recorded),
        found: if names.is_empty() {
            "a machine without a graphics card".to_owned()
        } else {
            names.join(", ")
        },
    })
}

/// Why a command connects to a run that is on a machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Aim {
    /// To show what the run does until it ends.
    Follow,
    /// To have it stop there, as "Pause" in the window does.
    Pause,
}

/// Connects again to a run on another machine.
pub fn reconnect(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    connect_again(core, invocation, Aim::Follow)
}

/// Connects to a run on another machine and has it stop there.
pub fn pause(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    connect_again(core, invocation, Aim::Pause)
}

fn connect_again(core: &Core, invocation: &Invocation, aim: Aim) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    let run_id = invocation.text("run", "");
    let name = core
        .machine_of(&project, run_id)?
        .ok_or_else(|| AwayError::NotAway {
            run: run_id.to_owned(),
        })?;
    let saved = saved(core, &name)?;
    let same_machine = invocation.switch("same-machine");
    if !same_machine {
        core.check_connection(&project, run_id, &saved.name, &saved.id)
            .map_err(|error| with_same_machine(error, &hint_to(aim, invocation, run_id)))?;
    }
    // The worker is on the machine already, so it need not be on this computer.
    let machine = worker_for_machines()
        .and_then(|worker| RemoteMachine::of(&saved, worker))
        .map_err(|error| refused(&error))?;
    println!("connecting to {}: {}", shown(&saved.name), place(&saved));
    let machine = Box::new(machine);
    let connected = if same_machine {
        core.reconnect_run_same_machine(&project, run_id, machine)
    } else {
        core.reconnect_run(&project, run_id, machine)
    };
    let job = connected.map_err(|error| match aim {
        Aim::Follow => error,
        Aim::Pause => with_way_to_pause(error),
    })?;
    // A run that is over has no steps to do; the job only clears up, and a stop would break
    // that off.
    let over = job.steps() == 0;
    if aim == Aim::Pause && !over {
        // The machine is connected to all the same, and then the run is asked to stop.
        job.cancel();
    }
    watch(core, invocation, &project, &job, aim)?;
    if over {
        println!("the run is over; nothing of it is left on {}", shown(&name));
    } else if matches!(
        core.run_detail(&project, run_id),
        Err(CoreError::UnknownRun { .. })
    ) {
        println!("the run had not begun; nothing of it is left, here or there");
    }
    Ok(())
}

/// The code of the core for a run that was sent over another connection than the one that is
/// entered now.
const OTHER_CONNECTION: &str = "EL-CORE-185";

/// `error`, and how to say that it is the same machine if that is what it asks for: `hint` is the
/// command that connects to the run.
fn with_same_machine(error: CoreError, hint: &str) -> CoreError {
    if error.code() != OTHER_CONNECTION {
        return error;
    }
    let mut failure = Failure::from(&error);
    failure.message.push_str(&format!(
        "; if it is the same machine, connect with: {hint} --same-machine"
    ));
    CoreError::Worker(failure)
}

/// The codes of the core for a run that does not go on because it, or files of it, may still be
/// on a machine.
const STILL_THERE: [&str; 2] = ["EL-CORE-180", "EL-CORE-187"];

/// `error`, and the command that connects to the run `run_id` if it asks for that first.
pub fn with_way_back(error: CoreError, invocation: &Invocation, run_id: &str) -> CoreError {
    if !STILL_THERE.contains(&error.code()) {
        return error;
    }
    let mut failure = Failure::from(&error);
    failure.message.push_str(&format!(
        "; connect to it with: {}",
        hint_to(Aim::Follow, invocation, run_id)
    ));
    CoreError::Worker(failure)
}

/// The code of the core for a run that another job works with.
const RUN_BUSY: &str = "EL-CORE-005";

/// `error`, and how to pause the run all the same if it says that somebody follows it already:
/// waiting for the end, as it advises, is what the user does not want.
fn with_way_to_pause(error: CoreError) -> CoreError {
    if error.code() != RUN_BUSY {
        return error;
    }
    let mut failure = Failure::from(&error);
    failure.message.push_str(
        "; to stop it before that, pause it in the window if it is open there; if another \
         command follows it, end that command, which leaves the run going, and pause it then",
    );
    CoreError::Worker(failure)
}

/// Gives a run up on its machine. Connects to nothing, and says first what can be lost.
pub fn give_up(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    let run_id = invocation.text("run", "");
    let machine = match core.machine_of(&project, run_id) {
        Ok(Some(machine)) => Some(machine),
        Ok(None) => {
            return Err(AwayError::NotAway {
                run: run_id.to_owned(),
            }
            .into());
        }
        // Nobody can read which machine it is on. It can be given up all the same.
        Err(CoreError::Away(AwayError::NoteUnreadable { .. })) => None,
        Err(error) => return Err(error),
    };
    let (run, machine) = (shown(run_id), named(machine.as_deref()));
    println!(
        "If {run} still computes on {machine}, it goes on: EasyLabs will not stop it and will \
         not look for it any more."
    );
    println!(
        "Every checkpoint and every event that was not fetched is lost for this project, and \
         files of the run may stay on {machine}."
    );
    if !invocation.switch("confirm-loss") {
        return Err(CoreError::Invalid {
            what: "giving the run up".to_owned(),
            reason: "it has to be confirmed; add --confirm-loss. Nothing was changed".to_owned(),
        });
    }
    let given_up = core.give_up_run(&project, run_id)?;
    println!("given up: {run} on {machine}");
    println!(
        "its folder there, in the working folder of the machine, is {}",
        shown(&given_up.folder)
    );
    match given_up.checkpoint {
        Some(step) => println!("the last checkpoint here is from step {step}"),
        None => println!("no checkpoint of it was fetched"),
    }
    Ok(())
}

/// Follows the run of `job` on a machine. Once that was reached, a line says how to pause the
/// run, unless that is the `aim` already. If the connection does not last, the error says how to
/// go back to the run; after any other end a line says it, if something of the run is still
/// there.
fn watch(
    core: &Core,
    invocation: &Invocation,
    project: &Project,
    job: &JobHandle,
    aim: Aim,
) -> Result<(), CoreError> {
    // Paused on a machine, it goes on there.
    let hint = job.machine().map_or_else(
        || resume_hint(project, invocation, job.run_id()),
        |machine| resume_there(project, invocation, job.run_id(), machine),
    );
    let back = hint_to(Aim::Follow, invocation, job.run_id());
    let pause = hint_to(Aim::Pause, invocation, job.run_id());
    let mut reached = || {
        if aim == Aim::Follow {
            println!(
                "{}: if you end this command, the run goes on there; pause it with: {pause}",
                shown(job.machine().unwrap_or_default())
            );
        }
    };
    match follow_there(job, job.steps(), &hint, &mut reached) {
        Err(CoreError::Worker(mut failure)) if failure.code == GOES_ON => {
            failure.message.push_str(&match aim {
                Aim::Follow => format!("; connect to it again with: {back}"),
                Aim::Pause => format!("; to pause it, try again with: {pause}"),
            });
            Err(CoreError::Worker(failure))
        }
        end => {
            if let Ok(Some(machine)) = core.machine_of(project, job.run_id()) {
                println!(
                    "something of it may still be on {}; before it goes on, connect to it with: \
                     {back}",
                    shown(&machine)
                );
            }
            end
        }
    }
}

/// The code of the core for a run that goes on without a connection.
const GOES_ON: &str = "EL-CORE-181";

/// The command that connects to the run `run_id` again with `aim`. Whoever said that it is the
/// same machine may have to say so again: it is noted only once the folder of the run was found
/// there.
fn hint_to(aim: Aim, invocation: &Invocation, run_id: &str) -> String {
    format!(
        "easylabs {} --project {} --run {}{}",
        match aim {
            Aim::Follow => "reconnect",
            Aim::Pause => "pause",
        },
        typed_project(invocation),
        shown(run_id),
        if invocation.switch("same-machine") {
            " --same-machine"
        } else {
            ""
        }
    )
}

/// What a machine does now, for the user; none if it is not worth a line.
pub fn news(news: &MachineNews) -> Option<String> {
    Some(match news {
        MachineNews::Connecting => "connecting".to_owned(),
        MachineNews::Sending { total, .. } => format!("sending {total} bytes"),
        MachineNews::Starting => "starting the run there".to_owned(),
        MachineNews::Computing => "connected; the run computes there".to_owned(),
        MachineNews::Reconnecting { .. } => {
            "the connection broke; the run may go on there, connecting again".to_owned()
        }
        // Every checkpoint is fetched, and each has a line of its own.
        MachineNews::Fetching { .. } => return None,
        MachineNews::Stopping => "asked the run to stop".to_owned(),
        MachineNews::Clearing => "removing the files of the run there".to_owned(),
    })
}

/// The machine `name` in a sentence; without a name nobody can read which one it is.
fn named(name: Option<&str>) -> String {
    name.map_or_else(|| "an unknown machine".to_owned(), shown)
}

/// Where the last segment of a run was computed, for the list of runs.
pub fn whereabouts(place: &RemotePlace) -> String {
    let machine = named(place.machine.as_deref());
    match place.left {
        Left::Nothing => format!("computed on {machine}"),
        Left::Files => format!("computed on {machine}, where files of it may be left"),
        Left::Run => format!("on {machine}, where it may still compute"),
    }
}
