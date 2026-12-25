//! The allow-list: justified exceptions.
//!
//! Each entry is one line `<rule-id or *> <path pattern> [<text>]`. With a text, the entry
//! excuses only findings whose excerpt contains that text (ignoring case). Every entry must
//! follow a comment line that gives the reason; entries may share one comment block.

use crate::glob::Glob;
use crate::{Finding, Rule};
use std::cell::Cell;

/// One exception.
#[derive(Debug)]
pub struct Entry {
    /// The rule it excuses; `None` for every rule.
    pub rule: Option<Rule>,
    /// The files it excuses.
    pub path: Glob,
    /// Only findings whose excerpt contains this text.
    pub text: Option<String>,
    /// The line of the allow-list, counted from 1.
    pub line: usize,
    used: Cell<bool>,
}

/// A parsed allow-list.
#[derive(Debug, Default)]
pub struct AllowList {
    entries: Vec<Entry>,
}

impl AllowList {
    /// Parses an allow-list. Refuses entries without a reason and unknown rule ids.
    pub fn parse(text: &str) -> Result<AllowList, String> {
        let mut entries = Vec::new();
        let mut has_reason = false;
        for (index, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() {
                has_reason = false;
                continue;
            }
            if line.starts_with('#') {
                has_reason = true;
                continue;
            }
            if !has_reason {
                return Err(format!(
                    "allow-list line {}: an entry needs a comment line with its reason right above it",
                    index + 1
                ));
            }
            let mut parts = line.splitn(3, char::is_whitespace);
            let rule_id = parts.next().unwrap_or_default();
            let path = parts.next().ok_or_else(|| {
                format!("allow-list line {}: the path pattern is missing", index + 1)
            })?;
            let text = parts
                .next()
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_string);
            let rule = if rule_id == "*" {
                None
            } else {
                Some(Rule::from_id(rule_id).ok_or_else(|| {
                    format!("allow-list line {}: unknown rule `{rule_id}`", index + 1)
                })?)
            };
            entries.push(Entry {
                rule,
                path: Glob::new(path),
                text,
                line: index + 1,
                used: Cell::new(false),
            });
        }
        Ok(AllowList { entries })
    }

    /// Whether an entry excuses the finding. Marks the entry as used.
    pub fn excuses(&self, finding: &Finding) -> bool {
        let mut excused = false;
        for entry in &self.entries {
            if entry.rule.is_some_and(|rule| rule != finding.rule) {
                continue;
            }
            if !entry.path.matches(&finding.path) {
                continue;
            }
            if let Some(text) = &entry.text {
                let haystack = format!("{} {}", finding.excerpt, finding.message).to_lowercase();
                if !haystack.contains(&text.to_lowercase()) {
                    continue;
                }
            }
            entry.used.set(true);
            excused = true;
        }
        excused
    }

    /// Entries that excused nothing.
    pub fn unused(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|entry| !entry.used.get())
    }

    /// The number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the list has no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
