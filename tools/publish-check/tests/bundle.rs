//! Tests of the package selection and of the licence bundle: with made-up inputs, and with
//! the real workspace (its lock file, the package sources in the cargo cache, its fonts and
//! notices).

use easylabs_publish_check::bundle::{
    self, Bundle, FontFolder, Inputs, LicenceFile, ProblemKind, Source,
};
use easylabs_publish_check::licences::{self, Package};
use easylabs_publish_check::rules::{self, Compiled};
use easylabs_publish_check::selection::{self, Edge, System};
use easylabs_publish_check::{Context, Group};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

// Fragments with the phrases the recognition looks for; not licence texts.
const MIT_LIKE: &str = "Permission is hereby granted, free of charge, to any person.\n\
    The above copyright notice and this permission notice shall be included in all copies.\n";
const APACHE_LIKE: &str = "Apache License\nVersion 2.0, January 2004\n\
    TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION\n2. Grant of Copyright License.\n";

fn key(name: &str, version: &str) -> (String, String) {
    (name.to_string(), version.to_string())
}

fn source(name: &str, license: Option<&str>, shipped: bool, files: &[(&str, &str)]) -> Source {
    Source {
        package: Package {
            name: name.into(),
            version: "1.0.0".into(),
            license: license.map(str::to_string),
            license_file: None,
            shipped,
        },
        origin: "registry+https://github.com/rust-lang/crates.io-index".into(),
        repository: Some(format!("https://example.com/{name}")),
        authors: vec![format!("{name} authors")],
        files: files
            .iter()
            .map(|(path, text)| LicenceFile {
                path: path.to_string(),
                bytes: text.as_bytes().to_vec(),
            })
            .collect(),
    }
}

/// A small, complete set of inputs.
fn inputs() -> Inputs {
    Inputs {
        system: System::Windows,
        own_licence: format!(
            "MIT License\n\nCopyright (c) 2026 The EasyLabs authors\n\n{MIT_LIKE}"
        ),
        packages: vec![
            source(
                "alpha",
                Some("MIT OR Apache-2.0"),
                true,
                &[
                    ("LICENSE-APACHE", APACHE_LIKE),
                    (
                        "LICENSE-MIT",
                        &format!("Copyright (c) 2020 Alpha\n\n{MIT_LIKE}"),
                    ),
                ],
            ),
            source("beta", Some("MIT"), true, &[]),
            source("gamma", Some("MIT"), false, &[("LICENSE", MIT_LIKE)]),
            source("delta", Some("MPL-2.0"), false, &[]),
        ],
        crates: BTreeSet::from(["easylabs-x".to_string()]),
        fonts: vec![FontFolder {
            folder: "assets/fonts/sans".into(),
            fonts: vec!["Sans-Regular.ttf".into()],
            files: vec![LicenceFile {
                path: "OFL.txt".into(),
                bytes: b"SIL OPEN FONT LICENSE Version 1.1\n".to_vec(),
            }],
            notice: Some([
                "Sans".into(),
                "1.0".into(),
                "https://example.com/sans".into(),
                "Copyright 2020 Sans".into(),
            ]),
        }],
        taken_over: vec![
            ("easylabs-x".into(), "Tables of somebody.\n".into()),
            ("easylabs-not-shipped".into(), "Other tables.\n".into()),
        ],
    }
}

/// The notices text whose generated list matches `inputs`.
fn notices_for(inputs: &Inputs) -> String {
    let packages: Vec<Package> = inputs.packages.iter().map(|s| s.package.clone()).collect();
    let empty = format!(
        "# Notices\n\n{}\n{}\n",
        licences::BEGIN_MARKER,
        licences::END_MARKER
    );
    licences::replace_generated(&empty, &packages).unwrap()
}

fn kinds(bundle: &Bundle, notices: &str) -> Vec<ProblemKind> {
    bundle::problems(bundle, Some(notices))
        .into_iter()
        .map(|p| p.kind)
        .collect()
}

#[test]
fn complete_inputs_give_a_complete_bundle() {
    let inputs = inputs();
    let made = bundle::assemble(&inputs);
    assert_eq!(bundle::problems(&made, Some(&notices_for(&inputs))), vec![]);
    let names: Vec<&str> = made
        .entries
        .iter()
        .map(|e| e.package.name.as_str())
        .collect();
    assert_eq!(names, ["alpha", "beta"], "only shipped packages");
    // beta has no file: the generic MIT text of gamma stands in, marked as such.
    let beta = &made.entries[1];
    assert_eq!(beta.texts.len(), 1);
    assert_eq!(beta.texts[0].standard_for.as_deref(), Some("MIT"));
    assert_eq!(beta.authors, ["beta authors"]);
    let text = &made.texts[beta.texts[0].text];
    assert_eq!(text.body, MIT_LIKE);
    assert_eq!(
        text.taken_from.as_deref(),
        Some("gamma 1.0.0, file LICENSE")
    );
    // alpha keeps both of its own texts and gets nothing added.
    assert_eq!(made.entries[0].texts.len(), 2);
    assert!(made.entries[0].texts.iter().all(|t| t.file.is_some()));
    assert!(made.entries[0].authors.is_empty());
    // Only the taken-over part of a crate of the programs is carried.
    assert_eq!(
        made.taken_over,
        [(
            "easylabs-x".to_string(),
            "Tables of somebody.\n".to_string()
        )]
    );

    let rendered = bundle::render(&made);
    assert!(rendered.contains("4.2 beta 1.0.0\n"));
    assert!(
        rendered.contains("standard text of MIT (the package contains no text of this licence)")
    );
    assert!(rendered.contains("Source code: https://crates.io/crates/alpha/1.0.0\n"));
    assert!(rendered.contains("Tables of somebody."));
    assert!(!rendered.contains("Other tables."));
    assert!(rendered.contains("[T1] OFL-1.1\n"));
}

#[test]
fn red_when_a_package_lands_without_a_licence_text() {
    let mut inputs = inputs();
    // No package offers a generic MIT text any more, and beta has none of its own.
    inputs.packages.retain(|s| s.package.name != "gamma");
    let notices = notices_for(&inputs);
    let found = kinds(&bundle::assemble(&inputs), &notices);
    assert!(found.contains(&ProblemKind::NoText), "{found:?}");
    assert!(found.contains(&ProblemKind::TextMissing), "{found:?}");

    // A font folder without its licence file is red as well.
    let mut inputs = self::inputs();
    inputs.fonts[0].files.clear();
    let found = kinds(&bundle::assemble(&inputs), &notices_for(&inputs));
    assert_eq!(found, [ProblemKind::NoText]);
}

#[test]
fn red_when_a_licence_is_not_on_the_list() {
    for statement in [
        Some("GPL-3.0-only"),
        Some("MIT AND LicenseRef-Proprietary"),
        Some("MIT OR"),
        None,
    ] {
        let mut inputs = inputs();
        inputs.packages[0].package.license = statement.map(str::to_string);
        let found = kinds(&bundle::assemble(&inputs), &notices_for(&inputs));
        assert!(
            found.contains(&ProblemKind::NotAccepted),
            "{statement:?}: {found:?}"
        );
    }
    // A licence on the list is fine, also in older spellings.
    let mut inputs = inputs();
    inputs.packages[0].package.license = Some("MIT/Apache-2.0".into());
    assert_eq!(kinds(&bundle::assemble(&inputs), &notices_for(&inputs)), []);
}

#[test]
fn red_when_the_notices_name_other_packages() {
    let inputs = inputs();
    let made = bundle::assemble(&inputs);
    let notices = notices_for(&inputs);

    // A package of the bundle marked as not shipped, and one not shipped marked as shipped.
    let flipped = notices
        .replace(
            "| beta | 1.0.0 | MIT | yes |",
            "| beta | 1.0.0 | MIT | no |",
        )
        .replace(
            "| gamma | 1.0.0 | MIT | no |",
            "| gamma | 1.0.0 | MIT | yes |",
        );
    assert_ne!(flipped, notices);
    let found = bundle::problems(&made, Some(&flipped));
    let subjects: Vec<&str> = found.iter().map(|p| p.subject.as_str()).collect();
    assert_eq!(subjects, ["beta 1.0.0", "gamma 1.0.0"], "{found:?}");
    assert!(found.iter().all(|p| p.kind == ProblemKind::NoticesDiffer));

    // A row without the column, and a list without the package at all.
    let old_style = notices.replace(
        "| alpha | 1.0.0 | MIT OR Apache-2.0 | yes |",
        "| alpha | 1.0.0 | MIT OR Apache-2.0 |",
    );
    assert!(kinds(&made, &old_style).contains(&ProblemKind::NoticesDiffer));
    let missing: String = notices
        .lines()
        .filter(|l| !l.starts_with("| alpha |"))
        .map(|l| format!("{l}\n"))
        .collect();
    assert_eq!(kinds(&made, &missing), [ProblemKind::NoticesDiffer]);
    assert_eq!(
        kinds(&made, "# Notices without the list\n"),
        [ProblemKind::NoticesDiffer]
    );
}

#[test]
fn a_bundle_names_the_programs_of_its_own_system() {
    let head = |system: System| {
        let text = bundle::render(&bundle::assemble(&Inputs { system, ..inputs() }));
        text.lines().take(10).collect::<Vec<_>>().join("\n")
    };
    let windows = head(System::Windows);
    assert!(windows.contains("programs for Windows"), "{windows}");
    assert!(windows.contains("easylabs-gui.exe"), "{windows}");
    assert!(windows.contains("x86_64-pc-windows-gnu"), "{windows}");
    let linux = head(System::Linux);
    assert!(linux.contains("programs for Linux"), "{linux}");
    assert!(
        linux.contains("easylabs-gui") && !linux.contains(".exe"),
        "{linux}"
    );
    assert!(linux.contains("x86_64-unknown-linux-gnu"), "{linux}");
    let mac = head(System::Mac);
    assert!(mac.contains("programs for macOS"), "{mac}");
    assert!(
        mac.contains("easylabs-gui") && !mac.contains(".exe"),
        "{mac}"
    );
    assert!(mac.contains("aarch64-apple-darwin"), "{mac}");
}

/// The last column of the notices speaks of the Windows programs only.
#[test]
fn a_bundle_for_linux_holds_other_packages_but_none_the_notices_do_not_know() {
    let notices = notices_for(&inputs());
    let mut linux = Inputs {
        system: System::Linux,
        ..inputs()
    };
    let gamma = &mut linux.packages[2].package;
    assert!(
        !gamma.shipped,
        "the notices mark it as no part of the Windows programs"
    );
    gamma.shipped = true;
    linux.packages[0].package.shipped = false;
    let made = bundle::assemble(&linux);
    assert_eq!(bundle::problems(&made, Some(&notices)), vec![]);

    linux.packages[2].package.version = "1.0.1".into();
    let made = bundle::assemble(&linux);
    let found = bundle::problems(&made, Some(&notices));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, ProblemKind::NoticesDiffer);
    assert_eq!(found[0].subject, "gamma 1.0.1");
}

#[test]
fn a_system_is_called_by_its_name() {
    for system in System::ALL {
        assert_eq!(System::called(&system.name().to_lowercase()), Some(system));
    }
    assert_eq!(System::called("plan9"), None);
}

#[test]
fn a_package_with_a_text_for_only_part_of_its_licence_gets_the_rest() {
    let mut inputs = inputs();
    inputs.packages[0].package.license = Some("MIT AND Apache-2.0".into());
    inputs.packages[0]
        .files
        .retain(|f| f.path == "LICENSE-APACHE");
    let made = bundle::assemble(&inputs);
    let added: Vec<Option<&str>> = made.entries[0]
        .texts
        .iter()
        .map(|t| t.standard_for.as_deref())
        .collect();
    assert_eq!(added, [None, Some("MIT")]);

    // With a choice, the alternative the package has texts for is taken: nothing added.
    inputs.packages[0].package.license = Some("MIT OR Apache-2.0".into());
    let made = bundle::assemble(&inputs);
    assert!(
        made.entries[0]
            .texts
            .iter()
            .all(|t| t.standard_for.is_none())
    );
}

#[test]
fn mpl_packages_say_where_their_source_is() {
    let mut inputs = inputs();
    inputs.packages[3].package.shipped = true;
    inputs.packages[3].files = vec![LicenceFile {
        path: "LICENSE".into(),
        bytes: b"Mozilla Public License Version 2.0\nExhibit A - Source Code Form License Notice\n"
            .to_vec(),
    }];
    let made = bundle::assemble(&inputs);
    let delta = made
        .entries
        .iter()
        .find(|e| e.package.name == "delta")
        .unwrap();
    assert!(delta.mpl);
    let rendered = bundle::render(&made);
    assert!(
        rendered
            .contains("is available at https://static.crates.io/crates/delta/delta-1.0.0.crate")
    );
    assert!(bundle::render(&made).matches("MPL-2.0:").count() == 1);
}

#[test]
fn texts_are_shared_normalised_and_the_output_repeats() {
    let mut inputs = inputs();
    // The same text with Windows line ends and a byte order mark is the same text.
    let crlf = format!("\u{feff}{}", MIT_LIKE.replace('\n', "\r\n"));
    inputs
        .packages
        .push(source("epsilon", Some("MIT"), true, &[("LICENSE", &crlf)]));
    let made = bundle::assemble(&inputs);
    let epsilon = made
        .entries
        .iter()
        .find(|e| e.package.name == "epsilon")
        .unwrap();
    let beta = made
        .entries
        .iter()
        .find(|e| e.package.name == "beta")
        .unwrap();
    assert_eq!(epsilon.texts[0].text, beta.texts[0].text);
    assert_eq!(
        bundle::render(&made),
        bundle::render(&bundle::assemble(&inputs))
    );

    // A file that is not UTF-8 is shown, and reported.
    inputs.packages[0].files[0].bytes = vec![b'a', 0xff, b'b'];
    let made = bundle::assemble(&inputs);
    assert!(kinds(&made, &notices_for(&inputs)).contains(&ProblemKind::NotText));
}

#[test]
fn standard_texts_are_generic_and_the_most_common() {
    let with_holder = format!("Copyright (c) 2019 Somebody\n\n{MIT_LIKE}");
    let other_generic = format!("MIT License\n\n{MIT_LIKE}");
    let packages = vec![
        source("a", Some("MIT"), false, &[("LICENSE", &with_holder)]),
        source("b", Some("MIT"), false, &[("LICENSE", &other_generic)]),
        source("c", Some("MIT"), false, &[("LICENSE-MIT", MIT_LIKE)]),
        source("d", Some("MIT"), false, &[("LICENSE", MIT_LIKE)]),
        // Two licences in one file, and a file in a subfolder: neither is a standard text.
        source(
            "e",
            Some("MIT"),
            false,
            &[("LICENSE", &format!("{MIT_LIKE}{APACHE_LIKE}"))],
        ),
        source(
            "f",
            Some("Apache-2.0"),
            false,
            &[("vendor/LICENSE", APACHE_LIKE)],
        ),
    ];
    let found = bundle::standard_texts(&packages);
    assert_eq!(found.keys().copied().collect::<Vec<_>>(), ["MIT"]);
    let (text, from, file) = &found["MIT"];
    assert_eq!(text, MIT_LIKE);
    assert_eq!((from.as_str(), file.as_str()), ("c 1.0.0", "LICENSE-MIT"));

    assert!(
        bundle::is_generic(APACHE_LIKE),
        "section numbers are no years"
    );
    assert!(bundle::is_generic(
        "Copyright [yyyy] [name of copyright owner]\n"
    ));
    assert!(!bundle::is_generic("Copyright 2014-2020 Somebody\n"));
    assert!(!bundle::is_generic("\u{a9} 2003 Somebody\n"));
}

#[test]
fn recognised_licences() {
    let set = |items: &[&'static str]| items.iter().copied().collect::<BTreeSet<_>>();
    assert_eq!(bundle::classify(MIT_LIKE), set(&["MIT"]));
    assert_eq!(bundle::classify(APACHE_LIKE), set(&["Apache-2.0"]));
    assert_eq!(
        bundle::classify(&format!("{MIT_LIKE}\n{APACHE_LIKE}")),
        set(&["Apache-2.0", "MIT"])
    );
    // A short notice that only points to the licence is not its text.
    assert_eq!(
        bundle::classify("Licensed under the Apache License, Version 2.0 (the \"License\")."),
        set(&[])
    );
    // A licence that names the GNU licences is not one of them.
    assert_eq!(
        bundle::classify(
            "Mozilla Public License Version 2.0\n\"Secondary License\" means the GNU General Public License.\nExhibit A - Source Code Form License Notice\n"
        ),
        set(&["MPL-2.0"])
    );
    assert_eq!(
        bundle::classify(
            "Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted."
        ),
        set(&["0BSD"])
    );
    // The MIT variant that keeps "the next paragraph" with the notice.
    assert_eq!(
        bundle::classify(
            "Permission is hereby granted, free of charge, to any person.\nThe above copyright notice and this permission notice (including the next paragraph) shall be included in all copies.\n"
        ),
        set(&["MIT"])
    );
    // The Boost licence grants "free of charge" too, but is not MIT-0.
    assert_eq!(
        bundle::classify(
            "Boost Software License - Version 1.0\nPermission is hereby granted, free of charge, to any person.\nTHE SOFTWARE IS PROVIDED \"AS IS\".\n"
        ),
        set(&["BSL-1.0"])
    );
    // The GPL names the Lesser GPL in its preamble; its title comes first.
    let preamble =
        "Everyone is permitted to copy and distribute verbatim copies of this license document.";
    assert_eq!(
        bundle::classify(&format!(
            "GNU GENERAL PUBLIC LICENSE\n{preamble}\nsome software is covered by the GNU Lesser General Public License instead.\n"
        )),
        set(&["GPL"])
    );
    assert_eq!(
        bundle::classify(&format!(
            "GNU LESSER GENERAL PUBLIC LICENSE\n{preamble}\nIt is a supplement of the GNU General Public License.\n"
        )),
        set(&["LGPL"])
    );
}

#[test]
fn licence_file_names() {
    for name in [
        "LICENSE",
        "LICENSE-MIT",
        "license-apache-2.0",
        "LICENCE.md",
        "COPYING",
        "NOTICE",
        "NOTICES.md",
        "UNLICENSE",
        "COPYRIGHT",
        "OFL.txt",
        "UFL.txt",
        "emoji-icon-font-mit-license.txt",
    ] {
        assert!(bundle::is_licence_name(name), "{name}");
    }
    for name in [
        "license.rs",
        "README.md",
        "roofline.rs",
        "libwinapi_oemlicense.a",
        "Cargo.toml",
        "licenses.json",
    ] {
        assert!(!bundle::is_licence_name(name), "{name}");
    }
}

#[test]
fn licence_files_are_found_in_every_folder() {
    let dir = std::env::temp_dir().join(format!("licence-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("fonts")).unwrap();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    for (path, text) in [
        ("LICENSE-MIT", "m"),
        ("README.md", "r"),
        ("fonts/Hack.ttf", "font"),
        ("fonts/Hack.txt", "notice of the font"),
        ("fonts/other.txt", "not a notice"),
        ("src/license.rs", "code"),
        ("src/COPYING", "c"),
    ] {
        std::fs::write(dir.join(path), text).unwrap();
    }
    let paths = |deep| -> Vec<String> {
        bundle::licence_files(&dir, deep)
            .unwrap()
            .into_iter()
            .map(|f| f.path)
            .collect()
    };
    assert_eq!(
        paths(true),
        ["LICENSE-MIT", "fonts/Hack.txt", "src/COPYING"]
    );
    assert_eq!(paths(false), ["LICENSE-MIT"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn notices_parts_and_font_rows() {
    let notices = "\
| Typeface | Release | Upstream | Copyright | Licence file |
|---|---|---|---|---|
| Sans | v1 | https://example.com/sans | Copyright 2020 Sans | `assets/fonts/sans/OFL.txt` |

<!-- licence-bundle: begin easylabs-x -->
Tables.
<!-- licence-bundle: end -->
";
    let rows = bundle::font_rows(notices);
    assert_eq!(rows["assets/fonts/sans"][0], "Sans");
    assert_eq!(rows["assets/fonts/sans"][3], "Copyright 2020 Sans");
    assert_eq!(
        bundle::taken_over_parts(notices).unwrap(),
        [("easylabs-x".to_string(), "Tables.\n".to_string())]
    );
    assert!(bundle::taken_over_parts("<!-- licence-bundle: begin x -->\nno end\n").is_err());
    assert!(bundle::taken_over_parts("<!-- licence-bundle: end -->\n").is_err());
}

#[test]
fn the_selection_follows_build_and_macro_dependencies() {
    // `cargo tree --target all -e no-dev --charset ascii -f {p}` for two programs.
    let all = "\
app v0.1.0 (/work/app)
|-- lib v1.0.0
|   |-- winonly v1.0.0
|   |-- unixonly v1.0.0
|   `-- derive v1.0.0 (proc-macro)
|       `-- syn v2.0.0
|   [build-dependencies]
|   `-- cc v1.0.0
|       `-- jobserver v1.0.0
|           `-- libc v0.2.0
`-- lib2 v1.0.0
[build-dependencies]
`-- gen v1.0.0
    `-- data v1.0.0

tool v0.1.0 (/work/tool)
`-- lib v1.0.0 (*)
";
    let graph = selection::parse_graph(all);
    assert_eq!(graph.roots, [key("app", "0.1.0"), key("tool", "0.1.0")]);
    assert!(graph.proc_macros.contains(&key("derive", "1.0.0")));
    assert!(graph.edges[&key("lib", "1.0.0")].contains(&(key("cc", "1.0.0"), Edge::Build)));
    assert!(graph.edges[&key("lib", "1.0.0")].contains(&(key("winonly", "1.0.0"), Edge::Normal)));
    assert!(graph.edges[&key("app", "0.1.0")].contains(&(key("gen", "1.0.0"), Edge::Build)));
    assert!(graph.edges[&key("app", "0.1.0")].contains(&(key("lib2", "1.0.0"), Edge::Normal)));

    // `cargo tree --target <windows> -e normal,no-proc-macro --prefix none -f {p}`.
    let compiled = selection::parse_flat(
        "app v0.1.0 (/work/app)\nlib v1.0.0\nwinonly v1.0.0\nlib2 v1.0.0\ntool v0.1.0 (/work/tool)\nlib v1.0.0 (*)\n",
    );
    let selected: Vec<String> = selection::select(&compiled, &graph)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    // Not `unixonly` (another platform); everything below a build-dependency or macro, on
    // every platform.
    assert_eq!(
        selected,
        [
            "app",
            "cc",
            "data",
            "derive",
            "gen",
            "jobserver",
            "lib",
            "lib2",
            "libc",
            "syn",
            "tool",
            "winonly"
        ]
    );
}

#[test]
fn the_notices_list_says_which_packages_are_shipped() {
    let mut packages: Vec<Package> = inputs().packages.into_iter().map(|s| s.package).collect();
    let notices = notices_for(&Inputs {
        packages: inputs().packages,
        ..Inputs::default()
    });
    assert!(licences::check(&packages, Some(&notices)).is_empty());
    let rows = licences::listed_rows(&notices).unwrap();
    assert_eq!(rows.len(), 4, "the counts below the list are not rows");
    assert_eq!(rows[&key("alpha", "1.0.0")].shipped, Some(true));
    assert_eq!(rows[&key("gamma", "1.0.0")].shipped, Some(false));
    packages[2].shipped = true;
    let found = licences::check(&packages, Some(&notices));
    assert_eq!(found.len(), 1);
    assert!(
        found[0].message.contains("gamma 1.0.0"),
        "{}",
        found[0].message
    );
}

// The real workspace.

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

/// The inputs of the real workspace, read once for all tests below.
fn real_inputs() -> &'static Inputs {
    static INPUTS: OnceLock<Inputs> = OnceLock::new();
    INPUTS.get_or_init(|| {
        bundle::read_inputs(&workspace(), System::Windows).expect("the inputs can be read")
    })
}

fn real_notices() -> String {
    std::fs::read_to_string(workspace().join("THIRD-PARTY-NOTICES.md")).unwrap()
}

#[test]
fn the_bundle_of_the_workspace_is_complete() {
    let made = bundle::assemble(real_inputs());
    let problems = bundle::problems(&made, Some(&real_notices()));
    let listed: Vec<String> = problems.iter().map(ToString::to_string).collect();
    assert!(problems.is_empty(), "open:\n{}", listed.join("\n"));
    assert!(!made.entries.is_empty());
    assert!(made.entries.iter().all(|e| !e.texts.is_empty()));
    let fonts: Vec<&str> = made
        .fonts
        .iter()
        .map(|f| f.folder.folder.as_str())
        .collect();
    assert_eq!(fonts, ["assets/fonts/inter", "assets/fonts/jetbrains-mono"]);
}

/// The encrypted connections go through OpenSSL on Linux and through SChannel on Windows. The
/// programs for Linux hold OpenSSL itself, so its notice and its licence come with them.
#[test]
fn the_bundle_of_the_workspace_for_linux_is_complete_and_its_own() {
    let made = bundle::build(&workspace(), System::Linux).unwrap();
    let problems = bundle::problems(&made, Some(&real_notices()));
    let listed: Vec<String> = problems.iter().map(ToString::to_string).collect();
    assert!(problems.is_empty(), "open:\n{}", listed.join("\n"));
    assert!(made.entries.iter().all(|e| !e.texts.is_empty()));
    let has = |made: &Bundle, name: &str| made.entries.iter().any(|e| e.package.name == name);
    let windows = bundle::assemble(real_inputs());
    assert!(has(&made, "openssl") && !has(&made, "schannel"));
    assert!(has(&windows, "schannel") && !has(&windows, "openssl"));
    let notice = "Copyright (c) 1998-2022 The OpenSSL Project";
    assert!(
        made.taken_over
            .iter()
            .any(|(_, text)| text.contains(notice))
    );
    assert!(
        made.texts
            .iter()
            .any(|text| text.kinds.contains("Apache-2.0"))
    );
}

/// On macOS the window draws with Metal, and the encrypted connections go through the system. The
/// package also holds the worker for Linux, which draws on nothing of that: it computes with
/// Vulkan.
#[test]
fn the_bundle_of_the_workspace_for_macos_holds_its_programs_and_the_worker_for_linux() {
    let made = bundle::build(&workspace(), System::Mac).unwrap();
    let problems = bundle::problems(&made, Some(&real_notices()));
    let listed: Vec<String> = problems.iter().map(ToString::to_string).collect();
    assert!(problems.is_empty(), "open:\n{}", listed.join("\n"));
    assert!(made.entries.iter().all(|e| !e.texts.is_empty()));
    let has = |name: &str| made.entries.iter().any(|e| e.package.name == name);
    assert!(has("objc2-metal") && has("security-framework"));
    assert!(has("ash"), "the worker for Linux computes with Vulkan");
    assert!(!has("schannel") && !has("openssl"));
}

#[test]
fn the_bundle_of_the_workspace_repeats_and_holds_no_local_paths() {
    let first = bundle::render(&bundle::assemble(real_inputs()));
    let again = bundle::render(&bundle::build(&workspace(), System::Windows).unwrap());
    assert!(first == again, "two runs on the same lock file differ");

    let root = std::fs::canonicalize(workspace()).unwrap();
    let mut local: Vec<String> = vec![
        root.display().to_string(),
        "registry/src".into(),
        "registry\\src".into(),
    ];
    for name in ["CARGO_HOME", "RUSTUP_HOME", "USERPROFILE", "HOME"] {
        if let Some(value) = std::env::var_os(name).filter(|v| v.len() > 3) {
            local.push(value.to_string_lossy().into_owned());
        }
    }
    for path in &local {
        let plain = path.trim_start_matches(r"\\?\");
        assert!(!first.contains(plain), "the bundle holds a local path");
    }
    // The checks for traces of a person or machine of the publication check.
    let context = Context::from_environment();
    let compiled = Compiled::new(&context);
    let traces: Vec<String> = rules::check_content(
        "THIRD-PARTY-LICENSES.txt",
        first.as_bytes(),
        &compiled,
        &context,
    )
    .into_iter()
    .filter(|f| f.rule.group() == Group::Traces && f.rule.id() != "email")
    .map(|f| f.to_string())
    .collect();
    assert!(traces.is_empty(), "{}", traces.join("\n"));
}

#[test]
fn removing_the_texts_of_a_real_package_turns_the_check_red() {
    let mut inputs = real_inputs().clone();
    // A package under MPL-2.0 with no file of its own: its text comes from another package.
    // Without any MPL-2.0 text in the lock file it lands without a text.
    for source in &mut inputs.packages {
        source
            .files
            .retain(|f| !bundle::classify(&String::from_utf8_lossy(&f.bytes)).contains("MPL-2.0"));
    }
    let found = bundle::problems(&bundle::assemble(&inputs), Some(&real_notices()));
    assert!(
        found
            .iter()
            .any(|p| p.kind == ProblemKind::NoText && p.subject == "buildid 1.1.0"),
        "{found:?}"
    );
}

#[test]
fn a_refused_licence_in_the_real_lock_turns_the_check_red() {
    let mut inputs = real_inputs().clone();
    let shipped = inputs
        .packages
        .iter_mut()
        .find(|s| s.package.shipped)
        .unwrap();
    shipped.package.license = Some("GPL-3.0-only".into());
    let subject = format!("{} {}", shipped.package.name, shipped.package.version);
    let found = bundle::problems(&bundle::assemble(&inputs), Some(&real_notices()));
    assert!(
        found
            .iter()
            .any(|p| p.kind == ProblemKind::NotAccepted && p.subject == subject),
        "{found:?}"
    );
}

#[test]
fn a_changed_row_of_the_real_notices_turns_the_check_red() {
    let made = bundle::assemble(real_inputs());
    let first = &made.entries[0].package;
    let row = format!(
        "| {} | {} | {} | yes |",
        first.name,
        first.version,
        first.stated()
    );
    let notices = real_notices();
    assert!(notices.contains(&row), "{row}");
    let changed = notices.replace(&row, &row.replace("| yes |", "| no |"));
    let found = bundle::problems(&made, Some(&changed));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, ProblemKind::NoticesDiffer);
}
