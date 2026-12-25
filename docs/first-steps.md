<p align="right"><b>English</b> · <a href="first-steps.de.md">Deutsch</a></p>

# First steps

You train your first model with one click, and it takes about a minute. After that you take a text of
your own, compare two attempts and take your model with you. You need no graphics card, and you do
not have to know how to program. Names of buttons and fields are **bold**.

1. [Get EasyLabs and start it](#1-get-easylabs-and-start-it)
2. [Train your first model](#2-train-your-first-model)
3. [Try your model](#3-try-your-model)
4. [Take a text of your own](#4-take-a-text-of-your-own)
5. [Compare two runs](#5-compare-two-runs)
6. [Take the model with you](#6-take-the-model-with-you)
7. [Where to go from here](#7-where-to-go-from-here)

For those who want to know more:

8. [A closer look](#8-a-closer-look)
9. [The same on the command line](#9-the-same-on-the-command-line)

## 1. Get EasyLabs and start it

Download the file for your system from the
[releases page](https://github.com/EasyLabs-Organisation/EasyLabs/releases). If there is none yet, build EasyLabs
yourself: the [README](../README.md#get-started) has the commands, and
[Building EasyLabs](building.md) the details.

**On Windows**, the name of the file ends in `windows-x86_64.zip`.

1. Right-click the file and choose **Extract All…**. Open the new folder, and in it the folder
   `EasyLabs`. Keep its files together, they need each other.
2. Double-click `easylabs-gui.exe`. Windows may warn you, because the programs are not signed. If you
   have the file from the releases page, choose **More info** and then **Run anyway**.

**On Linux**, the name of the file ends in `linux-x86_64.tar.gz`.

1. Double-click the file. Your file manager unpacks it, or it shows what is in it, and you choose
   **Extract**. Move the folder `EasyLabs` to where it is to stay, for example into your home folder,
   and open it. Keep its files together, they need each other.
2. Double-click `easylabs-gui`. If your file manager asks, choose to run it. If nothing happens,
   right-click it and choose to run it as a program. If no window can open, a message says what is
   missing.

**On a Mac** with an Apple chip (M1 or newer) and macOS 13 or newer, the name of the file ends in
`macos-arm64.dmg`.

1. Double-click the file and drag EasyLabs onto the folder **Applications** beside it. Open that
   folder and double-click EasyLabs in it.
2. The first time, macOS does not open it, because Apple has not seen this program. If you have the
   file from the releases page, allow it once: press **Done**, open the Apple menu at the top left,
   choose **System Settings** and there **Privacy & Security**. Scroll down to **Security**, press
   **Open Anyway** and enter your password. The button is there for about an hour after you tried to
   open EasyLabs.

On macOS 13 and 14 there is a shorter way: right-click EasyLabs, choose **Open**, and then **Open**
once more.

**At the first start**, one page asks for everything at once: your language, light or dark, the layout
of the window and the folder for your projects. Every row has an answer already, so you can simply
press **Start EasyLabs**. EasyLabs looks for updates by itself only if you tick **Check for updates
when EasyLabs starts**. On Linux it also offers to go into the menu where your other programs are, so
that you find it there next time. You can change all of it later in the **Settings**.

On the left you now see the six areas of the window: **Start**, **Design**, **Data**, **Train**,
**Compare** and **Library**. If everything is too small or too large, hold Ctrl (on a Mac ⌘) and press
the plus or the minus key.

## 2. Train your first model

In the area **Start**, below **Your first model**, press **Train it now**. That is all you have to
do.

<p align="center">
  <img src="images/first-steps-start-light.png" width="100%" alt="The area Start: below “Your first model” the button “Train it now”">
</p>

EasyLabs makes the project “My first model”, goes to **Train** and begins. The model reads short,
simple sentences and learns which letter comes next.

The curve shows the loss. It says how far off the model still is: the lower, the better. After about
a minute, the line above the curve says whether your model has learned. Below the curve it says
**This is what your model writes now:**, followed by what it writes.

<p align="center">
  <img src="images/train-light.png" width="100%" alt="The area Train after the training: on the left the recipe, on the right the result in one sentence, the falling curve, and below it the first sentences of the model">
</p>

One such training is called a run. **Pause** stops a long run, and **Continue** goes on from the same
place.

## 3. Try your model

Above the curve, press **Try it**. The window suggests a beginning, and your model goes on from there
right away.

<p align="center">
  <img src="images/try-light.png" width="100%" alt="The window “Try it”: the suggested beginning below “Input”, and how the model goes on from it">
</p>

Now write a beginning yourself: delete the suggestion below **Input**, write for example `The cat`,
and press **Let the model answer**. When we tried it, this came of it:

> The cat laughs by the river. The farmer finds a bright picture.

Yours may write other sentences.

Your model is tiny and knows only the 60 or so words of its sample sentences. If you write something
else, it answers with nonsense. That is no error.

## 4. Take a text of your own

Take a text file (`.txt`), for example a story or your own notes. The more text, the better.

1. In **Train**, below **What the model learns from**, press **Add a text file…** and choose the
   file. You can also drag it into the window with the mouse.
2. Press **Start training**.
3. When the run is finished, press **Try it** again.

Your file stays as it is; the project gets a copy. EasyLabs puts about a tenth of the text aside. The
model never learns from it, so it can show what the model is really able to do. If the text is too
short to divide, the window says so, and you can train all the same.

A real text is much harder than the sample sentences, and the first answers are muddled. More text
helps, and so does more practice: below **How the model learns**, change **Steps** from 300 to 1000.
The run then takes a little more than three times as long.

If it was the wrong file, choose its dataset in **Data** and press **Remove dataset…**.

## 5. Compare two runs

The **Learning rate** says how much the model changes at every step. Is a smaller value better? Find
out:

1. In **Train**, open the line **More settings** and in it **Advanced: learning rate, loss and
   more**. Change the **Learning rate** from 0.01 to 0.001 and leave everything else as it is. Press
   **Start training** and wait until the run is finished.
2. Press **Compare** on the left. Your newest runs are already ticked. You see their curves, and
   **Result** says in one sentence what came of it.
3. Press **Check on unseen data** there. EasyLabs now measures each model on the part of the text it
   never learned from.

After only two runs, **Result** says **Not decided yet**. Chance plays a part in training, and the
difference may come from it. If you want to know for sure, press **Start the missing runs** there.
EasyLabs then trains one of the two learning rates twice more, each time with other chance. Press
**Compare** again afterwards, and the same button once more for the other one. After that EasyLabs sees
how much chance alone accounts for.

## 6. Take the model with you

1. In **Train**, below **Runs**, choose the run whose model you want to keep.
2. Press **Export the selected run…** and choose a folder. If something is in it already, the model
   gets a folder of its own inside. Nothing is ever replaced.
3. Press **Open folder**.

The learned numbers are in the file `model.safetensors`, a format many programs read. Beside it are
the plan of the model and a file `README.md` that explains every file.

## 7. Where to go from here

- **The lessons** in the area **Start** go further, step by step: reading the loss curve, comparing
  two runs, inserting a block, writing a loss of your own as a formula, making a variant of a block.
  Once the first lesson is done, all the others open.
- **A block of your own**: in **Library**, under **Blocks**, press **New block…**. A name and a click
  make a loss, a layer, a learning rate schedule or an optimizer that works at once. **Use in
  training** puts it into the next run, **Insert into the graph** puts a layer into the model, and
  with **Open in an editor** you change it.
- **More templates**, also in **Start**: models that continue a pattern or notice a signal, a language
  model with two transformer blocks, and four experts with a router.
- **[What works today](status.md)** lists what EasyLabs can do and what it cannot do yet.
- **[Where data and settings are stored](storage.md)** says what to copy if you want to keep a
  project safe.

If something goes wrong, a message says what happened and what you can do. If that does not help, open
**Technical details** in the message, press **Copy for a report** and paste it into a
[new issue](https://github.com/EasyLabs-Organisation/EasyLabs/issues/new/choose). It holds a code such as
`EL-CORE-001`, which leads us to the cause.

## 8. A closer look

### Where your projects are

A project is an ordinary folder. The model, the settings, the data and every run lie in it as files.
New projects go into the folder you saw at the first start: `EasyLabs Projects` in your user folder,
if you did not choose another one. To see it, type `%USERPROFILE%\EasyLabs Projects` into the address
bar of Explorer. If you want another one, press **Settings** at the top right, then **Choose another
folder…**.

If you pick a template in **Start**, EasyLabs asks for a name and makes the project with **Create**.
With **Another folder…** this one project goes elsewhere.

### What your model is made of

The area **Design** shows your model as a drawing of blocks. The data flows from one to the next.
Click a block to change its settings.

| Block | What it does |
|---|---|
| Token input | Takes in up to 32 bytes of the text. A byte is mostly one letter. |
| Embedding | Turns each byte into 64 numbers the model can compute with. |
| Position | Adds the place at which each byte stands. |
| Attention | Lets each place look back at the places before it and take over what is useful there. |
| Feed-forward | Goes on computing at each place by itself. |
| Layer norm and Add | Keep the training steady. |
| Output head | Gives a score to each of the 256 values the next byte can have. |

The blocks hold tens of thousands of numbers of their own, the parameters. Click a block to see how
many it has. Training changes them a little at every step, so that the next guess gets better.

### What the numbers mean

You set the first three in **Train**, the learning rate and the seed under **More settings**.

- **Steps**: how often the model learns from a few examples.
- **Learning rate**: how much it changes at every step.
- **Seed**: the number every random choice starts from.
- Loss: how far the answers are from the right ones. Guessing blindly among the 256 values of a byte
  gives about 5.55. Below that, the model has learned something.

If you want to see how sure the model was of each byte, open **Look closer: probabilities and
command** below the answer in **Try it**.

### Learned, or by heart?

A model can know its text by heart without having learned anything that helps with a new one. After a
run, press **Check on unseen data…** above the curve. EasyLabs measures the loss on text the model has
never read, and in how many places it guessed right.

To compare, choose the other **Part**, **For learning**, and press **Check now (1)**. The model
learned from this part. If the loss there is much smaller, the model mostly knows its text by heart.

### Long runs

While a run computes, Windows does not go to sleep by itself, so you can leave it alone. The screen
may turn off. Leave a laptop open and plugged in. On Linux and on a Mac the settings of the computer
decide: switch its sleep off there before a long run.

### A newer version

When there is one, the button **Update to …** stands at the bottom of the window. It shows what is
new, and **Update now** downloads that version and opens EasyLabs again. Your projects and settings
stay as they are. If something goes wrong on the way, you keep the version you have.

For this, EasyLabs has to lie in a folder where you may write, such as one in your user folder, and on
a Mac in **Applications**. Where it cannot replace itself, the window says what you can do, and **Open
download page** leads you to the new file.

EasyLabs looks for a newer version when you choose **Check for updates** in the menu **View**, and at
every start if you switched that on, at the first start or in the **Settings**.

## 9. The same on the command line

The program `easylabs.exe`, on Linux `./easylabs`, does the same without the window. Open a
terminal in the folder that holds it; in PowerShell write `.\easylabs` instead of `easylabs`. On a Mac
it is `/Applications/EasyLabs.app/Contents/MacOS/easylabs`.

```
easylabs new --folder "C:\Projects\My second model" --template simple-sentences
easylabs check --project "C:\Projects\My second model"
easylabs run --project "C:\Projects\My second model"
```

`new` makes a project from the same template, `check` looks whether everything fits together, and
`run` trains and shows every step. Each run gets a name from the date and the time in UTC, such as
`run-20260131-154500`; `runs` lists them. Put the name into the commands that follow:

```
easylabs runs --project "C:\Projects\My second model"
easylabs try --project "C:\Projects\My second model" --run run-20260131-154500 "The cat"
easylabs evaluate --project "C:\Projects\My second model" --run run-20260131-154500
```

`evaluate` measures the loss on the part the model did not learn from. A text of your own comes into
the project with:

```
easylabs data-import --project "C:\Projects\My second model" --file C:\Texts\notes.txt --name notes
```

Then open the file `recipes\default.json` of the project in an editor, replace `data/sentences.json`
with `data/notes.json`, and start `run` again.

The window and the command line work on the same folders: open the project in the window with **Open
project…** in the area **Start**, and the runs of the command line are there. `easylabs help` lists
all commands, and `easylabs help run` explains one of them.
