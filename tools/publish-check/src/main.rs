//! `easylabs-publish-check`: checks the tree before it is published. See `--help`.

use easylabs_publish_check::allow::AllowList;
use easylabs_publish_check::rules::{self, Compiled};
use easylabs_publish_check::selection::System;
use easylabs_publish_check::{Context, Finding, Group, bundle, licences, selection, walk};
use std::path::PathBuf;

const USAGE: &str = "\
Checks the tree that would be published and lists everything that must be fixed or
excused first. Exit status 0 when nothing is found, 1 when something is, 2 on errors.

Usage: easylabs-publish-check [options]
       easylabs-publish-check bundle [options]   (see `bundle --help`)

Options:
  --root <folder>     The tree to check (default: the current folder).
  --git               Check only the files git tracks (default: every file on disk).
  --allow <file>      The allow-list (default: tools/publish-check/allow.txt in the tree).
  --deny <file>       A list of your own: names, addresses and patterns that must not
                      appear, and folders to leave out (see README.md). May be given more
                      than once; EASYLABS_PUBLISH_DENY may name one more file.
  --no-cargo          Skip the dependency rules (they run `cargo metadata` and `cargo tree`).
  --no-tree           Skip the rules about the whole tree (project licence, manifests,
                      notices); for a folder that is not the source tree, such as the
                      folder the licence bundle is written to.
  --write-notices     Rewrite the generated package list in THIRD-PARTY-NOTICES.md first.
  --quiet             Print only the counts.
  -h, --help          Print this text.

The folders target and .git at the top are not checked.";

struct Options {
    root: PathBuf,
    git: bool,
    allow: Option<PathBuf>,
    deny: Vec<PathBuf>,
    cargo: bool,
    tree: bool,
    write_notices: bool,
    quiet: bool,
}

fn parse() -> Result<Option<Options>, String> {
    let mut options = Options {
        root: PathBuf::from("."),
        git: false,
        allow: None,
        deny: Vec::new(),
        cargo: true,
        tree: true,
        write_notices: false,
        quiet: false,
    };
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let arg = arg.to_string_lossy().into_owned();
        let mut value = |name: &str| {
            args.next()
                .map(PathBuf::from)
                .ok_or_else(|| format!("the option {name} needs a value"))
        };
        match arg.as_str() {
            "--root" => options.root = value("--root")?,
            "--allow" => options.allow = Some(value("--allow")?),
            "--deny" => options.deny.push(value("--deny")?),
            "--git" => options.git = true,
            "--no-cargo" => options.cargo = false,
            "--no-tree" => options.tree = false,
            "--write-notices" => options.write_notices = true,
            "--quiet" => options.quiet = true,
            "-h" | "--help" => return Ok(None),
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    if let Some(file) = std::env::var_os("EASYLABS_PUBLISH_DENY").filter(|f| !f.is_empty()) {
        options.deny.push(PathBuf::from(file));
    }
    Ok(Some(options))
}

fn main() {
    let mut args = std::env::args_os().skip(1).peekable();
    if args.peek().is_some_and(|a| a == "bundle") {
        args.next();
        let args: Vec<String> = args.map(|a| a.to_string_lossy().into_owned()).collect();
        std::process::exit(bundle_main(&args));
    }
    let options = match parse() {
        Ok(Some(options)) => options,
        Ok(None) => {
            println!("{USAGE}");
            return;
        }
        Err(error) => {
            eprintln!("easylabs-publish-check: {error}\n\n{USAGE}");
            std::process::exit(2);
        }
    };
    match run(&options) {
        Ok(found) => std::process::exit(if found == 0 { 0 } else { 1 }),
        Err(error) => {
            eprintln!("easylabs-publish-check: {error}");
            std::process::exit(2);
        }
    }
}

fn run(options: &Options) -> Result<usize, String> {
    let root = &options.root;
    let mut context = Context::from_environment();
    if options.deny.is_empty() {
        eprintln!(
            "easylabs-publish-check: note: no list of your own given (--deny); names, addresses and patterns that only you know are not checked"
        );
    }
    for file in &options.deny {
        let text = std::fs::read_to_string(file)
            .map_err(|error| format!("the deny list {} cannot be read: {error}", file.display()))?;
        context.add_deny_list(&text)?;
    }
    let allow_path = options
        .allow
        .clone()
        .unwrap_or_else(|| root.join("tools/publish-check/allow.txt"));
    let allow = match std::fs::read_to_string(&allow_path) {
        Ok(text) => AllowList::parse(&text)?,
        Err(_) if options.allow.is_none() => AllowList::default(),
        Err(error) => {
            return Err(format!(
                "the allow-list {} cannot be read: {error}",
                allow_path.display()
            ));
        }
    };

    let files = if options.git {
        walk::files_from_git(root, &context.skipped_folders)?
    } else {
        walk::files_on_disk(root, &context.skipped_folders)
            .map_err(|error| format!("the tree {} cannot be read: {error}", root.display()))?
    };

    let compiled = Compiled::new(&context);
    let mut findings: Vec<Finding> = Vec::new();
    for file in &files {
        let full = root.join(file);
        let bytes =
            std::fs::read(&full).map_err(|error| format!("{file} cannot be read: {error}"))?;
        findings.extend(rules::check_name(file, bytes.len() as u64, &compiled));
        findings.extend(rules::check_content(file, &bytes, &compiled, &context));
    }
    if options.tree {
        findings.extend(rules::check_tree(root, &files));
    }
    let notices_text = std::fs::read_to_string(root.join("THIRD-PARTY-NOTICES.md")).ok();
    rules::excuse_listed_copyrights(&mut findings, notices_text.as_deref());

    let mut conditional = Vec::new();
    if options.cargo {
        let mut packages = licences::read_metadata(root)?;
        // The marks of the notices speak of the programs for Windows.
        licences::mark_shipped(&mut packages, &selection::shipped(root, System::Windows)?);
        let notices_path = root.join("THIRD-PARTY-NOTICES.md");
        let mut notices = std::fs::read_to_string(&notices_path).ok();
        if options.write_notices {
            let current = notices
                .as_deref()
                .ok_or("THIRD-PARTY-NOTICES.md is missing; --write-notices needs it")?;
            let updated = licences::replace_generated(current, &packages)
                .ok_or("THIRD-PARTY-NOTICES.md has no markers for the generated package list")?;
            let written = easylabs_ir::write_atomic(
                &notices_path,
                updated.as_bytes(),
                easylabs_ir::WriteOptions { overwrite: true },
            )
            .map_err(|error| format!("THIRD-PARTY-NOTICES.md cannot be written: {error}"))?;
            if let Some(left) = written.left_over {
                eprintln!(
                    "easylabs-publish-check: note: a temporary file stays next to it: {} ({})",
                    left.shown, left.reason
                );
            }
            eprintln!(
                "easylabs-publish-check: wrote the list of {} packages",
                packages.len()
            );
            notices = Some(updated);
        }
        findings.extend(licences::check(&packages, notices.as_deref()));
        conditional = licences::conditional(&packages);
    } else {
        eprintln!("easylabs-publish-check: note: dependency rules skipped (--no-cargo)");
    }

    findings.retain(|finding| !allow.excuses(finding));
    findings.sort_by(|a, b| {
        (a.rule.group(), &a.path, a.line, a.rule).cmp(&(b.rule.group(), &b.path, b.line, b.rule))
    });
    findings.dedup();

    for group in Group::ALL {
        let in_group: Vec<&Finding> = findings
            .iter()
            .filter(|f| f.rule.group() == group)
            .collect();
        if options.quiet {
            continue;
        }
        println!("== {} ({}) ==", group.title(), in_group.len());
        for finding in in_group {
            println!("{finding}");
        }
        println!();
    }
    println!("== Summary ==");
    println!("files checked: {}", files.len());
    for group in Group::ALL {
        let count = findings.iter().filter(|f| f.rule.group() == group).count();
        let mut by_rule: std::collections::BTreeMap<&str, usize> = Default::default();
        for finding in findings.iter().filter(|f| f.rule.group() == group) {
            *by_rule.entry(finding.rule.id()).or_default() += 1;
        }
        let detail = by_rule
            .iter()
            .map(|(rule, n)| format!("{rule} {n}"))
            .collect::<Vec<_>>()
            .join(", ");
        println!(
            "{}: {count}{}",
            group.title(),
            if detail.is_empty() {
                String::new()
            } else {
                format!(" ({detail})")
            }
        );
    }
    println!("total: {}", findings.len());
    for (package, condition) in &conditional {
        println!("note: {package} is under {condition}");
    }
    for entry in allow.unused() {
        eprintln!(
            "easylabs-publish-check: note: allow-list line {} excused nothing ({})",
            entry.line,
            entry.path.as_str()
        );
    }
    Ok(findings.len())
}

const BUNDLE_USAGE: &str = "\
Writes the licence bundle: one text file with the licence texts and notices of every
package, font and piece of code of others in the programs for one system, to be shipped
with them. Exit status 0 when the bundle is complete, 1 when something is open (the file is
written all the same), 2 on errors.

Usage: easylabs-publish-check bundle [options]

Options:
  --root <folder>     The workspace (default: the current folder).
  --out <file>        Where to write the bundle. Without it nothing is written.
  --for <system>      The system of the programs: windows (the default), linux or macos.
  --quiet             Print only the counts and what is open.
  -h, --help          Print this text.";

fn bundle_main(args: &[String]) -> i32 {
    let mut root = PathBuf::from(".");
    let mut out: Option<PathBuf> = None;
    let mut system = System::default();
    let mut quiet = false;
    let mut at = 0;
    while at < args.len() {
        match args[at].as_str() {
            "--root" | "--out" | "--for" if at + 1 >= args.len() => {
                eprintln!(
                    "easylabs-publish-check: the option {} needs a value\n\n{BUNDLE_USAGE}",
                    args[at]
                );
                return 2;
            }
            "--root" => {
                at += 1;
                root = PathBuf::from(&args[at]);
            }
            "--out" => {
                at += 1;
                out = Some(PathBuf::from(&args[at]));
            }
            "--for" => {
                at += 1;
                match System::called(&args[at]) {
                    Some(called) => system = called,
                    None => {
                        eprintln!(
                            "easylabs-publish-check: there are no programs for `{}`\n\n{BUNDLE_USAGE}",
                            args[at]
                        );
                        return 2;
                    }
                }
            }
            "--quiet" => quiet = true,
            "-h" | "--help" => {
                println!("{BUNDLE_USAGE}");
                return 0;
            }
            other => {
                eprintln!("easylabs-publish-check: unknown argument `{other}`\n\n{BUNDLE_USAGE}");
                return 2;
            }
        }
        at += 1;
    }
    let made = bundle::build(&root, system).and_then(|made| {
        let notices = std::fs::read_to_string(root.join("THIRD-PARTY-NOTICES.md"))
            .map_err(|error| format!("THIRD-PARTY-NOTICES.md cannot be read: {error}"))?;
        Ok((made, notices))
    });
    let (made, notices) = match made {
        Ok(made) => made,
        Err(error) => {
            eprintln!("easylabs-publish-check: {error}");
            return 2;
        }
    };
    let text = bundle::render(&made);
    let problems = bundle::problems(&made, Some(&notices));
    print_bundle_summary(&made, &text, quiet);
    if let Some(out) = &out {
        if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty())
            && let Err(error) = std::fs::create_dir_all(parent)
        {
            eprintln!("easylabs-publish-check: the folder of the bundle cannot be made: {error}");
            return 2;
        }
        // Through the one writer of the workspace: a reader never sees half a bundle, and an
        // older bundle stays whole when the new one cannot be written.
        match easylabs_ir::write_atomic(
            out,
            text.as_bytes(),
            easylabs_ir::WriteOptions { overwrite: true },
        ) {
            Ok(written) => {
                if let Some(left) = written.left_over {
                    eprintln!(
                        "easylabs-publish-check: note: a temporary file stays next to the bundle: {} ({})",
                        left.shown, left.reason
                    );
                }
            }
            Err(error) => {
                eprintln!("easylabs-publish-check: the bundle cannot be written: {error}");
                return 2;
            }
        }
        println!("wrote {} bytes", text.len());
    }
    println!("open: {}", problems.len());
    for problem in &problems {
        println!("  {problem}");
    }
    if problems.is_empty() { 0 } else { 1 }
}

fn print_bundle_summary(made: &bundle::Bundle, text: &str, quiet: bool) {
    use std::collections::BTreeMap;
    println!(
        "packages in the programs for {}: {} (of {} in Cargo.lock)",
        made.system.name(),
        made.entries.len(),
        made.lock_packages
    );
    println!("fonts: {}", made.fonts.len());
    println!("parts taken over: {}", made.taken_over.len());
    println!("licence texts: {}", made.texts.len());
    println!("size: {} bytes", text.len());
    let mut by_statement: BTreeMap<String, usize> = BTreeMap::new();
    for entry in &made.entries {
        *by_statement.entry(entry.package.stated()).or_default() += 1;
    }
    let mut by_count: Vec<(String, usize)> = by_statement.into_iter().collect();
    by_count.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let without_file: Vec<String> = made
        .entries
        .iter()
        .filter(|e| e.texts.iter().all(|t| t.file.is_none()))
        .map(|e| format!("{} {}", e.package.name, e.package.version))
        .collect();
    let added: Vec<String> = made
        .entries
        .iter()
        .filter(|e| {
            e.texts.iter().any(|t| t.file.is_none()) && e.texts.iter().any(|t| t.file.is_some())
        })
        .map(|e| {
            let kinds: Vec<&str> = e
                .texts
                .iter()
                .filter_map(|t| t.standard_for.as_deref())
                .collect();
            format!(
                "{} {} ({})",
                e.package.name,
                e.package.version,
                kinds.join(", ")
            )
        })
        .collect();
    let mpl: Vec<String> = made
        .entries
        .iter()
        .filter(|e| e.mpl)
        .map(|e| format!("{} {}", e.package.name, e.package.version))
        .collect();
    println!(
        "packages without a licence file of their own: {}",
        without_file.len()
    );
    println!(
        "packages with a licence file, but none for a licence they are under: {}",
        added.len()
    );
    println!("packages under MPL-2.0: {}", mpl.len());
    if quiet {
        return;
    }
    println!("per licence statement:");
    for (statement, count) in &by_count {
        println!("  {count:>4}  {statement}");
    }
    println!("without a licence file of their own (standard text added):");
    for item in &without_file {
        println!("  {item}");
    }
    println!("with a standard text added next to their own files:");
    for item in &added {
        println!("  {item}");
    }
    println!("under MPL-2.0 (with the address of their source):");
    for item in &mpl {
        println!("  {item}");
    }
    println!("standard texts:");
    for (index, text) in made.texts.iter().enumerate() {
        if let Some(from) = &text.taken_from {
            println!(
                "  [T{}] {}: {from}",
                index + 1,
                text.kinds.iter().copied().collect::<Vec<_>>().join(" + ")
            );
        }
    }
}
