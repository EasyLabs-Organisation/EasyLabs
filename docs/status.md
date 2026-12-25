# What works today, and what does not yet

EasyLabs is in early development (version 0.1.0-alpha.2). File formats and commands may still change,
so keep copies of projects that matter to you. It is tested on Windows and on Linux (Ubuntu 24.04),
both on x86_64. On Macs with an Apple chip it has only run on the computers of GitHub.

This is the full list. The [README](../README.md) has the short one.

## What works today

### The window

`easylabs-gui` is a single window with six areas. It works on the same projects as the command line:

- **Start** makes and trains a first model with one click, "Train it now". It makes projects from
  seven built-in templates, each with its own example data; a new project asks only for a name. Start
  lists your recent projects and the others in your projects folder ([storage.md](storage.md)), has the
  lessons and a glossary, and can take over projects of an earlier EasyLabs application that was never
  published.
- **Design** shows the model as a graph of blocks, in 2D or 3D. You edit it there, and EasyLabs checks
  it after every change: it shows what is still missing, how many parameters each block has, and which
  shapes go in and come out.
- **Data** takes in text or preference pairs as a dataset, sets part of it aside as unseen data and
  removes datasets you no longer need. It also takes in and checks folders of pictures, sounds and
  videos.
- **Train** starts and resumes runs. When a run ends, it says what the loss did and shows the first
  answer of the model. A run can start from what another one learned. You can adapt a model with a
  small adapter (LoRA) or with pairs of a preferred and a rejected answer (DPO), repeat a recipe with
  several seeds, and export the model of a run to a folder. You can delete runs you no longer need,
  several at once in Compare.
- **Compare** puts runs side by side, starting with the newest finished ones, and says which setting
  does better, or that there are too few runs to tell. It also evaluates runs and groups of runs on
  data they have not learned from.
- **Library** makes blocks of your own for the project, shows whether they passed their check and puts
  them to use. It also offers datasets from other publishers and shows what your computer can compute
  on.

The window "Try it" gives an input to a trained model and shows the answer as it arrives, next to that
of a second model if you like. There are also settings, a search for everything the window can do, and
light, dark and high-contrast looks. Every text is there in English and German.

On Windows the window is drawn through DirectX 12. Where that does not work, EasyLabs starts again by
itself and tries Vulkan, then OpenGL, and at last drawing on the processor. If nothing works, a
message says so and what may help. What a run computes on does not depend on this.

### Updates

EasyLabs can update itself on Windows, Linux and macOS. "Check for updates" in the menu "View" looks
for a newer version, and so does every start if you allow it. A button at the bottom of the window
then shows what is new, and "Update now" downloads it and restarts EasyLabs.

- It only installs a release that the owner of the project signed. It refuses every other one and says
  so.
- Nothing is final until the window of the new version has opened. If anything goes wrong before
  that, even a power cut, the old version comes back by itself, and the window says why. The one
  exception: if another program is holding one of its files just then, EasyLabs cannot start; a message
  names the file, and the next start carries on from there. On a Mac the new version stays if macOS
  does not let the old one come back.
- Your projects and settings are not touched. If you changed one of the files of the program, it is
  kept in the folder `changed-<version>` next to the programs. If you changed something in the program
  on a Mac, the whole old program is kept next to the new one, in the folder
  `EasyLabs-changed-<version>`.
- EasyLabs does not replace itself while another copy of it is running, for example as a command or
  for an agent.
- Sometimes it cannot update itself: a program you built yourself, a folder EasyLabs may not write to,
  a drive that cannot do what an update needs (as most USB sticks cannot), or, on a Mac, a program that
  still runs from the downloaded file. The window says so before anything is downloaded, tells you what
  you can do and takes you to the download page.
- After an update macOS may ask again whether EasyLabs may use a folder. Apple has not signed the
  program, so macOS treats every version as a new program.

### The command line

`easylabs` does most of this without a window. `easylabs help` lists the commands, and
`easylabs help <command>` explains one. It can:

- make a project folder from one of the templates. The default, `tiny-bytes`, is a small model that
  reads text byte by byte; it trains in seconds on the processor and works with any text of your own;
- check a recipe without training, start and resume runs, evaluate a run on held-back data, and give
  the model of a run an input and print its answer (`easylabs try`);
- repeat a recipe with several seeds as one group (`run --seeds`), show the loss of a group on
  held-back data as a mean with its interval (`group`), and export the model of a run to a folder
  (`export`);
- list runs, devices and blocks, and delete a run (`remove-run`);
- take a file of text or JSON Lines into a project as a dataset with part of it held back, do the same
  for a dataset that is there, or remove one (`data-import`, `data-hold-out`, `data-remove`);
- make a block of your own in a project (a formula, or a script in [Rhai](https://rhai.rs)), show and
  check the blocks of a project, make and discard variants of them, and take over what you changed in
  their sources with an editor;
- take folders of pictures, sounds and videos into a project, and check and describe them. Nothing
  trains on them yet;
- import graph files of the earlier application, and take whole projects of it over into a new folder
  (`import-legacy`). It first shows what becomes of every file and what is lost, and writes nothing
  until you agree.

Some things only the window can do: draw a model as a graph, say which of two variants is better,
download from the library, delete the older checkpoints of a finished run, accept what an agent
proposes, start an update, and show the lessons.

### Training

A separate worker program (`easylabs-worker`) does the computing, with a limit on memory and processor
time. The safety profile of the project sets it: "Learning" for a new project, "Standard" with more
room, or "Free" without a limit. macOS has no such limit for a program: there EasyLabs looks at the
worker twenty times a second and ends it when it holds more memory than it may.

The worker computes with [Burn](https://burn.dev) on the processor or on a graphics card through wgpu
(on Windows through Vulkan only). Runs write an event log and checkpoints and can be resumed. While a
run is going, and while a model is checked, tried out or exported, Windows does not go to sleep by
itself, though a laptop on battery still may; on Linux and macOS the settings of the computer decide.

### Agents

Agents are AI assistants in other programs. `easylabs mcp` is a Model Context Protocol server for one
project, which such a program starts on the same computer. Through it, agents see nothing of a project
until you let them in, never run anything, and can only propose changes to graphs and recipes. The
window "Agents" (at the very end of the settings) shows which lines a proposal changes; nothing
changes until you accept it there.

An agent that may run commands on your computer can use the command line `easylabs` instead, and do
anything you can do there: start runs, also on your other machines, watch them and delete them. It
then works with your rights, and none of these limits apply.

### Another machine

A machine with Linux (x86_64) that you reach over SSH with a key can compute a run. You add and check
it in the settings or with `easylabs machine-add` and `machine-check`, and choose it in the recipe in
the window or with `run --on`.

- The check finds out how much memory a run may use there (in a container, up to its limit) and which
  graphics cards there are. If the NVIDIA driver does not answer, the machine counts as one without a
  card, and the settings say so.
- EasyLabs reaches a card there through Vulkan, which a container often does not allow at first.
  Without a card it can use, it refuses a run for the graphics card rather than turning to the
  processor on its own; [building.md](building.md#what-another-machine-needs) says what the machine
  needs.
- Before the start EasyLabs lists the files that go there and how large they are, and it sends nothing
  else. It keeps no password and no key, only the path of a key file.
- The run does not need the connection: you can disconnect, close EasyLabs and connect again later. A
  failure on your computer, such as a full disk, does not stop it either. A rented machine costs money
  for as long as the run computes: to stop it, connect to it and choose "Pause" in the window, or type
  `easylabs pause` on the command line. Either way the run saves a checkpoint first and can go on from
  there later.
- If the machine never comes back, you can go on without it, in the window or with `easylabs give-up`:
  the run can then continue here from the last checkpoint that was fetched.
- If the machine has another address, port, account or folder by then, EasyLabs only connects after
  you have said that it is the same machine, in the window or with `easylabs reconnect
  --same-machine`. It looks for the folder of the run first and changes nothing without it.
- Some Linux systems end every program of an account when it logs out, and the run with them;
  [building.md](building.md#a-machine-that-ends-a-run-when-the-connection-ends) shows how to find out.
- The programs you download bring along the worker for Linux that this needs; if you build EasyLabs
  yourself, see [building.md](building.md#release-builds-and-local-paths). It is tested with a real SSH
  server on Linux (Ubuntu 24.04): whole runs, a connection that breaks, and going on without the
  machine. It has not been tried with the graphics card of another machine yet.

## What does not work yet

- **Other computers:** there are programs for Windows and Linux on x86_64 and for Macs with an Apple
  chip, but none for a Mac with an Intel processor or a PC with an ARM processor.
- **The program for Linux** is tested in fresh containers of Ubuntu 22.04 and 24.04, Debian 12 and
  Fedora before every release, with a window under X11 and under Wayland and with drawing in software.
  Not tried on a real desktop yet: double-clicking in the file managers, an update with one click, the
  title bar and the dock of GNOME, scaled screens, the drivers of NVIDIA under Wayland, the dialogs for
  folders and files, copying to and from other programs, dragging files into the window, and screen
  readers. Under GNOME with Wayland the title bar is a plain dark one without a title.
- **The program for macOS** is tested on the computers of GitHub before every release, with macOS 15
  and 26: they open the disk image, make a project and train it on the command line, open the window
  and quit it. Nobody has used it on a Mac of their own yet. So nobody has seen how macOS lets you
  allow it, whether macOS lets it replace itself in the folder "Applications", its icon in the Dock, the
  question when you press ⌘Q during a training, the dialogs for folders and files, computing on the
  graphics of an Apple chip, or how it works with a screen reader. It has not been tried on macOS 13 or
  14 at all.
- **Installing:** there is no installer, and the programs are not signed, so Windows may warn you when
  you start them, and macOS wants you to allow EasyLabs once
  ([first-steps.md](first-steps.md#1-get-easylabs-and-start-it) says how).
- **Models of the earlier application:** some of its blocks, such as its recurrent layer and the byte
  model of its training jobs, are not in EasyLabs. A graph with one of them can be looked at and
  edited, not trained.
- **Starting from a ready-made model:** a run can start from random numbers or from another run of the
  project. The library has no models to start from yet.
- **Tokenizers:** a model reads plain text byte by byte. If you want to train on other tokens, you have
  to turn the text into their numbers yourself ([file-formats.md](file-formats.md#datasets)).
- **Unseen data during a run:** the curve shows the loss on the data the model learns from. The loss on
  unseen data is measured afterwards, in the window or with `easylabs evaluate`. Only a run on pairs
  (DPO) measures pairs it does not learn from while it runs.
- **Pictures, sounds and videos** can be taken into a project, checked and described, in the window
  and on the command line. Nothing can be trained with them yet.
- **The library** ("Models & data") has three datasets and no models yet. The window downloads the
  datasets from where their publishers keep them, after you have agreed to the license; every file is
  checked against its SHA-256 checksum. A downloaded dataset of plain text goes into the open project
  with one click. The other two can be looked at, not trained with. The command line has no library.
- **Sums over millions of numbers:** on the processor, `sum`, `mean` and `norm` over a whole tensor
  add its numbers one after the other in 32 bits. With several million of them the result is off by a
  few percent, and with even more by half and more. This concerns only a formula or a script of your
  own, for example one that takes the mean over every score of a model with a large vocabulary. The
  built-in losses add up one number for each position, which stays far below that.
- **Components** (extra ways to compute) have a catalog, a fit check and a verified install procedure,
  but no download location is published, so none can be installed yet.
- **Blocks of your own** have no editor in the window. The window makes them, opens them in the text
  editor of your computer, checks what you save there, and says what is wrong and in which line.
- **Graphics cards:** computing on one is tested only with the graphics built into an Intel processor
  (Arc 140T), on Windows. Cards of NVIDIA and AMD are reached the same way, through Vulkan, and the
  graphics of an Apple chip through Metal, but nobody has tried one yet; the area Library says so for
  such a card. With several cards, EasyLabs computes on the one the graphics interface prefers, and you
  cannot choose among them. A chip made for neural networks (NPU) is found, but EasyLabs cannot compute
  on it.
- **Several seeds:** a group of runs that differ only in their seed runs on this computer only, not on
  another machine.
- **Space for long runs:** a run keeps all of its checkpoints while it computes, and nothing says
  beforehand how much space they will take. With two million parameters each one is about 24 MB. The
  recipe says how often a run saves one. Once a run is finished, you can delete its older checkpoints,
  or the whole run ([storage.md](storage.md#your-projects)).
- **Adapted models:** you cannot yet start a run from one that trained a small adapter (LoRA), and a
  model with a router cannot be adapted with preferred and rejected answers (DPO).
- **Machines behind another machine:** a machine you can only reach through a jump host cannot compute
  runs yet.
- **Google Colab:** there is tested library code for computing there, but neither the window nor the
  command line uses it yet.

## When EasyLabs uses the network

The window opens a network connection only after a click, or at its start if you switched the check
for updates on. That check asks for the public list of releases of this project. If there is a newer
version, it also downloads the short text the owner signed about it, from the pages of the project.
The new version itself is downloaded only after a click on "Update now". Such a request names the
program and its version and nothing else. A program that was built without the address of that list
says so and sends nothing.

The command line connects only for `machine-check`, `reconnect`, `pause`, and `run` or `resume` with
`--on`, and only to the machine you name.
