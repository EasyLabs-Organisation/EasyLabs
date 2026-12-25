//! Why lessons, the glossary or the progress file were refused, and why a call failed.

use easylabs_ir::{Language, WriteError};

/// The short name of a language in messages: `en`, `de`.
pub(crate) fn tag(language: Language) -> &'static str {
    match language {
        Language::En => "en",
        Language::De => "de",
    }
}

/// Why lessons, the glossary or the progress file were refused, or why a call failed. Each
/// kind has a stable code `EL-LEARN-<NNN>`.
///
/// `file` names the file a problem was found in: the name of a built-in file such as
/// `lessons/01-first-model.toml`, or the file name of an own lesson. `place` names the
/// field inside the file, such as `steps[2].text`. The messages are English and meant for
/// the people who write lessons; the window explains the code in the language of the user.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LearnError {
    /// The file is not valid TOML, for example because a key stands twice.
    #[error("{file}: not valid TOML: {detail}")]
    Syntax {
        /// The file.
        file: String,
        /// What the TOML reader found.
        detail: String,
    },
    /// A field is missing, unknown or of the wrong kind, or a structure was written as a list.
    #[error("{file}: not a file of the expected kind: {detail}")]
    NotThisFormat {
        /// The file.
        file: String,
        /// What was found and what was expected.
        detail: String,
    },
    /// The file states a schema version this build does not read.
    #[error(
        "{file}: schema version {found} is not supported; this build reads version {supported}"
    )]
    UnsupportedVersion {
        /// The file.
        file: String,
        /// The version the file states.
        found: i64,
        /// The version this build reads.
        supported: u32,
    },
    /// A text lacks one of the two languages. There is no fallback to the other language.
    #[error("{file}: {place}: the text has no {} version", tag(*.language))]
    MissingLanguage {
        /// The file.
        file: String,
        /// The field that holds the text.
        place: String,
        /// The language that is missing.
        language: Language,
    },
    /// A text is empty or holds a character that has no place in a text, such as a control
    /// character or a character that reverses the direction of writing.
    #[error("{file}: {place} ({}): {reason}", tag(*.language))]
    InvalidText {
        /// The file.
        file: String,
        /// The field that holds the text.
        place: String,
        /// The language of the text.
        language: Language,
        /// What is wrong with it.
        reason: String,
    },
    /// A name is not an identifier, or an error code does not have the form `EL-XX-NNN`.
    #[error("{file}: {place}: \"{value}\" is not valid: {reason}")]
    InvalidName {
        /// The file.
        file: String,
        /// The field that holds the name.
        place: String,
        /// The name, cut to a readable length.
        value: String,
        /// The rule it breaks.
        reason: String,
    },
    /// Two things that need distinct names have the same one.
    #[error("{file}: the {what} \"{id}\" appears twice")]
    Duplicate {
        /// The file where the second one was found.
        file: String,
        /// What kind of thing: `lesson`, `step`, `glossary entry`, `group`, `term`.
        what: &'static str,
        /// The repeated name.
        id: String,
    },
    /// A reference leads to nothing: a prerequisite, a glossary entry, a group, a command
    /// or a block that does not exist.
    #[error("{file}: {place}: there is no {what} \"{id}\"")]
    UnknownReference {
        /// The file.
        file: String,
        /// The field that holds the reference.
        place: String,
        /// What kind of thing is referred to.
        what: &'static str,
        /// The name that leads nowhere.
        id: String,
    },
    /// The prerequisites of some lessons form a circle, so none of them could ever be opened.
    #[error("the prerequisites form a circle: {}", circle(lessons))]
    PrerequisiteCycle {
        /// The lessons of the circle, each needing the next; the last needs the first.
        lessons: Vec<String>,
    },
    /// A question does not have exactly the declared number of right answers, has no right
    /// answer, has only right answers, or has fewer than two answers.
    #[error("{file}: {place}: {reason}")]
    AnswerCount {
        /// The file.
        file: String,
        /// The question.
        place: String,
        /// What does not add up.
        reason: String,
    },
    /// A file, a text or a list is larger than the limits of the caller allow.
    #[error("{file}: {place}: {found} is more than the limit of {limit}")]
    TooLarge {
        /// The file.
        file: String,
        /// What is too large: `the file`, a text or a list.
        place: String,
        /// The size found, in bytes or entries.
        found: u64,
        /// The limit.
        limit: u64,
    },
    /// A file or folder could not be read.
    #[error("{file}: could not be read: {detail}")]
    File {
        /// The file or folder.
        file: String,
        /// What the operating system or the reader reported.
        detail: String,
    },
    /// The folder of own lessons holds more lesson files than the limit allows. Nothing of
    /// it was read.
    #[error("the folder of own lessons holds more than {limit} lesson files; none was read")]
    TooManyFiles {
        /// The largest number of lesson files.
        limit: usize,
    },
    /// An own lesson has the id of a built-in lesson, which it may not replace.
    #[error("{file}: the lesson \"{id}\" is built in and cannot be replaced by an own lesson")]
    ShadowsBuiltIn {
        /// The own file.
        file: String,
        /// The id.
        id: String,
    },
    /// Two glossary entries claim the same block or error code, so "What is this?" would have
    /// two answers.
    #[error(
        "the {what} \"{link}\" is claimed by the glossary entries \"{first}\" and \"{second}\""
    )]
    AmbiguousLink {
        /// `block` or `error code`.
        what: &'static str,
        /// The block id or error code.
        link: String,
        /// The first entry.
        first: String,
        /// The second entry.
        second: String,
    },
    /// The condition of a task can never be met or is always met.
    #[error("{file}: {place}: {reason}")]
    InvalidCondition {
        /// The file.
        file: String,
        /// The condition.
        place: String,
        /// What is wrong with it.
        reason: String,
    },
    /// The progress file exists but cannot be used. It is left as it is.
    #[error("the progress file is damaged and was left as it is: {detail}")]
    ProgressDamaged {
        /// What is wrong with it.
        detail: String,
    },
    /// Saving would replace a progress file that cannot be read. Set it aside first with
    /// [`Progress::set_aside`](crate::Progress::set_aside).
    #[error("the progress file there cannot be read and was not replaced: {detail}")]
    WouldReplaceDamaged {
        /// Why the file there cannot be read.
        detail: String,
    },
    /// Writing the progress file failed. The code is the code of the [`WriteError`].
    #[error(transparent)]
    Write(#[from] WriteError),
    /// No lesson has this id.
    #[error("there is no lesson \"{lesson}\"")]
    UnknownLesson {
        /// The id that was asked for.
        lesson: String,
    },
    /// The lesson has no step with this id.
    #[error("the lesson \"{lesson}\" has no step \"{step}\"")]
    UnknownStep {
        /// The lesson.
        lesson: String,
        /// The id that was asked for.
        step: String,
    },
    /// The step is done in another way: an explanation is confirmed, a task is checked, a
    /// question is answered.
    #[error("the step \"{step}\" of the lesson \"{lesson}\" is {found}, not {expected}")]
    WrongStepKind {
        /// The lesson.
        lesson: String,
        /// The step.
        step: String,
        /// The kind the call is for.
        expected: &'static str,
        /// The kind the step is.
        found: &'static str,
    },
    /// An answer was chosen that the question does not have.
    #[error("answer {index} was chosen, but the question has {count} answers")]
    NoSuchAnswer {
        /// The chosen answer, counted from 0.
        index: usize,
        /// The number of answers.
        count: usize,
    },
    /// The lesson cannot be worked on before its prerequisites are complete.
    #[error("the lesson \"{lesson}\" needs these lessons first: {}", missing.join(", "))]
    Locked {
        /// The lesson.
        lesson: String,
        /// The prerequisites that are not complete.
        missing: Vec<String>,
    },
}

fn circle(lessons: &[String]) -> String {
    let mut text: Vec<String> = lessons.iter().map(|id| format!("\"{id}\"")).collect();
    if let Some(first) = text.first().cloned() {
        text.push(first);
    }
    text.join(" needs ")
}

/// Every code a [`LearnError`] of this crate's own can have, in rising order. A
/// [`LearnError::Write`] carries the code of the write error instead.
const CODES: [&str; 23] = [
    "EL-LEARN-001",
    "EL-LEARN-002",
    "EL-LEARN-003",
    "EL-LEARN-004",
    "EL-LEARN-005",
    "EL-LEARN-006",
    "EL-LEARN-007",
    "EL-LEARN-008",
    "EL-LEARN-009",
    "EL-LEARN-010",
    "EL-LEARN-011",
    "EL-LEARN-012",
    "EL-LEARN-013",
    "EL-LEARN-014",
    "EL-LEARN-015",
    "EL-LEARN-016",
    "EL-LEARN-020",
    "EL-LEARN-021",
    "EL-LEARN-023",
    "EL-LEARN-024",
    "EL-LEARN-025",
    "EL-LEARN-026",
    "EL-LEARN-027",
];

impl LearnError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Syntax { .. } => "EL-LEARN-001",
            Self::NotThisFormat { .. } => "EL-LEARN-002",
            Self::UnsupportedVersion { .. } => "EL-LEARN-003",
            Self::MissingLanguage { .. } => "EL-LEARN-004",
            Self::InvalidText { .. } => "EL-LEARN-005",
            Self::InvalidName { .. } => "EL-LEARN-006",
            Self::Duplicate { .. } => "EL-LEARN-007",
            Self::UnknownReference { .. } => "EL-LEARN-008",
            Self::PrerequisiteCycle { .. } => "EL-LEARN-009",
            Self::AnswerCount { .. } => "EL-LEARN-010",
            Self::TooLarge { .. } => "EL-LEARN-011",
            Self::File { .. } => "EL-LEARN-012",
            Self::TooManyFiles { .. } => "EL-LEARN-013",
            Self::ShadowsBuiltIn { .. } => "EL-LEARN-014",
            Self::AmbiguousLink { .. } => "EL-LEARN-015",
            Self::InvalidCondition { .. } => "EL-LEARN-016",
            Self::ProgressDamaged { .. } => "EL-LEARN-020",
            Self::WouldReplaceDamaged { .. } => "EL-LEARN-021",
            Self::Write(error) => error.code(),
            Self::UnknownLesson { .. } => "EL-LEARN-023",
            Self::UnknownStep { .. } => "EL-LEARN-024",
            Self::WrongStepKind { .. } => "EL-LEARN-025",
            Self::NoSuchAnswer { .. } => "EL-LEARN-026",
            Self::Locked { .. } => "EL-LEARN-027",
        }
    }

    /// Every code this crate gives its own errors, in rising order, for the explanations
    /// in `easylabs-i18n`. Write errors carry the code of `easylabs-ir` instead.
    pub fn all_codes() -> &'static [&'static str] {
        &CODES
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_of_codes_holds_exactly_the_codes_in_use() {
        let samples = [
            LearnError::Syntax {
                file: String::new(),
                detail: String::new(),
            },
            LearnError::Locked {
                lesson: String::new(),
                missing: Vec::new(),
            },
            LearnError::TooManyFiles { limit: 1 },
        ];
        for sample in samples {
            assert!(LearnError::all_codes().contains(&sample.code()));
        }
        assert_eq!(LearnError::all_codes().len(), 23);
        assert_eq!(LearnError::all_codes().last(), Some(&"EL-LEARN-027"));
    }

    #[test]
    fn a_circle_is_written_as_a_chain_back_to_its_start() {
        let error = LearnError::PrerequisiteCycle {
            lessons: vec!["a".to_owned(), "b".to_owned()],
        };
        assert_eq!(
            error.to_string(),
            "the prerequisites form a circle: \"a\" needs \"b\" needs \"a\""
        );
    }
}
