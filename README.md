<p align="right"><b>English</b> · <a href="README.de.md">Deutsch</a></p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/banner-dark.svg">
    <img src="docs/images/banner-light.svg" width="100%" alt="EasyLabs: an open laboratory for building, training and studying small AI models on your own computer">
  </picture>
</p>

Build a model out of blocks, train it on your own computer and find out what it has learned. Your
first one trains with a single click, in about a minute. EasyLabs is for beginners and researchers
alike: everything, from a single setting down to the source code, is yours to read and change.

**[Get started](#get-started)** · [First steps](docs/first-steps.md) ·
[What works today](docs/status.md) · [Documentation](docs/README.md) ·
[Download](https://github.com/EasyLabs-Organisation/EasyLabs/releases)

https://github.com/user-attachments/assets/8f1c4e43-427e-49ab-bee8-53bc71b9c01a

> **Early development, version 0.1.0-alpha.2.** File formats and commands may still change.
> It runs on Windows, Linux and macOS. So far, people have only used it on Windows.

## Put a model together

A model is a graph of blocks. Add one, and EasyLabs connects it for you and gives it sensible values,
which you can change. Before anything trains, EasyLabs tells you what does not fit and what you can
do about it. Seven ready-made templates range from simple sentences to four experts with a router,
and each comes with its own example data.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/window-dark.png">
    <img src="docs/images/window-light.png" width="100%" alt="The Design area of EasyLabs: a model with four experts shown as a graph of blocks, with the settings of its router beside it">
  </picture>
</p>

You can make your own block with just a name and a click: a loss, a layer, an optimizer or a learning
rate schedule. It starts out as a short example that works, written as a formula or a script, and one
more click puts it into your next run or your model. You edit it in your own text editor, and
EasyLabs checks every change before a run may use it. For a loss or a layer, it also checks the
gradient, which tells the training how to adjust the numbers of the model, against a measured slope.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/block-dark.png">
    <img src="docs/images/block-light.png" width="100%" alt="The Library area with a custom loss: a formula of one line, checked and ready to use">
  </picture>
</p>

## Train it and watch

Start with the included examples, or drag your own text into the window. The curve shows the model
getting better, and when the run is done you can read what it writes now, right below the curve. You
can pause a run and pick it up later where it left off. A separate program does the computing, on
your processor or a graphics card, within the memory and processor limits of the project.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/train-dark.png">
    <img src="docs/images/train-light.png" width="100%" alt="The Train area after the first training: the recipe on the left, the falling curve of the loss on the right, and the first sentences of the model below it">
  </picture>
</p>

## Compare with care

One run does not prove much: the seed, the number all the random choices of a run grow from, can
change the result on its own. So train each variant with several seeds. EasyLabs only calls one
better when the difference is bigger than the variation between seeds, and otherwise tells you why it
cannot decide. To see how well a model handles new data, you check it on a part it never learned from.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/compare-dark.png">
    <img src="docs/images/compare-light.png" width="100%" alt="The Compare area: two learning rates with three seeds each, the curves of the six runs, and the verdict that one is better by more than the variation between seeds">
  </picture>
</p>

## Try it

Give a trained model an input, such as the start of a sentence, and watch its answer appear. If you
are curious, you can see how likely the model thought each token was (a token is the smallest piece
of an answer). Two models can also answer the same input side by side.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/try-dark.png">
    <img src="docs/images/try-light.png" width="100%" alt="The window “Try it”: a small model continues a suggested beginning with whole sentences">
  </picture>
</p>

## Learn as you go

Six short lessons take you from your first run to a block of your own, and a glossary explains the
words. When something goes wrong, a message tells you what happened and what you can do about it.
The window speaks English and German.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/learn-dark.png">
    <img src="docs/images/learn-light.png" width="100%" alt="A question from the first lesson, answered, with an explanation below of why the answer is right">
  </picture>
</p>

## Use the machines you have

EasyLabs can use the graphics card in your computer; so far this has only been tried with the
graphics built into an Intel processor. Other Linux machines that you reach over SSH can train for
you too, even several at once, with each run on one of them. A run keeps going there while EasyLabs
is closed, and EasyLabs sends your data nowhere else.

## Let an assistant work with it

Most of what the window does also works on the command line. So an AI assistant that can run commands
on your computer can do the legwork for you: set up a project, start runs on your machines, keep an
eye on them and evaluate them. Over the Model Context Protocol (MCP), an assistant can also read a
project you have opened to it and suggest changes; nothing changes until you accept it in the window.

## For research

- **Size:** EasyLabs is made for small models. A run uses the processor or one graphics card, and
  every project limits steps, batch size and model size; you can raise the limits. Plain text is read
  byte by byte, and there is no tokenizer to choose yet.
- **Adapting models:** with a small adapter (LoRA), or with pairs of a preferred and a rejected
  answer (DPO).
- **Repeating:** groups of runs that differ only in their seed. On the processor of the same
  computer, the same recipe and seed give the same numbers again, bit for bit.
- **Comparing:** with enough runs, the difference between two variants comes with a confidence
  interval, from pairs with the same seed or by Welch's method. If something is missing for a
  verdict, EasyLabs says what.
- **Exporting:** a trained model is saved in the safetensors format, which other programs can read.
- **Your own blocks:** a formula of one line, or a script in [Rhai](https://rhai.rs), a small
  language built into EasyLabs. No Python involved.
- **Open files:** every graph, recipe and block of a project is a file you can read.
- **Without the window:** the command line `easylabs` makes projects, trains, repeats, evaluates and
  exports, from a script if you like; `easylabs help` lists the commands.
- **Offline:** EasyLabs connects to the network only after you click something, or at startup if you
  turned on the check for updates. The command line only connects to machines you name.
- **Not yet:** a curve on unseen data while a run is going, and starting from the models of others.
  The [full list](docs/status.md#what-does-not-work-yet) names every limit.

## Get started

You need a PC with Windows 10 or 11, a Linux desktop at least as new as Ubuntu 22.04, Debian 12,
Fedora 40 or Linux Mint 21 (either way 64-bit, with an Intel or AMD processor), or a Mac with an
Apple chip and macOS 13 or newer. You do not need a graphics card. EasyLabs can use one that supports
Vulkan, and on a Mac the graphics of its chip. What has been tested so far is
[below](#what-does-not-work-yet).

**With the finished program.** Download the file for your system from the
[releases page](https://github.com/EasyLabs-Organisation/EasyLabs/releases):

- **Windows:** the file ending in `windows-x86_64.zip`. Unpack all of it into a folder of its own,
  open the folder `EasyLabs` inside and double-click `easylabs-gui.exe`. Windows may warn you,
  because the programs are not signed. If you downloaded the file from that page, choose **More
  info** and then **Run anyway**.
- **Linux:** the file ending in `linux-x86_64.tar.gz`. Unpack it (a double-click usually does it),
  move the folder `EasyLabs` to where you want to keep it, open it and double-click `easylabs-gui`.
- **macOS:** the file ending in `macos-arm64.dmg`. Open it, drag EasyLabs onto the folder
  **Applications** next to it and start it from there. The first time you have to allow it, because
  Apple has not checked the program;
  [First steps](docs/first-steps.md#1-get-easylabs-and-start-it) shows how.

You only do this once. EasyLabs looks for a newer version only when you want it to: choose
**Check for updates** in the menu **View**, or let it check at every start. When there is one, a
button at the bottom of the window shows what is new, and **Update now** downloads it and opens
EasyLabs again.

**From the source.** This is the way if you want to change EasyLabs, or build it yourself. It takes
several GB of memory and of free disk space. These steps are for Windows; building on
[Linux](docs/building.md#on-linux) or on a [Mac](docs/building.md#on-macos) is described separately.

1. Install Rust with [rustup](https://rustup.rs). If its installer offers Visual Studio, decline:
   EasyLabs does not need it. Then put a `dlltool.exe` on your `PATH`;
   [Building EasyLabs](docs/building.md#what-to-install) says where to get one.
2. Get the source: on this page, choose **Code**, then **Download ZIP**, and unpack the file. Or use
   `git clone https://github.com/EasyLabs-Organisation/EasyLabs.git`.
3. Open a terminal in the folder that holds this README, and run:

   ```
   rustup toolchain install 1.99.1-x86_64-pc-windows-gnu --profile minimal
   rustup override set 1.99.1-x86_64-pc-windows-gnu
   cargo build --locked --release -p easylabs-gui -p easylabs-worker -p easylabs-cli
   target\release\easylabs-gui.exe
   ```

   The first build downloads the packages EasyLabs needs, so it takes a while.

**Your first model.** In the window:

1. At the first start, look over the few choices, such as your language and the folder for your
   projects, and press **Start EasyLabs**.
2. Below **Your first model**, press **Train it now**. EasyLabs makes a project and trains a small
   model in it. That takes about a minute, or longer on an older computer.
3. Below the curve you can now read what your model writes. With **Try it** you can start a sentence
   yourself.

[First steps](docs/first-steps.md) takes it from there: your own text, comparing two runs, and the
same on the command line. Your projects are in the folder `EasyLabs Projects` in your user folder,
unless you chose another one.

## What does not work yet

- There is no installer, and there is no program for Macs with an Intel processor or for PCs with an
  ARM processor. The programs for Linux and macOS are tested on the computers of GitHub, but nobody
  has used them on their own computer yet. Tell us how it goes on yours.
- You can add pictures, sounds and videos to a project and check them, but not train on them.
- The library offers three datasets from other publishers, and you can train on one of them. It has
  no models yet.
- Graphics cards have only been tested with the graphics built into an Intel processor. Nobody has
  tried a card of NVIDIA or AMD yet, or the graphics of an Apple chip.
- Another machine can do a run over SSH. This is tested with a real SSH server on Linux, but not yet
  with the graphics card of another machine.

The [full list](docs/status.md#what-does-not-work-yet) names the rest.

## What comes next

- Assistants that can act over MCP, not only suggest: in every project where you allow it, within
  limits you set.
- Runs that spread themselves over all your machines and graphics cards.
- Machines rented by the hour, which EasyLabs starts, uses and switches off again.
- Open models to start from.

These are plans, not promises. If something is missing for you, tell us in an
[issue](https://github.com/EasyLabs-Organisation/EasyLabs/issues/new/choose).

## Contributing

Questions, ideas and bug reports are welcome as an
[issue](https://github.com/EasyLabs-Organisation/EasyLabs/issues/new/choose), in English or German.
[CONTRIBUTING.md](CONTRIBUTING.md) explains how to build, test and send a change. Please report a
security problem as described in [SECURITY.md](SECURITY.md), not in a public issue. The
[code of conduct](CODE_OF_CONDUCT.md) applies to everyone.

## License

EasyLabs is released under the [MIT License](LICENSE). Fonts and packages made by others keep their
own licenses, listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md). If you use EasyLabs in your
research, [CITATION.cff](CITATION.cff) tells you how to cite it.
