# Changelog

All notable changes are listed here. A version with a day behind it was released on that day; one
without is still being worked on. The numbers follow [Semantic Versioning](https://semver.org/):
while the first one is 0, file formats and commands may change with every version.

## 0.1.0-alpha.2 (2026-12-25)

The first update: faults that are gone, and small things that were in the way. Your projects and
settings stay as they are.

### Training and comparing

- "Free up space…" in the area Train deletes the older checkpoints of a finished run. EasyLabs says
  first how much space that frees, and asks. The last checkpoint stays, and so does every one that
  another run, a group with several seeds or a recipe begins with. As long as a file cannot be read
  that may need one of them, none is deleted.
- What the command line computes shows up in the area Train as soon as you go there or come back to
  the window.
- Windows no longer goes to sleep by itself while a model is tried out or exported.

### The window

- Choosing the project that is open already changes nothing. Until now EasyLabs wanted to stop its run
  for that. And the window asks before it leaves a project between two runs of a group, too.
- Whoever works with the keyboard alone goes on at a useful place after "Cancel" at the bottom of the
  window, after "Detect again" and after the first start. Until now the keyboard was nowhere then.
- The menus of the area Design stay inside a narrow window, also with large text.
- In a project without a run, "Start training" no longer shows up in the recipe for a moment and goes
  away again. And a click on "Do not start after all" is not lost while the project is still read.

### Data

- The area Data can remove a dataset whose description is damaged. EasyLabs asks first, because nobody
  can check any more whether its files were changed.

### Linux and macOS

- If EasyLabs was started with `sudo` once, some of its folders belong to the administrator from then
  on, and nothing can be saved there. EasyLabs now says so and names the one command that gives them
  back.
- What a message about an error advises fits the system you use. Some of it was about settings only
  Windows has.
- On a Mac, `easylabs` finds the programs and files beside it when it is started through a link.

### The pages of the project

- They say where to download EasyLabs and are written in plainer words. CONTRIBUTING says how to send
  a first change.

### For developers

- The scripts that make the packages ask every program for its version, not only the command line.
- Some tests held only on some computers: they asked for 16 GB of memory, did not know the short names
  of folders, took a virus scanner for a fault, or used one file at the same time.

## 0.1.0-alpha.1 (2026-12-25)

The first public version of EasyLabs, an open laboratory for building, training and studying small
AI models on your own computer. File formats and commands may still change, so keep copies of
projects that matter to you.

The file for your system:

- **Windows 10 and 11 (64-bit, Intel or AMD):** the ZIP file. Unpack all of it, open the folder
  `EasyLabs` in it and double-click `easylabs-gui.exe`. The programs are not signed, so Windows may
  warn you. If you have the file from the release page of EasyLabs, choose "More info" and then "Run
  anyway".
- **Linux (64-bit, Intel or AMD):** the `tar.gz` file, for a desktop with Wayland or X11 from Ubuntu
  22.04, Debian 12, Fedora 40 or Linux Mint 21 on. Unpack it, open the folder `EasyLabs` and
  double-click `easylabs-gui`.
- **macOS 13 and newer, on a Mac with an Apple chip:** the `dmg` file. Open it, drag EasyLabs onto the
  folder "Applications" beside it and start it from there. macOS wants you to allow it once, because
  Apple has not seen this program; the file `README.txt` beside it says how.

The button "Train it now" then makes and trains your first model.

### The window

- Desktop program `easylabs-gui` with the areas Start, Design, Data, Train, Compare and
  Library, graph editor, lessons and glossary in English and German. It runs on the same core
  and worker as the command line: it makes and opens projects, edits and saves graphs, imports
  text, trains, resumes and compares runs. The areas stand in a bar on the left. The header holds
  the open project, a training that goes on, "Try it", "Search", "View" and, always last at the top
  right, "Settings".
- The area Start: whoever has no project yet presses "Train it now". EasyLabs then makes a project
  with a small model, trains it for about a minute and shows the first sentences it writes. Later the
  projects and the lesson to go on with stand first. There are seven templates, each with one
  sentence on what it learns and whether it takes text of your own. A new project asks for nothing
  but a name: it gets a folder of its own in `EasyLabs Projects` in your user folder, or where you
  choose. Start lists the projects there.
- A window "Try it" (button in the header and beside the curve of a run, Ctrl+T, "Search"): an
  input for the model of a run, the answer token by token, and, if you look closer, the
  probabilities of the most likely tokens and the command that gives the same answer on the
  command line. An answer that ended only because of its length goes on with a click. Two
  checkpoints can answer beside each other.
  A checkpoint of an earlier revision of the built-in blocks answers, too; the window and
  `easylabs try` say which revision wrote it and that the answer may differ. If the revision
  cannot be told, they say that. Evaluating such a checkpoint or continuing from it is refused.
- "Search" (button in the header, Ctrl+K) finds every action, the blocks and the settings of the
  view by a few letters, in the language of the window or in English. What cannot run now says why.
- "Search", the settings, the check for updates and "About EasyLabs" open in the middle, and the
  rest of the window is dimmed. Escape or a click beside them closes them. "Try it" and "Agents"
  stay open beside your work.
- A message about a fault says what happened and what you can do. The reason and the technical
  details are folded away below it, and a button there copies what a report needs.
- A project from elsewhere opens for reading only. Every area then offers "Approve…", which names
  the folder, what the approval allows and the limits. The limits can be changed later with "Change
  limits…" in the menu of the project, in the settings or with "Search". The bottom of the window
  shows them in the free layout, and in the simple one only where one of them stops you.
- A project of the earlier EasyLabs application, which was never published, is taken over into a
  new folder: "Open project…" on the old folder offers it, and `easylabs import-legacy` does it
  too. Where that application was on the computer, the area Start has a button for it. An overview
  names what becomes of every file and every loss before anything is written; the old folder stays
  as it is. The new project can go into any folder: if it holds other things, the project gets a
  folder of its own there, named after the old one.
  A take-over that was stopped leaves its new folder, and choosing that folder again starts over
  in it; only what the stopped one wrote is cleared away. The part an old dataset held back is
  the one a training is measured on. The report names every loss and every place in the new
  files that names this computer, a folder of it or its user. The new project opens for reading
  only until you approve it. Every graph, recipe and dataset it makes is in the lists of the
  window under a name that every safety profile allows. The course of the loss of an old run
  becomes a file beside the copies of the old files, not a run.
- Updates with one click, on Windows, Linux and macOS. When there is a newer version, the button
  "Update to …" stands at the bottom of the window and shows what is new. "Update now" downloads that
  version, closes EasyLabs and opens it again. EasyLabs takes only a release that the owner of the
  project signed. The version you have counts until the window of the new one was open, and comes back
  by itself if something fails before that, even a power cut. Projects, settings and files you changed
  stay. Where EasyLabs cannot replace itself, for example in a folder it may not write to, the window
  says what you can do and leads you to the download page.
- EasyLabs looks for a newer version after a click in the menu "View" or in the settings or, if the
  person wants it, at every start; the first start asks once, with nothing ticked beforehand. The
  check downloads no program; it names EasyLabs and its version and nothing else. A program that was
  built without the address of the list of releases says so and sends nothing.
- On Windows the window is drawn through DirectX 12. Where that does not work, EasyLabs starts again
  by itself and tries Vulkan, then OpenGL, and at last drawing on the processor. If nothing works, a
  message says so and what may help.
- A light, a dark and a high-contrast look, and sizes from 75 to 200 percent, in the menu "View".
  Ctrl and plus or minus make everything in the window larger or smaller, and Ctrl and 0 bring the
  usual size back. In the drawing of a graph, the same keys change the size of the drawing.
- A window "About EasyLabs" (menu "View", "Search") with the version, the license of
  EasyLabs and, searchable, the licenses of the work of others that comes with the programs.
- Whoever closes the window, or the project, or opens another project while a run goes on is asked
  first what is to become of the run.
- On Linux, EasyLabs offers at the first start to go into the menu where your other programs are; the
  settings make the entry later, too, and remove it. Folders and files are chosen with the dialogs of
  the desktop, and where it has none, the field for the path stays. If no window can open, a message
  says why and names the packages the window needs.
- On a Mac, EasyLabs names the keys as a Mac does, such as ⌘K for the search, and has the menu and the
  dialogs of the system. ⌘Q asks what the red button of the window asks.

### Models and blocks

- The area Design shows a model as a graph of blocks, in 2D or 3D, and checks it after every
  change. EasyLabs arranges a model like a text, in lines from left to right, so that it fits into
  the window and no connection runs behind a block it does not belong to. One large button names the
  next step: add a block, make a connection that is missing, go to a problem, start the training. An
  empty graph offers a small model to begin with. The settings of a block have names in plain words,
  with the name in the file beside them. Every block says how many parameters it has and which shapes
  go in and come out, and the shapes stand at the connections, too. Where a model has several blocks
  of one kind, the chosen one says what it is called in the graph, and for experts they all do. A
  group of blocks can be collapsed into one box, which says which blocks are in it.
- Blocks of your own as a formula or a script: a loss, a layer, a learning rate schedule, an
  optimizer. "New block…" in the area Library and the command `make-block` make one from a name and
  what it is to do. It starts as a short example that works, so it can be used at once and changed in
  the text editor of the computer; the window checks by itself what the editor saves. The area
  Library and the commands `blocks`, `block`, `make-variant`, `discard-variant` and `take-blocks`
  show the result of their check and the place of a fault, make a variant and compare it with its
  original. The library says in words what is wrong at that place, such as "The bracket “(” is never
  closed", and marks the line. A block that passed its check has a button there that leads to where
  it is used: "Use in training" puts a loss, an optimizer or a schedule into the next run, "Insert
  into the graph" a layer into the model. "Open in an editor" opens the file in the text editor of
  the computer. A run keeps the version it was made with. Nothing of a project from elsewhere runs
  before you approve it. With `log_softmax` and `pick`, a formula can be a loss for text; a loss
  that does not suit the data of a run says so where it is chosen.
- The inspector of the area Design says how the settings of an expert router and of the weights
  of its experts are meant, and warns about a router that would not learn. Every problem of a
  graph that belongs to a block is shown at that block. Everything a model still lacks is counted
  and listed, and where one click can fill it in, a button does.

### Data

- A file of text or preference pairs that is chosen in the area Data or dropped into the window
  becomes one dataset with a part for learning and a part for checking, which the model never
  learns from. That part is a tenth; in the free layout, for experts, the person can choose another
  share or none. The window says why, how much is in each part, and when a file is too small to
  divide, and one click takes the file out again. A file that is not checked yet can be checked with
  the button beside it, and what is wrong with one part does not hide how the others are.
  Paragraphs, lines that follow each other and pairs with the same question stay together, and
  equal entries are never in both parts; only lines that merely divide a text, such as `***` or
  `<|endoftext|>`, can be. From a dataset without such a part, you can make a new one that has it.
  A model evaluated on a part of another dataset than it learned from comes with a warning.
  A dataset can be removed again, after a question that names the recipes and runs that need it;
  the person's own file and the results of finished runs stay.
- The area Data also takes in folders of pictures, sounds and videos. Before anything is copied
  it says how many files the folder holds, how many the safety profile allows and what to do if
  that is too few, and that nothing can be trained with them yet. The datasets can be checked,
  described and removed there, and so can what a stopped import left.
- The area Library downloads three datasets from where their publishers keep them, after the person
  agreed to the license. Every file is checked against its SHA-256 checksum. The dataset of plain
  text goes from there into the open project with one click; the other two can only be looked at.

### Training and comparing

- The area Train shows the recipe of a run, first what the model learns from and how long, and the
  curve of the loss while the run goes on. At the end it says in a sentence how far the loss fell
  and what may help next, and shows the first answer of the model. "Check on unseen data…" measures
  the model on data it never learned from. A run that broke off can start again with a lower
  learning rate or on the processor, where that may help.
- A program of its own, the worker, computes the runs with the engine Burn: on the processor, or on a
  graphics card through Vulkan, on a Mac through Metal. The safety profile of the project limits its
  memory and its share of the processor. Every run has a log and checkpoints.
- While a run or an evaluation computes on this computer, Windows does not go to sleep by itself.
  The screen may turn off, and a laptop on battery may still go to sleep. On Linux and macOS the
  settings of the computer decide.
- The area Train says what a run starts from: random numbers or another run of the project. What
  cannot be chosen says why, a run of another graph offers its graph, and one click trains on from
  a finished run. A model can be adapted with a small addition (LoRA): what gets it is chosen by
  what it does, and how many numbers train is counted before the start.
- The area Train adapts a model with pairs of a preferred and a rejected answer (DPO). It
  explains the method with one pair and says before the start what is missing or does not fit. A
  run shows how often the model picks the preferred answer before the training and now, on pairs
  it never learns from. The area Data says how many pairs a dataset holds, how long they are and
  whether one length wins most of them.
- The area Train repeats a recipe with several seeds, one run after another. A group that was
  stopped goes on later.
- The area Compare opens with the newest finished runs of one model selected. It draws the curves of
  several runs on top of each other, those of one variant in one colour, lists what is different
  between them and says the result in words and numbers: which variant does better, by how much, and
  how far runs of the same variant lie apart; or that the gap may be chance. One button then starts
  the runs that are missing for an answer. They join the comparison once they are finished, and none
  is computed twice.
- In the area Compare, finished runs are evaluated on a part of a dataset they have not learned
  from: the loss, how often the best guess is right, and how much data that rests on. A group of
  runs with several seeds gives a mean with its 95% interval, or the reason why there is none, and
  two groups are compared.
- A run that is no longer needed can be deleted in the area Train, and several at once in the area
  Compare, after a question that says how much space that frees, what else needs the run and which
  runs build on it. The data, the graph and the recipe stay. A run that computes, here or on another
  machine, cannot be deleted, and neither can one with files of your own in its folder. A run built
  on a deleted one is evaluated with a note that it may know the data. `easylabs remove-run` deletes
  a run without asking.
- The area Train exports the model of a run as safetensors files to a folder of its own. The
  addition (LoRA) of a run is added into its model for that and also written to a file of its
  own; the merging shows how far it is and can be cancelled.
- A run can compute on another machine with Linux that is reached over SSH. The settings and the
  commands `machines`, `machine-add`, `machine-check` and `machine-remove` keep the list; the
  recipe in the window and `run --on` choose the machine. Before the start it says what is sent and
  where to. The run does not need a connection; the window and `reconnect` find it again, fetch what
  is new and remove its folder there once it is over and everything is here. Neither closing
  EasyLabs nor a failure on this computer, such as a full disk, stops such a run; EasyLabs then
  says that a rented machine goes on costing money, and how to stop the run. If the machine has
  another address by then, EasyLabs asks whether it is the same one (`reconnect --same-machine`)
  and looks for the folder of the run before anything else. If a machine never comes back, you go
  on without it, in the window or with `give-up`: the run then goes on here from the last
  checkpoint that was fetched.

### Command line

- Command line `easylabs`: make a project from one of seven templates, allow runs in a
  folder, check a recipe, start, resume and list runs, repeat a recipe with several seeds, show and
  evaluate a run or a group of runs, try a model out on an input, export it, list devices and blocks,
  import graph files of the earlier EasyLabs application, which was never published.
- `easylabs pause` and `easylabs resume` work for a run on another machine, too. `pause` has it save
  a checkpoint and brings that back. If a run may still go on there, `resume` names the command that
  connects to it.
- `easylabs-gui --version` and `easylabs-worker --version` say which version they are, as
  `easylabs --version` does.
- Commands for datasets of text and JSON Lines: `easylabs data-import` takes a file in and holds
  a part of it back for checking, `data-hold-out` makes such a dataset of one that has only the
  part to learn from, and `data-remove` removes one.
- Commands for datasets of pictures, sounds and videos (`easylabs media`, `media-import`,
  `media-check`, `media-describe`, `media-remove`, `media-clean`): the files are recorded with
  their checksums and checked; training with them is not possible yet.

### Agents

- Agents, AI assistants in other programs, can read a project and propose changes to it.
  `easylabs mcp --project <folder>` is the Model Context Protocol server such a program starts; it
  opens no network connection, and over it an agent never runs anything. A project shows agents
  nothing until its owner lets them in (`open-to-agents`, `close-to-agents`, or the window "Agents"
  at the end of all settings); the event logs of runs and the entries of datasets are released one by
  one. The window shows who proposes what, which lines change and what agents asked for; it writes a
  file only when a proposal is accepted there, and never over a change made meanwhile.
  `easylabs agents` lists the same.

### For developers

- Libraries for datasets, tokenizers, safetensors weights, text generation, formula and
  script blocks (Rhai), device detection, components and computing on Google Colab; not all of
  them are used by the programs yet.
- Build: pinned toolchain (Rust 1.99.1, `x86_64-pc-windows-gnu`), exact dependency pins,
  optional resource cap for the build (`tools/cap`), publication check
  (`tools/publish-check`).

### Known limits

- The programs for Linux are tried in containers of Ubuntu, Debian and Fedora, and the program for
  macOS on computers of GitHub with macOS 15 and 26. Nobody has used them on a computer of their own
  yet: tell us how it goes on yours.
- Computing on a graphics card is tested only with the graphics built into an Intel processor. Nobody
  has tried a card of NVIDIA or AMD yet, or the graphics of an Apple chip.
- Computing on another machine is tested with a real SSH server on Linux, but not yet with the
  graphics card of another machine.
- The library has three datasets, one of them to train with, and no models yet, so a run cannot start
  from a ready-made model of others.
- A model reads plain text byte by byte. There is no tokenizer to choose yet.
- On the processor, `sum`, `mean` and `norm` over a whole tensor add its numbers one after the
  other in 32 bits. With several million of them the result is off by a few percent, and with even
  more by half and more. This concerns only a formula or a script of your own, for example one that takes
  the mean over every score of a model with a large vocabulary; the built-in losses add up one
  number for each position, which stays far below that.
- Some blocks of the earlier application, which was never published, are not in EasyLabs, such as
  its recurrent layer and the byte model of its training jobs. A graph with one of them can be
  looked at and edited, not trained.
- Nothing can be trained with pictures, sounds or videos yet; they can be taken in, checked and
  described. One import takes at most 2,000 files and subfolders in the safety profile
  "Learning" and 4,096 in "Standard".
- Components, which are to add further ways to compute, cannot be downloaded yet: no download location
  is published.
