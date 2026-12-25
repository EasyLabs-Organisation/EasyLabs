//! Versions after Semantic Versioning 2.0.0 (<https://semver.org/spec/v2.0.0.html>), read
//! strictly and compared by their precedence.
//!
//! A version is `MAJOR.MINOR.PATCH`, optionally followed by `-` and dot-separated
//! pre-release identifiers and by `+` and dot-separated build identifiers. Numbers have no
//! leading zeros and must fit in 64 bits; identifiers are non-empty and made of ASCII
//! letters, digits and `-`. A release name may carry the prefix `v` ([`Version::parse_tag`]).

use std::{cmp::Ordering, fmt};

/// The longest name of a release that is read as a version, in bytes.
const MAX_TAG_BYTES: usize = 64;

/// One pre-release identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Identifier {
    /// Only digits, without a leading zero.
    Numeric(u64),
    /// Letters, digits and `-`, with at least one non-digit.
    Alphanumeric(String),
}

/// A version after Semantic Versioning 2.0.0.
///
/// Two versions are equal (`==`) when they are written the same, build identifiers
/// included; which one is newer says [`Version::precedence`], which ignores the build
/// identifiers as the specification asks.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Version {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Vec<Identifier>,
    build: Vec<String>,
}

/// Why a text is not a version.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not a version: {reason}")]
pub struct VersionFault {
    /// What is wrong, in plain words.
    pub reason: String,
}

fn fault(reason: impl Into<String>) -> VersionFault {
    VersionFault {
        reason: reason.into(),
    }
}

impl Version {
    /// Reads `text` strictly as `MAJOR.MINOR.PATCH[-PRE][+BUILD]`, without a prefix.
    pub fn parse(text: &str) -> Result<Self, VersionFault> {
        let (rest, build) = match text.split_once('+') {
            Some((rest, build)) => (rest, Some(build)),
            None => (text, None),
        };
        let (core, pre) = match rest.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (rest, None),
        };
        let numbers: Vec<&str> = core.split('.').collect();
        let [major, minor, patch] = numbers[..] else {
            return Err(fault("it needs exactly three numbers, MAJOR.MINOR.PATCH"));
        };
        let pre = match pre {
            None => Vec::new(),
            Some(pre) => identifiers(pre, "pre-release")?
                .into_iter()
                .map(pre_release_identifier)
                .collect::<Result<_, _>>()?,
        };
        let build = match build {
            None => Vec::new(),
            Some(build) => identifiers(build, "build")?
                .into_iter()
                .map(str::to_owned)
                .collect(),
        };
        Ok(Self {
            major: number(major)?,
            minor: number(minor)?,
            patch: number(patch)?,
            pre,
            build,
        })
    }

    /// Reads the name of a release: a version, optionally with the prefix `v`
    /// (`v1.2.0`). At most 64 bytes.
    pub fn parse_tag(text: &str) -> Result<Self, VersionFault> {
        if text.len() > MAX_TAG_BYTES {
            return Err(fault(format!(
                "the name is longer than {MAX_TAG_BYTES} bytes"
            )));
        }
        Self::parse(text.strip_prefix('v').unwrap_or(text))
    }

    /// The version of this program.
    pub fn current() -> Self {
        Self::parse(crate::CURRENT_VERSION).unwrap_or(Self {
            major: 0,
            minor: 0,
            patch: 0,
            pre: Vec::new(),
            build: Vec::new(),
        })
    }

    /// Whether the version has pre-release identifiers (`1.0.0-rc.1`).
    pub fn is_prerelease(&self) -> bool {
        !self.pre.is_empty()
    }

    /// Which of the two versions is newer, by the precedence of Semantic Versioning 2.0.0:
    /// build identifiers do not count.
    pub fn precedence(&self, other: &Self) -> Ordering {
        let core =
            (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch));
        if core != Ordering::Equal {
            return core;
        }
        // A version without pre-release identifiers counts more than one with them.
        match (self.pre.is_empty(), other.pre.is_empty()) {
            (true, true) => return Ordering::Equal,
            (true, false) => return Ordering::Greater,
            (false, true) => return Ordering::Less,
            (false, false) => {}
        }
        for (mine, theirs) in self.pre.iter().zip(&other.pre) {
            let order = match (mine, theirs) {
                (Identifier::Numeric(mine), Identifier::Numeric(theirs)) => mine.cmp(theirs),
                (Identifier::Numeric(_), Identifier::Alphanumeric(_)) => Ordering::Less,
                (Identifier::Alphanumeric(_), Identifier::Numeric(_)) => Ordering::Greater,
                (Identifier::Alphanumeric(mine), Identifier::Alphanumeric(theirs)) => {
                    mine.as_bytes().cmp(theirs.as_bytes())
                }
            };
            if order != Ordering::Equal {
                return order;
            }
        }
        // All identifiers so far are equal: more identifiers count more.
        self.pre.len().cmp(&other.pre.len())
    }
}

/// The dot-separated identifiers of `text`, each non-empty and made only of ASCII letters,
/// digits and `-`.
fn identifiers<'a>(text: &'a str, what: &str) -> Result<Vec<&'a str>, VersionFault> {
    let parts: Vec<&str> = text.split('.').collect();
    for part in &parts {
        if part.is_empty() {
            return Err(fault(format!("an empty {what} identifier")));
        }
        if !part
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return Err(fault(format!(
                "a {what} identifier holds a character other than ASCII letters, digits and -"
            )));
        }
    }
    Ok(parts)
}

/// A pre-release identifier: a number without a leading zero, or text with a non-digit.
fn pre_release_identifier(text: &str) -> Result<Identifier, VersionFault> {
    if text.bytes().all(|byte| byte.is_ascii_digit()) {
        number(text).map(Identifier::Numeric)
    } else {
        Ok(Identifier::Alphanumeric(text.to_owned()))
    }
}

/// A number of the version: digits only, no leading zero, at most 64 bits.
fn number(text: &str) -> Result<u64, VersionFault> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(fault(format!("\"{text}\" is not a number")));
    }
    if text.len() > 1 && text.starts_with('0') {
        return Err(fault(format!("\"{text}\" has a leading zero")));
    }
    text.parse::<u64>()
        .map_err(|_| fault(format!("\"{text}\" is too large")))
}

impl fmt::Display for Version {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}.{}", self.major, self.minor, self.patch)?;
        for (index, identifier) in self.pre.iter().enumerate() {
            let lead = if index == 0 { '-' } else { '.' };
            match identifier {
                Identifier::Numeric(number) => write!(formatter, "{lead}{number}")?,
                Identifier::Alphanumeric(text) => write!(formatter, "{lead}{text}")?,
            }
        }
        for (index, identifier) in self.build.iter().enumerate() {
            let lead = if index == 0 { '+' } else { '.' };
            write!(formatter, "{lead}{identifier}")?;
        }
        Ok(())
    }
}
