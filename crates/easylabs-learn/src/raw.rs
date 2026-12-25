//! The files as they are written: the shapes the TOML reader fills in before anything is
//! checked. Every structure refuses unknown fields.

use crate::{Condition, Place};
use easylabs_ir::BlockId;
use serde::{Deserialize, Serialize};

/// A text as written: either language may be missing here; the reader refuses that.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawText {
    #[serde(default)]
    pub(crate) en: Option<String>,
    #[serde(default)]
    pub(crate) de: Option<String>,
}

/// A lesson file.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawLesson {
    pub(crate) schema_version: i64,
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) requires: Vec<String>,
    pub(crate) title: RawText,
    pub(crate) goal: RawText,
    pub(crate) needs: RawText,
    #[serde(default)]
    pub(crate) outcomes: Vec<RawText>,
    pub(crate) steps: Vec<RawStep>,
}

/// One step as written; `kind` says which.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum RawStep {
    Explain {
        id: String,
        #[serde(default)]
        place: Option<Place>,
        text: RawText,
    },
    Terms {
        id: String,
        #[serde(default)]
        place: Option<Place>,
        #[serde(default)]
        text: Option<RawText>,
        terms: Vec<String>,
    },
    Task {
        id: String,
        #[serde(default)]
        place: Option<Place>,
        text: RawText,
        condition: Condition,
    },
    Question {
        id: String,
        #[serde(default)]
        place: Option<Place>,
        text: RawText,
        correct_answers: usize,
        answers: Vec<RawAnswer>,
    },
}

/// One answer as written.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawAnswer {
    pub(crate) text: RawText,
    pub(crate) correct: bool,
    pub(crate) reason: RawText,
}

/// The glossary file.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawGlossary {
    pub(crate) schema_version: i64,
    pub(crate) groups: Vec<RawGroup>,
    pub(crate) entries: Vec<RawEntry>,
}

/// One topic of the glossary as written.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawGroup {
    pub(crate) id: String,
    pub(crate) title: RawText,
}

/// One glossary entry as written.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawEntry {
    pub(crate) id: String,
    pub(crate) group: String,
    pub(crate) term: RawText,
    pub(crate) summary: RawText,
    pub(crate) detail: RawText,
    #[serde(default)]
    pub(crate) see_also: Vec<String>,
    #[serde(default)]
    pub(crate) blocks: Vec<BlockId>,
    #[serde(default)]
    pub(crate) codes: Vec<String>,
}
