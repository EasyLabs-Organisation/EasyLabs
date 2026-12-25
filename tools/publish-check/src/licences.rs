//! Licences of the Rust packages and their list in THIRD-PARTY-NOTICES.md.
//!
//! The packages come from `cargo metadata --offline --locked`: every package of the lock
//! file that is not part of the workspace, for every platform. The list in the notices
//! file lies between two markers and is written by `--write-notices`; its last column says
//! whether a package is built into the Windows programs ([`crate::selection`]). The check
//! compares the list with the packages, row by row.

use crate::{Finding, Rule};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The first line of the generated package list.
pub const BEGIN_MARKER: &str = "<!-- publish-check: rust-packages begin -->";
/// The line after the generated package list.
pub const END_MARKER: &str = "<!-- publish-check: rust-packages end -->";

/// Licences that allow distribution under MIT without further conditions than passing on
/// their notices.
pub const PERMISSIVE: &[&str] = &[
    "MIT",
    "MIT-0",
    "Apache-2.0",
    "BSD-1-Clause",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "Zlib",
    "0BSD",
    "Unlicense",
    "CC0-1.0",
    "BSL-1.0",
    "Unicode-3.0",
    "Unicode-DFS-2016",
    "CDLA-Permissive-2.0",
    "NCSA",
    "OFL-1.1",
    "Ubuntu-font-1.0",
];

/// Licences that are compatible but carry a condition worth knowing.
pub const CONDITIONAL: &[(&str, &str)] = &[(
    "MPL-2.0",
    "file-level copyleft: the source of these files stays available on crates.io, and changes to them must be published under MPL-2.0",
)];

/// Licence exceptions that are compatible.
pub const EXCEPTIONS: &[&str] = &["LLVM-exception"];

/// How a licence statement fits MIT distribution.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    /// Permissive.
    Permissive,
    /// Compatible with a condition.
    Conditional(String),
    /// Not compatible, or not understood.
    Refused(String),
}

/// One package from the lock file.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Package {
    /// The name.
    pub name: String,
    /// The version.
    pub version: String,
    /// The `license` field, an SPDX expression.
    pub license: Option<String>,
    /// The `license-file` field, when the package names a file instead.
    pub license_file: Option<String>,
    /// Whether the package is built into the programs that are handed on (see
    /// [`crate::selection`]).
    pub shipped: bool,
}

impl Package {
    /// The licence as the notices list states it.
    pub fn stated(&self) -> String {
        match (&self.license, &self.license_file) {
            (Some(license), _) => license.clone(),
            (None, Some(file)) => {
                let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
                format!("license-file: {name}")
            }
            (None, None) => "(none stated)".to_string(),
        }
    }
}

/// Runs `cargo metadata --offline --locked` in `root` and returns its output.
pub fn metadata_json(root: &Path) -> Result<String, String> {
    crate::selection::cargo(
        root,
        &["metadata", "--offline", "--locked", "--format-version", "1"],
    )
}

/// Runs `cargo metadata --offline --locked` in `root` and returns the packages that are not
/// part of the workspace.
pub fn read_metadata(root: &Path) -> Result<Vec<Package>, String> {
    parse_metadata(&metadata_json(root)?)
}

/// Marks the packages that are built into the programs that are handed on.
pub fn mark_shipped(packages: &mut [Package], shipped: &BTreeSet<(String, String)>) {
    for package in packages {
        package.shipped = shipped.contains(&(package.name.clone(), package.version.clone()));
    }
}

/// Reads the packages that are not part of the workspace from `cargo metadata` output.
pub fn parse_metadata(json: &str) -> Result<Vec<Package>, String> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|error| format!("cargo metadata output: {error}"))?;
    let packages = value
        .get("packages")
        .and_then(|p| p.as_array())
        .ok_or("cargo metadata output has no package list")?;
    let text = |item: &serde_json::Value, key: &str| {
        item.get(key).and_then(|v| v.as_str()).map(str::to_string)
    };
    let mut out: Vec<Package> = packages
        .iter()
        .filter(|item| item.get("source").is_some_and(|s| !s.is_null()))
        .map(|item| Package {
            name: text(item, "name").unwrap_or_default(),
            version: text(item, "version").unwrap_or_default(),
            license: text(item, "license"),
            license_file: text(item, "license_file"),
            shipped: false,
        })
        .collect();
    out.sort_by(|a, b| {
        (a.name.to_lowercase(), &a.version).cmp(&(b.name.to_lowercase(), &b.version))
    });
    out.dedup();
    Ok(out)
}

/// How an SPDX expression fits MIT distribution. `/` counts as `OR`, as in older manifests.
pub fn fit(expression: &str) -> Fit {
    let spaced = expression
        .replace('(', " ( ")
        .replace(')', " ) ")
        .replace('/', " OR ");
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    let mut parser = Parser { tokens, at: 0 };
    let result = parser.or_expression();
    match result {
        Ok(fit) if parser.at == parser.tokens.len() => fit,
        Ok(_) | Err(_) => Fit::Refused(format!("the expression `{expression}` is not understood")),
    }
}

struct Parser<'a> {
    tokens: Vec<&'a str>,
    at: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&'a str> {
        self.tokens.get(self.at).copied()
    }

    fn or_expression(&mut self) -> Result<Fit, ()> {
        let mut best = self.and_expression()?;
        while self.peek().is_some_and(|t| t.eq_ignore_ascii_case("OR")) {
            self.at += 1;
            let next = self.and_expression()?;
            best = best.min(next);
        }
        Ok(best)
    }

    fn and_expression(&mut self) -> Result<Fit, ()> {
        let mut worst = self.atom()?;
        while self.peek().is_some_and(|t| t.eq_ignore_ascii_case("AND")) {
            self.at += 1;
            let next = self.atom()?;
            worst = worst.max(next);
        }
        Ok(worst)
    }

    fn atom(&mut self) -> Result<Fit, ()> {
        let token = self.peek().ok_or(())?;
        self.at += 1;
        if token == "(" {
            let inner = self.or_expression()?;
            if self.peek() != Some(")") {
                return Err(());
            }
            self.at += 1;
            return Ok(inner);
        }
        if token == ")" || token.eq_ignore_ascii_case("AND") || token.eq_ignore_ascii_case("OR") {
            return Err(());
        }
        let mut fit = single(token.trim_end_matches('+'));
        if self.peek().is_some_and(|t| t.eq_ignore_ascii_case("WITH")) {
            self.at += 1;
            let exception = self.peek().ok_or(())?;
            self.at += 1;
            if !EXCEPTIONS.iter().any(|e| e.eq_ignore_ascii_case(exception)) {
                fit = fit.max(Fit::Refused(format!(
                    "the exception {exception} is not known"
                )));
            }
        }
        Ok(fit)
    }
}

fn single(id: &str) -> Fit {
    if PERMISSIVE
        .iter()
        .any(|known| known.eq_ignore_ascii_case(id))
    {
        return Fit::Permissive;
    }
    if let Some((_, condition)) = CONDITIONAL
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(id))
    {
        return Fit::Conditional(format!("{id}: {condition}"));
    }
    Fit::Refused(format!(
        "{id} is not known to be compatible with MIT distribution"
    ))
}

/// One row of the generated package list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The licence as the row states it.
    pub stated: String,
    /// The last column: `yes` when the package is built into the programs that are handed
    /// on, `no` when not, `None` when the column is missing or holds something else.
    pub shipped: Option<bool>,
    /// The line of the row in the notices text.
    pub line: usize,
}

/// The rows of the generated package list: (name, version) to the row. Only the first table
/// after the begin marker is read; the counts below it are not packages.
pub fn listed_rows(notices: &str) -> Option<BTreeMap<(String, String), Row>> {
    let mut inside = false;
    let mut found = false;
    let mut in_table = false;
    let mut rows = BTreeMap::new();
    for (index, line) in notices.lines().enumerate() {
        if line.trim() == BEGIN_MARKER {
            inside = true;
            found = true;
            continue;
        }
        if line.trim() == END_MARKER {
            inside = false;
            continue;
        }
        if !inside {
            continue;
        }
        if !line.starts_with('|') {
            if in_table {
                inside = false;
            }
            continue;
        }
        in_table = true;
        let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
        if cells.len() < 3 || !cells[1].starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        let shipped = match cells.get(3).copied() {
            Some("yes") => Some(true),
            Some("no") => Some(false),
            _ => None,
        };
        rows.insert(
            (cells[0].trim_matches('`').to_string(), cells[1].to_string()),
            Row {
                stated: cells[2].to_string(),
                shipped,
                line: index + 1,
            },
        );
    }
    found.then_some(rows)
}

fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

/// The text between the markers, generated from the packages.
pub fn render(packages: &[Package]) -> String {
    let mut out = String::new();
    out.push_str(
        "| Name | Version | Licence (as stated in the package) | In the Windows programs |\n|---|---|---|---|\n",
    );
    for package in packages {
        out.push_str(&format!(
            "| {} | {} | {} | {} |\n",
            package.name,
            package.version,
            package.stated(),
            yes_no(package.shipped)
        ));
    }
    let mut counts: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for package in packages {
        let entry = counts.entry(package.stated()).or_default();
        entry.0 += 1;
        entry.1 += usize::from(package.shipped);
    }
    let mut by_count: Vec<(String, (usize, usize))> = counts.into_iter().collect();
    by_count.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    out.push_str(&format!(
        "\nNumber of packages per licence statement ({} packages in total, {} of them in the Windows programs):\n\n| Packages | In the Windows programs | Licence statement |\n|---|---|---|\n",
        packages.len(),
        packages.iter().filter(|p| p.shipped).count()
    ));
    for (statement, (count, shipped)) in by_count {
        out.push_str(&format!("| {count} | {shipped} | {statement} |\n"));
    }
    out
}

/// The notices text with the generated list replaced. `None` when the markers are missing.
pub fn replace_generated(notices: &str, packages: &[Package]) -> Option<String> {
    let begin = notices.find(BEGIN_MARKER)?;
    let end = notices.find(END_MARKER)?;
    if end < begin {
        return None;
    }
    let after_begin = begin + BEGIN_MARKER.len();
    let newline = if notices.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let body = render(packages).replace('\n', newline);
    Some(format!(
        "{}{newline}{body}{}",
        &notices[..after_begin],
        &notices[end..]
    ))
}

/// Why a licence statement is not accepted, or `None` when it is.
pub fn refusal(package: &Package) -> Option<String> {
    match (&package.license, &package.license_file) {
        (Some(license), _) => match fit(license) {
            Fit::Refused(reason) => Some(reason),
            Fit::Permissive | Fit::Conditional(_) => None,
        },
        (None, Some(_)) => Some("the licence is given only as a file; check it by hand".into()),
        (None, None) => Some("the package states no licence".into()),
    }
}

/// Checks every package licence and the generated list in the notices text.
pub fn check(packages: &[Package], notices: Option<&str>) -> Vec<Finding> {
    let mut out = Vec::new();
    const NOTICES: &str = "THIRD-PARTY-NOTICES.md";
    for package in packages {
        if let Some(reason) = refusal(package) {
            out.push(Finding {
                rule: Rule::DepLicence,
                path: "Cargo.lock".into(),
                line: None,
                message: format!("{} {}: {reason}", package.name, package.version),
                excerpt: package.stated(),
            });
        }
    }

    let Some(notices) = notices else {
        return out;
    };
    let Some(rows) = listed_rows(notices) else {
        out.push(Finding {
            rule: Rule::DepNoticeMissing,
            path: NOTICES.into(),
            line: None,
            message: format!("the generated package list is missing (markers `{BEGIN_MARKER}`); run with --write-notices"),
            excerpt: String::new(),
        });
        return out;
    };
    let mut seen = BTreeSet::new();
    for package in packages {
        let key = (package.name.clone(), package.version.clone());
        seen.insert(key.clone());
        match rows.get(&key) {
            None => out.push(Finding {
                rule: Rule::DepNoticeMissing,
                path: NOTICES.into(),
                line: None,
                message: format!(
                    "{} {} is in Cargo.lock but not in the list",
                    package.name, package.version
                ),
                excerpt: package.stated(),
            }),
            Some(row) if row.stated != package.stated() => out.push(Finding {
                rule: Rule::DepNoticeMismatch,
                path: NOTICES.into(),
                line: Some(row.line),
                message: format!(
                    "{} {}: the list says `{}`, the package says `{}`",
                    package.name,
                    package.version,
                    row.stated,
                    package.stated()
                ),
                excerpt: String::new(),
            }),
            Some(row) if row.shipped != Some(package.shipped) => out.push(Finding {
                rule: Rule::DepNoticeMismatch,
                path: NOTICES.into(),
                line: Some(row.line),
                message: format!(
                    "{} {}: the list says `{}` for the Windows programs, the dependencies say `{}`",
                    package.name,
                    package.version,
                    row.shipped.map(yes_no).unwrap_or("(nothing)"),
                    yes_no(package.shipped)
                ),
                excerpt: String::new(),
            }),
            Some(_) => {}
        }
    }
    for ((name, version), row) in &rows {
        if !seen.contains(&(name.clone(), version.clone())) {
            out.push(Finding {
                rule: Rule::DepNoticeStale,
                path: NOTICES.into(),
                line: Some(row.line),
                message: format!("{name} {version} is listed but no longer in Cargo.lock"),
                excerpt: String::new(),
            });
        }
    }
    if rows.len() == packages.len()
        && out.iter().all(|f| f.rule == Rule::DepLicence)
        && let Some(expected) = replace_generated(notices, packages)
        && expected != notices
    {
        out.push(Finding {
            rule: Rule::DepNoticeMismatch,
            path: NOTICES.into(),
            line: None,
            message: "the counts below the package list are out of date; run with --write-notices"
                .into(),
            excerpt: String::new(),
        });
    }
    out
}

/// One licence of an expression, with its exception.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Term {
    /// The SPDX id, without a trailing `+`.
    pub id: String,
    /// The id after `WITH`.
    pub exception: Option<String>,
}

/// The ways an SPDX expression can be met: each inner list must be met in full, any one of
/// the lists is enough. `/` counts as `OR`. `None` when the expression is not understood.
pub fn alternatives(expression: &str) -> Option<Vec<Vec<Term>>> {
    let spaced = expression
        .replace('(', " ( ")
        .replace(')', " ) ")
        .replace('/', " OR ");
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    let mut at = 0;
    let out = dnf_or(&tokens, &mut at)?;
    (at == tokens.len()).then_some(out)
}

fn is_word(token: &str, word: &str) -> bool {
    token.eq_ignore_ascii_case(word)
}

fn dnf_or(tokens: &[&str], at: &mut usize) -> Option<Vec<Vec<Term>>> {
    let mut out = dnf_and(tokens, at)?;
    while tokens.get(*at).is_some_and(|t| is_word(t, "OR")) {
        *at += 1;
        out.extend(dnf_and(tokens, at)?);
    }
    Some(out)
}

fn dnf_and(tokens: &[&str], at: &mut usize) -> Option<Vec<Vec<Term>>> {
    let mut out = dnf_atom(tokens, at)?;
    while tokens.get(*at).is_some_and(|t| is_word(t, "AND")) {
        *at += 1;
        let right = dnf_atom(tokens, at)?;
        let mut combined = Vec::new();
        for left in &out {
            for more in &right {
                let mut both = left.clone();
                for term in more {
                    if !both.contains(term) {
                        both.push(term.clone());
                    }
                }
                combined.push(both);
            }
        }
        out = combined;
    }
    Some(out)
}

fn dnf_atom(tokens: &[&str], at: &mut usize) -> Option<Vec<Vec<Term>>> {
    let token = *tokens.get(*at)?;
    *at += 1;
    if token == "(" {
        let inner = dnf_or(tokens, at)?;
        if tokens.get(*at) != Some(&")") {
            return None;
        }
        *at += 1;
        return Some(inner);
    }
    if token == ")" || is_word(token, "AND") || is_word(token, "OR") || is_word(token, "WITH") {
        return None;
    }
    let mut term = Term {
        id: token.trim_end_matches('+').to_string(),
        exception: None,
    };
    if tokens.get(*at).is_some_and(|t| is_word(t, "WITH")) {
        *at += 1;
        term.exception = Some(tokens.get(*at)?.to_string());
        *at += 1;
    }
    Some(vec![vec![term]])
}

/// How one alternative of [`alternatives`] fits MIT distribution.
pub fn fit_terms(terms: &[Term]) -> Fit {
    let mut worst = Fit::Permissive;
    for term in terms {
        let mut fit = single(&term.id);
        if let Some(exception) = &term.exception
            && !EXCEPTIONS.iter().any(|e| e.eq_ignore_ascii_case(exception))
        {
            fit = fit.max(Fit::Refused(format!(
                "the exception {exception} is not known"
            )));
        }
        worst = worst.max(fit);
    }
    worst
}

/// The packages whose licence carries a condition, with the condition.
pub fn conditional(packages: &[Package]) -> Vec<(String, String)> {
    packages
        .iter()
        .filter_map(|package| match package.license.as_deref().map(fit) {
            Some(Fit::Conditional(condition)) => {
                Some((format!("{} {}", package.name, package.version), condition))
            }
            _ => None,
        })
        .collect()
}
