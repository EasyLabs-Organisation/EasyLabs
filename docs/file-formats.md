# Project folders and file formats

This page gives the overview. The exact fields of every file are documented on the types of
the crate `easylabs-ir` (`cargo doc --locked --offline --no-deps -p easylabs-ir --open`),
which is the reference. The formats are young and will change; every file carries a schema
version so that a later version can upgrade it.

## A project folder

| Path | Content | Format |
|---|---|---|
| `easylabs.toml` | the project: name, language, safety profile | TOML (`ProjectFile`) |
| `README.md` | what the template of the project shows and what to try next, in the language of the project; the core writes it once and never reads it | Markdown |
| `models.lock.toml` | models the project refers to, with checksums (only when it refers to any) | TOML (`ModelsLock`) |
| `models/<name>/` | the files of one of these models: its `config.json` and one `.safetensors` file, and any others. Where the disk allows it they share their space with the installed files of the library | |
| `graphs/<name>.json` | model graphs: their blocks with parameters and connections. A block of a graph is called a node in the file: the list `nodes` holds them, and `block` in each names its kind | JSON (`Graph`) |
| `graphs/<name>.layout.json` | where the blocks of that graph stand in the window, their groups and the last view. It never changes what a graph computes: without it, or if it cannot be read, the window arranges the blocks itself. When a graph is saved, a file here that cannot be read is kept as `<name>.layout.json.old-<number>` | JSON (`GraphLayout` in `easylabs-graph-model`) |
| `recipes/<name>.json` | what a run does: graph, data, loss, optimizer, schedule, device, and optionally the weights it starts from (`start`), an adapter and training on preference pairs; the command line uses `recipes/default.json` unless told otherwise | JSON (`Recipe`) |
| `data/<name>.json` | a dataset description (format, splits, checksums, what the token ids stand for) next to its data files | JSON (`DatasetManifest`) |
| `data/<name>.json` of pictures, sounds or videos | the description of a media dataset | JSON (`MediaManifest` of `easylabs-data`) |
| `blocks/<id>.toml` | a block of the project in one file: one formula | TOML |
| `blocks/<id>.toml.origin` | which block that one is a variant of, with the checksum the original had | TOML |
| `blocks/<id>.block.json` | the description of a block of the project whose source stands in a file of its own: kind, title, inputs, outputs, parameters, and the file and checksum of its source | JSON (`BlockManifest` of `easylabs-blocks`) |
| `blocks/<id>.formula`, `blocks/<id>.rhai` | the source that belongs to that description: a formula or a script | text |
| `blocks/<id>.formula.origin`, `blocks/<id>.rhai.origin` | the copy a variant keeps of the source it started from | text |
| `groups/<group>.json` | a group of runs that repeat one recipe with several seeds: the recipe, the fingerprints of graph and data, the checksums of the project blocks its runs use (in the graph, as loss, optimizer or schedule), the weights the runs start from if the recipe names some, and the run of each seed. A group whose runs use a project block and that states no checksum of it is refused. `<group>.lock` beside it is held by the one call that works on the group | JSON |
| `groups/recipe-<number>.recipe` | the recipe a group was made from in the window, when it is in no file of `recipes/`; the runs of the group use the copy in the group file | JSON (`Recipe`) |
| `runs/<run>/` | one folder per run, see below | |
| `proposals/<id>.json` | a change an agent proposes: the whole new content of one graph or recipe, and the checksum the file had when the agent read it. It changes nothing until a person accepts it in the window; then it leaves this folder. What else stands there belongs to accepting: `.lock` is held by the one call that works on the folder, and files with other names beginning with a dot keep the state before a change until it is complete | JSON (`Proposal` of `easylabs-mcp`) |

A block has one of the two forms. Take `<id>.toml` for a single formula (a layer, a loss, a
metric or a schedule): it is one short file without a checksum, the easiest to write by hand.
Take a description with a source file for a script, for an optimizer or a sampler, and for a
variant that should keep a copy of its starting point. "New block…" in the area Library and
`easylabs make-block` write this form, also for a formula: the file you then change holds the formula
and nothing else.

What the right answers hold that a loss or a metric is given, a formula says itself:

| In the formula | What `target` holds |
|---|---|
| `target` stands only in `pick(values, target)` | numbers of answers (`i64`), one for each position, counted from 0: the shape of `pred` without its last axis |
| `target` stands only outside `pick` | amounts to compute with (`f32`), in the shape of `pred` |
| both | the formula is refused |

`pick` takes, at every position, the value with that number along the last axis of `values`; a
number outside the axis is an error. `log_softmax(x)` turns the scores of a position into the
logarithms of their probabilities. The right answers of every dataset are numbers of tokens or
classes, so a loss a run trains with has to pick. A sum or a mean over several million numbers at
once is not exact on the processor ([what does not work yet](status.md#what-does-not-work-yet)).
The cross entropy is written like this:

```toml
schema_version = 1
id = "my_text_loss"
kind = "loss"
title = "My loss for text"
summary = "The cross-entropy of the right token."
source = "-mean(pick(log_softmax(pred), target))"
```

If a file `<id>.toml` and a description `<id>.block.json` name the same id, neither is used. A
source that was changed after its description was written counts as changed and is not used
until the change is taken over (`easylabs take-blocks`, or the area Library); this writes the
new checksum into the description and checks the block again. Nothing in `blocks` is run before
the user has approved the project on this computer.

## Datasets

A dataset description names its format and its splits. The split `train` is what a run trains
on; the split `validation` is held back, and `easylabs evaluate` uses it unless told
otherwise. Every built-in template brings both. A `title`, which may be missing, is what people
call the dataset: in its simple layout the window shows it instead of the name. The free layout,
files and commands use the name.

| Format | What a file holds | What a model needs |
|---|---|---|
| `text` | plain text, read byte by byte and cut into sequences of the length the model reads | a vocabulary of at least 256 entries |
| `json_lines` | one example per line, `{"ids":[..],"target":[..]}`: token ids and, per position, the right answer; every line has the same number of positions | a vocabulary that holds every id and a context at least as long as the examples |

A file of your own gets both, too: `easylabs data-import` and the area Data of the desktop
program put a tenth of it into `validation`, unless you choose another share or none.
`easylabs data-hold-out` makes such a dataset of one that has only `train` and leaves the old
one as it is. The same file with the same seed always gives the same parts. `easylabs data-remove`
and the area Data delete a description and those of its files that lie in `data/<name>/`; files
in other places stay.

| What the file holds | What stays together |
|---|---|
| text with at least ten paragraphs | a paragraph; in the parts one blank line stands between two of them |
| other text | blocks of 4 to 16 lines that follow each other; blank lines are left out |
| `json_lines` whose lines all have a text `prompt`, such as preference pairs | all lines with the same `prompt` |
| other `json_lines` | each line by itself |

Equal lines never go to different parts, white space aside, so a share can turn out a little
different from the one you chose. Only a line that merely divides a text can be in both parts:
one without a letter or a digit, such as `***`, or a mark such as `<|endoftext|>`. A file with
fewer than two such pieces, or one too large for the memory the safety profile allows, is taken
in whole as `train`, and the program says so.

Examples hold numbers only. Two more fields of the description say what the numbers stand for;
both may be missing, and only a description of `json_lines` may have them:

| Field | What it holds |
|---|---|
| `vocabulary` | the entry at place `i` is what the token id `i` stands for: either every entry is one character, or the entries are short names without white space, which are written with a space between them |
| `classes` | the entry at place `i` is the name of the answer `i`, as `{"en": .., "de": ..}`, when the targets are classes and not tokens |

Without a `vocabulary` a model can still be trained, evaluated and tried out; its input is then
written as numbers. The ids of plain text are its bytes, so your own text needs neither field.

Pictures, sounds and videos make a media dataset (`easylabs media-import`). Its files are
copied to `data/<name>/` and recorded with their size and checksum. The folder they come from
may hold at most 2,000 entries (files and subfolders) in the safety profile Learning and 4,096
in Standard; Free sets no bound. No run can use a media dataset yet: a recipe that names one is
refused.

## A run folder

`runs/run-<date>-<time>/` holds everything a run was computed from and everything it
produced:

| File | Content |
|---|---|
| `recipe.json`, `graph.json`, `dataset.json` | copies the run is computed from |
| `blocks/<id>.toml`, or `blocks/<id>.block.json` with its source | copies of the project blocks it uses; resuming, evaluating and trying out the run use these copies, not the files of the project, and so does the export of a run that trained an adapter |
| `manifest.json` | the record of the run (`RunManifest`) |
| `events.jsonl` | the event log: one JSON object per line (`Event`) |
| `events.torn-<n>.jsonl` | a line at the end of the log that was not finished because the run broke off, set aside when the run goes on |
| `checkpoints/part<k>/step<n>.safetensors` | the checkpoints of segment `k`, in the safetensors format |
| `files/part<k>/adapter.safetensors` | the adapter a run trained, written once after its last step |
| `files/part<k>/preference-reference.safetensors` | what the model gave the preference pairs before the first step, for a run that learns from pairs |
| `remote.json` | for a run on another machine: the name of the machine, a random identifier of the connection, the folder of the segment there and what may still be there; no address, no account, no key. If the machine has another connection by now, its identifier is written only after you confirmed that it is the same machine and the folder of the segment was found there. If the file is there and cannot be read, the run does not go on; giving the run up keeps it as `remote.unreadable-<n>.json` |
| `remote/` | for a run on another machine, for each segment `k` computed there: the order that was sent (`part<k>.order.json`), a copy of the events the machine reported (`part<k>.jsonl`; a damaged one is set aside as `part<k>.damaged.jsonl` and made anew; if a file it names went away before the run had it, the copy is kept whole as `part<k>.whole-<n>.jsonl` and cut there, so that the file is fetched once more) and a note about its engine (`part<k>.engine.json`) |
| `run.lock` | held by the one job that works on the run |

Only the core writes `manifest.json` and `events.jsonl` and names the files of a run; it checks
every event the worker reports before writing it.

When a run is deleted, in the areas Train and Compare or with `easylabs remove-run`, its folder
first gets the name `runs/.removed-<n>-<run>`, which nothing takes for a run, and then its files go.
Such a folder stays if that was stopped halfway or if another program had one of the files open; it
goes the next time the project is opened in the window, or with the next run that is deleted. If the
folder of a run holds anything that is not a file of a run, or something that is write-protected,
nothing is deleted. Only what the system puts into every folder, such as `desktop.ini`, goes with
the run.

The last checkpoint of a run proves where the run stands: without it, or if it was changed, the run
is damaged. The ones before it may be missing. The area Train deletes them from a finished run when
you ask for it, all but those that another run, a group with several seeds or a recipe begins with.
The event log goes on naming them, because it tells the history of the run.

A recipe may name the weights a run starts from instead of random numbers:
`"start": { "from": "run", "run": "<run>", "step": 120 }` for a checkpoint of another run of
the project (without `step`, its last one) or `"start": { "from": "model", "name": "<name>" }`
for a model of `models.lock.toml`. The other run has to have computed the same graph with the
same version of every project block in it; a model fits only its own graph, and the learning
profile starts from none. The manifest of the new run records the source, always with its step,
and the checksum of the file. Until the run has a checkpoint of its own, continuing it needs
that file again. The seed still decides the order of the data.

Plain text reaches a model byte by byte. A model of `models.lock.toml` with a tokenizer file of
its own (such as `tokenizer.json`) does not understand that, so a run that starts from it, also
over other runs, needs a dataset of token ids (`"format": "json_lines"`) below its vocabulary.

A recipe may train a low-rank adapter (LoRA) instead of the whole model; it then has to name a
start: `"adapter": { "rank": 4, "alpha": 8.0, "targets": [{ "tensor": "attn*/query" }] }`. A
target chooses matrices by their name `<block>/<name>`, with the name the block has in the graph,
where `*` stands for any characters, and optionally by the kind of the block (`block`); the
learning profile allows a rank of at most 16. The model under the adapter stays as it is, bit
for bit. A checkpoint of such a run holds the model and the adapter side by side, the adapter as
`lora:<block>/<name>:a` and `:b`, so the run continues from it without the file it started from.
After the last step the adapter is written once more as a file of its own; the log records it,
and the run counts as finished only while that file is the recorded one. An export computes the
adapter into the model and puts the adapter file beside it. A run cannot start from such a run
yet.

A recipe may learn from preference pairs (DPO) instead of its loss; it then has to name a start
too: `"preference": { "beta": 0.1 }`, alone or with an `adapter`. Its dataset is
`data/<name>.json` in the format `json_lines`, every line with the texts `prompt`, `chosen` and
`rejected`; `batch` counts pairs. The texts reach the model byte by byte, without a template for
chats, so the model may not have a tokenizer of its own nor come from a run that learned token
ids, and a pair that is longer than the model
reads is refused, never cut. The learning profile asks for an adapter and a `beta` from 0.05 to 2.

Before the first step the run computes once what the model gives every pair, the reference, and
writes it to a file the log records with its checksum. It is never computed again: a run that
goes on reads that file, and a run whose file changed is damaged. Every step records four
measures beside its loss: `chosen_share`, `mean_margin`, `reference_share` and
`reference_margin`; where a checkpoint is due, `held_out_chosen_share` and
`held_out_mean_margin` follow for the pairs of the split `validation`. These two also stand once
at step 0, right after the reference and before the first step: they say how the model judged
the pairs held out before it learned from any, and the last ones how it judges them after. A run
that goes on from a checkpoint does not measure step 0 again. A run without an
adapter needs the file it started from for as long as it is to go on. An evaluation on pairs
says how often the model prefers the preferred answer; its loss is that on the preferred answers.

## Rules for every file

- Every JSON and TOML file carries a `schema_version` (currently `1`).
- Files are read strictly: unknown fields, duplicate keys and values outside the limits of
  the project's safety profile are refused with an error code, not ignored.
- A TOML file may be nested at most 64 levels deep. Every part of a dotted name counts as a
  level, and the levels are estimated from above, so a few less may already be refused.
- Files are written atomically (to a temporary file, then renamed), so a reader sees the old
  or the new file, never half of one.
- Paths inside a project are relative and may not leave the project folder.

## Files of the earlier application

Before this EasyLabs there was an earlier application. It was never published, so you need this
section only if you worked with it.

`easylabs import --project <folder> --file <file> --to <name>` reads a graph file of the
earlier EasyLabs application and writes it as `graphs/<name>.json`.

A whole project of that application is taken over into a new folder: in the window with "Open
project…" on the old folder, or with
`easylabs import-legacy --from <old folder> --to <new folder>`. Without `--yes` the command only
shows what would become of every file and what would be lost. The old folder is only read. If the
work is stopped, the new folder stays; choosing it again clears away what the stopped attempt
wrote, and nothing else, and starts over. The new project opens for reading only until you approve
it, because the old folder may come from someone else.

The command refuses a folder that holds any other file. In the window you can choose any folder, for
example the one the old project lies in: if it holds other things, the new project gets a folder of
its own there, called like the old one.

The report, `legacy-import/report.json` in the new project, names for each old file the files
made of it and what was lost. A new file is named after the path of the old one, with `_` for
every character a name may not have. A name longer than the safety profile Learning allows is cut
and ends in the first eight digits of the checksum of that path, so the same old file always gets
the same name. A name that would stand for another file, such as `plan.layout`, becomes
`plan_layout`. The course of the loss of an old run lies in `legacy-import/traces`: EasyLabs
cannot continue, evaluate or compare that run, as the old files hold no recipe, data or checkpoint
of it.

The part an old dataset held back is named `validation` in the new one, because that is the part
EasyLabs measures on. A recipe is made only if the old files state its learning rates. Old
settings are copied and have no effect. A file that is too large to be copied stays in the old
folder only, so keep that folder; the overview names each such file.

What is carried over keeps the texts of the old files as they were.
The report therefore lists every field of a new file that names a folder of your computer, the
computer or your user name, so that you can change it before you pass the project on. The folder
`legacy-import` of the new project holds unchanged copies of all old files, also of private ones
such as `.env`. Only datasets whose manifest names a file in it need it; otherwise delete it
before you share the project.
