# Pictures

| File | What it is |
|---|---|
| `logo.svg` | The logo of EasyLabs: a round flask that is also a small e. Its liquid falls like the loss of a model that learns, and the yellow dot is where it arrives. The icon of the program shows the same motif (`crates/easylabs-gui/symbol`). |
| `banner-light.svg`, `banner-dark.svg` | The banner of the README, for light and dark pages; `.de.svg` in German. |
| `social-preview.png` | The picture shown when somebody shares a link to the project. |
| `window`, `block`, `train`, `compare`, `try`, `learn` | The pictures of the README: `-light.png` and `-dark.png` for light and dark pages; `.de.png` in German. [First steps](../first-steps.md) shows `train` and `try` as well. |
| `first-steps-start` | The first picture of [First steps](../first-steps.md), for light pages only: `-light.png`; `-light.de.png` in German. |

The colours come from `crates/easylabs-theme`, the letters from `assets/fonts`; they are drawn as
paths, because a page cannot load typefaces of its own.

The pictures of the window are taken from the real window, never drawn or changed by hand:

```
cargo build --locked -p easylabs-worker
cargo run --locked -p easylabs-gui --example readme_pictures
```

This makes a few small projects, trains them on the processor and writes every picture again. Names
at the end take only those pictures: `… --example readme_pictures -- train compare`. The window names
a run after its day and time. In the pictures the first run of a project is always made on 31 January
at 15:45, so that taking a picture again does not change it.

A computer of GitHub can do the same: Actions > pictures > Run workflow. It writes nothing to the
repository; the pictures are kept with the run. Look at every one before it goes into this folder.

`… --example readme_pictures -- tour` takes a picture of every other place of the window, from the
very first start to the glossary, for anyone who wants to look through all of it before a release.
These go to `readme-pictures/tour` in the target folder and appear on no page.
