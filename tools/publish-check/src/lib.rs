//! Checks the tree that would be published.
//!
//! The checker walks every file of the tree except the folders that are not published,
//! applies the rules of [`rules`] to names, sizes and contents, applies the dependency rules
//! of [`licences`] to the output of `cargo metadata` and `cargo tree`, and drops what the
//! allow-list of [`allow`] excuses. What is left is a [`Finding`].
//!
//! Values that identify the person running the check (user name, computer name, home
//! folder) are read from the environment at run time and never written anywhere: findings
//! show a placeholder instead.
//!
//! [`bundle`] writes the licence bundle that ships with the programs for one system.

pub mod allow;
pub mod bundle;
pub mod glob;
pub mod licences;
pub mod patterns;
pub mod rules;
pub mod selection;
pub mod walk;

use crate::glob::Glob;
use regex::Regex;
use std::fmt;

/// The five groups of rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    /// Local paths, personal names, e-mail addresses, and what a private list names.
    Traces,
    /// Text that is not English, outside the places where German user texts belong, and
    /// characters nobody sees.
    Language,
    /// Files that must not be there, size, licence notes and notices for assets.
    Files,
    /// Tokens, keys and client ids.
    Secrets,
    /// Licences of the Rust packages and their list in THIRD-PARTY-NOTICES.md.
    Dependencies,
}

impl Group {
    /// Every group in report order.
    pub const ALL: [Group; 5] = [
        Group::Traces,
        Group::Language,
        Group::Files,
        Group::Secrets,
        Group::Dependencies,
    ];

    /// The heading of the group in the output.
    pub fn title(self) -> &'static str {
        match self {
            Group::Traces => "1. Local paths and personal or private traces",
            Group::Language => "2. Text that is not English, and characters nobody sees",
            Group::Files => "3. Files, sizes, licence notes and asset notices",
            Group::Secrets => "4. Secrets",
            Group::Dependencies => "5. Dependency licences and notices",
        }
    }
}

/// One rule. Its id is what the allow-list names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    LocalPath,
    PersonalName,
    Email,
    PrivateName,
    PrivateUrl,
    PrivatePattern,
    NonEnglish,
    NonEnglishLiteral,
    NonEnglishFileName,
    HiddenCharacter,
    ForbiddenFile,
    LargeFile,
    LicenceNote,
    ForeignCopyright,
    AssetNotice,
    Secret,
    DepLicence,
    DepNoticeMissing,
    DepNoticeMismatch,
    DepNoticeStale,
}

impl Rule {
    /// Every rule.
    pub const ALL: [Rule; 20] = [
        Rule::LocalPath,
        Rule::PersonalName,
        Rule::Email,
        Rule::PrivateName,
        Rule::PrivateUrl,
        Rule::PrivatePattern,
        Rule::NonEnglish,
        Rule::NonEnglishLiteral,
        Rule::NonEnglishFileName,
        Rule::HiddenCharacter,
        Rule::ForbiddenFile,
        Rule::LargeFile,
        Rule::LicenceNote,
        Rule::ForeignCopyright,
        Rule::AssetNotice,
        Rule::Secret,
        Rule::DepLicence,
        Rule::DepNoticeMissing,
        Rule::DepNoticeMismatch,
        Rule::DepNoticeStale,
    ];

    /// The id the allow-list uses.
    pub fn id(self) -> &'static str {
        match self {
            Rule::LocalPath => "local-path",
            Rule::PersonalName => "personal-name",
            Rule::Email => "email",
            Rule::PrivateName => "private-name",
            Rule::PrivateUrl => "private-url",
            Rule::PrivatePattern => "private-pattern",
            Rule::NonEnglish => "non-english",
            Rule::NonEnglishLiteral => "non-english-literal",
            Rule::NonEnglishFileName => "non-english-file-name",
            Rule::HiddenCharacter => "hidden-character",
            Rule::ForbiddenFile => "forbidden-file",
            Rule::LargeFile => "large-file",
            Rule::LicenceNote => "licence-note",
            Rule::ForeignCopyright => "foreign-copyright",
            Rule::AssetNotice => "asset-notice",
            Rule::Secret => "secret",
            Rule::DepLicence => "dep-licence",
            Rule::DepNoticeMissing => "dep-notice-missing",
            Rule::DepNoticeMismatch => "dep-notice-mismatch",
            Rule::DepNoticeStale => "dep-notice-stale",
        }
    }

    /// The rule with this id.
    pub fn from_id(id: &str) -> Option<Rule> {
        Rule::ALL.into_iter().find(|rule| rule.id() == id)
    }

    /// The group the rule belongs to.
    pub fn group(self) -> Group {
        match self {
            Rule::LocalPath
            | Rule::PersonalName
            | Rule::Email
            | Rule::PrivateName
            | Rule::PrivateUrl
            | Rule::PrivatePattern => Group::Traces,
            Rule::NonEnglish
            | Rule::NonEnglishLiteral
            | Rule::NonEnglishFileName
            | Rule::HiddenCharacter => Group::Language,
            Rule::ForbiddenFile
            | Rule::LargeFile
            | Rule::LicenceNote
            | Rule::ForeignCopyright
            | Rule::AssetNotice => Group::Files,
            Rule::Secret => Group::Secrets,
            Rule::DepLicence
            | Rule::DepNoticeMissing
            | Rule::DepNoticeMismatch
            | Rule::DepNoticeStale => Group::Dependencies,
        }
    }
}

/// One thing that must be fixed or excused before the tree is published.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// The rule that found it.
    pub rule: Rule,
    /// The file, relative to the root, with `/` between folders.
    pub path: String,
    /// The line, counted from 1, where the finding is in a line.
    pub line: Option<usize>,
    /// What is wrong.
    pub message: String,
    /// The text that was found, with personal values and secrets replaced.
    pub excerpt: String,
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(
                f,
                "{}:{}: [{}] {}",
                self.path,
                line,
                self.rule.id(),
                self.message
            )?,
            None => write!(f, "{}: [{}] {}", self.path, self.rule.id(), self.message)?,
        }
        if !self.excerpt.is_empty() {
            write!(f, " | {}", self.excerpt)?;
        }
        Ok(())
    }
}

/// A value that identifies the person or machine running the check.
#[derive(Clone, Debug)]
pub struct PersonalValue {
    /// The value as the environment gives it.
    pub value: String,
    /// What the output shows instead.
    pub placeholder: &'static str,
    /// A path (matched with either slash) rather than a word.
    pub is_path: bool,
}

/// A pattern of a private list.
#[derive(Clone, Debug)]
pub struct PrivatePattern {
    /// The text that must not appear.
    pub pattern: Regex,
    /// Whether it counts in comments and prose only.
    pub comments_only: bool,
}

/// A place where the patterns of a private list do not count.
#[derive(Clone, Debug)]
pub struct PatternException {
    /// The files it is about.
    pub path: Glob,
    /// With a text, only the lines that contain it; in lower case.
    pub text: Option<String>,
}

impl PatternException {
    /// Whether the patterns do not count in `line`, a line of a file the exception is about.
    pub fn covers(&self, line: &str) -> bool {
        self.text
            .as_ref()
            .is_none_or(|text| line.to_lowercase().contains(text))
    }
}

/// What the rules need to know beyond the files.
#[derive(Clone, Debug, Default)]
pub struct Context {
    /// User name, computer name and home folder of the person running the check.
    pub personal: Vec<PersonalValue>,
    /// Names that must not appear.
    pub private_names: Vec<String>,
    /// Addresses that must not appear, with everything below them.
    pub private_urls: Vec<String>,
    /// Patterns that must not appear.
    pub private_patterns: Vec<PrivatePattern>,
    /// Where these patterns do not count.
    pub pattern_exceptions: Vec<PatternException>,
    /// Folders at the top of the tree that are not checked.
    pub skipped_folders: Vec<String>,
}

impl Context {
    /// Reads the personal values from the environment of this process.
    pub fn from_environment() -> Context {
        let mut context = Context::default();
        for (variable, placeholder) in [
            ("USERNAME", "<user>"),
            ("USER", "<user>"),
            ("LOGNAME", "<user>"),
            ("COMPUTERNAME", "<host>"),
            ("HOSTNAME", "<host>"),
        ] {
            if let Ok(value) = std::env::var(variable) {
                context.add_personal(&value, placeholder, false);
            }
        }
        for variable in ["USERPROFILE", "HOME"] {
            if let Ok(value) = std::env::var(variable) {
                context.add_personal(&value, "<home>", true);
            }
        }
        context
    }

    /// Adds a personal value unless it is too short or too common to identify anyone.
    pub fn add_personal(&mut self, value: &str, placeholder: &'static str, is_path: bool) {
        let value = value.trim().trim_end_matches(['\\', '/']);
        let last = value.rsplit(['\\', '/']).next().unwrap_or(value);
        if last.chars().count() < 3
            || patterns::GENERIC_PERSONAL_VALUES
                .iter()
                .any(|generic| generic.eq_ignore_ascii_case(last))
        {
            return;
        }
        if self
            .personal
            .iter()
            .any(|known| known.value.eq_ignore_ascii_case(value))
        {
            return;
        }
        self.personal.push(PersonalValue {
            value: value.to_string(),
            placeholder,
            is_path,
        });
    }

    /// Reads a private list, one entry per line, `#` for comments:
    ///
    /// - `name <word>`: a name that must not appear;
    /// - `url <address>`: an address that must not appear, nor anything below it;
    /// - `pattern <regular expression>`: text that must not appear, German user texts aside;
    /// - `comment-pattern <regular expression>`: the same, in comments and prose only;
    /// - `except <path pattern> [<text>]`: files in which the patterns do not count, or, with
    ///   a text, only the lines that contain it;
    /// - `folder <name>`: a folder at the top of the tree that is not checked.
    pub fn add_deny_list(&mut self, text: &str) -> Result<(), String> {
        for (index, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let refused = |reason: &str| format!("deny list line {}: {reason}", index + 1);
            let (kind, value) = line
                .split_once(char::is_whitespace)
                .ok_or_else(|| refused("expected `<kind> <value>`"))?;
            let value = value.trim();
            match kind {
                "name" => self.private_names.push(value.to_string()),
                "url" => self.private_urls.push(value.to_string()),
                "pattern" | "comment-pattern" => self.private_patterns.push(PrivatePattern {
                    pattern: Regex::new(value).map_err(|error| refused(&error.to_string()))?,
                    comments_only: kind == "comment-pattern",
                }),
                "except" => {
                    let (path, text) = match value.split_once(char::is_whitespace) {
                        Some((path, text)) => (path, Some(text.trim().to_lowercase())),
                        None => (value, None),
                    };
                    self.pattern_exceptions.push(PatternException {
                        path: Glob::new(path),
                        text,
                    });
                }
                "folder" => self.skipped_folders.push(value.to_string()),
                _ => {
                    return Err(refused(&format!(
                        "unknown kind `{kind}` (use `name`, `url`, `pattern`, \
                         `comment-pattern`, `except` or `folder`)"
                    )));
                }
            }
        }
        Ok(())
    }

    /// The text with every personal value replaced by its placeholder.
    pub fn mask(&self, text: &str) -> String {
        let mut out = text.to_string();
        // Longest first, so that a home folder is replaced before the user name in it.
        let mut values: Vec<&PersonalValue> = self.personal.iter().collect();
        values.sort_by_key(|value| std::cmp::Reverse(value.value.len()));
        for value in values {
            let variants: Vec<String> = if value.is_path {
                vec![
                    value.value.clone(),
                    value.value.replace('\\', "/"),
                    value.value.replace('\\', "\\\\"),
                ]
            } else {
                vec![value.value.clone()]
            };
            for variant in variants {
                out = replace_ignore_case(&out, &variant, value.placeholder);
            }
        }
        out
    }
}

/// Replaces every occurrence of `needle` in `text`, ignoring ASCII case.
pub fn replace_ignore_case(text: &str, needle: &str, with: &str) -> String {
    if needle.is_empty() {
        return text.to_string();
    }
    let lower_text = text.to_ascii_lowercase();
    let lower_needle = needle.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut start = 0;
    while let Some(found) = lower_text[start..].find(&lower_needle) {
        let at = start + found;
        out.push_str(&text[start..at]);
        out.push_str(with);
        start = at + needle.len();
    }
    out.push_str(&text[start..]);
    out
}

/// Shortens an excerpt to a readable length.
pub fn shorten(text: &str) -> String {
    const LIMIT: usize = 160;
    let text = text.trim();
    if text.chars().count() <= LIMIT {
        return text.to_string();
    }
    let mut out: String = text.chars().take(LIMIT).collect();
    out.push('…');
    out
}
