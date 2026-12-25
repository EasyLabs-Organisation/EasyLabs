//! No call of the core writes into a project folder that is open for reading only.
//!
//! The test reads the sources of the core. Every public method of `Core` that is given a
//! project or a folder either asks `Core::writable`, itself or through the methods of `Core` it
//! calls, or is in [`WITHOUT`] with the reason why it need not. A new method that does neither
//! fails the test, and so does an entry that no longer holds, so the list stays exact.
//!
//! What the methods do in such a folder is tested where each of them is tested.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

/// It only reads the project.
const READS: &str = "it only reads the project";
/// It starts or continues runs, which ask for the profile of the project first.
const RUNS: &str = "a run needs the profile of the project, and one open for reading only has none";
/// It writes the settings of the user.
const SETTINGS: &str = "it writes only the settings of the user";
/// It makes the folder.
const MAKES: &str = "it makes a new project, which belongs to the user";

/// The public methods that are given a project or a folder and do not ask `Core::writable`,
/// each with the reason.
const WITHOUT: &[(&str, &str)] = &[
    ("agent_releases", READS),
    ("block_text", READS),
    ("blocks", READS),
    ("blocks_cancellable", READS),
    ("blocks_mark", READS),
    ("changed_since", READS),
    ("check", READS),
    ("check_cancellable", READS),
    ("check_connection", READS),
    ("check_graph", READS),
    ("check_media", READS),
    ("check_new_folder", READS),
    ("close_to_agents", SETTINGS),
    ("create_project", MAKES),
    ("create_project_as", MAKES),
    ("create_seed_group", RUNS),
    ("dataset_use", READS),
    ("datasets", READS),
    ("datasets_cancellable", READS),
    ("describe_media", READS),
    ("evaluate_run", READS),
    ("evaluate_run_cancellable", READS),
    ("files_to_send", READS),
    ("files_to_send_again", READS),
    ("given", "it only names a folder"),
    ("ids_before_text", READS),
    ("load_graph", READS),
    ("load_graph_with_layout", READS),
    ("load_recipe", READS),
    ("look_at_old_project", READS),
    ("machine_of", READS),
    ("media_datasets", READS),
    ("model_weights", READS),
    ("models", READS),
    ("next_seed_group_run", RUNS),
    ("open_project", READS),
    ("open_project_cancellable", READS),
    ("preview_dataset", READS),
    ("reconnect_run", RUNS),
    ("reconnect_run_same_machine", RUNS),
    ("resume_run", RUNS),
    ("resume_run_on", RUNS),
    ("run_detail", READS),
    ("run_events", READS),
    ("run_graph", READS),
    ("run_marks", READS),
    ("run_seed_group", RUNS),
    ("run_use", READS),
    ("run_weights", READS),
    ("runs", READS),
    ("runs_among", READS),
    ("runs_until", READS),
    ("seed_group", READS),
    ("seed_groups", READS),
    (
        "serve_agent",
        "an agent writes proposals only through a call that asks `Core::writable`",
    ),
    ("spare_checkpoints", READS),
    ("start_offers", READS),
    ("start_run", RUNS),
    ("start_run_on", RUNS),
    ("survey_graph", READS),
    ("survey_graph_cancellable", READS),
    ("take_over_project", MAKES),
    ("trust_project", SETTINGS),
    ("try_out", READS),
    ("try_out_model", READS),
    ("unusable_datasets", READS),
    ("variant_changes", READS),
    ("variant_origin", READS),
    ("waiting_agent_proposals", READS),
    ("why_no_project", READS),
];

/// What the sources say about one method of `Core`.
#[derive(Default)]
struct Method {
    /// Whether it is public and is given a project or a folder.
    offered: bool,
    /// The methods it calls, by name.
    calls: BTreeSet<String>,
}

/// The name at the start of `text`.
fn name(text: &str) -> String {
    text.chars()
        .take_while(|letter| letter.is_alphanumeric() || *letter == '_')
        .collect()
}

/// Adds the methods of the blocks `impl Core` in `source`, which is written as `rustfmt` writes
/// it: a block and a method end with a brace at their own depth.
fn read(source: &str, methods: &mut BTreeMap<String, Method>) {
    let mut lines = source.lines();
    let mut before = "";
    while let Some(line) = lines.next() {
        let tests_only = before == "#[cfg(test)]";
        before = line;
        if line != "impl Core {" || tests_only {
            continue;
        }
        let mut method: Option<(String, String, Method)> = None;
        let mut in_signature = false;
        for line in lines.by_ref().take_while(|line| *line != "}") {
            if line.trim_start().starts_with("//") {
                continue;
            }
            let begins = [
                "    pub fn ",
                "    fn ",
                "    pub(crate) fn ",
                "    pub(super) fn ",
            ]
            .into_iter()
            .find_map(|start| line.strip_prefix(start));
            if let Some(rest) = begins {
                method = Some((name(rest), String::new(), Method::default()));
                in_signature = true;
            }
            let Some((called, signature, found)) = &mut method else {
                continue;
            };
            if in_signature {
                signature.push_str(line);
                in_signature = !line.ends_with('{');
                let given = signature.contains("Project") || signature.contains("&Path");
                found.offered = signature.starts_with("    pub fn ") && given;
            } else {
                // `self.name(`, also where the name stands on a line of its own.
                let calls = line.split('.').skip(1).filter(|part| {
                    let called = name(part);
                    !called.is_empty() && part[called.len()..].starts_with('(')
                });
                found.calls.extend(calls.map(name));
            }
            if line == "    }" {
                let found = std::mem::take(found);
                methods.insert(std::mem::take(called), found);
                method = None;
            }
        }
    }
}

fn read_folder(folder: &Path, methods: &mut BTreeMap<String, Method>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            read_folder(&path, methods);
        } else if path.extension().is_some_and(|ending| ending == "rs") {
            read(&fs::read_to_string(&path).unwrap(), methods);
        }
    }
}

/// The names of the methods that ask `writable`, themselves or through one they call.
fn asking(methods: &BTreeMap<String, Method>) -> BTreeSet<&str> {
    let mut asking = BTreeSet::from(["writable"]);
    loop {
        let before = asking.len();
        for (name, method) in methods {
            let mut calls = method.calls.iter();
            if calls.any(|call| asking.contains(call.as_str())) {
                asking.insert(name);
            }
        }
        if asking.len() == before {
            return asking;
        }
    }
}

/// The offered methods that do not ask.
fn without(methods: &BTreeMap<String, Method>) -> Vec<&str> {
    let asking = asking(methods);
    methods
        .iter()
        .filter(|(name, method)| method.offered && !asking.contains(name.as_str()))
        .map(|(name, _)| name.as_str())
        .collect()
}

#[test]
fn every_call_that_is_given_a_project_asks_before_it_writes_or_says_why_not() {
    let mut methods = BTreeMap::new();
    read_folder(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut methods,
    );
    let found = without(&methods);
    let listed: Vec<&str> = WITHOUT.iter().map(|(name, _)| *name).collect();
    let new: Vec<_> = found.iter().filter(|name| !listed.contains(name)).collect();
    assert!(
        new.is_empty(),
        "these methods of Core do not ask `Core::writable`; let them, or list them with the \
         reason if they write nothing into the project: {new:?}"
    );
    let gone: Vec<_> = listed.iter().filter(|name| !found.contains(name)).collect();
    assert!(
        gone.is_empty(),
        "these methods are listed and are gone or ask by now: {gone:?}"
    );
    // The reading of the sources finds what it should.
    for name in ["import_graph", "take_model", "export_run", "save_graph"] {
        assert!(
            methods.get(name).is_some_and(|method| method.offered),
            "{name}"
        );
    }
}

#[test]
fn a_method_that_writes_without_asking_is_found() {
    let source = "\
impl Core {
    pub fn asks(&self, project: &Project) -> Result<(), CoreError> {
        self.asks_in(project)
            .map_err(self.within(project))
    }

    fn asks_in(&self, project: &Project) -> Result<(), CoreError> {
        let (project, limits) = self.writable(project)?;
        Ok(())
    }

    /// This one only talks about `self.writable(project)`.
    pub fn writes(
        &self,
        project: &Project,
    ) -> Result<(), CoreError> {
        // self.writable(project)
        write_new(&project.folder)
    }

    pub fn version(&self) -> u32 {
        1
    }
}

#[cfg(test)]
impl Core {
    pub fn only_for_tests(&self, project: &Project) -> u32 {
        1
    }
}
";
    let mut methods = BTreeMap::new();
    read(source, &mut methods);
    assert_eq!(without(&methods), ["writes"]);
}
