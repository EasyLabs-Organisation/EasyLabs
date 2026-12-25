# Where data and settings are stored

## Your projects

The window makes each project in a folder of its own in `EasyLabs Projects` in your user folder. To
see them in Explorer, type `%USERPROFILE%\EasyLabs Projects` into the address bar and press Enter. On
Linux and on a Mac they are in `~/EasyLabs Projects`, in your home folder. If you choose German at the
first start, the folder is called `EasyLabs-Projekte`, and it keeps that name if you change the
language later. The page of the first start shows the folder and lets you choose another one.

In the settings you can change the folder for all new projects, and "Another folder…" changes it for a
single one. Runs keep writing large files, so avoid folders that OneDrive or a similar service syncs.
The command line makes a project in the folder you name.

A project folder holds `easylabs.toml`, a `README.md`, its graphs, recipes, data descriptions, blocks
and a `runs` folder with one folder per run (see [file-formats.md](file-formats.md)). To move a
project or to keep a copy of it, copy the folder.

Most of the space usually goes to the runs: every checkpoint holds the whole model and what the
training needs to go on from there, and a run keeps all of its checkpoints until you clear it up.
Choose a finished run in the list of the Train area and press "Free up space…": EasyLabs says how much
space that frees, asks, and deletes its older checkpoints. The last one stays, and with it the finished
model and its curve. So does every checkpoint that another run, a group with several seeds or a recipe
begins with. Afterwards you can no longer try out or export the earlier states.

To delete a whole run you no longer need, choose it there and press "Delete run…", or tick several in
Compare and choose "Delete the selected runs…" behind "…". While the window computes a run, the Train
area stays with it, so delete others in Compare. EasyLabs asks first and says how much space that
frees and which other runs build on it. `easylabs remove-run --project <folder> <run>` deletes a run
without asking and says the same afterwards. The data, the graph and the recipe stay.

## Settings

The command line and the window share one settings folder: `%LOCALAPPDATA%\EasyLabs` on Windows,
`~/Library/Application Support/EasyLabs` on macOS, and `$XDG_DATA_HOME/EasyLabs` or
`$HOME/.local/share/EasyLabs` on Linux. To see it on a Mac, choose "Go to Folder" in the menu "Go" of
the Finder. It keeps:

- which project folders may run, and up to which safety profile (`trust.json`);
- the settings of the window (`settings.json`), and in `learning` how far you are in the lessons;
- your other machines (`machines.json`): their addresses, your accounts there and where your key files
  are, never a password or a key;
- which projects are open to agents (`agents.json`), and in `agents` what agents asked for last;
- in `library`, what you download from the library; installed components would go to `components`.

A project folder that comes from another computer, or that you copied or moved, is open for reading
only until you allow runs in it, with "Approve…" in the window or with
`easylabs trust --project <folder>`.

If you want it in the menu of your Linux desktop, EasyLabs also writes the files
`easylabs-gui.desktop` and `easylabs-gui.png` to `~/.local/share/applications`.

## The folder of the programs

On Windows and Linux, EasyLabs keeps a folder `easylabs-update` next to its programs, which it needs to
put a newer version in its own place. Between two updates it holds only an empty file. A file of the
program that you changed is not lost in an update: it goes to the folder `changed-<version>` next to
the programs.

On a Mac nothing may be written into the program. The folder for an update lies hidden next to it,
`.EasyLabs.app-update`, and is gone again after the update. If you changed something in the program,
all of it stays next to the new one, in the folder `EasyLabs-changed-<version>`.

## Typefaces of the window

The window reads its typefaces from the folder `assets/fonts` next to the program or in a folder above
it, on a Mac from inside the program. Without the files it draws with built-in typefaces.

## Environment variables

| Variable | What it does |
|---|---|
| `EASYLABS_HOME` | Uses this folder for the settings instead, for example in tests. New projects of the window then go to `projects` in it. |
| `EASYLABS_WORKER` | Points to the program `easylabs-worker` if it is not next to the other programs. |
| `EASYLABS_FONTS` | Points to another folder for the typefaces, laid out like [assets/fonts](../assets/fonts/README.md). |
| `WGPU_BACKEND` | Chooses the graphics interface the window draws with (`dx12`, `vulkan`, `metal` or `gl`), if its picture is not right. On Windows EasyLabs finds one that works by itself; with this variable it uses only what you name. |
