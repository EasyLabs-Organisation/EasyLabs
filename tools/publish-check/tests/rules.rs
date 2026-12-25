//! Each rule of the checker with one example it must find and one it must leave alone.
//! Every name, path and token here is made up for the test.

use easylabs_publish_check::allow::AllowList;
use easylabs_publish_check::licences::{self, BEGIN_MARKER, END_MARKER, Fit, Package};
use easylabs_publish_check::rules::{self, Compiled};
use easylabs_publish_check::{Context, Finding, Rule, walk};
use std::path::{Path, PathBuf};

fn context() -> Context {
    let mut context = Context::default();
    context.add_personal("qzuser", "<user>", false);
    context.add_personal("QZHOST-7", "<host>", false);
    context.add_personal(r"C:\Homes\qzuser", "<home>", true);
    context
        .add_deny_list(
            r"
            # private
            name Hiddenproj
            url git.example.invalid/secret-org
            url Example-Org/vault
            pattern (?i)\bsecret\s+(?:paper|meeting)s?\b
            comment-pattern \bQ[0-9]{2}\b
            except src/cards.rs Shuffled
            ",
        )
        .unwrap();
    context
}

fn text_findings(path: &str, text: &str) -> Vec<Finding> {
    let context = context();
    let compiled = Compiled::new(&context);
    rules::check_text(path, text, &compiled, &context)
}

fn has(path: &str, text: &str, rule: Rule) -> bool {
    text_findings(path, text).iter().any(|f| f.rule == rule)
}

fn name_has(path: &str, size: u64, rule: Rule) -> bool {
    let compiled = Compiled::new(&context());
    rules::check_name(path, size, &compiled)
        .iter()
        .any(|f| f.rule == rule)
}

#[test]
fn local_path() {
    assert!(has("a.rs", r"// see C:\Users\zed\project", Rule::LocalPath));
    assert!(has("a.md", "under /home/zed/src", Rule::LocalPath));
    assert!(!has(
        "a.rs",
        r"// see C:\Users\<name>\project",
        Rule::LocalPath
    ));
    assert!(!has("a.md", "under /home/user/src", Rule::LocalPath));
}

#[test]
fn personal_name_is_found_and_masked() {
    let found = text_findings("a.md", "built by QZUSER on qzhost-7 in C:/Homes/qzuser/x");
    let personal: Vec<&Finding> = found
        .iter()
        .filter(|f| f.rule == Rule::PersonalName)
        .collect();
    assert_eq!(personal.len(), 1);
    let excerpt = &personal[0].excerpt;
    assert!(!excerpt.to_lowercase().contains("qzuser"), "{excerpt}");
    assert!(!excerpt.to_lowercase().contains("qzhost"), "{excerpt}");
    assert!(excerpt.contains("<home>"), "{excerpt}");
    assert!(!has(
        "a.md",
        "built by someone on a computer",
        Rule::PersonalName
    ));
}

#[test]
fn generic_personal_values_are_ignored() {
    let mut context = Context::default();
    context.add_personal("runner", "<user>", false);
    context.add_personal("/home/runner", "<home>", true);
    context.add_personal("ab", "<user>", false);
    assert!(context.personal.is_empty());
}

#[test]
fn email() {
    let found = text_findings("a.md", "write to jo@somecorp.internal");
    assert!(
        found
            .iter()
            .any(|f| f.rule == Rule::Email && f.excerpt.contains("<email>"))
    );
    assert!(!has("a.md", "write to jo@example.com", Rule::Email));
}

#[test]
fn private_name() {
    assert!(has(
        "a.ps1",
        "# started by the Hiddenproj tools",
        Rule::PrivateName
    ));
    assert!(!has(
        "a.ps1",
        "# started by the hidden project tools",
        Rule::PrivateName
    ));
}

#[test]
fn private_url() {
    assert!(has(
        "a.md",
        "https://git.example.invalid/secret-org/repo",
        Rule::PrivateUrl
    ));
    assert!(!has(
        "a.md",
        "https://git.example.invalid/public/repo",
        Rule::PrivateUrl
    ));
}

#[test]
fn a_private_url_counts_where_its_name_ends() {
    for text in [
        "git clone https://example.org/Example-Org/vault.git",
        "It lies in example-org/vault.",
        "https://example.org/Example-Org/vault/issues",
        "\"Example-Org/vault\"",
    ] {
        assert!(has("a.md", text, Rule::PrivateUrl), "{text}");
    }
    // A longer name is another repository.
    for text in [
        "https://example.org/Example-Org/vault-open",
        "https://example.org/Example-Org/vault.github.io",
        "Example-Org/vault2",
    ] {
        assert!(!has("a.md", text, Rule::PrivateUrl), "{text}");
    }
    // A folder of addresses holds everything below it.
    let mut context = Context::default();
    context.add_deny_list("url example.org/team/\n").unwrap();
    let compiled = Compiled::new(&context);
    let found = rules::check_text("a.md", "example.org/team/a-b", &compiled, &context);
    assert_eq!(found.len(), 1, "{found:?}");
}

#[test]
fn private_pattern() {
    assert!(has(
        "a.rs",
        "// as the secret  meeting decided",
        Rule::PrivatePattern
    ));
    assert!(has(
        "a.rs",
        r#"let a = "Secret papers";"#,
        Rule::PrivatePattern
    ));
    assert!(!has(
        "a.rs",
        "// the secretary meets papers",
        Rule::PrivatePattern
    ));
    // A German user text is no trace, the comment beside it is one.
    let de = "# the secret paper\n[area]\nstart = \"Secret Paper\"\n";
    let found = text_findings("crates/easylabs-x/locales/de.toml", de);
    assert_eq!(
        found.iter().map(|f| (f.rule, f.line)).collect::<Vec<_>>(),
        vec![(Rule::PrivatePattern, Some(1))]
    );
}

#[test]
fn comment_pattern() {
    assert!(has(
        "a.rs",
        "let a = 1; // answers (Q17)",
        Rule::PrivatePattern
    ));
    assert!(has("a.md", "Q17 is open.", Rule::PrivatePattern));
    // The same text in code or in a value is no comment.
    assert!(!has(
        "a.rs",
        r#"let Q17 = "Q17"; // a question"#,
        Rule::PrivatePattern
    ));
    assert!(!has("a.json", r#"{"id": "Q17"}"#, Rule::PrivatePattern));
}

#[test]
fn a_private_pattern_is_found_from_one_line_into_the_next() {
    let lines = |path: &str, text: &str| -> Vec<Option<usize>> {
        text_findings(path, text)
            .iter()
            .filter(|f| f.rule == Rule::PrivatePattern)
            .map(|f| f.line)
            .collect()
    };
    for (path, text) in [
        ("a.rs", "    /// As the secret\n    /// meeting decided.\n"),
        ("a.toml", "# As the secret\n# meeting decided.\n"),
        ("a.md", "As the secret\nmeeting decided.\n"),
    ] {
        assert_eq!(lines(path, text), [Some(2)], "{path}");
    }
    // Code, an empty line and data end the sentence.
    for (path, text) in [
        ("a.rs", "// a secret\nlet a = 1;\n// meeting\n"),
        ("a.md", "a secret\n\nmeeting\n"),
        ("a.json", "\"a secret\",\n\"meeting\"\n"),
    ] {
        assert!(lines(path, text).is_empty(), "{path}");
    }
    // What stands in one line is reported once.
    let twice = "// secret paper\n// secret paper\n";
    assert_eq!(lines("a.rs", twice), [Some(1), Some(2)]);
}

#[test]
fn exceptions_of_the_private_patterns() {
    let shuffled = "// secret papers, shuffled (Q17)";
    assert!(!has("src/cards.rs", shuffled, Rule::PrivatePattern));
    assert!(has("src/other.rs", shuffled, Rule::PrivatePattern));
    assert!(has(
        "src/cards.rs",
        "// secret papers",
        Rule::PrivatePattern
    ));
    // Without a text the exception holds for the whole file.
    let mut context = context();
    context.add_deny_list("except src/**\n").unwrap();
    let compiled = Compiled::new(&context);
    for (path, count) in [("src/a/b.rs", 0), ("tests/b.rs", 2)] {
        let found = rules::check_text(path, shuffled, &compiled, &context);
        assert_eq!(found.len(), count, "{path}: {found:?}");
    }
}

#[test]
fn a_private_list_with_a_mistake_is_refused() {
    for line in ["host something", "name", "pattern (unclosed"] {
        let mut context = Context::default();
        let error = context
            .add_deny_list(&format!("# first\n{line}\n"))
            .unwrap_err();
        assert!(error.contains("line 2"), "{line}: {error}");
    }
}

#[test]
fn non_english() {
    assert!(has("src/a.rs", "// das ist nicht fertig", Rule::NonEnglish));
    assert!(has("README.md", "Die Datei liegt hier.", Rule::NonEnglish));
    assert!(!has(
        "src/a.rs",
        "// this is not finished",
        Rule::NonEnglish
    ));
}

#[test]
fn non_english_literal() {
    assert!(has(
        "src/a.rs",
        r#"let text = "Grüße";"#,
        Rule::NonEnglishLiteral
    ));
    assert!(!has(
        "src/a.rs",
        r#"let text = "Greetings";"#,
        Rule::NonEnglishLiteral
    ));
}

#[test]
fn german_user_texts_are_allowed_where_they_belong() {
    // A German text file: values are wanted, comments are checked.
    let de = "# Texte für die Werkbank\n[area]\nstart = \"Übersicht für alle\"\n";
    let found = text_findings("crates/easylabs-x/locales/de.toml", de);
    assert_eq!(
        found.iter().map(|f| (f.rule, f.line)).collect::<Vec<_>>(),
        vec![(Rule::NonEnglish, Some(1))]
    );
    // A bilingual file: only the `de` values may be German.
    let lesson = "[title]\nen = \"Read\"\nde = \"Lesen für alle\"\n[text]\nde = \"\"\"\nZeile für Zeile\n\"\"\"\nen = \"für\"\n";
    let found = text_findings("crates/easylabs-learn/content/lessons/01-x.toml", lesson);
    assert_eq!(
        found.iter().map(|f| (f.rule, f.line)).collect::<Vec<_>>(),
        vec![(Rule::NonEnglishLiteral, Some(8))]
    );
}

#[test]
fn non_english_file_name() {
    assert!(name_has(
        "tests/data/beispiel_plattform.json",
        10,
        Rule::NonEnglishFileName
    ));
    assert!(!name_has(
        "tests/data/example_platform.json",
        10,
        Rule::NonEnglishFileName
    ));
}

#[test]
fn hidden_character() {
    // Written as escapes, so that this file holds none of them.
    for hidden in ['\u{7}', '\u{200b}', '\u{202e}', '\u{feff}', '\u{e0041}'] {
        let line = format!("let a = \"x{hidden}y\";");
        let found = text_findings("src/a.rs", &line);
        assert_eq!(found.len(), 1, "{line:?}: {found:?}");
        assert_eq!(found[0].rule, Rule::HiddenCharacter, "{line:?}");
        // The output names the character and does not hold it.
        let shown = format!("[U+{:04X}]", u32::from(hidden));
        for text in [&found[0].message, &found[0].excerpt] {
            assert!(text.contains(&shown), "{text:?}");
            assert!(!text.contains(hidden), "{text:?}");
        }
    }
    // Also where every other text is wanted.
    let line = "a = \"\u{200b}\"";
    for path in ["Cargo.lock", "crates/easylabs-x/locales/de.toml"] {
        assert!(has(path, line, Rule::HiddenCharacter), "{path}");
    }
    let windows = "\tlet a = 1;\r\n\tlet b = 2;\r\n";
    assert!(!has("src/a.rs", windows, Rule::HiddenCharacter));
}

#[test]
fn a_letter_that_only_looks_latin() {
    for text in ["// ex\u{430}mple", "// \u{441}ode", "x\u{443} = 1"] {
        assert!(has("src/a.rs", text, Rule::HiddenCharacter), "{text:?}");
    }
    // A word of another script is seen as what it is, also behind an escape.
    for text in ["\"\u{43c}\u{438}\"", "\"one\\n\u{43c}\u{438}\""] {
        assert!(!has("src/a.rs", text, Rule::HiddenCharacter), "{text:?}");
    }
}

#[test]
fn forbidden_file() {
    assert!(name_has("models/tiny.safetensors", 10, Rule::ForbiddenFile));
    assert!(name_has(
        "tests/snapshots/pane.diff.png",
        10,
        Rule::ForbiddenFile
    ));
    assert!(name_has("weights.bin", 1024 * 1024, Rule::ForbiddenFile));
    assert!(name_has(".vscode/settings.json", 10, Rule::ForbiddenFile));
    assert!(!name_has(
        "tests/snapshots/pane.png",
        10,
        Rule::ForbiddenFile
    ));
    assert!(!name_has("tests/data/small.bin", 100, Rule::ForbiddenFile));
}

#[test]
fn large_file() {
    assert!(name_has("tests/data/big.json", 600 * 1024, Rule::LargeFile));
    assert!(!name_has(
        "assets/fonts/x/Font-Regular.ttf",
        600 * 1024,
        Rule::LargeFile
    ));
    assert!(!name_has("tests/data/small.json", 1024, Rule::LargeFile));
}

#[test]
fn secret() {
    let token = format!("token = \"ghp_{}\"", "a1B2".repeat(9));
    let found = text_findings("a.toml", &token);
    let secret: Vec<&Finding> = found.iter().filter(|f| f.rule == Rule::Secret).collect();
    assert!(!secret.is_empty());
    assert!(
        !secret[0].excerpt.contains("a1B2a1B2"),
        "{}",
        secret[0].excerpt
    );
    let header = format!("{}BEGIN RSA PRIVATE KEY{}", "-".repeat(5), "-".repeat(5));
    assert!(has("a.txt", &header, Rule::Secret));
    assert!(!has("a.toml", "token_count = 5", Rule::Secret));
}

#[test]
fn google_client_secret() {
    // The prefix is put together here, so that no file of the workspace holds it whole.
    let secret = format!(
        "client = \"{}{}\"",
        concat!("GOCSPX", "-"),
        "a1B2c3D4e5F6g7H8"
    );
    assert!(has("a.json", &secret, Rule::Secret));
    assert!(!has(
        "a.json",
        concat!("GOCSPX", "-", "short"),
        Rule::Secret
    ));
}

#[test]
fn google_tokens() {
    // Put together here as well, for the same reason.
    for token in [
        concat!("ya", "29.a1B2c3D4e5F6g7H8"),
        concat!("1/", "/0a1B2c3D4e5F6g7H8"),
    ] {
        let found = text_findings("a.txt", &format!("sent {token} to it"));
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].rule, Rule::Secret);
        assert!(!found[0].excerpt.contains(token), "{}", found[0].excerpt);
    }
    assert!(!has("a.txt", "see https://a.example/1//0", Rule::Secret));
}

#[test]
fn foreign_copyright() {
    assert!(has(
        "src/a.rs",
        "// Copyright (c) 2020 Someone Else",
        Rule::ForeignCopyright
    ));
    assert!(!has(
        "src/a.rs",
        "// Copyright (c) 2026 The EasyLabs authors",
        Rule::ForeignCopyright
    ));
    let mut found = text_findings("src/a.rs", "// Copyright (c) 2020 Someone Else");
    rules::excuse_listed_copyrights(
        &mut found,
        Some("File `src/a.rs` holds tables of Someone Else."),
    );
    assert!(found.iter().all(|f| f.rule != Rule::ForeignCopyright));
}

#[test]
fn binary_files_are_searched_for_personal_values() {
    let context = context();
    let compiled = Compiled::new(&context);
    let mut bytes = vec![0u8, 1, 2];
    bytes.extend("qzuser".encode_utf16().flat_map(|u| u.to_le_bytes()));
    let found = rules::check_content("a.png", &bytes, &compiled, &context);
    assert!(found.iter().any(|f| f.rule == Rule::PersonalName));
    let found = rules::check_content("a.png", &[0u8, 1, 2, 3], &compiled, &context);
    assert!(found.is_empty());
}

/// A folder under the temporary folder that is removed again.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let path = std::env::temp_dir().join(format!(
            "easylabs-publish-check-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Scratch(path)
    }

    fn write(&self, relative: &str, content: &str) {
        let path = self.0.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn good_tree(name: &str) -> Scratch {
    let tree = Scratch::new(name);
    tree.write(
        "LICENSE",
        "MIT License\n\nCopyright (c) 2026 The EasyLabs authors\n",
    );
    tree.write("Cargo.toml", "[workspace.package]\nlicense = \"MIT\"\n");
    tree.write(
        "crates/a/Cargo.toml",
        "[package]\nname = \"a\"\nlicense.workspace = true\n",
    );
    tree.write("assets/fonts/f/F-Regular.ttf", "font");
    tree.write("assets/fonts/f/OFL.txt", "licence");
    tree.write("THIRD-PARTY-NOTICES.md", "Font F in `assets/fonts/f/`.\n");
    tree
}

fn tree_rules(tree: &Scratch) -> Vec<(Rule, String)> {
    let files = walk::files_on_disk(tree.path(), &[]).unwrap();
    rules::check_tree(tree.path(), &files)
        .into_iter()
        .map(|f| (f.rule, f.path))
        .collect()
}

#[test]
fn licence_note_and_asset_notice() {
    let tree = good_tree("good");
    assert_eq!(tree_rules(&tree), vec![]);

    let tree = good_tree("bad");
    tree.write("crates/a/Cargo.toml", "[package]\nname = \"a\"\n");
    tree.write("assets/fonts/g/G-Regular.ttf", "font");
    let found = tree_rules(&tree);
    assert!(
        found.contains(&(Rule::LicenceNote, "crates/a/Cargo.toml".into())),
        "{found:?}"
    );
    assert!(
        found.contains(&(Rule::LicenceNote, "assets/fonts/g/G-Regular.ttf".into())),
        "{found:?}"
    );
    assert!(
        found.contains(&(Rule::AssetNotice, "assets/fonts/g/G-Regular.ttf".into())),
        "{found:?}"
    );
}

#[test]
fn walk_skips_unpublished_folders_and_build_caches() {
    let tree = Scratch::new("walk");
    tree.write("README.md", "x");
    tree.write("drafts/old.rs", "x");
    tree.write("target/debug/a", "x");
    tree.write("other-build/CACHEDIR.TAG", "x");
    tree.write("other-build/a", "x");
    tree.write("crates/a/drafts/kept.rs", "x");
    tree.write("crates/a/src/lib.rs", "x");
    assert_eq!(
        walk::files_on_disk(tree.path(), &[]).unwrap(),
        [
            "README.md",
            "crates/a/drafts/kept.rs",
            "crates/a/src/lib.rs",
            "drafts/old.rs"
        ]
    );
    // A private list can name more folders, at the top of the tree only.
    let mut context = Context::default();
    context.add_deny_list("folder drafts\n").unwrap();
    assert_eq!(
        walk::files_on_disk(tree.path(), &context.skipped_folders).unwrap(),
        [
            "README.md",
            "crates/a/drafts/kept.rs",
            "crates/a/src/lib.rs"
        ]
    );
}

fn package(name: &str, version: &str, license: &str) -> Package {
    Package {
        name: name.into(),
        version: version.into(),
        license: Some(license.into()),
        license_file: None,
        shipped: false,
    }
}

#[test]
fn licence_expressions() {
    assert_eq!(licences::fit("MIT/Apache-2.0"), Fit::Permissive);
    assert_eq!(
        licences::fit("Apache-2.0 WITH LLVM-exception OR MIT"),
        Fit::Permissive
    );
    assert_eq!(
        licences::fit("MIT OR Apache-2.0 OR LGPL-2.1-or-later"),
        Fit::Permissive
    );
    assert!(matches!(licences::fit("MPL-2.0+"), Fit::Conditional(_)));
    assert!(matches!(
        licences::fit("(MIT OR Apache-2.0) AND GPL-2.0-only"),
        Fit::Refused(_)
    ));
    assert!(matches!(licences::fit("MIT OR"), Fit::Refused(_)));
}

#[test]
fn dep_licence() {
    let found = licences::check(&[package("bad", "1.0.0", "GPL-3.0-only")], None);
    assert_eq!(
        found.iter().map(|f| f.rule).collect::<Vec<_>>(),
        vec![Rule::DepLicence]
    );
    let only_file = Package {
        license: None,
        license_file: Some("LICENSE".into()),
        ..package("file", "1.0.0", "")
    };
    assert_eq!(
        licences::check(&[only_file], None)[0].rule,
        Rule::DepLicence
    );
    assert!(licences::check(&[package("good", "1.0.0", "MIT OR Apache-2.0")], None).is_empty());
}

fn notices_with(packages: &[Package]) -> String {
    let empty = format!("# Notices\n\n{BEGIN_MARKER}\n{END_MARKER}\n");
    licences::replace_generated(&empty, packages).unwrap()
}

#[test]
fn dep_notices() {
    let packages = vec![
        package("a", "1.0.0", "MIT"),
        package("b", "2.0.0", "Apache-2.0"),
    ];
    let notices = notices_with(&packages);
    assert!(licences::check(&packages, Some(&notices)).is_empty());
    // The generated list survives a second write unchanged.
    assert_eq!(
        licences::replace_generated(&notices, &packages).unwrap(),
        notices
    );

    let found = licences::check(&packages, Some("# Notices without the list\n"));
    assert_eq!(found[0].rule, Rule::DepNoticeMissing);

    let listed = notices_with(&[package("a", "1.0.0", "MIT")]);
    let found = licences::check(&packages, Some(&listed));
    assert!(
        found
            .iter()
            .any(|f| f.rule == Rule::DepNoticeMissing && f.message.contains("b 2.0.0"))
    );

    let listed = notices_with(&[
        package("a", "1.0.0", "BSD-3-Clause"),
        package("b", "2.0.0", "Apache-2.0"),
    ]);
    let found = licences::check(&packages, Some(&listed));
    assert_eq!(
        found.iter().map(|f| f.rule).collect::<Vec<_>>(),
        vec![Rule::DepNoticeMismatch]
    );

    let listed = notices_with(&[
        package("a", "1.0.0", "MIT"),
        package("b", "2.0.0", "Apache-2.0"),
        package("gone", "0.1.0", "MIT"),
    ]);
    let found = licences::check(&packages, Some(&listed));
    assert_eq!(
        found.iter().map(|f| f.rule).collect::<Vec<_>>(),
        vec![Rule::DepNoticeStale]
    );
}

#[test]
fn metadata_keeps_registry_packages_only() {
    let json = r#"{"packages":[
        {"name":"easylabs-x","version":"0.1.0","license":"MIT","license_file":null,"source":null},
        {"name":"serde","version":"1.0.0","license":"MIT OR Apache-2.0","license_file":null,"source":"registry+https://github.com/rust-lang/crates.io-index"}
    ]}"#;
    let packages = licences::parse_metadata(json).unwrap();
    assert_eq!(
        packages,
        vec![package("serde", "1.0.0", "MIT OR Apache-2.0")]
    );
}

#[test]
fn allow_list() {
    assert!(
        AllowList::parse("non-english src/a.rs\n").is_err(),
        "an entry needs a reason"
    );
    assert!(AllowList::parse("# reason\nno-such-rule src/a.rs\n").is_err());
    let list =
        AllowList::parse("# German test data.\nnon-english-literal src/*.rs Grüße\n\n* docs/**\n")
            .unwrap_err();
    assert!(list.contains("line 4"), "{list}");

    let list = AllowList::parse(
        "# German test data.\nnon-english-literal src/*.rs Grüße\n# Unused.\nemail other/**\n",
    )
    .unwrap();
    let finding = |excerpt: &str| Finding {
        rule: Rule::NonEnglishLiteral,
        path: "src/a.rs".into(),
        line: Some(1),
        message: String::new(),
        excerpt: excerpt.into(),
    };
    assert!(list.excuses(&finding(r#"let a = "Grüße";"#)));
    assert!(!list.excuses(&finding(r#"let a = "Straße";"#)));
    assert_eq!(list.unused().count(), 1);
}
