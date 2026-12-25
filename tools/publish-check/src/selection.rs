//! Which packages of the lock file end up in the programs that are handed on.
//!
//! The programs are built for each [`System`] from the workspace packages in [`PROGRAMS`]. A
//! package belongs to them when cargo compiles it while building them:
//!
//! - every package compiled for the target, as `cargo tree` resolves it with the real
//!   features of that build (`-e normal,no-proc-macro --target <target>`),
//! - for macOS, every package compiled into the worker for Linux, which every package brings along
//!   for runs on another machine, and
//! - as a margin, every package that runs while building them: build-dependencies,
//!   procedural macros and everything those depend on. Their code does not run in the
//!   programs, but code they generate can end up there.
//!
//! The last part is read from `cargo tree --target all`, so that the result does not
//! depend on the computer that computes it: on another host the build-time packages would
//! be resolved for that host. Taking every platform there can only add packages.
//!
//! Test-only packages (dev-dependencies) and packages of other platforms are left out.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

/// A system the programs are handed on for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum System {
    /// Windows on x86_64.
    #[default]
    Windows,
    /// Linux on x86_64 with the C library glibc.
    Linux,
    /// macOS on Apple chips.
    Mac,
}

impl System {
    /// Every system the programs are handed on for.
    pub const ALL: [Self; 3] = [Self::Windows, Self::Linux, Self::Mac];

    /// Its name, as a sentence writes it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Windows => "Windows",
            Self::Linux => "Linux",
            Self::Mac => "macOS",
        }
    }

    /// The system the command line calls `name`: its name in small letters.
    pub fn called(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|system| system.name().to_lowercase() == name)
    }

    /// The platform cargo builds the programs for.
    pub fn target(self) -> &'static str {
        match self {
            Self::Windows => "x86_64-pc-windows-gnu",
            Self::Linux => "x86_64-unknown-linux-gnu",
            Self::Mac => "aarch64-apple-darwin",
        }
    }

    /// The programs in its package and the platform each is built for. The worker for Linux goes
    /// into every package. In that for Linux it is one of the programs; what it holds beyond those
    /// for Windows, the notices say by hand (section 2.6).
    fn builds(self) -> Vec<(&'static str, &'static [&'static str])> {
        let own = (self.target(), PROGRAMS);
        match self {
            Self::Windows | Self::Linux => vec![own],
            Self::Mac => vec![own, (Self::Linux.target(), FOR_OTHER_MACHINES)],
        }
    }

    /// The files of the programs, as a sentence names them.
    pub fn programs(self) -> &'static str {
        match self {
            Self::Windows => "easylabs.exe, easylabs-worker.exe and easylabs-gui.exe",
            Self::Linux | Self::Mac => "easylabs, easylabs-worker and easylabs-gui",
        }
    }
}

/// The workspace packages whose programs are handed on (see docs/building.md, release builds).
pub const PROGRAMS: &[&str] = &["easylabs-cli", "easylabs-worker", "easylabs-gui"];

/// The one of them that computes on other machines.
const FOR_OTHER_MACHINES: &[&str] = &["easylabs-worker"];

/// A package as `cargo tree` names it: name and version.
pub type Key = (String, String);

/// How a package depends on another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Edge {
    /// A normal dependency.
    Normal,
    /// A build-dependency (its code runs while building).
    Build,
}

/// The dependency graph of a `cargo tree` print-out (indented, `--charset ascii`, `-f {p}`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Graph {
    /// The packages at the top of the print-out.
    pub roots: Vec<Key>,
    /// Every dependency seen under a package, merged over all places it is printed.
    pub edges: BTreeMap<Key, BTreeSet<(Key, Edge)>>,
    /// The packages that are procedural macros.
    pub proc_macros: BTreeSet<Key>,
}

/// Runs cargo with `args` in `root` and returns its standard output.
pub fn cargo(root: &Path, args: &[&str]) -> Result<String, String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .current_dir(root)
        .args(args)
        .output()
        .map_err(|error| format!("cargo could not be started: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo {} failed: {}",
            args.first().copied().unwrap_or_default(),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn tree_args<'a>(programs: &[&'a str], extra: &[&'a str]) -> Vec<&'a str> {
    let mut args = vec![
        "tree",
        "--offline",
        "--locked",
        "--color",
        "never",
        "-f",
        "{p}",
    ];
    args.extend_from_slice(extra);
    for program in programs {
        args.push("-p");
        args.push(program);
    }
    args
}

/// Computes the packages of the programs in [`PROGRAMS`] for `system` by running `cargo tree`
/// for each platform they are built for and once for all platforms. The result holds workspace
/// packages too; the caller keeps those of the lock file.
pub fn shipped(root: &Path, system: System) -> Result<BTreeSet<Key>, String> {
    let mut compiled = BTreeSet::new();
    for (target, programs) in system.builds() {
        let args = tree_args(
            programs,
            &[
                "--target",
                target,
                "-e",
                "normal,no-proc-macro",
                "--prefix",
                "none",
            ],
        );
        let found = parse_flat(&cargo(root, &args)?);
        if found.is_empty() {
            return Err(format!("cargo tree listed no package for {target}"));
        }
        compiled.extend(found);
    }
    let all = cargo(
        root,
        &tree_args(
            PROGRAMS,
            &["--target", "all", "-e", "no-dev", "--charset", "ascii"],
        ),
    )?;
    Ok(select(&compiled, &parse_graph(&all)))
}

/// Reads `name vVERSION ...` from the start of a `cargo tree` line.
fn key_of(text: &str) -> Option<(Key, bool)> {
    let mut words = text.split_whitespace();
    let name = words.next()?;
    let version = words.next()?.strip_prefix('v')?;
    if !version.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let proc_macro = text.contains("(proc-macro)");
    Some(((name.to_string(), version.to_string()), proc_macro))
}

/// The packages of a `cargo tree --prefix none` print-out.
pub fn parse_flat(text: &str) -> BTreeSet<Key> {
    text.lines()
        .filter_map(|line| key_of(line.trim()).map(|(key, _)| key))
        .collect()
}

/// Reads the graph of an indented `cargo tree` print-out with `--charset ascii`.
pub fn parse_graph(text: &str) -> Graph {
    let mut graph = Graph::default();
    // The package at each depth on the way down, and the kind of the section each depth
    // is in ("[build-dependencies]" switches it until the parent changes).
    let mut stack: Vec<Key> = Vec::new();
    let mut kinds: Vec<Edge> = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            stack.clear();
            kinds.clear();
            continue;
        }
        let mut at = 0;
        while line[at..].starts_with("|   ") || line[at..].starts_with("    ") {
            at += 4;
        }
        let rest = &line[at..];
        let connector = rest.starts_with("|-- ") || rest.starts_with("`-- ");
        let header = rest.strip_prefix('[');
        let depth = if connector || header.is_some() {
            at / 4 + 1
        } else if at == 0 {
            0
        } else {
            continue;
        };
        if let Some(header) = header {
            // A section header: the following lines at `depth` are of this kind.
            let kind = if header.starts_with("build-dependencies") {
                Edge::Build
            } else {
                Edge::Normal
            };
            kinds.truncate(depth);
            kinds.resize(depth, Edge::Normal);
            kinds.push(kind);
            continue;
        }
        let text = if depth == 0 { rest } else { &rest[4..] };
        let Some((key, proc_macro)) = key_of(text) else {
            continue;
        };
        if proc_macro {
            graph.proc_macros.insert(key.clone());
        }
        stack.truncate(depth);
        if depth == 0 {
            graph.roots.push(key.clone());
            kinds.clear();
        } else {
            let Some(parent) = stack.last() else {
                continue;
            };
            let kind = kinds.get(depth).copied().unwrap_or(Edge::Normal);
            graph
                .edges
                .entry(parent.clone())
                .or_default()
                .insert((key.clone(), kind));
            // A new package at this depth starts a fresh set of sections below it.
            kinds.truncate(depth + 1);
        }
        if kinds.len() <= depth {
            kinds.resize(depth + 1, Edge::Normal);
        }
        stack.push(key);
    }
    graph
}

/// Combines the packages compiled for the target with everything that runs while building
/// them. `compiled` is the target print-out, `graph` the print-out for every platform.
pub fn select(compiled: &BTreeSet<Key>, graph: &Graph) -> BTreeSet<Key> {
    let mut out: BTreeSet<Key> = compiled.clone();
    // (package, reached while building) - a package can be both.
    let mut seen: BTreeSet<(Key, bool)> = BTreeSet::new();
    let mut todo: Vec<(Key, bool)> = graph.roots.iter().map(|k| (k.clone(), false)).collect();
    while let Some((key, host)) = todo.pop() {
        if !seen.insert((key.clone(), host)) {
            continue;
        }
        if host {
            out.insert(key.clone());
        }
        let Some(children) = graph.edges.get(&key) else {
            continue;
        };
        for (child, edge) in children {
            let next = if host || *edge == Edge::Build || graph.proc_macros.contains(child) {
                Some(true)
            } else if compiled.contains(child) {
                Some(false)
            } else {
                // A dependency for another platform.
                None
            };
            if let Some(next) = next {
                todo.push((child.clone(), next));
            }
        }
    }
    out
}
