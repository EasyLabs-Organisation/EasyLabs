//! What a presenter hands over: the code, the values of the error and the actions.

use super::{FixAction, Presentation, SettingsPage};
use crate::{Arg, Msg, Place, diag_texts::diagnostic_texts};
use easylabs_i18n::Language;
use easylabs_ir::NodeId;

/// The values of one error, as the explanation of its code asks for them.
pub(super) struct Typed {
    pub(super) code: String,
    pub(super) fields: Vec<(&'static str, Arg)>,
    pub(super) actions: Vec<FixAction>,
}

impl Typed {
    /// An error with the code `code` and no values yet.
    pub(super) fn new(code: &str) -> Self {
        Self {
            code: code.to_owned(),
            fields: Vec::new(),
            actions: Vec::new(),
        }
    }

    /// An error known by its code alone.
    pub(super) fn bare(code: &str) -> Self {
        Self::new(code)
    }

    /// A text value.
    #[must_use]
    pub(super) fn text(mut self, name: &'static str, value: impl ToString) -> Self {
        self.fields.push((name, Arg::Text(value.to_string())));
        self
    }

    /// A node value.
    #[must_use]
    pub(super) fn node(self, node: &NodeId) -> Self {
        self.text("node", node)
    }

    /// An action to offer, after those already there.
    #[must_use]
    pub(super) fn then(mut self, action: FixAction) -> Self {
        self.actions.push(action);
        self
    }

    /// Offers to jump to `node` if there is one.
    #[must_use]
    pub(super) fn with_node(self, node: Option<&NodeId>) -> Self {
        match node {
            Some(node) => self.then(FixAction::FocusNode(node.clone())),
            None => self,
        }
    }

    /// For an error known by its code alone: the actions that fit the code. Does nothing for
    /// an error that came with values, which chose its actions itself.
    #[must_use]
    pub(super) fn with_actions_by_code(mut self, code: &str) -> Self {
        if !self.fields.is_empty() {
            return self;
        }
        let number: u32 = code
            .rsplit('-')
            .next()
            .and_then(|digits| digits.parse().ok())
            .unwrap_or(0);
        let retry = code == "EL-WB-001"
            || code.starts_with("EL-COMP-") && matches!(number, 102 | 203 | 306..=309 | 311 | 405);
        if retry {
            self.actions.push(FixAction::Retry);
        }
        if code.starts_with("EL-COMP-") && matches!(number, 301..=304) {
            self.actions
                .push(FixAction::OpenSettings(SettingsPage::Components));
        }
        self
    }
}

/// Whether the explanation of a code can be drawn with the values at hand.
enum Status {
    /// The explanation exists and every value it needs is there.
    Explained,
    /// Nobody explains this code; the general message of `easylabs-i18n` names it.
    Unknown,
    /// The explanation needs values the failure does not carry.
    NeedsMore,
}

fn status(code: &str, fields: &[(&'static str, Arg)]) -> Status {
    let Ok(texts) = diagnostic_texts() else {
        return Status::Unknown;
    };
    match texts.translator(Language::En).error_placeholders(code) {
        None => Status::Unknown,
        Some(needed) => {
            let supplied =
                |name: &str| name == "code" || fields.iter().any(|(given, _)| *given == name);
            if needed.iter().all(|name| supplied(name)) {
                Status::Explained
            } else {
                Status::NeedsMore
            }
        }
    }
}

/// The presentation of an error with the message the core gave and the place it sits at.
pub(super) fn build(typed: Typed, message: &str, place: &Place) -> Presentation {
    let Typed {
        code,
        fields,
        actions,
    } = typed;
    let part = |name: &str| match status(&code, &fields) {
        Status::NeedsMore => {
            Msg::new(format!("diag.general.{name}")).with("code", Arg::Code(code.clone()))
        }
        Status::Explained => fields.iter().fold(
            Msg::new(format!("error.{code}.{name}")),
            |msg, (field, value)| msg.with(*field, value.clone()),
        ),
        Status::Unknown => Msg::new(format!("error.{code}.{name}")),
    };
    Presentation {
        what: part("what"),
        why: part("why"),
        fix: part("fix"),
        technical: format!("{code}\n{message}\nplace: {place}"),
        code,
        actions,
    }
}
