//! The commands that only show: the runs of a project, one run, the devices.

use crate::{commands::shown, machines};
use easylabs_core::{
    Core, CoreError, Project, RunState, RunSummary, is_same_device, protocol::AdapterMatrix,
};
use easylabs_ir::{
    Event, LockedModel, LoraSpec, Measure, PreferenceSpec, RunFileKind, SafetyProfile, StartWeights,
};

/// The name of a profile, as the command line writes it.
pub fn profile_name(profile: SafetyProfile) -> &'static str {
    match profile {
        SafetyProfile::Learning => "learning",
        SafetyProfile::Standard => "standard",
        SafetyProfile::Free => "free",
    }
}

/// The name of a state of a run, as the command line writes it.
pub fn state_name(state: RunState) -> &'static str {
    match state {
        RunState::Running => "running",
        RunState::Interrupted => "interrupted",
        RunState::Finished => "finished",
        RunState::Failed => "failed",
        RunState::Cancelled => "paused",
        RunState::Damaged => "damaged",
    }
}

/// One line about a run.
fn line(summary: &RunSummary) -> String {
    let steps = match (summary.last_step, summary.steps) {
        (Some(done), Some(planned)) => format!("{done}/{planned} steps"),
        (Some(done), None) => format!("{done} steps"),
        (None, _) => "no steps".to_owned(),
    };
    let loss = summary
        .last_loss
        .map_or_else(String::new, |loss| format!("  loss {loss:.6}"));
    let checkpoint = summary.checkpoint_step.map_or_else(String::new, |step| {
        format!("  checkpoint after step {step}")
    });
    let machine = summary.remote.as_ref().map_or_else(String::new, |place| {
        format!("  {}", machines::whereabouts(place))
    });
    format!(
        "{}  {}  {steps}{loss}{checkpoint}{machine}",
        shown(&summary.run_id),
        state_name(summary.state)
    )
}

/// Lists the runs of `project`.
pub fn runs(core: &Core, project: &Project) -> Result<(), CoreError> {
    let runs = core.runs(project)?;
    if runs.is_empty() {
        println!("the project has no runs yet");
    }
    for summary in &runs {
        println!("{}", line(summary));
        if let Some(failure) = &summary.last_failure {
            println!(
                "    last failure {}: {}",
                shown(&failure.code),
                shown(&failure.message)
            );
        }
        if let Some(problem) = &summary.problem {
            println!(
                "    damaged, {}: {}",
                shown(&problem.code),
                shown(&problem.message)
            );
        }
    }
    Ok(())
}

/// Shows the record and the event log of the run `run_id`.
pub fn run(core: &Core, project: &Project, run_id: &str) -> Result<(), CoreError> {
    let detail = core.run_detail(project, run_id)?;
    let manifest = &detail.manifest;
    println!("{}", line(&detail.summary));
    println!("  made: {}", shown(&manifest.created_utc));
    println!(
        "  engine: {} {} on {}",
        shown(&manifest.engine.name),
        shown(&manifest.engine.version),
        shown(&manifest.device)
    );
    println!("  profile: {}", profile_name(manifest.profile));
    println!(
        "  recipe: graph {}, data {}, {} steps, batch {}, seed {}",
        shown(&detail.recipe.graph),
        shown(&detail.recipe.data),
        detail.recipe.steps,
        detail.recipe.batch,
        detail.recipe.seed
    );
    if let Some(start) = &manifest.start {
        println!("  starts from: {}", origin(&start.source));
    }
    if let Some(adapter) = &detail.recipe.adapter {
        println!("  {}", self::adapter(adapter));
        if let Some(record) = &detail.log.adapter {
            println!("  {}", run_file(record.kind, &record.file));
        }
    }
    if let Some(preference) = &detail.recipe.preference {
        println!("  {}", self::preference(preference));
        if let Some(record) = &detail.log.reference {
            println!("  {}", run_file(record.kind, &record.file));
        }
    }
    for block in &manifest.blocks {
        println!(
            "  block {}: {}",
            shown(block.id.as_str()),
            shown(&block.file)
        );
    }
    println!("  events:");
    let mut held_out = HeldOut::default();
    core.run_events(project, run_id, &mut |event| {
        held_out.take(event);
        show_event(event, &manifest.device);
    })?;
    if let Some(line) = held_out.line() {
        println!("  {line}");
    }
    Ok(())
}

/// Prints one event of a run that was made on `made_on`.
fn show_event(event: &Event, made_on: &str) {
    match event {
        Event::Started { step, device, .. } => {
            println!("    started at step {step} on {}", shown(device));
            if !is_same_device(made_on, device) {
                println!("    {}", moved_note(made_on));
            }
        }
        Event::Step {
            step,
            loss,
            learning_rate,
        } => println!("    step {step}  loss {loss:.6}  learning rate {learning_rate:.6}"),
        Event::Checkpoint { step, file, .. } => {
            println!("    checkpoint after step {step}: {}", shown(file));
        }
        Event::Parameters {
            trainable, frozen, ..
        } => println!("    {}", parameters(*trainable, *frozen)),
        Event::Measures { step, values } => println!("    {}", measures(*step, values)),
        Event::File { kind, file, .. } => println!("    {}", run_file(*kind, file)),
        Event::Finished { step, loss } => {
            println!("    finished after {step} steps, loss {loss:.6}")
        }
        Event::Failed {
            step,
            code,
            message,
        } => println!(
            "    failed after {step} steps, {}: {}",
            shown(code),
            shown(message)
        ),
        Event::Cancelled { step } => println!("    paused after {step} steps"),
    }
}

/// What a run on preference pairs measured on the pairs held out: before its first step, and
/// the last time after one.
#[derive(Debug, Default)]
struct HeldOut {
    before: Option<String>,
    after: Option<(u64, String)>,
}

impl HeldOut {
    /// Takes the next event of the log.
    fn take(&mut self, event: &Event) {
        match event {
            // The steps after the checkpoint a run goes on from no longer count.
            Event::Started { step, .. } => {
                if self.after.as_ref().is_some_and(|(at, _)| at > step) {
                    self.after = None;
                }
            }
            Event::Measures { step, values } => {
                let values: Vec<Measure> = values
                    .iter()
                    .filter(|measure| measure.name.starts_with("held_out_"))
                    .cloned()
                    .collect();
                if values.is_empty() {
                    return;
                }
                let values = named(&values);
                if *step == 0 {
                    self.before = Some(values);
                } else {
                    self.after = Some((*step, values));
                }
            }
            _ => {}
        }
    }

    /// The numbers before and after beside each other; none for a run without them.
    fn line(&self) -> Option<String> {
        let before = self
            .before
            .as_ref()
            .map(|values| format!("before the first step {values}"));
        let after = self
            .after
            .as_ref()
            .map(|(step, values)| format!("after step {step} {values}"));
        let told: Vec<String> = before.into_iter().chain(after).collect();
        (!told.is_empty()).then(|| format!("pairs held out: {}", told.join("; ")))
    }
}

/// Where the weights of a run came from.
fn origin(source: &StartWeights) -> String {
    match source {
        StartWeights::Run {
            run,
            step: Some(step),
        } => format!("the run {} after step {step}", shown(run)),
        StartWeights::Run { run, step: None } => {
            format!("the last checkpoint of the run {}", shown(run))
        }
        StartWeights::Model { name } => format!("the model {}", shown(name)),
    }
}

/// One line about a model of a project.
pub fn model(model: &LockedModel) -> String {
    let bytes = model
        .files
        .iter()
        .fold(0_u64, |sum, file| sum.saturating_add(file.bytes));
    format!(
        "{}  {} files, {bytes} bytes  {} at {}",
        shown(&model.name),
        model.files.len(),
        shown(&model.source),
        shown(&model.revision)
    )
}

/// Lists the models of `project`.
pub fn models(core: &Core, project: &Project) -> Result<(), CoreError> {
    let models = core.models(project)?;
    if models.is_empty() {
        println!("the project holds no models yet");
    }
    for listed in &models {
        println!("{}", model(listed));
    }
    Ok(())
}

/// How many numbers of a model train, and how many stay as they are.
pub fn parameters(trainable: u64, frozen: u64) -> String {
    let all = trainable.saturating_add(frozen);
    format!("trains {trainable} of {all} numbers")
}

/// The adapter a recipe trains.
pub fn adapter(adapter: &LoraSpec) -> String {
    format!(
        "trains an adapter of rank {} with alpha {}; the model under it stays as it is",
        adapter.rank, adapter.alpha
    )
}

/// The training on preference pairs a recipe asks for.
pub fn preference(preference: &PreferenceSpec) -> String {
    format!("learns from preference pairs with beta {}", preference.beta)
}

/// A matrix an adapter of `rank` is added to, and how many numbers that trains.
pub fn adapter_matrix(rank: u32, matrix: &AdapterMatrix) -> String {
    let numbers = u64::from(rank).saturating_mul(matrix.rows.saturating_add(matrix.cols));
    format!(
        "{}  {} x {}  {numbers} numbers",
        shown(&matrix.parameter),
        matrix.rows,
        matrix.cols
    )
}

/// What a run measured at a step beside its loss.
pub fn measures(step: u64, values: &[Measure]) -> String {
    let values = named(values);
    if step == 0 {
        format!("before the first step  {values}")
    } else {
        format!("step {step}  {values}")
    }
}

/// `values` with their names, for a line.
fn named(values: &[Measure]) -> String {
    let values: Vec<String> = values
        .iter()
        .map(|measure| format!("{} {:.6}", shown(&measure.name), measure.value))
        .collect();
    values.join("  ")
}

/// A file a run wrote beside its checkpoints.
pub fn run_file(kind: RunFileKind, file: &str) -> String {
    let name = match kind {
        RunFileKind::Adapter => "adapter",
        RunFileKind::PreferenceReference => "reference of the preference pairs",
        RunFileKind::MergedWeights => "weights with the adapter added in",
    };
    format!("{name}: {}", shown(file))
}

/// The note for a run that continues on another device than the one it was made on.
pub fn moved_note(made_on: &str) -> String {
    format!(
        "note: the run was made on {}; on another device its numbers may differ from those \
         of a run that stays on one device",
        shown(made_on)
    )
}

/// Lists the devices.
pub fn devices(core: &Core) -> Result<(), CoreError> {
    for device in core.devices()? {
        let kind = match device.kind {
            easylabs_ir::DeviceChoice::Cpu => "cpu",
            easylabs_ir::DeviceChoice::Gpu => "gpu",
        };
        let exact = if device.repeats_exactly {
            "repeats exactly"
        } else {
            "does not repeat exactly"
        };
        println!("{kind}  {}  ({exact})", shown(&device.name));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{HeldOut, measures};
    use easylabs_ir::{Event, Measure};

    fn measured(step: u64, name: &str, value: f64) -> Event {
        Event::Measures {
            step,
            values: vec![Measure {
                name: name.to_owned(),
                value,
            }],
        }
    }

    #[test]
    fn the_pairs_held_out_are_named_before_and_after() {
        let mut held_out = HeldOut::default();
        assert_eq!(held_out.line(), None);
        held_out.take(&measured(0, "held_out_chosen_share", 0.5));
        held_out.take(&measured(1, "chosen_share", 0.25));
        held_out.take(&measured(2, "held_out_chosen_share", 0.75));
        assert_eq!(
            held_out.line().unwrap(),
            "pairs held out: before the first step held_out_chosen_share 0.500000; \
             after step 2 held_out_chosen_share 0.750000"
        );
        // A run that begins once more leaves what it measured after its steps behind.
        held_out.take(&Event::Started {
            schema_version: 1,
            run_id: "run-1".to_owned(),
            step: 0,
            device: "cpu".to_owned(),
            inputs_sha256: None,
        });
        assert_eq!(
            held_out.line().unwrap(),
            "pairs held out: before the first step held_out_chosen_share 0.500000"
        );
    }

    #[test]
    fn a_measure_before_the_first_step_says_so() {
        let value = Measure {
            name: "held_out_mean_margin".to_owned(),
            value: 1.0,
        };
        assert_eq!(
            measures(0, std::slice::from_ref(&value)),
            "before the first step  held_out_mean_margin 1.000000"
        );
        assert_eq!(
            measures(3, &[value]),
            "step 3  held_out_mean_margin 1.000000"
        );
    }
}
