//! The commands that take a file in and hold a part of it back for checking, from the
//! outside: the program `easylabs`. None of them starts a worker.

use std::{
    fs,
    path::PathBuf,
    process::{Command, Output, Stdio},
};

/// A folder of its own for one test, removed again when the test ends in any way.
struct Scratch {
    root: PathBuf,
}

impl Scratch {
    /// A new folder with the project `lab`, the text `story.txt` of 400 lines and the pairs
    /// `taste.jsonl`, 40 with a question each.
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("easylabs-cli-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let scratch = Self { root };
        let story: String = (0..400).map(|index| format!("line {index}\n")).collect();
        fs::write(scratch.path("story.txt"), story).unwrap();
        let taste: String = (0..40)
            .map(|index| {
                format!(
                    "{{\"prompt\":\"question {index}\",\"chosen\":\"good\",\"rejected\":\"bad\"}}\n"
                )
            })
            .collect();
        fs::write(scratch.path("taste.jsonl"), taste).unwrap();
        ok(&scratch, &["new", "--folder", "lab", "--name", "lab"]);
        scratch
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    /// The lines of the file `relative` in the data folder of the project.
    fn lines(&self, relative: &str) -> usize {
        let text = fs::read_to_string(self.path("lab/data").join(relative)).unwrap();
        text.lines().count()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Runs `easylabs` with `arguments` in the folder of the test.
fn easylabs(scratch: &Scratch, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_easylabs"))
        .current_dir(&scratch.root)
        .env("EASYLABS_HOME", scratch.path("home"))
        .args(arguments)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

/// Runs `easylabs` and expects it to succeed; returns what it wrote.
fn ok(scratch: &Scratch, arguments: &[&str]) -> String {
    let output = easylabs(scratch, arguments);
    assert!(
        output.status.success(),
        "{arguments:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Runs `easylabs`, expects it to refuse with `code` and returns the message.
fn refused(scratch: &Scratch, arguments: &[&str], code: &str) -> String {
    let output = easylabs(scratch, arguments);
    let message = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(output.status.code(), Some(1), "{arguments:?}: {message}");
    assert!(
        message.contains(&format!("error {code}:")),
        "{arguments:?}: {message}"
    );
    message
}

/// The arguments that take `file` into the project as `name`, and `more`.
fn import<'a>(file: &'a str, name: &'a str, more: &[&'a str]) -> Vec<&'a str> {
    let mut arguments = vec!["data-import", "--project", "lab", "--file", file];
    arguments.extend(["--name", name]);
    arguments.extend(more);
    arguments
}

#[test]
fn a_text_and_pairs_are_taken_in_with_a_tenth_held_back() {
    let scratch = Scratch::new("data-import");
    let text = ok(&scratch, &import("story.txt", "story", &[]));
    assert!(text.contains("as the dataset story"), "{text}");
    assert!(text.contains("train, to train on: 360 entries"), "{text}");
    assert!(text.contains("for checking: 40 entries"), "{text}");
    assert!(text.contains("blocks of 4 lines"), "{text}");
    assert!(!text.contains("rough"), "{text}");
    assert_eq!(scratch.lines("story/train.txt"), 360);
    assert_eq!(scratch.lines("story/validation.txt"), 40);
    // A dataset is never replaced.
    refused(&scratch, &import("story.txt", "story", &[]), "EL-DATA-013");

    let text = ok(&scratch, &import("taste.jsonl", "taste", &[]));
    assert!(text.contains("for checking: 4 entries"), "{text}");
    assert!(text.contains("the same \"prompt\""), "{text}");
    assert!(text.contains("rough number"), "{text}");
}

#[test]
fn the_share_and_the_seed_are_chosen_and_a_wrong_share_is_refused() {
    let scratch = Scratch::new("data-share");
    let half = ["--held-out", "50", "--seed", "7"];
    ok(&scratch, &import("story.txt", "one", &half));
    ok(&scratch, &import("story.txt", "two", &half));
    assert_eq!(scratch.lines("one/validation.txt"), 200);
    let part = |name: &str| fs::read(scratch.path(name)).unwrap();
    assert_eq!(
        part("lab/data/one/validation.txt"),
        part("lab/data/two/validation.txt")
    );
    let text = ok(&scratch, &import("story.txt", "all", &["--held-out", "0"]));
    assert!(text.contains("no part of it is held back"), "{text}");
    assert_eq!(scratch.lines("all/train.txt"), 400);
    assert!(!scratch.path("lab/data/all/validation.txt").exists());
    for share in ["100", "70000"] {
        let arguments = import("story.txt", "no", &["--held-out", share]);
        let message = refused(&scratch, &arguments, "EL-CORE-022");
        assert!(message.contains("at most 99 percent"), "{message}");
    }
    assert!(!scratch.path("lab/data/no.json").exists());
}

#[test]
fn a_file_too_short_to_divide_is_taken_in_whole_and_the_command_says_so() {
    let scratch = Scratch::new("data-short");
    fs::write(scratch.path("short.txt"), "one\ntwo\n").unwrap();
    let text = ok(&scratch, &import("short.txt", "short", &[]));
    assert!(text.contains("nothing is held back"), "{text}");
    assert!(text.contains("too short"), "{text}");
    assert_eq!(scratch.lines("short/train.txt"), 2);
}

#[test]
fn a_part_of_a_dataset_that_is_there_is_held_back_in_a_new_one() {
    let scratch = Scratch::new("data-hold-out");
    let whole = ["--held-out", "0"];
    ok(&scratch, &import("taste.jsonl", "taste", &whole));
    let hold_out = |source: &'static str, name: &'static str| {
        [
            "data-hold-out",
            "--project",
            "lab",
            "--data",
            source,
            "--name",
            name,
        ]
    };
    let text = ok(&scratch, &hold_out("taste", "taste_parts"));
    assert!(text.contains("from taste, which stays as it is"), "{text}");
    assert!(text.contains("for checking: 4 entries"), "{text}");
    assert_eq!(scratch.lines("taste/train.jsonl"), 40);
    assert_eq!(scratch.lines("taste_parts/train.jsonl"), 36);
    // One that has a part to check with already, one that cannot be divided, and none.
    let message = refused(&scratch, &hold_out("taste_parts", "again"), "EL-CORE-022");
    assert!(message.contains("already"), "{message}");
    fs::write(scratch.path("short.txt"), "one\ntwo\n").unwrap();
    ok(&scratch, &import("short.txt", "short", &whole));
    refused(&scratch, &hold_out("short", "again"), "EL-DATA-040");
    let missing = easylabs(&scratch, &hold_out("nothing", "again"));
    assert_eq!(missing.status.code(), Some(1));
    assert!(!scratch.path("lab/data/again.json").exists());
    let mut none = hold_out("taste", "again").to_vec();
    none.extend(whole);
    let message = refused(&scratch, &none, "EL-CORE-022");
    assert!(message.contains("at least 1 percent"), "{message}");
}

#[test]
fn a_name_a_stopped_import_holds_is_freed_with_the_command_of_the_message() {
    let scratch = Scratch::new("data-stopped");
    // What an import leaves when the program is ended right after its first step.
    let stop = |name: &str| {
        let journal = format!("{{\"journal\":{{\"version\":1,\"dataset\":\"{name}\"}}}}\n");
        fs::write(scratch.path(&format!("lab/data/.{name}.journal")), journal).unwrap();
    };
    stop("story");
    let command = "remove what is left of it with: easylabs media-clean --project lab --name story";
    let add = import("story.txt", "story", &["--held-out", "0"]);
    let message = refused(&scratch, &add, "EL-DATA-019");
    assert!(message.contains(command), "{message}");
    ok(
        &scratch,
        &["media-clean", "--project", "lab", "--name", "story"],
    );
    ok(&scratch, &add);

    // The same for a part held back, whose new dataset has the name.
    stop("parts");
    let split = [
        "data-hold-out",
        "--project",
        "lab",
        "--data",
        "story",
        "--name",
        "parts",
    ];
    let message = refused(&scratch, &split, "EL-DATA-019");
    assert!(message.contains("--name parts"), "{message}");
    // Another refusal names no such command.
    let message = refused(&scratch, &add, "EL-DATA-013");
    assert!(!message.contains("media-clean"), "{message}");
}

/// The arguments that remove the dataset `name`.
fn remove(name: &str) -> [&str; 5] {
    ["data-remove", "--project", "lab", "--name", name]
}

#[test]
fn a_dataset_is_removed_with_its_files_and_what_still_names_it_is_told() {
    let scratch = Scratch::new("data-remove");
    ok(&scratch, &import("story.txt", "story", &[]));
    let text = ok(&scratch, &remove("story"));
    assert!(text.contains("the dataset story (3 files)"), "{text}");
    assert!(!text.contains("recipes"), "{text}");
    assert!(!scratch.path("lab/data/story").exists());
    assert!(!scratch.path("lab/data/story.json").exists());
    // The file it was taken from stays, and the name is free.
    assert!(scratch.path("story.txt").is_file());
    let text = ok(&scratch, &remove("story"));
    assert!(text.contains("nothing was removed"), "{text}");
    ok(&scratch, &import("story.txt", "story", &[]));

    // The recipe of the project trains on the dataset it was made with.
    let text = ok(&scratch, &remove("tiny"));
    assert!(
        text.contains("still name it and need another dataset: recipes/default.json"),
        "{text}"
    );
}

#[test]
fn a_dataset_with_a_changed_file_is_not_removed() {
    let scratch = Scratch::new("data-remove-changed");
    ok(&scratch, &import("story.txt", "story", &[]));
    fs::write(scratch.path("lab/data/story/train.txt"), "my own work\n").unwrap();
    let message = refused(&scratch, &remove("story"), "EL-DATA-025");
    assert!(message.contains("data/story/train.txt"), "{message}");
    assert_eq!(scratch.lines("story/train.txt"), 1);
    assert!(scratch.path("lab/data/story.json").is_file());
}
