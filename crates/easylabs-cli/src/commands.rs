//! The commands: each reads its arguments, asks the core and writes what came out.

use crate::{
    agents, args::Invocation, blocks, data, groups, machines, media, old_project, run_removal,
    show, try_out,
};
use easylabs_core::{
    Core, CoreError, DEFAULT_TEMPLATE, ExportOptions, Failure, JobEnd, JobHandle, JobMessage,
    MachineReport, Project, RunOptions, clean_text, is_same_device,
};
use easylabs_ir::{Event, LeftOver, Recipe, SafetyProfile, StartWeights};
use std::path::{Path, PathBuf};

/// The recipe a command uses when none is named.
const DEFAULT_RECIPE: &str = "recipes/default.json";

/// Text from a file or a worker, safe to print on one line.
pub fn shown(text: &str) -> String {
    clean_text(text, false, 4_096)
}

/// Writes `names` in a line below what a command did, with `what` they are; nothing if there are
/// none.
pub(crate) fn tell_names(what: &str, names: &[String]) {
    if !names.is_empty() {
        let names: Vec<String> = names.iter().map(|name| shown(name)).collect();
        println!("  {what}: {}", names.join(", "));
    }
}

/// Says that the temporary file `left` stays behind, and why; what it belongs to is
/// complete.
pub(crate) fn tell_left_over(left: &LeftOver) {
    if left.is_only_name() {
        println!(
            "a file is kept: {} ({}); compare it with the file it was written for before you \
             delete one of them",
            shown(&left.shown),
            shown(&left.reason)
        );
        return;
    }
    println!(
        "a temporary file stays behind: {} ({}); remove it later, for example when no other \
         program holds it any more",
        shown(&left.shown),
        shown(&left.reason)
    );
}

/// A path, safe to print.
pub fn shown_path(path: &Path) -> String {
    shown(&without_prefix(&path.display().to_string()))
}

/// `text` with the paths in it written as people write them. Windows writes resolved
/// paths with a prefix for long names (`\\?\`, for shares `\\?\UNC\`).
pub fn without_prefix(text: &str) -> String {
    text.replace(r"\\?\UNC\", r"\\").replace(r"\\?\", "")
}

/// The project argument as the user gave it, ready to be typed again.
pub fn typed_project(invocation: &Invocation) -> String {
    match invocation.path("project") {
        Some(path) => typed(path),
        None => ".".to_owned(),
    }
}

/// A path ready to be typed, in quotes if it needs them.
pub(crate) fn typed(path: &Path) -> String {
    in_quotes(shown_path(path))
}

/// What a terminal takes for more than text where it stands without quotes, besides a space.
const NOT_PLAIN: &str = "&|<>()[]{};,'^#";

/// `text` ready to be typed: in quotes if it holds a space or something else a terminal does not
/// take for plain text. A `\` at its end would take the closing quote for text, so it is written
/// twice there, as in `"C:\My lab\\"`.
pub(crate) fn in_quotes(text: String) -> String {
    if !text.contains(|character: char| character.is_whitespace() || NOT_PLAIN.contains(character))
    {
        return text;
    }
    let last = text.len() - text.trim_end_matches('\\').len();
    format!("\"{text}{}\"", "\\".repeat(last))
}

/// Carries out `invocation`.
pub fn run(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    match invocation.command.as_str() {
        "new" => new(core, invocation),
        "trust" => trust(core, invocation),
        "check" => check(core, invocation),
        "run" => start(core, invocation),
        "resume" => resume(core, invocation),
        "runs" => show::runs(core, &project(core, invocation)?),
        "show" => show::run(
            core,
            &project(core, invocation)?,
            invocation.text("run", ""),
        ),
        "remove-run" => run_removal::remove(core, invocation),
        "devices" => show::devices(core),
        "blocks" => blocks::list(core, invocation),
        "block" => blocks::show(core, invocation),
        "make-block" => blocks::make_block(core, invocation),
        "make-variant" => blocks::make_variant(core, invocation),
        "discard-variant" => blocks::discard_variant(core, invocation),
        "take-blocks" => blocks::take_edited(core, invocation),
        "models" => show::models(core, &project(core, invocation)?),
        "take-model" => take_model(core, invocation),
        "import" => import(core, invocation),
        "resume-group" => groups::resume_group(core, invocation),
        "groups" => groups::groups(core, invocation),
        "group" => groups::group(core, invocation),
        "evaluate" => groups::evaluate(core, invocation),
        "try" => try_out::try_out(core, invocation),
        "export" => export(core, invocation),
        "data-import" => data::import(core, invocation),
        "data-hold-out" => data::hold_back(core, invocation),
        "data-remove" => data::remove(core, invocation),
        "media" => media::list(core, invocation),
        "media-import" => media::import(core, invocation),
        "media-check" => media::check(core, invocation),
        "media-describe" => media::describe(core, invocation),
        "media-remove" => media::remove(core, invocation),
        "media-clean" => media::clean(core, invocation),
        "mcp" => agents::serve(core, invocation),
        "agents" => agents::list(core, invocation),
        "open-to-agents" => agents::open(core, invocation),
        "close-to-agents" => agents::close(core, invocation),
        "import-legacy" => old_project::import_legacy(core, invocation),
        "machines" => machines::list(core),
        "machine-add" => machines::add(core, invocation),
        "machine-check" => machines::check(core, invocation),
        "machine-remove" => machines::remove(core, invocation),
        "reconnect" => machines::reconnect(core, invocation),
        "pause" => machines::pause(core, invocation),
        "give-up" => machines::give_up(core, invocation),
        other => Err(CoreError::Invalid {
            what: format!("the command \"{}\"", shown(other)),
            reason: "it is in the registry, but this program does not carry it out".to_owned(),
        }),
    }
}

/// The project the argument `--project` names, for a command of a person: changes of agents
/// that were broken off in it are said once on the error output, whatever the command does.
pub fn project(core: &Core, invocation: &Invocation) -> Result<Project, CoreError> {
    let project = opened(core, invocation)?;
    // Not knowing it is no reason to refuse the command.
    let count = core.broken_off_agent_changes(&project).unwrap_or_default();
    if count > 0 {
        let what = match count {
            1 => "1 change of an agent was".to_owned(),
            _ => format!("{count} changes of agents were"),
        };
        eprintln!(
            "easylabs: {what} broken off; files of the project may hold part of it. Undo it in \
             the window \"Agents\"; to see which: easylabs agents --project {}",
            typed_project(invocation)
        );
    }
    Ok(project)
}

/// [`project`] without a word about agents, for the command that lists what they did.
pub fn opened(core: &Core, invocation: &Invocation) -> Result<Project, CoreError> {
    let folder = invocation
        .path("project")
        .cloned()
        .unwrap_or_else(|| PathBuf::from("."));
    core.open_project(&folder)
}

fn new(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let folder = invocation.path("folder").cloned().unwrap_or_default();
    let template = invocation.text("template", DEFAULT_TEMPLATE);
    let project = core.create_project(&folder, invocation.text("name", ""), template)?;
    println!(
        "made the project \"{}\" in {} from the template {}",
        shown(&project.file.name),
        shown_path(&folder),
        shown(template)
    );
    println!(
        "runs are allowed in it on this machine up to the learning profile; larger ones after: \
         easylabs trust --project {} --profile standard",
        typed(&folder)
    );
    project.left_over.iter().for_each(tell_left_over);
    for file in project
        .graphs
        .iter()
        .chain(&project.recipes)
        .chain(&project.datasets)
    {
        println!("  {}", shown(file));
    }
    Ok(())
}

fn trust(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let folder = invocation.path("project").cloned().unwrap_or_default();
    let profile = match invocation.text("profile", "learning") {
        "learning" => SafetyProfile::Learning,
        "standard" => SafetyProfile::Standard,
        "free" => SafetyProfile::Free,
        other => {
            return Err(CoreError::Invalid {
                what: format!("the profile \"{}\"", shown(other)),
                reason: "the profiles are learning, standard and free".to_owned(),
            });
        }
    };
    let project = core.trust_project(&folder, profile)?;
    let effective = project
        .effective
        .profile()
        .map_or("none", show::profile_name);
    println!(
        "runs in {} are allowed up to the {} profile; the project asks for the {} profile, \
         so runs use the {effective} profile",
        shown_path(&folder),
        show::profile_name(profile),
        show::profile_name(project.file.safety_profile.wish()),
    );
    Ok(())
}

fn check(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    let file = invocation.text("recipe", DEFAULT_RECIPE);
    let recipe = core.load_recipe(&project, file)?;
    let report = core.check(&project, &recipe)?;
    println!("{} is ready to run", shown(file));
    match (&recipe.adapter, report.frozen_parameter_count) {
        (Some(adapter), Some(frozen)) => {
            println!(
                "  model: {}",
                show::parameters(report.parameter_count, frozen)
            );
            println!("  {}", show::adapter(adapter));
            for matrix in &report.adapter_matrices {
                println!("    {}", show::adapter_matrix(adapter.rank, matrix));
            }
        }
        _ => println!("  model: {} trainable numbers", report.parameter_count),
    }
    println!("  outputs: {}", shown(&report.outputs.join(", ")));
    if let (Some(preference), Some(pairs)) = (&recipe.preference, report.pairs) {
        println!("  {}", show::preference(preference));
        println!("  data: {pairs} preference pairs");
    } else if let (Some(bytes), Some(length)) = (report.data_bytes, report.sequence_length) {
        println!("  data: {bytes} bytes, in sequences of {length} positions");
    }
    if let Some(device) = &report.device {
        println!("  device: {}", shown(device));
    }
    println!(
        "  plan: {} steps, batch {}, seed {}, a checkpoint every {} steps",
        recipe.steps, recipe.batch, recipe.seed, recipe.checkpoint_every
    );
    warn_about_ids(core, &project, &recipe);
    Ok(())
}

/// Warns if `recipe` lets a model that learned ready-made numbers go on with plain text: no
/// error follows, and only the user knows whether the numbers were bytes.
pub(crate) fn warn_about_ids(core: &Core, project: &Project, recipe: &Recipe) {
    let Some(learned) = core.ids_before_text(project, recipe) else {
        return;
    };
    let (run, dataset) = (shown(&learned.run_id), shown(&learned.dataset));
    let who = match &recipe.start {
        Some(StartWeights::Run { run: chosen, .. }) if *chosen != learned.run_id => {
            format!("the run {} builds on the run {run}, which", shown(chosen))
        }
        _ => format!("the run {run}"),
    };
    println!(
        "warning: {who} learned from ready-made numbers (dataset {dataset}), this recipe learns \
         from text; EasyLabs turns every byte of a text into a number from 0 to 255, and that \
         fits only if those numbers were bytes too; otherwise they mean something else, and the \
         model learns nonsense without an error message"
    );
}

/// How a run is started or continued, from the arguments of `invocation`.
pub fn options(invocation: &Invocation) -> RunOptions {
    RunOptions {
        confirm_free: invocation.switch("confirm-free"),
        stop_after: invocation.count("stop-after"),
        allow_other_device: invocation.switch("allow-other-device"),
    }
}

fn start(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let file = invocation.text("recipe", DEFAULT_RECIPE);
    let elsewhere = invocation.values.contains_key("on");
    if invocation.values.contains_key("seeds") {
        if elsewhere {
            return Err(CoreError::Invalid {
                what: "--on".to_owned(),
                reason: "a group of runs with several seeds is computed on this computer; \
                         leave out --seeds or --on"
                    .to_owned(),
            });
        }
        return groups::start_group(core, invocation, file, invocation.text("seeds", ""));
    }
    if invocation.values.contains_key("time-limit") {
        return Err(CoreError::Invalid {
            what: "--time-limit".to_owned(),
            reason: "it limits a group of runs with several seeds; add --seeds".to_owned(),
        });
    }
    let project = project(core, invocation)?;
    let recipe = core.load_recipe(&project, file)?;
    if elsewhere {
        // Before anything goes there.
        warn_about_ids(core, &project, &recipe);
        return machines::start(core, invocation, &project, &recipe);
    }
    let steps = recipe.steps;
    let job = core.start_run(&project, &recipe, options(invocation))?;
    warn_about_ids(core, &project, &recipe);
    follow(
        &job,
        steps,
        &resume_hint(&project, invocation, job.run_id()),
    )
}

fn resume(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    if invocation.values.contains_key("on") {
        return machines::resume(core, invocation, &project);
    }
    let run_id = invocation.text("run", "");
    machines::tell_way_there(core, invocation, &project, run_id);
    let job = core
        .resume_run(&project, run_id, options(invocation))
        .map_err(|error| machines::with_way_back(error, invocation, run_id))?;
    let hint = resume_hint(&project, invocation, job.run_id());
    follow(&job, job.steps(), &hint).map_err(|error| with_consent(error, &hint))
}

/// The code of the core for a run that would continue on another device without consent.
const MOVE_REFUSED: &str = "EL-CORE-026";

/// `error`, and how to consent if it refuses to move a run to another device: `hint` is the
/// command that continues the run there.
pub fn with_consent(error: CoreError, hint: &str) -> CoreError {
    if error.code() != MOVE_REFUSED {
        return error;
    }
    let mut failure = Failure::from(&error);
    failure.message.push_str(&format!(
        "; to continue there all the same: {hint} --allow-other-device"
    ));
    CoreError::Worker(failure)
}

/// The command that continues the run `run_id` of `project` after a cancel: with the
/// project argument as the user typed it, and with the confirmation a run in the free
/// profile needs again for every start.
pub fn resume_hint(project: &Project, invocation: &Invocation, run_id: &str) -> String {
    let mut hint = format!(
        "easylabs resume --project {} --run {}",
        typed_project(invocation),
        shown(run_id)
    );
    if project
        .effective
        .profile()
        .is_some_and(|profile| profile.requires_confirmation())
    {
        hint.push_str(" --confirm-free");
    }
    hint
}

/// Writes every event of `job` until it ends; `hint` is the command that continues the run
/// after a cancel.
pub fn follow(job: &JobHandle, steps: u64, hint: &str) -> Result<(), CoreError> {
    follow_there(job, steps, hint, &mut || {})
}

/// Follows `job` as [`follow`] does, and calls `reached` once the machine that computes its run
/// was reached.
pub fn follow_there(
    job: &JobHandle,
    steps: u64,
    hint: &str,
    reached: &mut dyn FnMut(),
) -> Result<(), CoreError> {
    let run = shown(job.run_id());
    let mut told = None;
    let mut is_reached = false;
    let end = job.wait_with(&mut |message| match message {
        JobMessage::LeftOver(left) => tell_left_over(left),
        // How far a transfer is comes many times; one line says that it goes on.
        JobMessage::Machine(MachineReport::News(news)) => {
            if let Some(line) = machines::news(news)
                && told.as_ref() != Some(&line)
            {
                println!("{}: {line}", shown(job.machine().unwrap_or_default()));
                told = Some(line);
            }
            if news.is_connected() && !is_reached {
                is_reached = true;
                reached();
            }
        }
        // A run answers nothing; only a job that tries a model out does.
        JobMessage::Machine(MachineReport::Use(_))
        | JobMessage::Output(_)
        | JobMessage::Ended(_) => {}
        JobMessage::Event(event) => match event {
            Event::Started { step, device, .. } if *step == 0 => {
                println!("run {run} started on {}", shown(device));
            }
            Event::Started { step, device, .. } => {
                println!("run {run} continues from step {step} on {}", shown(device));
                let made_on = job.recorded_device();
                if let Some(made_on) = made_on.filter(|made_on| !is_same_device(made_on, device)) {
                    println!("{}", show::moved_note(made_on));
                }
            }
            Event::Step {
                step,
                loss,
                learning_rate,
            } => println!("step {step}/{steps}  loss {loss:.6}  learning rate {learning_rate:.6}"),
            Event::Checkpoint { step, .. } => println!("checkpoint after step {step}"),
            Event::Parameters {
                trainable, frozen, ..
            } => println!("{}", show::parameters(*trainable, *frozen)),
            Event::Measures { step, values } => println!("{}", show::measures(*step, values)),
            Event::File { kind, file, .. } => println!("{}", show::run_file(*kind, file)),
            Event::Finished { step, loss } => {
                println!("finished after {step} steps, loss {loss:.6}");
            }
            Event::Cancelled { step } => {
                println!("paused after {step} steps; continue with: {hint}");
            }
            Event::Failed { step, code, .. } => {
                println!("failed after {step} steps ({})", shown(code));
            }
        },
    });
    match end {
        JobEnd::Finished | JobEnd::Cancelled => Ok(()),
        JobEnd::Failed(failure) => Err(CoreError::Worker(failure)),
    }
}

fn take_model(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    let folder = invocation.path("from").cloned().unwrap_or_default();
    let name = invocation
        .values
        .get("name")
        .map(|_| invocation.text("name", ""));
    let taken = core.take_installed_model(&project, &folder, name)?;
    println!("the project has the model {}", show::model(&taken.model));
    println!(
        "  a recipe starts from it with \"start\": {{ \"from\": \"model\", \"name\": \"{}\" }}",
        shown(&taken.model.name)
    );
    taken.left_over.iter().for_each(tell_left_over);
    Ok(())
}

fn import(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    let file = invocation.path("file").cloned().unwrap_or_default();
    let report = core.import_graph(&project, &file, invocation.text("to", ""))?;
    println!(
        "imported {} as {} with {} blocks",
        shown_path(&file),
        shown(&report.graph),
        report.nodes
    );
    for dropped in &report.dropped {
        println!(
            "  not carried over (belongs into a recipe): {}",
            shown(dropped)
        );
    }
    report.left_over.iter().for_each(tell_left_over);
    Ok(())
}

fn export(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    let run_id = invocation.text("run", "");
    let target = invocation.path("to").cloned().unwrap_or_default();
    let options = ExportOptions {
        step: invocation.count("step"),
        record_time: !invocation.switch("no-timestamp"),
    };
    let report = core.export_run(&project, run_id, &target, &options)?;
    let description = &report.description;
    let training = &description.training;
    let state = if training.finished {
        "the finished run"
    } else {
        "the run"
    };
    println!(
        "exported step {} of {} of {state} {} to {}",
        training.step,
        training.planned_steps,
        shown(run_id),
        shown_path(&target)
    );
    for file in &description.files {
        println!(
            "  {}  {} bytes  sha256 {}",
            shown(&file.name),
            file.bytes,
            shown(&file.sha256)
        );
    }
    println!(
        "  easylabs-export.json  the description: every tensor and the checksum of every file"
    );
    let weights = &description.weights;
    match description.model.llama {
        Some(_) => println!(
            "  {} tensors under the names of the transformers library (built like Llama), \
             {} trainable numbers",
            weights.tensors.len(),
            weights.parameter_count
        ),
        None => println!(
            "  {} tensors under their names in EasyLabs (<block>/<name>), {} trainable numbers",
            weights.tensors.len(),
            weights.parameter_count
        ),
    }
    if let Some(adapter) = &description.adapter {
        println!(
            "  the adapter of rank {} is computed into the weights of {} matrices{}",
            adapter.rank,
            adapter.matrices.len(),
            match &adapter.file {
                Some(file) => format!("; {} holds it alone", shown(file)),
                None => String::new(),
            }
        );
    }
    match &description.exported_utc {
        Some(time) => println!(
            "  the description records the time of the export, {}; leave it out with \
             --no-timestamp",
            shown(time)
        ),
        None => println!("  the description records no time"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{in_quotes, options};
    use crate::args::{Request, parse};
    use easylabs_core::command_specs;
    use std::ffi::OsString;

    fn resume(text: &str) -> easylabs_core::RunOptions {
        let arguments: Vec<OsString> = text.split_whitespace().map(OsString::from).collect();
        let Ok(Request::Run(invocation)) = parse(&command_specs(), &arguments) else {
            panic!("not a command: {text}");
        };
        options(&invocation)
    }

    #[test]
    fn a_folder_in_a_command_to_type_is_one_argument() {
        for plain in [r"C:\labs\one", r"C:\labs\", "/home/anna/lab-1", "RUNNER~1"] {
            assert_eq!(in_quotes(plain.to_owned()), plain);
        }
        for (folder, typed) in [
            (r"C:\My labs\one", r#""C:\My labs\one""#),
            // As the terminal completes the name of a folder.
            (r"C:\My labs\", r#""C:\My labs\\""#),
            (r"C:\R&D\lab", r#""C:\R&D\lab""#),
            ("/labs/lab(2)", r#""/labs/lab(2)""#),
        ] {
            assert_eq!(in_quotes(folder.to_owned()), typed);
        }
    }

    #[test]
    fn a_run_moves_to_another_device_only_with_its_own_switch() {
        assert!(!resume("resume --project lab --run r1").allow_other_device);
        assert!(!resume("resume --project lab --run r1 --confirm-free").allow_other_device);
        assert!(resume("resume --project lab --run r1 --allow-other-device").allow_other_device);
        let Ok(Request::Help(help)) = parse(
            &command_specs(),
            &[OsString::from("resume"), OsString::from("--help")],
        ) else {
            panic!("no help");
        };
        assert!(help.contains("--allow-other-device"), "{help}");
        // A new run has nothing to move from.
        let arguments: Vec<OsString> = ["run", "--project", "lab", "--allow-other-device"]
            .into_iter()
            .map(OsString::from)
            .collect();
        assert!(parse(&command_specs(), &arguments).is_err());
    }
}
