//! The rules for file names, sizes and contents, and the rules that look at the tree as a
//! whole (licence notes, asset notices).

use crate::glob::{Glob, matches_any};
use crate::patterns as p;
use crate::{Context, Finding, PatternException, Rule, shorten};
use regex::{Captures, Match, Regex};
use std::path::Path;

/// The patterns, compiled once.
pub struct Compiled {
    local_paths: Vec<Regex>,
    email: Regex,
    secrets: Vec<(&'static str, Regex)>,
    copyright: Regex,
    hidden: Regex,
    look_alike: Regex,
    german_words: Regex,
    private_names: Vec<(String, Regex)>,
    private_urls: Vec<Regex>,
    german_files: Vec<Glob>,
    bilingual_files: Vec<Glob>,
}

impl Compiled {
    /// Compiles the fixed patterns and the private names and addresses of the context.
    pub fn new(context: &Context) -> Compiled {
        let compile = |source: &str| Regex::new(source).expect("the fixed patterns compile");
        let words = p::GERMAN_STRONG_WORDS
            .iter()
            .map(|word| regex::escape(word))
            .collect::<Vec<_>>()
            .join("|");
        Compiled {
            local_paths: p::LOCAL_PATH_PATTERNS.iter().map(|s| compile(s)).collect(),
            email: compile(p::EMAIL_PATTERN),
            secrets: p::SECRET_PATTERNS
                .iter()
                .map(|(name, source)| (*name, compile(source)))
                .collect(),
            copyright: compile(p::COPYRIGHT_PATTERN),
            hidden: compile(p::HIDDEN_PATTERN),
            look_alike: compile(p::LOOK_ALIKE_PATTERN),
            german_words: compile(&format!(r"(?i)\b(?:{words})\b")),
            private_names: context
                .private_names
                .iter()
                .map(|name| {
                    (
                        name.clone(),
                        compile(&format!(r"(?i)\b{}\b", regex::escape(name))),
                    )
                })
                .collect(),
            private_urls: context
                .private_urls
                .iter()
                .map(|url| compile(&address_pattern(url)))
                .collect(),
            german_files: p::GERMAN_FILES.iter().map(|g| Glob::new(g)).collect(),
            bilingual_files: p::BILINGUAL_FILES.iter().map(|g| Glob::new(g)).collect(),
        }
    }
}

/// The pattern for an address of the private list: `owner/name` counts with everything below
/// it, as `owner/name.git` and at the end of a sentence, but `owner/name-more` is another one.
fn address_pattern(url: &str) -> String {
    let address = regex::escape(url);
    if url.ends_with(|c: char| c.is_ascii_alphanumeric() || "-._".contains(c)) {
        format!(r"(?i){address}(?:\.git)?\.*(?:[^A-Za-z0-9._-]|$)")
    } else {
        format!("(?i){address}")
    }
}

/// How comments are written in a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Syntax {
    /// `//` comments: Rust, Rhai.
    Slashes,
    /// `#` comments: TOML, YAML, PowerShell, git files, plain lists.
    Hash,
    /// Prose: every line counts as comment (Markdown, plain text).
    Prose,
    /// Data without comments: JSON, lock files.
    Data,
}

fn syntax_of(path: &str) -> Syntax {
    let name = path.rsplit('/').next().unwrap_or(path);
    let ending = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    match ending.as_deref() {
        Some("rs" | "rhai") => Syntax::Slashes,
        Some("toml" | "yml" | "yaml" | "ps1" | "gitignore" | "gitattributes" | "sh") => {
            Syntax::Hash
        }
        Some("md" | "txt") => Syntax::Prose,
        Some("lock" | "json" | "jsonl" | "ids") => Syntax::Data,
        _ if name.starts_with('.') => Syntax::Hash,
        _ if name.starts_with("LICENSE") || name == "SHA256SUMS" => Syntax::Prose,
        _ => Syntax::Data,
    }
}

/// The comment part of a line, or `None` when the line has none.
fn comment_part(line: &str, syntax: Syntax) -> Option<&str> {
    match syntax {
        Syntax::Prose => Some(line),
        Syntax::Data => None,
        Syntax::Slashes | Syntax::Hash => {
            let bytes = line.as_bytes();
            let mut in_string = false;
            let mut index = 0;
            while index < bytes.len() {
                let byte = bytes[index];
                if in_string {
                    if byte == b'\\' {
                        index += 2;
                        continue;
                    }
                    if byte == b'"' {
                        in_string = false;
                    }
                } else if byte == b'"' {
                    in_string = true;
                } else {
                    let starts = match syntax {
                        Syntax::Hash => byte == b'#',
                        _ => byte == b'/' && bytes.get(index + 1) == Some(&b'/'),
                    };
                    if starts {
                        return Some(&line[index..]);
                    }
                }
                index += 1;
            }
            None
        }
    }
}

/// The words of a line that holds nothing but a comment, without its marks; `None` for an
/// empty line and one with code or data.
fn comment_words(line: &str, syntax: Syntax) -> Option<&str> {
    let line = line.trim();
    let words = match syntax {
        Syntax::Prose => line,
        Syntax::Slashes => line.strip_prefix("//")?.trim_start_matches(['/', '!']),
        Syntax::Hash => line.strip_prefix('#')?.trim_start_matches('#'),
        Syntax::Data => return None,
    };
    let words = words.trim();
    (!words.is_empty()).then_some(words)
}

/// What `pattern` finds in two joined lines from the first one into the second; the first one
/// ends at `seam`, where a space follows it.
fn over_the_seam<'t>(pattern: &Regex, joined: &'t str, seam: usize) -> Option<Match<'t>> {
    pattern
        .find_iter(joined)
        .find(|found| found.start() < seam && seam + 1 < found.end())
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn is_licence_file(path: &str) -> bool {
    let name = file_name(path).to_ascii_uppercase();
    p::LICENCE_FILE_PREFIXES
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

/// The German word or letter in `text`, if any.
pub fn german_in(text: &str, compiled: &Compiled) -> Option<String> {
    if let Some(letter) = text.chars().find(|c| p::GERMAN_LETTERS.contains(c)) {
        return Some(letter.to_string());
    }
    compiled
        .german_words
        .find(text)
        .map(|found| found.as_str().to_string())
}

/// `text` with every character nobody sees written as its code point, `[U+202E]`.
fn visible(text: &str, compiled: &Compiled) -> String {
    compiled
        .hidden
        .replace_all(text, |found: &Captures<'_>| {
            let code = found[0].chars().next().map_or(0, u32::from);
            format!("[U+{code:04X}]")
        })
        .into_owned()
}

/// Rules for the name and size of a file.
pub fn check_name(path: &str, size: u64, compiled: &Compiled) -> Vec<Finding> {
    let mut out = Vec::new();
    let name = file_name(path);
    let lower = name.to_ascii_lowercase();
    let finding = |rule: Rule, message: String| Finding {
        rule,
        path: path.to_string(),
        line: None,
        message,
        excerpt: String::new(),
    };
    if p::FORBIDDEN_NAMES
        .iter()
        .any(|n| n.eq_ignore_ascii_case(name))
        || p::FORBIDDEN_ENDINGS
            .iter()
            .any(|ending| lower.ends_with(ending))
    {
        out.push(finding(
            Rule::ForbiddenFile,
            "a file of this kind is never published (weights, data, archive, binary, key or leftover)".into(),
        ));
    }
    if let Some(folder) = path
        .split('/')
        .rev()
        .skip(1)
        .find(|folder| p::FORBIDDEN_FOLDERS.contains(folder))
    {
        out.push(finding(
            Rule::ForbiddenFile,
            format!("the folder `{folder}` is never published"),
        ));
    }
    if lower.ends_with(".bin") && size > p::BIN_LIMIT {
        out.push(finding(
            Rule::ForbiddenFile,
            format!("a .bin file of {size} bytes may hold model weights"),
        ));
    }
    let limit = if matches_any(p::KNOWN_ASSETS, path) {
        p::ASSET_SIZE_LIMIT
    } else {
        p::SIZE_LIMIT
    };
    if size > limit {
        out.push(finding(
            Rule::LargeFile,
            format!("{size} bytes, above the bound of {limit} bytes"),
        ));
    }
    for part in path.split('/') {
        if let Some(word) = german_name_part(part, compiled) {
            out.push(Finding {
                rule: Rule::NonEnglishFileName,
                path: path.to_string(),
                line: None,
                message: format!("the name `{part}` is German (`{word}`)"),
                excerpt: String::new(),
            });
            break;
        }
    }
    out
}

fn german_name_part(part: &str, compiled: &Compiled) -> Option<String> {
    if let Some(letter) = part.chars().find(|c| p::GERMAN_LETTERS.contains(c)) {
        return Some(letter.to_string());
    }
    let lower = part.to_lowercase();
    if let Some(stem) = p::GERMAN_NAME_STEMS
        .iter()
        .find(|stem| lower.contains(*stem))
    {
        return Some((*stem).to_string());
    }
    // Whole German words between separators.
    let spaced: String = part
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    compiled
        .german_words
        .find(&spaced)
        .map(|found| found.as_str().to_string())
}

/// Rules for the content of a file.
pub fn check_content(
    path: &str,
    bytes: &[u8],
    compiled: &Compiled,
    context: &Context,
) -> Vec<Finding> {
    let head = &bytes[..bytes.len().min(8000)];
    match std::str::from_utf8(bytes) {
        Ok(text) if !head.contains(&0) => check_text(path, text, compiled, context),
        _ => check_binary(path, bytes, compiled, context),
    }
}

fn check_binary(path: &str, bytes: &[u8], compiled: &Compiled, context: &Context) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut needles: Vec<(&str, String)> = context
        .personal
        .iter()
        .map(|value| (value.placeholder, value.value.clone()))
        .collect();
    for (name, _) in &compiled.private_names {
        needles.push(("a private project name", name.clone()));
    }
    for (label, needle) in needles {
        let narrow = needle.as_bytes().to_vec();
        let wide: Vec<u8> = needle
            .encode_utf16()
            .flat_map(|unit| unit.to_le_bytes())
            .collect();
        if contains_ignore_ascii_case(bytes, &narrow) || contains_ignore_ascii_case(bytes, &wide) {
            let rule = if label.starts_with('<') {
                Rule::PersonalName
            } else {
                Rule::PrivateName
            };
            out.push(Finding {
                rule,
                path: path.to_string(),
                line: None,
                message: format!("the binary file contains {label}"),
                excerpt: String::new(),
            });
        }
    }
    out
}

fn contains_ignore_ascii_case(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window.eq_ignore_ascii_case(needle))
}

/// Rules for the content of a text file.
pub fn check_text(path: &str, text: &str, compiled: &Compiled, context: &Context) -> Vec<Finding> {
    let mut out = Vec::new();
    let syntax = syntax_of(path);
    let german_file = compiled.german_files.iter().any(|g| g.matches(path));
    let bilingual = compiled.bilingual_files.iter().any(|g| g.matches(path));
    let notices = path == "THIRD-PARTY-NOTICES.md";
    let lock = file_name(path) == "Cargo.lock";
    let licence_file = is_licence_file(path);
    let exceptions: Vec<&PatternException> = context
        .pattern_exceptions
        .iter()
        .filter(|exception| exception.path.matches(path))
        .collect();
    let mut in_german_value = false;
    // The words of the line before, if it holds nothing but a comment.
    let mut before: Option<&str> = None;

    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        let mut push = |rule: Rule, message: String, excerpt: &str| {
            out.push(Finding {
                rule,
                path: path.to_string(),
                line: Some(number),
                message,
                excerpt: shorten(&mask_line(excerpt, compiled, context)),
            });
        };

        // 1. Traces.
        if context.mask(line) != line {
            push(
                Rule::PersonalName,
                "names the user, computer or home folder of this machine".into(),
                line,
            );
        }
        for pattern in &compiled.local_paths {
            for captures in pattern.captures_iter(line) {
                let user = captures.get(1).map(|m| m.as_str()).unwrap_or_default();
                let user_lower = user.to_lowercase();
                let placeholder = p::PLACEHOLDER_USERS.contains(&user_lower.as_str())
                    || user.starts_with(['<', '{', '%', '$', '*', '.']);
                if !placeholder {
                    push(
                        Rule::LocalPath,
                        "a local path that names a user folder".into(),
                        line,
                    );
                }
            }
        }
        for captures in compiled.email.captures_iter(line) {
            let domain = captures
                .get(1)
                .map(|m| m.as_str().to_lowercase())
                .unwrap_or_default();
            let neutral = p::NEUTRAL_EMAIL_DOMAINS
                .iter()
                .any(|d| domain == *d || domain.ends_with(&format!(".{d}")));
            if !neutral {
                push(
                    Rule::Email,
                    "an e-mail address outside the neutral list".into(),
                    line,
                );
            }
        }
        for (name, pattern) in &compiled.private_names {
            if pattern.is_match(line) {
                push(
                    Rule::PrivateName,
                    format!("names the private project `{name}`"),
                    line,
                );
            }
        }
        for pattern in &compiled.private_urls {
            if pattern.is_match(line) {
                push(Rule::PrivateUrl, "names a private repository".into(), line);
            }
        }

        // 4. Secrets.
        for (kind, pattern) in &compiled.secrets {
            if pattern.is_match(line) {
                push(Rule::Secret, format!("looks like a secret ({kind})"), line);
            }
        }

        // 2. Characters nobody sees, and letters that only look like Latin ones.
        if let Some(found) = compiled.hidden.find(line) {
            let hidden = visible(found.as_str(), compiled);
            push(
                Rule::HiddenCharacter,
                format!("a character nobody sees: {hidden}"),
                &visible(line, compiled),
            );
        }
        if let Some(found) = compiled.look_alike.find(line) {
            let letters = found.as_str().escape_default();
            push(
                Rule::HiddenCharacter,
                format!("a Cyrillic letter in a Latin word: {letters}"),
                line,
            );
        }

        if lock {
            continue;
        }

        // The part of the line that is not a wanted German user text: in a German text file
        // only its comments, in a bilingual file every line outside a `de` value.
        let trimmed = line.trim_start();
        let own: Option<&str> = if german_file {
            comment_part(line, syntax)
        } else if bilingual {
            let opens_value = trimmed.starts_with("de =")
                || trimmed.starts_with("de=")
                || trimmed.starts_with("\"de\":")
                || trimmed.starts_with("\"de\" :");
            if in_german_value {
                if line.contains("\"\"\"") {
                    in_german_value = false;
                }
                None
            } else if opens_value {
                // A multi-line value runs until the closing quotes.
                if line.matches("\"\"\"").count() == 1 {
                    in_german_value = true;
                }
                None
            } else {
                Some(line)
            }
        } else {
            Some(line)
        };
        let Some(own) = own else {
            before = None;
            continue;
        };

        let comment = comment_part(own, syntax);
        let words = comment_words(own, syntax);
        let joined = before
            .zip(words)
            .map(|(before, words)| (format!("{before} {words}"), before.len()));
        before = words;

        // 1. Traces again: the patterns of the private list, in this line and from the
        // comment of the line before into this one.
        if !exceptions.iter().any(|exception| exception.covers(line)) {
            for private in &context.private_patterns {
                let part = if private.comments_only {
                    comment
                } else {
                    Some(own)
                };
                let found = part
                    .and_then(|part| private.pattern.find(part))
                    .or_else(|| {
                        let (text, seam) = joined.as_ref()?;
                        over_the_seam(&private.pattern, text, *seam)
                    });
                if let Some(found) = found {
                    let message = format!("matches a private pattern (`{}`)", found.as_str());
                    push(Rule::PrivatePattern, message, line);
                }
            }
        }

        // 2. Language. Licence texts and the notices quote upstream text as it is.
        if !notices && !licence_file {
            if let Some(word) = comment.and_then(|comment| german_in(comment, compiled)) {
                push(Rule::NonEnglish, format!("German text (`{word}`)"), line);
            } else if !german_file && let Some(word) = german_in(own, compiled) {
                // German in code or data (a string, a name, a value), not in a comment.
                push(
                    Rule::NonEnglishLiteral,
                    format!("German text in code or data (`{word}`)"),
                    line,
                );
            }
        }

        // 3. Foreign copyright lines, outside licence texts and the notices.
        if !notices
            && !licence_file
            && compiled.copyright.is_match(line)
            && !line.contains("EasyLabs authors")
        {
            push(
                Rule::ForeignCopyright,
                "a copyright line of someone else: the file must be listed in THIRD-PARTY-NOTICES.md".into(),
                line,
            );
        }
    }
    out
}

/// Masks personal values, e-mail addresses and secrets in an excerpt.
fn mask_line(line: &str, compiled: &Compiled, context: &Context) -> String {
    let mut out = context.mask(line);
    out = compiled.email.replace_all(&out, "<email>").into_owned();
    for (_, pattern) in &compiled.secrets {
        out = pattern
            .replace_all(&out, |captures: &Captures<'_>| {
                let found = &captures[0];
                let keep: String = found.chars().take(6).collect();
                format!("{keep}<hidden>")
            })
            .into_owned();
    }
    out
}

/// Rules that look at the tree as a whole: the licence of the project and of each crate, a
/// licence file next to third-party files, and an entry in THIRD-PARTY-NOTICES.md for them.
pub fn check_tree(root: &Path, files: &[String]) -> Vec<Finding> {
    let mut out = Vec::new();
    let note = |path: &str, message: String| Finding {
        rule: Rule::LicenceNote,
        path: path.to_string(),
        line: None,
        message,
        excerpt: String::new(),
    };
    let read = |path: &str| std::fs::read_to_string(root.join(path)).unwrap_or_default();

    if files.iter().any(|f| f == "LICENSE") {
        let licence = read("LICENSE");
        if !licence.contains("MIT License") || !licence.contains("The EasyLabs authors") {
            out.push(note(
                "LICENSE",
                "is not the MIT License of \"The EasyLabs authors\"".into(),
            ));
        }
    } else {
        out.push(note(
            "LICENSE",
            "the licence file of the project is missing".into(),
        ));
    }

    for manifest in files.iter().filter(|f| file_name(f) == "Cargo.toml") {
        let text = read(manifest);
        let is_root = manifest == "Cargo.toml";
        let has_package = text.lines().any(|l| l.trim() == "[package]");
        let declared = text.lines().any(|l| {
            let l = l.replace(' ', "");
            l == "license.workspace=true" || l == "license=\"MIT\""
        });
        if (has_package || is_root) && !declared {
            out.push(note(
                manifest,
                "the manifest does not state the licence (`license.workspace = true` or `license = \"MIT\"`)".into(),
            ));
        }
    }

    let notices = if files.iter().any(|f| f == "THIRD-PARTY-NOTICES.md") {
        Some(read("THIRD-PARTY-NOTICES.md"))
    } else {
        out.push(note(
            "THIRD-PARTY-NOTICES.md",
            "the list of third-party parts is missing".into(),
        ));
        None
    };

    for file in files.iter().filter(|f| matches_any(p::NOTICE_NEEDED, f)) {
        let folder = file
            .rsplit_once('/')
            .map(|(folder, _)| folder)
            .unwrap_or("");
        let has_licence = files.iter().any(|other| {
            other.rsplit_once('/').map(|(f, _)| f).unwrap_or("") == folder && is_licence_file(other)
        });
        if !has_licence {
            out.push(note(
                file,
                "a third-party file without a licence file in its folder".into(),
            ));
        }
        if let Some(notices) = &notices {
            let listed = (!folder.is_empty() && notices.contains(&format!("{folder}/")))
                || notices.contains(file_name(file));
            if !listed {
                out.push(Finding {
                    rule: Rule::AssetNotice,
                    path: file.clone(),
                    line: None,
                    message: "neither the file nor its folder is named in THIRD-PARTY-NOTICES.md"
                        .into(),
                    excerpt: String::new(),
                });
            }
        }
    }
    out
}

/// Drops the copyright findings of files that THIRD-PARTY-NOTICES.md names by their path.
pub fn excuse_listed_copyrights(findings: &mut Vec<Finding>, notices: Option<&str>) {
    let Some(notices) = notices else {
        return;
    };
    findings.retain(|finding| {
        finding.rule != Rule::ForeignCopyright || !notices.contains(&format!("`{}`", finding.path))
    });
}
