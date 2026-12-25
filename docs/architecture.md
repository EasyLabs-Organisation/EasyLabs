# Architecture

EasyLabs is one Cargo workspace. Each crate has one job, and the crates below the programs open no
window of their own, so they are tested without one. Every crate documents itself:
`cargo doc --locked --offline --no-deps -p <crate> --open` shows the details.

## The way of a run

```
easylabs (command line)            easylabs-gui (window)
      |                                  |
      |                            easylabs-workbench (state, tasks, the interface of a core)
      |                                  |
      |                            easylabs-live (that interface on the real core)
      |                                  |
easylabs-core <--------------------------+
      |  starts, under easylabs-caps
easylabs-worker (separate process)
      |
easylabs-engine (Burn: processor or graphics card)
```

- The command line asks the **core** for everything: project folders, which folders may
  run (trust), checks, runs and their records.
- The core never computes. It writes an order and starts the **worker** program as a
  separate process under a resource cap (`easylabs-caps`: committed memory and processor
  share, on Windows through a job object, on macOS by looking at it many times a second). The
  worker reads the order, computes with the **engine** and reports events back. The core treats
  every line of the worker as untrusted, checks each event against the rules of the run and is
  the only writer of its event log and record.
- The desktop program talks to the **workbench**, which holds its state and runs every call
  as a background task. Its calls reach the core through **`easylabs-live`**. Tests may use a
  stand-in core instead that keeps everything in memory.
- To see what graphics cards the computer has, the window starts itself once more for each
  graphics interface (`easylabs-devices`): a driver that crashes takes down only that process. On
  Windows the program also starts itself again, with another graphics interface, when its window
  could not be drawn.

## The crates

| Group | Crate | Job |
|---|---|---|
| Programs | `easylabs-cli` | The command line `easylabs`. |
| | `easylabs-gui` | The program `easylabs-gui`: the window with its six areas and the bar they are chosen from, docking, the search for actions, blocks and settings, and the status bar. |
| | `easylabs-worker` | The worker process: reads one order, computes with the engine and reports events, or the answer of a model that is tried out. On another machine its commands `remote start`, `follow` and `cancel` keep a run going without a connection and tell how far it is. |
| Core | `easylabs-core` | Project folders, runs, the job service and the worker process under its cap. |
| | `easylabs-caps` | Resource cap for worker processes (Windows, and Linux and macOS with means of their own), the program `easylabs-cap` that runs any command under it, and what else only the operating system can tell or do: the free space of a disk and the local time, and, on Windows only so far, opening a web page or a folder, showing a message without a window and keeping the computer awake while it computes; on Windows and macOS checking the signature of a release; on Linux and macOS two folders that take each other's name in one step; on macOS also the languages of the person, a message without a window, the menu of the program and the question before it ends. |
| | `easylabs-ir` | The typed file formats and their schema version (see [file-formats.md](file-formats.md)). |
| | `easylabs-api` | Public interfaces: tensor operations, block traits, registry, acceptance check, engine and commands. |
| Computing | `easylabs-engine` | The engine interface, the tensor operations and the standard blocks, implemented with Burn. |
| | `easylabs-formula` | The formula language: blocks written as one expression, from an activation to the cross entropy of a language model. |
| | `easylabs-script` | Blocks written in Rhai, run in a sandbox against the tensor operations. |
| | `easylabs-blocks` | Formula and script blocks as files in a project, their acceptance, variants. |
| | `easylabs-decode` | Text generation: samplers, a generation loop that streams tokens, evaluation of generated text. |
| | `easylabs-devices` | What hardware the computer has and what of it EasyLabs can compute on. Also picking one card out of several and checking whether a planned run fits, which the programs do not use yet. |
| Data and models | `easylabs-data` | Datasets: import, check, describe, split and read them for training. |
| | `easylabs-tokenizer` | Text to token ids and back: a byte tokenizer and a byte-level BPE tokenizer. A run does not use it yet: it reads plain text byte by byte. |
| | `easylabs-weights` | Reading and writing model weights in the safetensors format, without trusting the file. |
| | `easylabs-legacy-import` | Recognizes the files of the earlier EasyLabs application, which was never published, and carries them into the current formats, with a report of what is not carried over. The command line and the area Start use it through the core. |
| | `easylabs-std` | Templates with their own sample data, explanations of every built-in block, what a new block starts as, an example formula. The core makes new projects from the templates, the worker reads their examples. |
| Interface | `easylabs-workbench` | The state and logic behind the window, without a window: gateway to the core, background tasks, settings. |
| | `easylabs-live` | The interface of the workbench to a core, carried out by the real core. What the core cannot do for the window yet, it says. |
| | `easylabs-egui-kit` | The shared drawing layer: design values as an egui theme and the building blocks every area uses, such as buttons by their weight, icons, tiles, choice cards, message cards, places that are still empty and the heads of windows. |
| | `easylabs-theme` | Design values as checked data: colours, type, spacing, contrast rules. |
| | `easylabs-graph-model` | The graph editor as plain logic: document, edits, undo, geometry, keyboard paths. |
| | `easylabs-graph-view` | The visible graph editor: an egui canvas over `easylabs-graph-model`. |
| | `easylabs-compare` | The logic of the Compare area: run summaries, differences between recipes and graphs, and the statistics of a verdict. The core uses it for groups of runs, too. |
| | `easylabs-learn` | Lessons and glossary: file format, built-in content, checks, progress, queries. |
| | `easylabs-i18n` | Texts a person reads, in English and German, and the explanations of all error codes. The window, the workbench and the graph editor keep more texts in folders `locales` of their own. |
| Extensions | `easylabs-components` | Components and library entries added after installation: catalog, fit to the computer, install, update, removal. Only its feature `https`, which `easylabs-gui` and `easylabs-update` use, opens a network connection. |
| | `easylabs-update` | Asks the public list of releases whether a newer version exists. If the person wants it, downloads that version and puts it in the place of this one: only with a signature of the project, and with a way back until the new window is open. On Windows and Linux it exchanges the files one by one, on a Mac the whole program in one step. Every program that runs holds a lock, which keeps an update away. |
| | `easylabs-remote` | Computing on another machine: the list of machines of the user and runs over SSH, which the programs use; sign-in, machines, files and commands of Google Colab, which they do not use yet. It fulfils the interface `Elsewhere` of the core, so every event and file of such a run passes the same checks as one of this computer. |
| | `easylabs-mcp` | A Model Context Protocol server: assistants may read and propose, never execute. The core gives it its tools, the command line starts it with `easylabs mcp`, and you accept or turn down its proposals in the window. |
| Tools | `easylabs-publish-check` (`tools/publish-check`) | Checks the tree before it is published (see its README). |

## Rules every crate follows

- `unsafe` is forbidden in every crate except `easylabs-caps`, which calls the operating
  system; each `unsafe` block there states why it is sound.
- Dependencies are exact pins in the workspace manifest; `Cargo.lock` is committed.
- Errors carry stable codes (for example `EL-CAPS-107`); `easylabs-i18n` explains each code
  in English and German.
- The file formats have no built-in bounds: sizes and counts are fields of `Limits` in
  `easylabs-ir`, whose values come from the safety profile of the project.
