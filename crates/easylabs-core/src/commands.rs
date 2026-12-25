//! The commands of the core, as the command registry describes them. The command line
//! reads its subcommands, arguments and help from this list; the window shows the command
//! behind an action from it.

use crate::template::template_names;
use easylabs_api::{ArgumentKind, ArgumentSpec, CommandLevel, CommandSpec};

/// The template a project is made from when none is named: the one that works with any text.
pub const DEFAULT_TEMPLATE: &str = "tiny-bytes";

/// An argument.
fn argument(name: &str, kind: ArgumentKind, required: bool, summary: &str) -> ArgumentSpec {
    ArgumentSpec {
        name: name.to_owned(),
        kind,
        required,
        summary: summary.to_owned(),
    }
}

/// A command.
fn command(
    id: &str,
    level: CommandLevel,
    title: &str,
    summary: &str,
    arguments: Vec<ArgumentSpec>,
) -> CommandSpec {
    CommandSpec {
        id: id.to_owned(),
        level,
        title: title.to_owned(),
        summary: summary.to_owned(),
        arguments,
    }
}

/// The argument that names the project folder.
fn project(required: bool) -> ArgumentSpec {
    argument(
        "project",
        ArgumentKind::Path,
        required,
        "The project folder.",
    )
}

/// The switch that confirms the free profile for one run.
fn confirm_free() -> ArgumentSpec {
    argument(
        "confirm-free",
        ArgumentKind::Switch,
        false,
        "Confirms that this run may use the free profile, which sets no limits, so that the \
         run may use the whole machine; needed once per run in a project that asks for the \
         free profile.",
    )
}

/// The argument that limits the time of a call that computes a group of runs.
fn time_limit() -> ArgumentSpec {
    argument(
        "time-limit",
        ArgumentKind::Count,
        false,
        "Minutes after which no further run of the group starts; the run that is computing \
         then is not cut short. The group can be resumed later. No limit if none is given.",
    )
}

/// The argument that names the machine a run is computed on.
fn on_machine() -> ArgumentSpec {
    argument(
        "on",
        ArgumentKind::Text,
        false,
        "The machine that computes, by the name \"machines\" shows; this computer if none is \
         given. The recipe, the graph, the data and the blocks of the run are sent there, and \
         what the run saves comes back; the command lists every file before it connects.",
    )
}

/// The commands for other machines that compute runs.
fn machine_commands() -> Vec<CommandSpec> {
    use ArgumentKind::{Count, Path, Switch, Text};
    use CommandLevel::{Execute, Read};
    let name = || {
        argument(
            "name",
            Text,
            true,
            "The name of the machine, as \"machines\" shows it.",
        )
    };
    let run = || argument("run", Text, true, "The name of the run.");
    let same_machine = || {
        argument(
            "same-machine",
            Switch,
            false,
            "Confirms that the machine is the one the run was sent to, although its address, \
             port, account or folder is another one now. The folder of the run has to be there; \
             without it nothing changes.",
        )
    };
    vec![
        command(
            "machines",
            Read,
            "Machines",
            "Lists the other machines that can compute runs. Connects to none of them.",
            Vec::new(),
        ),
        command(
            "machine-add",
            Execute,
            "Add machine",
            "Enters a machine of your own that you reach over SSH with a key. It is kept in \
             the settings of this computer, never in a project; there is no password in it. \
             Connects to nothing.",
            vec![
                argument("name", Text, true, "The name you give the machine."),
                argument(
                    "host",
                    Text,
                    true,
                    "Its address or its name in the network.",
                ),
                argument("user", Text, true, "Your account on the machine."),
                argument(
                    "port",
                    Count,
                    false,
                    "The port of its SSH server; 22 if none is given.",
                ),
                argument(
                    "key",
                    Path,
                    false,
                    "The file of the key to log in with; the keys the SSH program finds by \
                     itself if none is given.",
                ),
                argument(
                    "folder",
                    Text,
                    false,
                    "The folder on the machine the runs are computed in; the folder easylabs \
                     in the home folder below /home if none is given.",
                ),
            ],
        ),
        command(
            "machine-check",
            Execute,
            "Check machine",
            "Connects to a machine and finds out whether runs can be computed there, and what \
             memory and graphics cards it has.",
            vec![name()],
        ),
        command(
            "machine-remove",
            Execute,
            "Remove machine",
            "Removes a machine from the settings. Nothing on the machine changes, and a run \
             that computes there goes on.",
            vec![name()],
        ),
        command(
            "reconnect",
            Execute,
            "Reconnect",
            "Connects again to a run on another machine and shows its events until it ends. \
             If the run is over, what is left of it there is removed.",
            vec![project(true), run(), same_machine()],
        ),
        command(
            "pause",
            Execute,
            "Pause on the machine",
            "Connects to a run on another machine and has it stop there: it saves a checkpoint, \
             which comes back, and can be continued with \"resume\", there or here. A run on \
             this computer is paused in the window, or with --stop-after when it is started.",
            vec![project(true), run(), same_machine()],
        ),
        command(
            "give-up",
            Execute,
            "Give up on the machine",
            "Gives a run up on another machine that is not coming back. The run can then go on \
             here from the last checkpoint that was fetched. Connects to nothing: the run may \
             still compute there, and its files stay there.",
            vec![
                project(true),
                run(),
                argument(
                    "confirm-loss",
                    Switch,
                    false,
                    "Confirms that everything that was not fetched may be lost. Without it the \
                     command only says what would happen.",
                ),
            ],
        ),
    ]
}

/// The argument that names a group of runs.
fn group() -> ArgumentSpec {
    argument(
        "group",
        ArgumentKind::Text,
        true,
        "The name of the group, as \"run --seeds\" or \"groups\" shows it.",
    )
}

/// The argument that names a block of a project.
fn block() -> ArgumentSpec {
    argument(
        "block",
        ArgumentKind::Text,
        true,
        "The id of the block, as \"blocks\" shows it.",
    )
}

/// The arguments that say how much of a dataset is held back for checking; `share` ends the
/// help of the first.
fn hold_out_arguments(share: &str) -> [ArgumentSpec; 2] {
    let share = format!("How many percent of the data are held back, 1 to 99{share}");
    [
        argument("held-out", ArgumentKind::Count, false, &share),
        argument(
            "seed",
            ArgumentKind::Count,
            false,
            "The seed the part is drawn with; the same file and the same seed give the same \
             parts. 0 if none is given.",
        ),
    ]
}

/// The commands for datasets of text and JSON Lines.
fn data_commands() -> Vec<CommandSpec> {
    use ArgumentKind::{Path, Text};
    use CommandLevel::Execute;
    let mut import = vec![
        project(true),
        argument(
            "file",
            Path,
            true,
            "The text file (.txt) or JSON Lines file (.jsonl); it is read, never changed.",
        ),
        argument(
            "name",
            Text,
            true,
            "The name of the new dataset; it is written to data/<name>.json.",
        ),
    ];
    let or_none = "; 0 holds nothing back. 10 if none is given.";
    import.extend(hold_out_arguments(or_none));
    let mut hold_out = vec![
        project(true),
        argument(
            "data",
            Text,
            true,
            "The name of the dataset the part is taken from; it stays as it is.",
        ),
        argument(
            "name",
            Text,
            true,
            "The name of the new dataset; it is written to data/<name>.json.",
        ),
    ];
    hold_out.extend(hold_out_arguments(". 10 if none is given."));
    vec![
        command(
            "data-import",
            Execute,
            "Import data",
            "Copies a file with text or preference pairs into a project as a new dataset, and \
             holds a part of it back for checking: the part \"train\" is for training, the \
             part \"validation\" shows what a model makes of data it did not see. A file too \
             small for that is taken in whole.",
            import,
        ),
        command(
            "data-hold-out",
            Execute,
            "Hold data back",
            "Makes a new dataset of one that has only the part \"train\", with a part of it \
             held back as \"validation\". The old dataset stays.",
            hold_out,
        ),
        command(
            "data-remove",
            Execute,
            "Remove data",
            "Removes a dataset of text from a project with its files; the file it was taken \
             from, the runs and the recipes stay. It says which recipes name the dataset and \
             which runs cannot go on without it. If a run computes with it, or if one of its \
             files was changed, nothing is removed.",
            vec![
                project(true),
                argument("name", Text, true, "The name of the dataset."),
            ],
        ),
    ]
}

/// The command that takes a project of the earlier application over.
fn old_project_command() -> CommandSpec {
    use ArgumentKind::{Path, Switch, Text};
    command(
        "import-legacy",
        CommandLevel::Execute,
        "Take over old project",
        "Takes a project folder of the earlier EasyLabs application, which was never \
         published, over into a new project. Without --yes it only shows what becomes of every \
         file and what is lost, and writes nothing. The old folder is only read. A take-over \
         that was stopped goes on with the same command.",
        vec![
            argument(
                "from",
                Path,
                true,
                "The folder of the earlier application; it is read, never changed.",
            ),
            argument(
                "to",
                Path,
                true,
                "The folder of the new project; it has to be empty or new, or hold a take-over \
                 that was stopped, and lies outside the old folder.",
            ),
            argument(
                "name",
                Text,
                false,
                "The name of the new project; the name of its folder if none is given.",
            ),
            argument(
                "yes",
                Switch,
                false,
                "Takes the project over after showing what becomes of every file.",
            ),
        ],
    )
}

/// The argument that names a media dataset.
fn media_dataset() -> ArgumentSpec {
    argument(
        "name",
        ArgumentKind::Text,
        true,
        "The name of the dataset, as \"media\" shows it.",
    )
}

/// The commands for agents: programs, such as an assistant, that read a project and propose
/// changes to it. There is none that accepts a proposal: that is done in the window, where a
/// person sees what would change.
fn agent_commands() -> Vec<CommandSpec> {
    use ArgumentKind::Switch;
    use CommandLevel::{Execute, Propose, Read};
    vec![
        command(
            "mcp",
            Propose,
            "Serve an agent",
            "Lets an agent, such as an assistant, read one project and propose changes to it, \
             over its standard input and output (Model Context Protocol). An agent program \
             starts this command itself. It changes nothing, starts no run and opens no \
             network connection.",
            vec![project(true)],
        ),
        command(
            "agents",
            Read,
            "Agents of a project",
            "Says what agents may see of a project, which of their proposals wait for you and \
             what they asked for last.",
            vec![project(true)],
        ),
        command(
            "open-to-agents",
            Execute,
            "Open to agents",
            "Lets agents read the graphs, recipes, blocks and the figures of the runs of a \
             project, and propose changes. What is not named here is not released, also if it \
             was before.",
            vec![
                project(true),
                argument(
                    "logs",
                    Switch,
                    false,
                    "Releases the lines of the event logs of the runs too.",
                ),
                argument(
                    "samples",
                    Switch,
                    false,
                    "Releases entries of the datasets too: agents then read some of your data.",
                ),
            ],
        ),
        command(
            "close-to-agents",
            Execute,
            "Close to agents",
            "Lets agents see nothing of a project any more, from their next request on.",
            vec![project(true)],
        ),
    ]
}

/// The commands for datasets of pictures, sounds and videos.
fn media_commands() -> Vec<CommandSpec> {
    use ArgumentKind::{Count, Path, Text};
    use CommandLevel::{Execute, Read};
    vec![
        command(
            "media",
            Read,
            "Media datasets",
            "Lists the datasets of pictures, sounds and videos of a project, and the imports \
             that were stopped before they were done.",
            vec![project(true)],
        ),
        command(
            "media-import",
            Execute,
            "Import media",
            "Copies the pictures, sounds and videos of a folder into a project as a new \
             dataset, each with its checksum. The files are recorded and checked; training \
             with them is not possible yet.",
            vec![
                project(true),
                argument(
                    "folder",
                    Path,
                    true,
                    "The folder with the files; it is read, never changed.",
                ),
                argument(
                    "name",
                    Text,
                    true,
                    "The name of the new dataset; it is written to data/<name>.json.",
                ),
                argument(
                    "labels",
                    Text,
                    false,
                    "Where the labels come from: folders takes the name of the first subfolder \
                     a file lies in, as cats for cats/001.png; none gives no labels. folders \
                     if none is given.",
                ),
                argument(
                    "depth",
                    Count,
                    false,
                    "How many subfolders deep to look, 0 for the files directly in the folder \
                     only; as deep as EasyLabs allows if none is given.",
                ),
            ],
        ),
        command(
            "media-check",
            Read,
            "Check media",
            "Compares every file of a media dataset with the size and checksum recorded when \
             it was taken in.",
            vec![project(true), media_dataset()],
        ),
        command(
            "media-describe",
            Read,
            "Describe media",
            "Checks a media dataset and shows what is in it: kinds and formats of the files, \
             labels, repeated files and the sizes of pictures.",
            vec![project(true), media_dataset()],
        ),
        command(
            "media-remove",
            Execute,
            "Remove media",
            "Removes a media dataset with its copies from a project. The files it was made \
             from stay. If a copy was changed, nothing is removed.",
            vec![project(true), media_dataset()],
        ),
        command(
            "media-clean",
            Execute,
            "Remove rest of an import",
            "Removes what an import left that was stopped before it was done; then its name \
             can be used again. A finished dataset stays.",
            vec![
                project(true),
                argument(
                    "name",
                    Text,
                    true,
                    "The name of the import, as \"media\" or the message of a refused import \
                     shows it.",
                ),
            ],
        ),
    ]
}

/// The arguments that choose the data of an evaluation.
fn evaluation_data() -> Vec<ArgumentSpec> {
    vec![
        argument(
            "split",
            ArgumentKind::Text,
            false,
            "The part of the dataset to evaluate on; validation if none is given. Use data \
             the run was not trained on to see how well the model does on unseen data.",
        ),
        argument(
            "data",
            ArgumentKind::Text,
            false,
            "A dataset manifest inside the project, such as data/tiny.json; the run's own \
             copy of its dataset if none is given.",
        ),
    ]
}

/// The arguments of the command that tries a model out. The settings have the names and the
/// ranges of the parameters of the sampler blocks.
fn try_arguments() -> Vec<ArgumentSpec> {
    use ArgumentKind::{Count, Input, Number, Text};
    vec![
        project(true),
        argument("run", Text, true, "The name of the run."),
        argument(
            "checkpoint",
            Text,
            false,
            "The checkpoint to try out, by its step, such as 30, or by its file, such as \
             checkpoints/part1/step30.safetensors; the last checkpoint of the run if none is \
             given.",
        ),
        argument(
            "temperature",
            Number,
            false,
            "How evenly the next token is drawn: 0 always takes the most likely one, which \
             gives the same answer every time; 0 if none is given.",
        ),
        argument(
            "top-k",
            Count,
            false,
            "Draws only from this many of the most likely tokens; 0, from all, if none is \
             given.",
        ),
        argument(
            "top-p",
            Number,
            false,
            "Draws only from the most likely tokens that together reach this share, above 0 up \
             to 1; 1, from all, if none is given.",
        ),
        argument(
            "penalty",
            Number,
            false,
            "By how much a token the model has in view becomes less likely; 1, not at all, if \
             none is given.",
        ),
        argument(
            "length",
            Count,
            false,
            "The number of tokens of the answer, at most 2048; 64 if none is given. An answer \
             with classes has none.",
        ),
        argument(
            "seed",
            Count,
            false,
            "The seed of the random numbers; the same seed draws the same answer. 0 if none is \
             given.",
        ),
        argument(
            "input",
            Input,
            true,
            "What the model is to read, in quotes if it holds a space. A model of plain text \
             takes any text, another one only the characters, names or numbers of its dataset.",
        ),
    ]
}

/// The switch that consents to continue a run on another device.
fn allow_other_device() -> ArgumentSpec {
    argument(
        "allow-other-device",
        ArgumentKind::Switch,
        false,
        "Consents to continue the run on another device than the one its last checkpoint \
         was computed on; its numbers may then differ from those of a run in one piece. The \
         log records the device of every segment.",
    )
}

/// The argument that stops a run on purpose after some steps.
fn stop_after() -> ArgumentSpec {
    argument(
        "stop-after",
        ArgumentKind::Count,
        false,
        "Cancels the run once this many steps are done in total; it keeps a checkpoint and \
         can be resumed.",
    )
}

/// What the argument for the template says: the default and every template there is.
fn template_summary() -> String {
    format!(
        "The template to start from; {DEFAULT_TEMPLATE} if none is given. The templates are: {}.",
        template_names()
    )
}

/// Every command of the core, in the order a help text lists them.
pub fn command_specs() -> Vec<CommandSpec> {
    use ArgumentKind::{Count, Input, Path, Switch, Text};
    use CommandLevel::{Execute, Read};
    let mut commands = vec![
        command(
            "new",
            Execute,
            "New project",
            "Makes a project folder from a template and allows runs in it.",
            vec![
                argument(
                    "folder",
                    Path,
                    true,
                    "The folder of the new project; it has to be empty or new.",
                ),
                argument("name", Text, false, "The name of the project."),
                argument("template", Text, false, &template_summary()),
            ],
        ),
        command(
            "trust",
            Execute,
            "Allow runs",
            "Allows runs in a project folder on this machine, up to a safety profile.",
            vec![
                project(true),
                argument(
                    "profile",
                    Text,
                    false,
                    "The freest profile allowed: learning, standard or free; learning if \
                     none is given.",
                ),
            ],
        ),
        command(
            "check",
            Read,
            "Check",
            "Checks a recipe with its graph, data and blocks without training.",
            vec![
                project(true),
                argument(
                    "recipe",
                    Text,
                    false,
                    "The recipe file inside the project; recipes/default.json if none is \
                     given.",
                ),
            ],
        ),
        command(
            "run",
            Execute,
            "Run",
            "Starts a new run of a recipe and shows its events until it ends.",
            vec![
                project(true),
                argument(
                    "recipe",
                    Text,
                    false,
                    "The recipe file inside the project; recipes/default.json if none is \
                     given.",
                ),
                confirm_free(),
                stop_after(),
                argument(
                    "seeds",
                    Text,
                    false,
                    "Runs the recipe once per seed, one run after another, as a group, such as \
                     1,2,3 or 1-5 (at most 32). The seed decides the starting weights, \
                     unless the recipe names them, and the order of the data; several seeds show how much of a result is luck. \
                     Without it the run uses the seed of the recipe.",
                ),
                time_limit(),
                on_machine(),
            ],
        ),
        command(
            "resume",
            Execute,
            "Resume",
            "Continues a run that was cancelled or stopped from its last checkpoint.",
            vec![
                project(true),
                argument("run", Text, true, "The name of the run."),
                confirm_free(),
                stop_after(),
                allow_other_device(),
                on_machine(),
            ],
        ),
        command(
            "runs",
            Read,
            "Runs",
            "Lists the runs of a project with their state, steps and loss.",
            vec![project(true)],
        ),
        command(
            "show",
            Read,
            "Show run",
            "Shows the record and the event log of one run.",
            vec![
                project(true),
                argument("run", Text, true, "The name of the run."),
            ],
        ),
        command(
            "remove-run",
            Execute,
            "Delete run",
            "Deletes a run with its model and its events for good; the data, the graph and the \
             recipe stay. It says what needs the run to go on. If the run computes, or if \
             something in its folder is not of a run, nothing is deleted.",
            vec![
                argument(
                    "project",
                    Path,
                    false,
                    "The project folder; the current folder if none is given.",
                ),
                argument(
                    "run",
                    Input,
                    true,
                    "The name of the run, as \"runs\" shows it.",
                ),
            ],
        ),
        command(
            "resume-group",
            Execute,
            "Resume group",
            "Continues a group of runs with several seeds: finished runs are kept, a stopped \
             run continues from its last checkpoint, and seeds without a run get one.",
            vec![
                project(true),
                group(),
                confirm_free(),
                stop_after(),
                time_limit(),
            ],
        ),
        command(
            "groups",
            Read,
            "Groups",
            "Lists the groups of runs with several seeds of a project.",
            vec![project(true)],
        ),
        command(
            "group",
            Read,
            "Show group",
            "Shows a group of runs with several seeds: each run, and the loss of the finished \
             runs on held-out data as mean ± interval.",
            {
                let mut arguments = vec![project(true), group()];
                arguments.extend(evaluation_data());
                arguments
            },
        ),
        command(
            "evaluate",
            Read,
            "Evaluate run",
            "Measures the loss of a checkpoint of a run on a part of a dataset, without \
             training and without changing the run.",
            {
                let mut arguments = vec![
                    project(true),
                    argument("run", Text, true, "The name of the run."),
                    argument(
                        "step",
                        ArgumentKind::Count,
                        false,
                        "The step of the checkpoint to evaluate; the last checkpoint of the \
                         run if none is given.",
                    ),
                ];
                arguments.extend(evaluation_data());
                arguments
            },
        ),
        command(
            "try",
            Read,
            "Try out",
            "Gives an input to the model of a run and writes its answer: the text that follows, \
             or the classes with their probabilities. Nothing is trained and the run stays as \
             it is. A small or barely trained model answers with nonsense; that is no error.",
            try_arguments(),
        ),
        command(
            "devices",
            Read,
            "Devices",
            "Lists the devices a run can compute on.",
            Vec::new(),
        ),
        command(
            "blocks",
            Read,
            "Blocks",
            "Lists every block a project can use, with the result of its acceptance check. In \
             a project you have not allowed, its own blocks are only read and never run.",
            vec![project(false)],
        ),
        command(
            "block",
            Read,
            "Show block",
            "Shows the source of a block of a project, and for a variant the lines that differ \
             from the block it was made from. Nothing of the project runs.",
            vec![project(true), block()],
        ),
        command(
            "make-block",
            Execute,
            "Make block",
            "Puts a new block into a project: a short example that works, for you to change. Its \
             texts are in the language of the project.",
            vec![
                project(true),
                argument("name", Text, true, "What the block is called."),
                argument(
                    "kind",
                    Text,
                    true,
                    "What it does: \"loss\", \"layer\", \"schedule\" (of the learning rate) or \
                     \"optimizer\".",
                ),
            ],
        ),
        command(
            "make-variant",
            Execute,
            "Make variant",
            "Copies a block of a project under a new name, so that you can change the copy. A \
             block of EasyLabs itself has no source to copy.",
            vec![project(true), block()],
        ),
        command(
            "discard-variant",
            Execute,
            "Discard variant",
            "Removes a variant that no graph and no recipe of the project uses. Runs keep \
             their own copies.",
            vec![project(true), block()],
        ),
        command(
            "take-blocks",
            Execute,
            "Take over edited blocks",
            "Takes over the formulas and scripts you changed in an editor and checks them. \
             Until then a changed source is refused, so that no run uses a text you do not \
             know of.",
            vec![project(true)],
        ),
        command(
            "models",
            Read,
            "Models",
            "Lists the models a project holds, which its runs can start from.",
            vec![project(true)],
        ),
        command(
            "take-model",
            Execute,
            "Take model",
            "Takes a model the library installed on this computer into a project, so that a \
             recipe can start from it with \"start\": { \"from\": \"model\", \"name\": ... }. \
             Downloads nothing.",
            vec![
                project(true),
                argument(
                    "from",
                    Path,
                    true,
                    "The folder of the installed files, <library>/installed/<id>/files.",
                ),
                argument(
                    "name",
                    Text,
                    false,
                    "The name the project uses for the model; the id of the entry of the \
                     library if none is given.",
                ),
            ],
        ),
        command(
            "import",
            Execute,
            "Import graph",
            "Takes a graph file of the earlier EasyLabs application, which was never published, \
             into a project as a new graph.",
            vec![
                project(true),
                argument("file", Path, true, "The file of the earlier application."),
                argument(
                    "to",
                    Text,
                    true,
                    "The name of the new graph; it is written to graphs/<name>.json.",
                ),
            ],
        ),
        command(
            "export",
            Execute,
            "Export model",
            "Writes the model of a run to a new folder that other programs can read: its \
             weights as model.safetensors, its graph, a description with checksums and a \
             README. A model built like Llama gets the names of the transformers library \
             and a config.json.",
            vec![
                project(true),
                argument("run", Text, true, "The name of the run."),
                argument(
                    "to",
                    Path,
                    true,
                    "The new folder of the export; it may not exist yet or has to be empty, \
                     and lies outside the project.",
                ),
                argument(
                    "step",
                    Count,
                    false,
                    "The step of the checkpoint to export; the last checkpoint of the run if \
                     none is given.",
                ),
                argument(
                    "no-timestamp",
                    Switch,
                    false,
                    "Leaves the time of the export out of the description; then nothing in \
                     the folder says when it was made.",
                ),
            ],
        ),
    ];
    commands.extend(data_commands());
    commands.extend(media_commands());
    commands.extend(agent_commands());
    commands.push(old_project_command());
    commands.extend(machine_commands());
    commands
}

#[cfg(test)]
mod tests {
    use super::command_specs;
    use crate::{MAX_TRY_OUT_LENGTH, TryOutSettings};
    use easylabs_api::CommandRegistry;

    #[test]
    fn every_command_passes_the_rules_of_the_registry() {
        let mut registry = CommandRegistry::new();
        for spec in command_specs() {
            registry.register(spec, ()).unwrap();
        }
        for id in [
            "new", "check", "run", "resume", "runs", "devices", "blocks", "import", "export",
        ] {
            assert!(registry.get(id).is_some(), "{id}");
        }
        for id in [
            "resume-group",
            "groups",
            "group",
            "evaluate",
            "try",
            "models",
            "take-model",
        ] {
            assert!(registry.get(id).is_some(), "{id}");
        }
        for id in [
            "media",
            "media-import",
            "media-check",
            "media-describe",
            "media-remove",
            "media-clean",
        ] {
            assert!(registry.get(id).is_some(), "{id}");
        }
        for id in ["show", "remove-run"] {
            assert!(registry.get(id).is_some(), "{id}");
        }
        for id in [
            "block",
            "make-block",
            "make-variant",
            "discard-variant",
            "take-blocks",
        ] {
            assert!(registry.get(id).is_some(), "{id}");
        }
        for id in ["mcp", "agents", "open-to-agents", "close-to-agents"] {
            assert!(registry.get(id).is_some(), "{id}");
        }
        for id in [
            "data-import",
            "data-hold-out",
            "data-remove",
            "import-legacy",
        ] {
            assert!(registry.get(id).is_some(), "{id}");
        }
        for id in [
            "machines",
            "machine-add",
            "machine-check",
            "machine-remove",
            "reconnect",
            "pause",
            "give-up",
        ] {
            assert!(registry.get(id).is_some(), "{id}");
        }
    }

    #[test]
    fn the_help_of_the_command_try_names_the_settings_in_effect() {
        let specs = command_specs();
        let spec = specs.iter().find(|spec| spec.id == "try").unwrap();
        let summary = |name: &str| {
            let argument = spec.arguments.iter().find(|one| one.name == name);
            argument.unwrap().summary.as_str()
        };
        let settings = TryOutSettings::default();
        for (name, value) in [
            ("temperature", settings.temperature.to_string()),
            ("top-k", settings.top_k.to_string()),
            ("top-p", settings.top_p.to_string()),
            ("penalty", settings.penalty.to_string()),
            ("length", settings.length.to_string()),
            ("seed", settings.seed.to_string()),
        ] {
            let text = summary(name);
            let said = [format!(" {value} if none"), format!("; {value}, ")];
            assert!(
                said.iter().any(|said| text.contains(said)),
                "{name}: {text}"
            );
        }
        assert!(summary("length").contains(&MAX_TRY_OUT_LENGTH.to_string()));
    }
}
