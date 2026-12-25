//! The report of one import: what was not carried over, what was assumed, and what another
//! part of the import carries.

use easylabs_ir::PREVIEW_CHARACTERS;
use serde::Serialize;
use serde_json::Value;
use std::cell::{Cell, RefCell};

/// The longest field name an entry shows, in characters: a path of a few nested keys, each
/// already cut to [`PREVIEW_CHARACTERS`] by [`crate::path::key`]. A longer one is cut.
const MAX_FIELD_CHARACTERS: usize = 4 * PREVIEW_CHARACTERS;

/// The bytes the entries of reports may still take.
#[derive(Clone, Copy)]
struct Left {
    /// For the old file that is carried now.
    file: u64,
    /// For this and all later files together.
    all: u64,
}

thread_local! {
    /// The bytes the entries of reports may still take on this thread, or `None` for no
    /// bound (see [`ReportBudget`]).
    static BUDGET: Cell<Option<Left>> = const { Cell::new(None) };
    /// The fields of entries carried elsewhere that the bound left out, with the format of
    /// their report, while a [`ReportBudget`] lives: another part may still fail to carry
    /// such a field, and then its entry counts as lost
    /// ([`ImportReport::not_carried_elsewhere`]).
    static OMITTED_ELSEWHERE: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
}

/// A bound for the entries of the reports made on this thread while it lives: an entry
/// past it is left out and counted in [`ImportReport::omitted`]. A migration sets one for
/// each old file, so that what it holds and writes about a file grows at most with the file,
/// and what it holds and writes about all files keeps a bound whatever their number.
pub(crate) struct ReportBudget {
    previous: Option<Left>,
    omitted: Vec<(String, String)>,
}

impl ReportBudget {
    /// Allows `file` bytes of entries from now on, besides those about the file as a whole,
    /// and `all` bytes with those.
    pub(crate) fn install(file: u64, all: u64) -> Self {
        let previous = BUDGET.with(|budget| budget.replace(Some(Left { file, all })));
        let omitted = OMITTED_ELSEWHERE.with(RefCell::take);
        Self { previous, omitted }
    }

    /// The bytes still allowed: for the file, and for all entries.
    pub(crate) fn left(&self) -> (u64, u64) {
        let left = BUDGET.with(Cell::get);
        left.map_or((u64::MAX, u64::MAX), |left| (left.file, left.all))
    }
}

impl Drop for ReportBudget {
    fn drop(&mut self) {
        BUDGET.with(|budget| budget.set(self.previous));
        let earlier = std::mem::take(&mut self.omitted);
        OMITTED_ELSEWHERE.with(|omitted| *omitted.borrow_mut() = earlier);
    }
}

/// Whether an entry of `bytes` bytes still fits; if it does, it is counted. An entry about the
/// file as a whole (`whole_file`) only has to fit among those of all files.
fn take(bytes: u64, whole_file: bool) -> bool {
    BUDGET.with(|budget| {
        let Some(left) = budget.get() else {
            return true;
        };
        let file = left.file.checked_sub(bytes);
        let Some(all) = left.all.checked_sub(bytes) else {
            return false;
        };
        if file.is_none() && !whole_file {
            return false;
        }
        budget.set(Some(Left {
            file: file.unwrap_or(left.file),
            all,
        }));
        true
    })
}

/// How many entries of each kind a report leaves out because its bound was reached.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Omitted {
    /// Fields not carried over that are not listed.
    pub lost: u64,
    /// Assumed values that are not listed.
    pub assumed: u64,
    /// Fields carried elsewhere that are not listed.
    pub elsewhere: u64,
    /// Fields of the new files that hold a place or a name of this machine and are not
    /// listed.
    pub places: u64,
}

impl Omitted {
    /// All entries left out.
    pub fn total(&self) -> u64 {
        self.lost
            .saturating_add(self.assumed)
            .saturating_add(self.elsewhere)
            .saturating_add(self.places)
    }
}

/// One entry of an [`ImportReport`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReportItem {
    /// The field of the old file, for example `training.lr` or `nodes[2].code`.
    pub field: String,
    /// The value, as compact JSON, shortened to
    /// [`PREVIEW_CHARACTERS`](easylabs_ir::PREVIEW_CHARACTERS) characters.
    pub value: String,
    /// Why the entry is there, in one sentence.
    pub reason: String,
}

/// What one import did with every field of the old file that is not carried over as it
/// was.
///
/// A field that is carried over unchanged into the new files is not listed. Every other
/// field is listed in one of three places, so that nothing is lost without a word:
///
/// * [`lost`](Self::lost): the new files do not hold it;
/// * [`assumed`](Self::assumed): the new files hold a value the old file did not state, or
///   a changed one, such as a name that had to become an identifier;
/// * [`elsewhere`](Self::elsewhere): another part of the import carries it, for example the
///   graph importer of `easylabs-ir`.
///
/// A migration lists in [`places`](Self::places) besides which fields of the new files hold
/// a place or a name of this machine, so that the user learns of them before the project is
/// passed on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ImportReport {
    /// The format of the old file.
    pub format: String,
    /// Fields the new files do not hold.
    pub lost: Vec<ReportItem>,
    /// Values the new files hold that the old file did not state as they are.
    pub assumed: Vec<ReportItem>,
    /// Fields another part of the import carries; `reason` names that part.
    pub elsewhere: Vec<ReportItem>,
    /// Fields of the new files that hold a folder of this machine, its name or the name of
    /// its user, as the old file did: `graphs/a.json: nodes[0].params.source`, after an
    /// entry `(graphs/a.json)` for the file. The value is shown with the place replaced.
    pub places: Vec<ReportItem>,
    /// Entries left out because the bound for the report of the file was reached. Every
    /// field is still in one of the three kinds: these are counted, not listed.
    pub omitted: Omitted,
}

impl ImportReport {
    /// An empty report for a file of `format`.
    pub fn new(format: impl Into<String>) -> Self {
        Self {
            format: format.into(),
            ..Self::default()
        }
    }

    /// Whether every field was carried over: nothing is listed or counted as lost.
    pub fn is_complete(&self) -> bool {
        self.lost.is_empty() && self.omitted.lost == 0
    }

    /// The fields listed as lost, in order.
    pub fn lost_fields(&self) -> Vec<&str> {
        self.lost.iter().map(|item| item.field.as_str()).collect()
    }

    /// The fields listed as assumed, in order.
    pub fn assumed_fields(&self) -> Vec<&str> {
        self.assumed
            .iter()
            .map(|item| item.field.as_str())
            .collect()
    }

    /// The fields another part of the import carries, in order.
    pub fn elsewhere_fields(&self) -> Vec<&str> {
        self.elsewhere
            .iter()
            .map(|item| item.field.as_str())
            .collect()
    }

    /// Lists `field` with `value` as not carried over.
    pub(crate) fn lose(&mut self, field: impl Into<String>, value: &Value, reason: &str) {
        add(
            &mut self.lost,
            &mut self.omitted.lost,
            item(field, preview(value), reason),
        );
    }

    /// Lists `field` with the value `shown` as not carried over.
    pub(crate) fn lose_shown(&mut self, field: impl Into<String>, shown: String, reason: &str) {
        add(
            &mut self.lost,
            &mut self.omitted.lost,
            item(field, shorten(&shown), reason),
        );
    }

    /// Lists `field` as holding `value`, which the old file did not state as it is.
    pub(crate) fn assume(&mut self, field: impl Into<String>, value: &Value, reason: &str) {
        add(
            &mut self.assumed,
            &mut self.omitted.assumed,
            item(field, preview(value), reason),
        );
    }

    /// As [`assume`](Self::assume), for a text of the import itself, `shown`.
    pub(crate) fn assume_shown(&mut self, field: impl Into<String>, shown: String, reason: &str) {
        add(
            &mut self.assumed,
            &mut self.omitted.assumed,
            item(field, shorten(&shown), reason),
        );
    }

    /// Lists `field` as carried by another part of the import, named in `by`.
    pub(crate) fn elsewhere(&mut self, field: impl Into<String>, value: &Value, by: &str) {
        let field = field.into();
        let listed = add(
            &mut self.elsewhere,
            &mut self.omitted.elsewhere,
            item(field.clone(), preview(value), by),
        );
        if !listed {
            let format = self.format.clone();
            OMITTED_ELSEWHERE.with(|omitted| omitted.borrow_mut().push((format, field)));
        }
    }

    /// Lists `field` of a new file as holding a place or a name of this machine in the text
    /// `shown`, in which it is replaced already.
    pub(crate) fn keep_place(&mut self, field: String, shown: String, reason: &str) {
        add(
            &mut self.places,
            &mut self.omitted.places,
            item(field, shown, reason),
        );
    }

    /// Moves every entry of `field`, and of the fields inside it, from
    /// [`ImportReport::elsewhere`] to [`ImportReport::lost`], with `reason`: the part that
    /// was to carry it did not. Entries of it that the bound left out move from
    /// [`Omitted::elsewhere`] to [`Omitted::lost`]. Returns whether there was one.
    pub(crate) fn not_carried_elsewhere(&mut self, field: &str, reason: &str) -> bool {
        let inside = |other: &str| {
            other == field
                || other
                    .strip_prefix(field)
                    .is_some_and(|rest| rest.starts_with(['.', '[']))
                || field
                    .strip_prefix(other)
                    .is_some_and(|rest| rest.starts_with(['.', '[']))
        };
        let (moved, kept): (Vec<ReportItem>, Vec<ReportItem>) = std::mem::take(&mut self.elsewhere)
            .into_iter()
            .partition(|entry| inside(&entry.field));
        self.elsewhere = kept;
        let mut found = !moved.is_empty();
        let left_out = OMITTED_ELSEWHERE.with(|omitted| {
            let mut omitted = omitted.borrow_mut();
            let before = omitted.len();
            omitted.retain(|(format, other)| !(*format == self.format && inside(other)));
            u64::try_from(before - omitted.len()).unwrap_or(u64::MAX)
        });
        if left_out > 0 {
            found = true;
            self.omitted.elsewhere = self.omitted.elsewhere.saturating_sub(left_out);
            self.omitted.lost = self.omitted.lost.saturating_add(left_out);
        }
        for entry in moved {
            // The entry was counted when it was listed; it only changes its kind.
            self.lost.push(ReportItem {
                reason: shorten_reason(&format!(
                    "{reason} (it was to be carried by {})",
                    entry.reason
                )),
                ..entry
            });
        }
        found
    }
}

/// Adds `entry` to `list` if the bound of the reports allows it, and counts it in
/// `omitted` otherwise. Returns whether it was listed.
///
/// An entry for the file as a whole or one of its new files (a field in parentheses, such
/// as `(file)`) is listed whatever the bound of the file: a file has few of them, and they say
/// the most. Only the bound for the entries of all files holds for these too.
fn add(list: &mut Vec<ReportItem>, omitted: &mut u64, entry: ReportItem) -> bool {
    // What the entry takes in the written report, with its names and indentation.
    let bytes = entry.field.len() + entry.value.len() + entry.reason.len() + 96;
    let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
    if take(bytes, entry.field.starts_with('(')) {
        list.push(entry);
        true
    } else {
        *omitted = omitted.saturating_add(1);
        false
    }
}

/// An entry. The field and the reason have the places of this machine replaced (see the
/// module `redact`), but for the fixed names of fields; the field is cut after
/// [`MAX_FIELD_CHARACTERS`] characters.
fn item(field: impl Into<String>, value: String, reason: &str) -> ReportItem {
    let field = field.into();
    let field = crate::redact::redact_field(&field);
    let mut shown: String = field.chars().take(MAX_FIELD_CHARACTERS).collect();
    if field.chars().count() > MAX_FIELD_CHARACTERS {
        shown.push('…');
    }
    ReportItem {
        field: shown,
        value,
        reason: shorten_reason(reason),
    }
}

/// `reason` with the places of this machine replaced and control characters escaped. A
/// reason is a sentence of this crate that may quote short texts of the old file.
pub(crate) fn shorten_reason(reason: &str) -> String {
    escaped(&crate::redact::redact_sentence(reason))
}

/// `field`, the place of a field of an old file, as [`shorten_reason`] shows a sentence.
pub(crate) fn clean_field(field: &str) -> String {
    escaped(&crate::redact::redact_field(field))
}

/// `text` with control characters escaped.
fn escaped(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    for character in text.chars() {
        push_escaped(&mut shown, character);
    }
    shown
}

/// Adds `character` to `shown`, a control character as its escape.
fn push_escaped(shown: &mut String, character: char) {
    if character.is_control() {
        shown.extend(character.escape_default());
    } else {
        shown.push(character);
    }
}

/// `value` as compact JSON, shortened to [`PREVIEW_CHARACTERS`] characters. JSON writes
/// every control character of a text as an escape, so the result holds none.
pub fn preview(value: &Value) -> String {
    shorten(&value.to_string())
}

/// `text` shortened to [`PREVIEW_CHARACTERS`] characters, with control characters escaped.
/// During a migration, the places of this machine are replaced first (see the module
/// `redact`).
pub(crate) fn shorten(text: &str) -> String {
    cut(&crate::redact::redact(text))
}

/// [`shorten`] for one key of an old file: the fixed name of a field stays.
pub(crate) fn shorten_key(key: &str) -> String {
    cut(&crate::redact::redact_key(key))
}

/// The first [`PREVIEW_CHARACTERS`] characters of `text`, with control characters escaped.
fn cut(text: &str) -> String {
    let mut shown = String::new();
    for (count, character) in text.chars().enumerate() {
        if count == PREVIEW_CHARACTERS {
            shown.push('…');
            break;
        }
        push_escaped(&mut shown, character);
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redact::Redaction;

    /// With the field shown as `<user>.steps`, it would stay listed as carried by a part of the
    /// import that did not carry it.
    #[test]
    fn a_field_that_was_not_carried_counts_as_lost_whatever_the_user_is_called() {
        let names = [("training".to_owned(), "<user>")];
        let _redaction = Redaction::install_with(&[], &names);
        let mut report = ImportReport::new("test");
        report.elsewhere("training.steps", &Value::from(5), "the recipe import");
        assert!(report.not_carried_elsewhere("training", "no recipe made"));
        assert_eq!(report.lost_fields(), ["training.steps"]);
        assert!(report.elsewhere.is_empty());
    }
}
