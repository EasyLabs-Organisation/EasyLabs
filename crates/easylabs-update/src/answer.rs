//! Reading the answer: a JSON list of releases in the format of the public releases
//! interface of GitHub, of which only `tag_name`, `name`, `body`, `published_at`, `draft`
//! and `prerelease` are read. Everything else is ignored, the address fields (`html_url`
//! and the like) included.

use crate::{
    CheckOptions, MAX_NOTES_CHARS, MAX_NOTES_LINES, MAX_TITLE_CHARS, RELEASES_ASKED, ReleaseSource,
    UpdateError, Version, clean_block, clean_line,
};
use serde::{
    Deserialize, Deserializer,
    de::{self, DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor},
};
use std::{cmp::Ordering, fmt};

/// A day, as the release names it (`published_at`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReleaseDate {
    /// The year.
    pub year: u16,
    /// The month, 1 to 12.
    pub month: u8,
    /// The day, 1 to 31.
    pub day: u8,
}

/// A release newer than this program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRelease {
    /// Its version.
    pub version: Version,
    /// Its title, cleaned and shortened; `None` if it has none.
    pub title: Option<String>,
    /// The day it was published, if the answer names a valid one.
    pub date: Option<ReleaseDate>,
    /// What changed, as plain text: cleaned, shortened, never interpreted.
    pub notes: String,
    /// Whether the notes were shortened.
    pub notes_cut: bool,
    /// The download page, built from [`crate::RELEASES_URL`] and the checked name of the
    /// release; never an address of the answer.
    pub page: String,
}

/// What the check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finding {
    /// This program is the newest published version.
    UpToDate {
        /// The newest published version.
        latest: Version,
    },
    /// A newer version is published.
    Newer(Box<NewRelease>),
    /// This program is newer than the newest published version.
    Ahead {
        /// The newest published version.
        latest: Version,
    },
    /// The list holds no release at all.
    NothingPublished,
    /// The list holds releases, but none of them counts: drafts, pre-releases unless they
    /// are asked for, and names that are not versions are left out (see [`Skipped`]).
    NoneThatCounts,
}

/// The entries of the answer that were not considered, by reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Skipped {
    /// Drafts.
    pub drafts: usize,
    /// Pre-releases, by their flag or their version.
    pub prereleases: usize,
    /// Entries whose name is not a version or whose fields are not of the right kind.
    pub invalid: usize,
}

/// How much of the list of releases the answer held. Every entry of the answer is looked
/// at; the list itself may be longer than one answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Coverage {
    /// The entries of the answer.
    pub entries: usize,
    /// Whether the answer holds as many entries as were asked for ([`crate::RELEASES_ASKED`])
    /// or more, so that the list may go on with releases published before them, which were
    /// not looked at. A finding then holds for these entries only.
    pub may_go_on: bool,
}

/// The result of a check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The version of this program.
    pub current: Version,
    /// What was found.
    pub finding: Finding,
    /// What was not considered.
    pub skipped: Skipped,
    /// How much of the list was looked at.
    pub coverage: Coverage,
}

/// Reads `body`, the answer of the list of releases of `source`, and compares it with
/// `current`. Sends nothing.
pub fn judge(
    body: &[u8],
    source: &ReleaseSource,
    current: &Version,
    options: &CheckOptions,
) -> Result<Report, UpdateError> {
    let Tally {
        entries,
        skipped,
        newest,
        ..
    } = read(body, options)?;
    let coverage = Coverage {
        entries,
        may_go_on: entries >= RELEASES_ASKED,
    };
    let finding = match newest {
        None if entries == 0 => Finding::NothingPublished,
        None => Finding::NoneThatCounts,
        Some((latest, tag, raw)) => match latest.precedence(current) {
            Ordering::Equal => Finding::UpToDate { latest },
            Ordering::Less => Finding::Ahead { latest },
            Ordering::Greater => Finding::Newer(Box::new(new_release(latest, &tag, &raw, source))),
        },
    };
    Ok(Report {
        current: current.clone(),
        finding,
        skipped,
        coverage,
    })
}

/// What the person sees of the release `raw`, named `tag`, of version `version`.
fn new_release(
    version: Version,
    tag: &str,
    raw: &RawRelease,
    source: &ReleaseSource,
) -> NewRelease {
    let title = raw
        .name
        .as_ref()
        .and_then(Loose::text)
        .map(|name| clean_line(name, MAX_TITLE_CHARS).text)
        .filter(|title| !title.is_empty());
    let notes = raw
        .body
        .as_ref()
        .and_then(Loose::text)
        .map(|body| clean_block(body, MAX_NOTES_CHARS, MAX_NOTES_LINES))
        .unwrap_or_default();
    NewRelease {
        version,
        title,
        date: raw
            .published
            .as_ref()
            .and_then(Loose::text)
            .and_then(release_date),
        notes: notes.text,
        notes_cut: notes.cut,
        page: source.release_page(tag),
    }
}

/// A flag of a release: absent or `null` is `false`; anything but a boolean is not valid.
fn flag(value: Option<&Loose>) -> Option<bool> {
    match value {
        None | Some(Loose::Null) => Some(false),
        Some(Loose::Bool(value)) => Some(*value),
        Some(Loose::Text(_) | Loose::Other) => None,
    }
}

/// The day of a time written `YYYY-MM-DDTHH:MM:SSZ`, if it is a real one.
fn release_date(text: &str) -> Option<ReleaseDate> {
    let bytes = text.as_bytes();
    if bytes.len() != 20 {
        return None;
    }
    let digits = |range: std::ops::Range<usize>| -> Option<u16> {
        let part = text.get(range)?;
        part.bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| part.parse().ok())
            .flatten()
    };
    let marks = [
        (4, b'-'),
        (7, b'-'),
        (10, b'T'),
        (13, b':'),
        (16, b':'),
        (19, b'Z'),
    ];
    if !marks.iter().all(|(index, mark)| bytes[*index] == *mark) {
        return None;
    }
    let year = digits(0..4)?;
    let month = u8::try_from(digits(5..7)?).ok()?;
    let day = u8::try_from(digits(8..10)?).ok()?;
    let (hour, minute, second) = (digits(11..13)?, digits(14..16)?, digits(17..19)?);
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    let valid = (1..=days).contains(&day) && hour < 24 && minute < 60 && second <= 60;
    valid.then_some(ReleaseDate { year, month, day })
}

// --- Reading the JSON ---------------------------------------------------------------------

/// A value of a field that is read, whatever kind it has.
#[derive(Debug)]
enum Loose {
    Text(String),
    Bool(bool),
    Null,
    Other,
}

impl Loose {
    fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }
}

struct LooseVisitor;

impl<'de> Visitor<'de> for LooseVisitor {
    type Value = Loose;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("any value")
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Loose, E> {
        Ok(Loose::Text(value.to_owned()))
    }

    fn visit_string<E: de::Error>(self, value: String) -> Result<Loose, E> {
        Ok(Loose::Text(value))
    }

    fn visit_bool<E: de::Error>(self, value: bool) -> Result<Loose, E> {
        Ok(Loose::Bool(value))
    }

    fn visit_unit<E: de::Error>(self) -> Result<Loose, E> {
        Ok(Loose::Null)
    }

    fn visit_none<E: de::Error>(self) -> Result<Loose, E> {
        Ok(Loose::Null)
    }

    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Loose, E> {
        Ok(Loose::Other)
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Loose, E> {
        Ok(Loose::Other)
    }

    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Loose, E> {
        Ok(Loose::Other)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Loose, A::Error> {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(Loose::Other)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Loose, A::Error> {
        while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(Loose::Other)
    }
}

impl<'de> Deserialize<'de> for Loose {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(LooseVisitor)
    }
}

/// The fields of one release that are read.
#[derive(Debug, Default)]
struct RawRelease {
    tag: Option<Loose>,
    name: Option<Loose>,
    body: Option<Loose>,
    published: Option<Loose>,
    draft: Option<Loose>,
    prerelease: Option<Loose>,
    /// Whether one of these fields is named twice, which leaves its value in doubt.
    repeated: bool,
}

/// One entry of the list: a release, or something else.
#[derive(Debug)]
enum Entry {
    Release(RawRelease),
    NotAnObject,
}

struct EntryVisitor;

impl<'de> Visitor<'de> for EntryVisitor {
    type Value = Entry;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a release")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Entry, A::Error> {
        let mut raw = RawRelease::default();
        while let Some(key) = map.next_key::<String>()? {
            let slot = match key.as_str() {
                "tag_name" => &mut raw.tag,
                "name" => &mut raw.name,
                "body" => &mut raw.body,
                "published_at" => &mut raw.published,
                "draft" => &mut raw.draft,
                "prerelease" => &mut raw.prerelease,
                _ => {
                    map.next_value::<IgnoredAny>()?;
                    continue;
                }
            };
            let value = map.next_value::<Loose>()?;
            if slot.replace(value).is_some() {
                raw.repeated = true;
            }
        }
        Ok(Entry::Release(raw))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Entry, A::Error> {
        LooseVisitor.visit_seq(seq).map(|_| Entry::NotAnObject)
    }

    fn visit_str<E: de::Error>(self, _: &str) -> Result<Entry, E> {
        Ok(Entry::NotAnObject)
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Entry, E> {
        Ok(Entry::NotAnObject)
    }

    fn visit_unit<E: de::Error>(self) -> Result<Entry, E> {
        Ok(Entry::NotAnObject)
    }

    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Entry, E> {
        Ok(Entry::NotAnObject)
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Entry, E> {
        Ok(Entry::NotAnObject)
    }

    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Entry, E> {
        Ok(Entry::NotAnObject)
    }
}

impl<'de> Deserialize<'de> for Entry {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(EntryVisitor)
    }
}

/// The list, judged entry by entry while it is read: every entry counts, whatever their
/// number, and none is kept but the newest. The bound of the answer
/// ([`crate::MAX_BODY_BYTES`]) bounds the work.
struct Tally {
    include_prereleases: bool,
    entries: usize,
    skipped: Skipped,
    newest: Option<(Version, String, RawRelease)>,
}

impl Tally {
    fn add(&mut self, entry: Entry) {
        self.entries += 1;
        let skipped = &mut self.skipped;
        let Entry::Release(raw) = entry else {
            skipped.invalid += 1;
            return;
        };
        let (Some(tag), Some(draft), Some(prerelease)) = (
            raw.tag.as_ref().and_then(Loose::text),
            flag(raw.draft.as_ref()),
            flag(raw.prerelease.as_ref()),
        ) else {
            skipped.invalid += 1;
            return;
        };
        if raw.repeated {
            skipped.invalid += 1;
            return;
        }
        if draft {
            skipped.drafts += 1;
            return;
        }
        let Ok(version) = Version::parse_tag(tag) else {
            skipped.invalid += 1;
            return;
        };
        if (prerelease || version.is_prerelease()) && !self.include_prereleases {
            skipped.prereleases += 1;
            return;
        }
        let newer = self
            .newest
            .as_ref()
            .is_none_or(|(best, _, _)| version.precedence(best) == Ordering::Greater);
        if newer {
            let tag = tag.to_owned();
            self.newest = Some((version, tag, raw));
        }
    }
}

impl<'de> DeserializeSeed<'de> for &mut Tally {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for &mut Tally {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a list of releases")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while let Some(entry) = seq.next_element::<Entry>()? {
            self.add(entry);
        }
        Ok(())
    }
}

/// Reads `body` as a list of releases and judges every entry of it.
fn read(body: &[u8], options: &CheckOptions) -> Result<Tally, UpdateError> {
    let unreadable = |error: serde_json::Error| UpdateError::Unreadable {
        detail: clean_line(&error.to_string(), 200).text,
    };
    let first = body.iter().find(|byte| !byte.is_ascii_whitespace());
    if first == Some(&b'[') {
        let mut tally = Tally {
            include_prereleases: options.include_prereleases,
            entries: 0,
            skipped: Skipped::default(),
            newest: None,
        };
        let mut reader = serde_json::Deserializer::from_slice(body);
        (&mut tally).deserialize(&mut reader).map_err(unreadable)?;
        reader.end().map_err(unreadable)?;
        return Ok(tally);
    }
    match serde_json::from_slice::<IgnoredAny>(body) {
        Ok(_) => Err(UpdateError::WrongShape),
        Err(error) => Err(unreadable(error)),
    }
}
