<p align="right"><b>English</b> · <a href="README.de.md">Deutsch</a></p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/banner-dark.svg">
    <img src="docs/images/banner-light.svg" width="100%" alt="EasyLabs: an open laboratory for building, training and studying small AI models on your own computer">
  </picture>
</p>

Put a model together from blocks, train it on your own computer and find out what it has learned. You
train your first one with one click, in about a minute. EasyLabs is for people who are just beginning
and for people who do research: everything, from a single setting down to the source code, can be read
and changed.

**[Get started](#get-started)** · [First steps](docs/first-steps.md) ·
[What works today](docs/status.md) · [Documentation](docs/README.md) ·
[Releases](https://github.com/EasyLabs-Organisation/EasyLabs/releases)

https://github.com/user-attachments/assets/8f1c4e43-427e-49ab-bee8-53bc71b9c01a

> **Early development, version 0.1.0-alpha.1.** File formats and commands may still change.
> It runs on Windows, Linux and macOS. So far, people have tried it on Windows only.

## Put a model together

A model is a graph of blocks. When you add one, EasyLabs connects it and gives it fitting values; you
can change all of it. Before anything is trained, EasyLabs says what does not fit and what you can do
about it. Seven templates are ready to train, from simple sentences to four experts with a router;
each brings its own sample data.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/window-dark.png">
    <img src="docs/images/window-light.png" width="100%" alt="The window of EasyLabs, area Design: a model of four experts as a graph of blocks, and beside it the settings of its router">
  </picture>
</p>

You make a block of your own with a name and a click: a loss, a layer, an optimizer or a learning rate
schedule. It starts as a short example that works, a formula or a script, and with one more click it
is in the next run or in the model. You change it in your text editor, and EasyLabs checks it every
time before a run may use it. For a loss or a layer it also compares the gradient, which tells the
training how to change the numbers of the model, with a measured slope.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/block-dark.png">
    <img src="docs/images/block-light.png" width="100%" alt="The area Library with a loss of one's own: a formula of one line, checked and ready to use">
  </picture>
</p>

## Train it and watch

Take the examples that come with it, or drag a text of your own into the window. The curve shows how
the model gets better, and at the end you read below it what the model writes now. You can pause a run
and go on later from where it was. A separate program computes it, on the processor or on a graphics
card, with a limit on its memory and its share of the processor.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/train-dark.png">
    <img src="docs/images/train-light.png" width="100%" alt="The area Train after the first training: on the left the recipe, on the right the falling curve of the loss, and below it the first sentences of the model">
  </picture>
</p>

## Compare with care

One run proves little: the seed, from which a run draws all its random numbers, can change the result
by itself. Train each variant with several seeds: EasyLabs calls one better only if the difference is
larger than the spread between the seeds, and otherwise says why not. How well a model does on unseen
data is measured on a part it never learned from.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/compare-dark.png">
    <img src="docs/images/compare-light.png" width="100%" alt="The area Compare: two learning rates with three seeds each, the curves of the six runs, and the verdict that one is better by more than the spread between the seeds">
  </picture>
</p>

## Try it

Give a trained model an input and watch its answer arrive. If you want to know more, you see for every
token, the smallest piece of the answer, how likely the model found it. Two models can answer the same
input side by side.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/try-dark.png">
    <img src="docs/images/try-light.png" width="100%" alt="The window “Try it”: a small model goes on from a suggested beginning with whole sentences">
  </picture>
</p>

## Learn as you go

Six lessons lead from the first training to a block of your own, and a glossary explains the words.
When something fails, a message says what happened and what you can do. The window speaks English and
German.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/learn-dark.png">
    <img src="docs/images/learn-light.png" width="100%" alt="A question of the first lesson, answered: below the answer stands why it is right">
  </picture>
</p>

## Use the machines you have

EasyLabs can compute on the graphics card of your own computer; so far this has been tried only with
the graphics built into an Intel processor. Other machines with Linux that you reach over SSH can
compute runs for you as well, also several at the same time; each run computes on one of them. A run
goes on there while EasyLabs is closed, and EasyLabs sends your data nowhere else.

## Let an assistant work with it

Most of what the window does works on the command line, too. An AI assistant that can run commands on
your computer can therefore work for you: set up a project, start runs on your machines, watch and
evaluate them. Over the Model Context Protocol (MCP) an assistant reads a project you opened to it
and proposes changes; nothing changes before you accept it in the window.

## For research

- **Size:** EasyLabs is made for small models. A run computes on the processor or on one graphics
  card, and every project has limits on steps, batch and model size, which you can raise. Plain text is
  read byte by byte; there is no tokenizer to choose yet.
- **Adapting models:** with a small addition (LoRA), or with pairs of a preferred and a rejected
  answer (DPO).
- **Repeating:** groups of runs that differ only in their seed. On the processor of one computer,
  the same recipe and seed give the same numbers again, bit for bit.
- **Comparing:** with enough runs, the difference between two variants comes with an interval, from
  pairs with the same seed or by Welch's method. If a verdict still needs something, EasyLabs says what.
- **Exporting:** a trained model is written in the safetensors format, which other programs can read.
- **Blocks of your own:** a formula of one line, or a script in [Rhai](https://rhai.rs), a small
  language that comes with EasyLabs. There is no Python in it.
- **Open files:** every graph, recipe and block of a project is a file you can read.
- **Without the window:** the command line `easylabs` makes projects, trains, repeats, evaluates and
  exports, for example from a script; `easylabs help` lists the commands.
- **Offline:** EasyLabs opens a network connection only after a click, or at its start if you
  switched the check for updates on. The command line connects only to a machine you name.
- **Not yet:** a curve on unseen data while a run computes, and a start from models of others. The
  [full list](docs/status.md#what-does-not-work-yet) names every limit.

## Get started

You need a PC with Windows 10 or 11, or with a Linux desktop from Ubuntu 22.04, Debian 12, Fedora 40 or
Linux Mint 21 on (64-bit, with a processor of Intel or AMD), or a Mac with an Apple chip and macOS 13
or newer. You need no graphics card. EasyLabs can compute on one that supports Vulkan, and on a Mac on
the graphics of its chip. What has been tested so far is [below](#what-does-not-work-yet).

**With the finished program.** If the
[releases page](https://github.com/EasyLabs-Organisation/EasyLabs/releases) offers a file for your system, this is
the short way:

- **Windows:** Download the file that ends in `windows-x86_64.zip` and unpack all of it into a folder
  of its own. Open the folder `EasyLabs` in it and double-click `easylabs-gui.exe`. Windows may warn
  you, because the programs are not signed. If you have the file from that page, choose **More info**
  and then **Run anyway**.
- **Linux:** Download the file that ends in `linux-x86_64.tar.gz` and unpack it, for example with a
  double-click. Move the folder `EasyLabs` to where it is to stay, open it and double-click
  `easylabs-gui`.
- **macOS:** Download the file that ends in `macos-arm64.dmg` and open it. Drag EasyLabs onto the folder
  **Applications** beside it, and start it from there. The first time you have to allow it, because
  Apple has not seen this program; [First steps](docs/first-steps.md#1-get-easylabs-and-start-it) shows
  how.

You do this only once: later versions come with one click. When there is one, a button at the bottom
of the window shows what is new, and **Update now** downloads it and opens EasyLabs again.

**From the source.** This is the way if there is no file for you yet, or if you want to change
EasyLabs. It takes several GB of memory and of free disk space. The steps are for Windows; on
[Linux](docs/building.md#on-linux) and on a [Mac](docs/building.md#on-macos) you need less.

1. Install Rust with [rustup](https://rustup.rs). If its installer offers Visual Studio, decline:
   EasyLabs does not need it. Then put a `dlltool.exe` on `PATH`;
   [Building EasyLabs](docs/building.md#what-to-install) says where to get one.
2. On this page choose **Code**, then **Download ZIP**, and unpack the file. Or run `git clone` with
   the address shown there.
3. Open a terminal in the folder that holds this README, and run:

   ```
   rustup toolchain install 1.99.1-x86_64-pc-windows-gnu --profile minimal
   rustup override set 1.99.1-x86_64-pc-windows-gnu
   cargo build --locked --release -p easylabs-gui -p easylabs-worker -p easylabs-cli
   target\release\easylabs-gui.exe
   ```

   The first build downloads the packages EasyLabs needs, and takes a while.

**Your first model.** In the window:

1. Look through the few choices, such as your language and the folder for your projects, and press
   **Start EasyLabs**.
2. Below **Your first model**, press **Train it now**. EasyLabs makes a project and trains a small
   model in it. That takes about a minute, or longer on an older computer.
3. Below the curve you now see what your model writes. With **Try it** you give it a beginning
   yourself.

[First steps](docs/first-steps.md) goes on from here: to a text of your own, to comparing two runs,
and to the same on the command line. Your projects lie in the folder `EasyLabs Projects` in your user
folder, unless you chose another one. EasyLabs looks for a newer version only if you want it to: after
a click on **Check for updates** in the menu **View**, or at every start if you switch that on.

## What does not work yet

- There is no installer, and no program for Macs with an Intel processor or PCs with an ARM processor.
  The programs for Linux and macOS are tried by computers of GitHub, but nobody has used them on a
  computer of their own yet: tell us how it goes on yours.
- Pictures, sounds and videos can be taken into a project and checked, but not trained on.
- The library has three datasets of others to download, and you can train with one of them. It has no
  models yet.
- Computing on a graphics card is tested only with the graphics built into an Intel processor. Nobody
  has tried a card of NVIDIA or AMD yet, or the graphics of an Apple chip.
- Another machine can compute a run over SSH. This is tested with a real SSH server on Linux, but
  not yet with the graphics card of another machine.

The [full list](docs/status.md#what-does-not-work-yet) names the rest.

## What comes next

- Assistants that may act over MCP: in every project where you allow it, within limits you set.
- Runs that spread over all your machines and graphics cards by themselves.
- Machines rented by the hour, which EasyLabs starts, uses and switches off again.
- Open models to start from.

These are plans, not promises. If you miss something, tell us in an
[issue](https://github.com/EasyLabs-Organisation/EasyLabs/issues/new/choose).

## Contributing

Questions, wishes and reports of mistakes are welcome as an
[issue](https://github.com/EasyLabs-Organisation/EasyLabs/issues/new/choose), in English or German.
[CONTRIBUTING.md](CONTRIBUTING.md) says how to build, test and propose a change. Please report a
security problem as described in [SECURITY.md](SECURITY.md), not in an issue. The
[code of conduct](CODE_OF_CONDUCT.md) applies to everyone.

## License

EasyLabs is under the [MIT License](LICENSE). The typefaces and packages of others keep their own
licenses, listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md). If you use EasyLabs in
research, [CITATION.cff](CITATION.cff) says how to cite it.
