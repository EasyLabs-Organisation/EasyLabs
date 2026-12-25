# Lessons that wait for the window

Nothing in this folder is part of the program. `src/builtin.rs` embeds only
`content/glossary.toml` and the files it lists from `content/lessons/`; only the tests read
this folder. They put its content where it will go and hold it to the rules for every text
that ships (`tests/common/mod.rs`, `catalog_with_upcoming`).

| File | Where it goes |
|---|---|
| `07-adapt-a-model.toml` | `content/lessons/`, and into `LESSONS` in `src/builtin.rs` |
| `03-compare-runs.steps.toml` | into `content/lessons/03-compare-runs.toml`, in front of the step `what-happened` |

The conditions of the tasks ask for facts the app cannot tell yet, such as
`started_from_a_run`. `Condition` in `src/condition.rs` does not know them, so a program that
read these files would refuse them. The tests read each as a command of that name, which
counts by the same rule: only what happens after the step was opened.

The files move together with the conditions, once every place a lesson names is built.
