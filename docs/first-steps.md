<p align="right"><b>English</b> · <a href="first-steps.de.md">Deutsch</a></p>

# First steps

You train your first model with a single click, and it takes about a minute. After that you train on a
text of your own, compare two attempts and take your model with you. You do not need a graphics card,
and you do not need to know how to program. The names of buttons and fields are in **bold**.

1. [Get EasyLabs and start it](#1-get-easylabs-and-start-it)
2. [Train your first model](#2-train-your-first-model)
3. [Try your model](#3-try-your-model)
4. [Use your own text](#4-use-your-own-text)
5. [Compare two runs](#5-compare-two-runs)
6. [Take the model with you](#6-take-the-model-with-you)
7. [Where to go from here](#7-where-to-go-from-here)

For those who want to know more:

8. [A closer look](#8-a-closer-look)
9. [The same on the command line](#9-the-same-on-the-command-line)

## 1. Get EasyLabs and start it

Download the file for your system from the
[releases page](https://github.com/EasyLabs-Organisation/EasyLabs/releases). If you would rather build EasyLabs
yourself, the [README](../README.md#get-started) has the commands and
[Building EasyLabs](building.md) the details.

**On Windows**, the name of the file ends in `windows-x86_64.zip`.

1. Right-click the file and choose **Extract All…**. Open the new folder, and in it the folder
   `EasyLabs`. Keep its files together; they need each other.
2. Double-click `easylabs-gui.exe`. Windows may warn you, because the programs are not signed. If you
   downloaded the file from the releases page, choose **More info** and then **Run anyway**.

**On Linux**, the name of the file ends in `linux-x86_64.tar.gz`.

1. Double-click the file. Your file manager unpacks it, or shows what is inside, and then you choose
   **Extract**. Move the folder `EasyLabs` to where you want to keep it, for example your home folder,
   and open it. Keep its files together; they need each other.
2. Double-click `easylabs-gui`. If your file manager asks, choose to run it. If nothing happens,
   right-click it and choose to run it as a program. If no window can open, a message says what is
   missing.

**On a Mac** with an Apple chip (M1 or newer) and macOS 13 or newer, the name of the file ends in
`macos-arm64.dmg`.

1. Double-click the file and drag EasyLabs onto the folder **Applications** next to it. Open that
   folder and double-click EasyLabs in it.
2. The first time, macOS does not open it, because Apple has not checked the program. If you
   downloaded the file from the releases page, allow it once: press **Done**, open the Apple menu at
   the top left, choose **System Settings** and there **Privacy & Security**. Scroll down to
   **Security**, press **Open Anyway** and enter your password. The button stays there for about an
   hour after you tried to open EasyLabs.

On macOS 13 and 14 there is a shorter way: right-click EasyLabs, choose **Open**, and then **Open**
once more.

**At the first start**, one page asks for everything at once: your language, light or dark, the layout
of the window and the folder for your projects. Every row has an answer already, so you can simply
press **Start EasyLabs**. EasyLabs looks for updates by itself only if you tick **Check for updates
when EasyLabs starts**. On Linux it also offers to add itself to the menu where your other programs
are, so that you find it there next time. You can change all of this later in the **Settings**.

On the left you now see the six areas of the window: **Start**, **Design**, **Data**, **Train**,
**Compare** and **Library**. If everything is too small or too large, hold Ctrl (on a Mac ⌘) and press
the plus or the minus key.

## 2. Train your first model

In the **Start** area, below **Your first model**, press **Train it now**. That is all there is to it.

<p align="center">
  <img src="images/first-steps-start-light.png" width="100%" alt="The Start area: below “Your first model” the button “Train it now”">
</p>

EasyLabs makes the project “My first model”, switches to **Train** and gets going. The model reads
short, simple sentences and learns which letter comes next.

The curve shows the loss, which says how far off the model still is: the lower, the better. After
about a minute, the line above the curve says whether your model has learned. Below the curve, under
**This is what your model writes now:**, you can read what it writes.

<p align="center">
  <img src="images/train-light.png" width="100%" alt="The Train area after the training: the recipe on the left, the result in one sentence, the falling curve and, below it, the first sentences of the model">
</p>

One round of training like this is called a run. **Pause** stops a long run, and **Continue** picks
it up where it stopped.

## 3. Try your model

Above the curve, press **Try it**. The window suggests the start of a sentence, and your model carries
on from there right away.

<p align="center">
  <img src="images/try-light.png" width="100%" alt="The window “Try it”: the suggested beginning below “Input”, and how the model continues it">
</p>

Now start a sentence yourself: delete the suggestion below **Input**, write for example `The cat`,
and press **Let the model answer**. When we tried it, we got:

> The cat laughs by the river. The farmer finds a bright picture.

Yours may write something else.

Your model is tiny and knows only the 60 or so words of its example sentences. If you write anything
else, it answers with nonsense. That is normal.

## 4. Use your own text

Pick a text file (`.txt`), for example a story or your own notes. The more text, the better.

1. In **Train**, below **What the model learns from**, press **Add a text file…** and choose the file.
   You can also drag it into the window.
2. Press **Start training**.
3. When the run is finished, press **Try it** again.

Your file stays as it is; the project gets a copy. EasyLabs sets about a tenth of the text aside. The
model never learns from that part, so it shows what the model can really do. If the text is too short
to split, the window says so, and you can still train.

Real text is much harder than the example sentences, and the first answers are muddled. More text
helps, and so does more practice: below **How the model learns**, change **Steps** from 300 to 1000.
The run then takes a little more than three times as long.

Picked the wrong file? Choose its dataset in **Data** and press **Remove dataset…**.

## 5. Compare two runs

The **Learning rate** says how much the model changes at every step. Is a smaller value better? Find
out:

1. In **Train**, open the line **More settings** and in it **Advanced: learning rate, loss and
   more**. Change the **Learning rate** from 0.01 to 0.001 and leave everything else as it is. Press
   **Start training** and wait until the run is finished.
2. Press **Compare** on the left. Your newest runs are already ticked. You see their curves, and
   **Result** sums up in a sentence what came out.
3. Press **Check on unseen data** there. EasyLabs now measures each model on the part of the text it
   never learned from.

With only two runs, **Result** says **Not decided yet**: every run involves some chance, and the
difference may come from that. To find out, press **Start the missing runs** there. EasyLabs then
trains one of the two learning rates two more times, each time with different random numbers. Press
**Compare** again afterwards, and the same button once more for the other one. After that EasyLabs
knows how much of a difference chance alone makes.

## 6. Take the model with you

1. In **Train**, below **Runs**, choose the run whose model you want to keep.
2. Press **Export the selected run…** and choose a folder. If there is already something in it, the
   model gets a folder of its own inside. Nothing is ever replaced.
3. Press **Open folder**.

The learned numbers are in the file `model.safetensors`, a format many programs can read. Next to it
are the graph of the model and a file `README.md` that explains every file.

## 7. Where to go from here

- **The lessons** in the **Start** area go further, step by step: reading the loss curve, comparing two
  runs, inserting a block, writing your own loss as a formula and making a variant of a block. Once you
  have finished the first lesson, all the others open.
- **A block of your own**: in **Library**, under **Blocks**, press **New block…**. A name and a click
  make a loss, a layer, a learning rate schedule or an optimizer that works right away. **Use in
  training** puts it into the next run, **Insert into the graph** puts a layer into the model, and
  with **Open in an editor** you change it.
- **More templates**, also in **Start**: models that continue a pattern or spot a signal, a language
  model with two transformer blocks, and four experts with a router.
- **[What works today](status.md)** lists what EasyLabs can do and what it cannot do yet.
- **[Where data and settings are stored](storage.md)** tells you what to copy to keep a project safe.

If something goes wrong, a message says what happened and what you can do. If that does not help, open
**Technical details** in the message, press **Copy for a report** and paste it into a
[new issue](https://github.com/EasyLabs-Organisation/EasyLabs/issues/new/choose). It contains a code such as
`EL-CORE-001`, which leads us to the cause.

## 8. A closer look

### Where your projects are

A project is an ordinary folder. The model, the settings, the data and every run are files inside it.
New projects go into the folder you saw at the first start: `EasyLabs Projects` in your user folder,
unless you chose another one. To see it on Windows, type `%USERPROFILE%\EasyLabs Projects` into the
address bar of Explorer; on Linux and on a Mac it is in your home folder. If you want another one,
press **Settings** at the top right, then **Choose another folder…**.

When you pick a template in **Start**, EasyLabs asks for a name and makes the project with **Create**.
With **Another folder…** just this one project goes somewhere else.

### What your model is made of

The **Design** area shows your model as a drawing of blocks. The data flows from one to the next.
Click a block to change its settings.

| Block | What it does |
|---|---|
| Token input | Takes in up to 32 bytes of the text. A byte is usually one letter. |
| Embedding | Turns each byte into 64 numbers the model can work with. |
| Position | Adds where in the text each byte is. |
| Attention | Lets each position look back at the earlier ones and pick up what is useful there. |
| Feed-forward | Works on each position by itself. |
| Layer norm and Add | Keep the training steady. |
| Output head | Gives a score to each of the 256 values the next byte can have. |

Together the blocks hold tens of thousands of numbers, the parameters. Click a block to see how many
it has. Training changes them a little at every step, so that the next guess gets better.

### What the numbers mean

You set the first three in **Train**, the learning rate and the seed under **More settings**.

- **Steps**: how often the model learns from a handful of examples.
- **Learning rate**: how much it changes at every step.
- **Seed**: the number every random choice starts from.
- Loss: how far the answers are from the right ones. Guessing blindly among the 256 values of a byte
  gives about 5.55. Anything below that means the model has learned something.

To see how sure the model was of each byte, open **Look closer: probabilities and command** below the
answer in **Try it**.

### Learned, or just memorised?

A model can know its text by heart without having learned anything that helps with a new one. After a
run, press **Check on unseen data…** above the curve. EasyLabs measures the loss on text the model has
never read, and how often it guessed right.

To compare, choose the other **Part**, **For learning**, and press **Check now (1)**. The model learned
from this part. If the loss there is much lower, the model mostly knows its text by heart.

### Long runs

While a run is going, Windows does not go to sleep on its own, so you can leave it be. The same holds
while EasyLabs checks, tries out or exports a model. The screen may turn off. Keep a laptop open and
plugged in. On Linux and on a Mac the settings of the computer decide: turn off sleep there before a
long run.

### A newer version

When there is a newer version, the button **Update to …** appears at the bottom of the window. It shows
what is new, and **Update now** downloads that version and opens EasyLabs again. Your projects and
settings stay as they are. If something goes wrong on the way, you keep the version you have.

For this, EasyLabs has to be in a folder you can write to, such as one in your user folder, or in
**Applications** on a Mac. Where it cannot replace itself, the window says what you can do, and **Open
download page** takes you to the new file.

EasyLabs looks for a newer version when you choose **Check for updates** in the menu **View**, and at
every start if you turned that on, at the first start or in the **Settings**.

## 9. The same on the command line

The program `easylabs` (`easylabs.exe` on Windows) does the same without the window. Open a terminal
in the folder it is in; in PowerShell write `.\easylabs` instead of `easylabs`, on Linux `./easylabs`.
On a Mac it is at `/Applications/EasyLabs.app/Contents/MacOS/easylabs`. The paths below are Windows
paths; on Linux and on a Mac, use ones like `"$HOME/My second model"`.

```
easylabs new --folder "C:\Projects\My second model" --template simple-sentences
easylabs check --project "C:\Projects\My second model"
easylabs run --project "C:\Projects\My second model"
```

`new` makes a project from the same template, `check` looks whether everything fits together, and
`run` trains and shows every step. Each run is named after its date and time in UTC, such as
`run-20260131-154500`; `runs` lists them. Put that name into the commands that follow:

```
easylabs runs --project "C:\Projects\My second model"
easylabs try --project "C:\Projects\My second model" --run run-20260131-154500 "The cat"
easylabs evaluate --project "C:\Projects\My second model" --run run-20260131-154500
```

`evaluate` measures the loss on the part the model did not learn from. To bring a text of your own
into the project:

```
easylabs data-import --project "C:\Projects\My second model" --file C:\Texts\notes.txt --name notes
```

Then open the file `recipes/default.json` of the project in an editor, replace `data/sentences.json`
with `data/notes.json`, and start `run` again.

The window and the command line work on the same folders: open the project in the window with **Open
project…** in the **Start** area, and the runs from the command line are there. What the command line
computes while the project is open shows up in **Train** as soon as you go there or come back to the
window. `easylabs help` lists every command, and `easylabs help run` explains one of them.
