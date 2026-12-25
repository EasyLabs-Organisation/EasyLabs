//! The form of the parameters of one block, made from the description of the block.

use crate::{
    Arg, BlockTexts, Msg, SnapshotHistory,
    numbers::{NumberFault, parse_decimal, parse_whole, value_text},
};
use easylabs_api::{BlockSpec, ParamKind, ParamSpec, Source};
use easylabs_i18n::Language;
use easylabs_ir::{BlockId, GraphLimits, ParamValue};
use std::collections::BTreeMap;

/// How many steps a form keeps for undo, unless told otherwise. It matches the default of
/// the setting for the graph canvas.
pub const DEFAULT_HISTORY_LIMIT: usize = 1_000;

/// What a field says about the text in it.
#[derive(Debug, Clone, PartialEq)]
pub enum FieldState {
    /// No value is stated; the default of the block applies.
    Default,
    /// A value is stated.
    Set,
    /// The text in the field cannot be used, or the value that is stated is not usable.
    /// The message says why.
    Invalid(Msg),
}

/// What an entry into a field means for the parameters of the node.
#[derive(Debug, Clone, PartialEq)]
pub enum FieldEdit {
    /// The parameter has this value now.
    Set(ParamValue),
    /// The parameter is no longer stated; the default of the block applies.
    Reset,
    /// The entry is refused. The text stays in the field, nothing else changes.
    Invalid(Msg),
}

/// One parameter in the form.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamField {
    /// The name of the parameter.
    pub name: String,
    /// The kind of value.
    pub kind: ParamKind,
    /// One sentence about the parameter.
    pub summary: String,
    /// The text in the field: what the person typed, or the value written in the language
    /// of the form. Empty for a parameter without value and without default.
    pub text: String,
    /// The default written in the language of the form; `None` if the block has none, which
    /// means the parameter has to be stated.
    pub default_text: Option<String>,
    /// What the field says about its text.
    pub state: FieldState,
}

/// Where the behaviour of the block comes from, as the form shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceView {
    /// A formula.
    Formula(String),
    /// A script.
    Script(String),
    /// Compiled code built into EasyLabs, which has no source text to show.
    Native {
        /// The block.
        block: BlockId,
    },
}

/// Whether the block can be copied into the project as a variant.
#[derive(Debug, Clone, PartialEq)]
pub enum VariantOffer {
    /// A variant can be made.
    Available,
    /// The block already is a variant of this block.
    IsVariantOf(BlockId),
    /// A variant cannot be made, for the reason in the message.
    NotPossible(Msg),
}

/// The parameters of one block as a form: the main parameters, "Advanced", and the source.
///
/// The form keeps what a person typed, checks it, and tells what changed in the node.
/// An entry that cannot be used stays in its field with a message and changes nothing. All
/// changes can be taken back; typing in one field counts as one step until
/// [`finish_edit`](Self::finish_edit) is called (when the field loses focus).
#[derive(Debug, Clone, PartialEq)]
pub struct ParamForm {
    /// The parameters shown first.
    pub main: Vec<ParamField>,
    /// The parameters under "Advanced".
    pub advanced: Vec<ParamField>,
    /// The source of the block.
    pub source: SourceView,
    /// Whether a variant can be made.
    pub variant: VariantOffer,
    /// The names of stated parameters that the block does not have, sorted. They stay in
    /// the values.
    pub unknown: Vec<String>,
    specs: Vec<ParamSpec>,
    values: BTreeMap<String, ParamValue>,
    language: Language,
    max_text_bytes: Option<usize>,
    history: SnapshotHistory<BTreeMap<String, ParamValue>>,
    session: u64,
}

impl ParamForm {
    /// The form of `spec` for a node that states the parameters `given`, with numbers
    /// written and read in `language`.
    pub fn new(spec: &BlockSpec, given: &BTreeMap<String, ParamValue>, language: Language) -> Self {
        let mut form = Self {
            main: Vec::new(),
            advanced: Vec::new(),
            source: match &spec.source {
                Source::Native => SourceView::Native {
                    block: spec.id.clone(),
                },
                Source::Formula(text) => SourceView::Formula(text.clone()),
                Source::Script(text) => SourceView::Script(text.clone()),
            },
            variant: match (&spec.origin, &spec.source) {
                (Some(origin), _) => VariantOffer::IsVariantOf(origin.clone()),
                (None, Source::Native) => {
                    VariantOffer::NotPossible(Msg::new("form.variant.native"))
                }
                (None, _) => VariantOffer::Available,
            },
            unknown: given
                .keys()
                .filter(|name| spec.param(name).is_none())
                .cloned()
                .collect(),
            specs: spec.params.clone(),
            values: given.clone(),
            language,
            max_text_bytes: None,
            history: SnapshotHistory::new(DEFAULT_HISTORY_LIMIT),
            session: 0,
        };
        form.rebuild();
        form
    }

    /// The same form with the text limit of the project: a text parameter longer than
    /// [`GraphLimits::max_text_bytes`] is refused.
    #[must_use]
    pub fn with_limits(mut self, limits: &GraphLimits) -> Self {
        self.max_text_bytes = Some(limits.max_text_bytes);
        self
    }

    /// The same form with the sentences of the block in `language`, where the block has
    /// them; a parameter without a text keeps its English summary.
    #[must_use]
    pub fn with_texts(mut self, texts: &BlockTexts, language: Language) -> Self {
        for spec in &mut self.specs {
            let found = texts.params.get(&spec.name).map(|text| text.get(language));
            if let Some(summary) = found.filter(|summary| !summary.is_empty()) {
                summary.clone_into(&mut spec.summary);
            }
        }
        self.rebuild();
        self
    }

    /// The same form keeping at most `limit` steps for undo.
    #[must_use]
    pub fn with_history_limit(mut self, limit: usize) -> Self {
        self.history = SnapshotHistory::new(limit);
        self
    }

    /// The parameters the node states now, including those the block does not have.
    pub fn values(&self) -> &BTreeMap<String, ParamValue> {
        &self.values
    }

    /// Whether the block has parameters under "Advanced".
    pub fn has_advanced(&self) -> bool {
        !self.advanced.is_empty()
    }

    /// Whether no field is invalid.
    pub fn is_valid(&self) -> bool {
        self.main
            .iter()
            .chain(&self.advanced)
            .all(|field| !matches!(field.state, FieldState::Invalid(_)))
    }

    /// Takes `text` as the new entry of the field `name`.
    ///
    /// An empty entry takes the parameter back to its default, or is refused where there
    /// is none. Anything else has to be a value of the kind of the parameter, in the written
    /// form of the language of the form. A refused entry stays in the field with its
    /// message; the values do not change and no step for undo is made.
    pub fn edit(&mut self, name: &str, text: &str) -> FieldEdit {
        let Some(index) = self.index_of(name) else {
            return FieldEdit::Invalid(unknown(name));
        };
        let outcome = self.interpret(&self.specs[index], text);
        match &outcome {
            FieldEdit::Set(value) => self.commit(index, Some(value.clone())),
            FieldEdit::Reset => self.commit(index, None),
            FieldEdit::Invalid(_) => {}
        }
        if let Some(field) = self.field_mut(name) {
            field.text = text.to_owned();
            field.state = match &outcome {
                FieldEdit::Set(_) => FieldState::Set,
                FieldEdit::Reset => FieldState::Default,
                FieldEdit::Invalid(msg) => FieldState::Invalid(msg.clone()),
            };
        }
        outcome
    }

    /// Takes the parameter `name` back to its default and shows the default in the field.
    /// A parameter without default cannot be reset.
    pub fn reset(&mut self, name: &str) -> FieldEdit {
        let Some(index) = self.index_of(name) else {
            return FieldEdit::Invalid(unknown(name));
        };
        if self.specs[index].default.is_none() {
            let msg = Msg::new("form.param.no_default").with("name", Arg::Text(name.to_owned()));
            return FieldEdit::Invalid(msg);
        }
        self.commit(index, None);
        let shown = self.field_for(&self.specs[index]);
        if let Some(field) = self.field_mut(name) {
            *field = shown;
        }
        FieldEdit::Reset
    }

    /// Ends the entry in the current field: the next entry is a new step for undo.
    pub fn finish_edit(&mut self) {
        self.session = self.session.wrapping_add(1);
    }

    /// Takes back the last step. Says whether there was one.
    pub fn undo(&mut self) -> bool {
        let restored = self.history.undo();
        self.restore(restored)
    }

    /// Repeats the step taken back last. Says whether there was one.
    pub fn redo(&mut self) -> bool {
        let restored = self.history.redo();
        self.restore(restored)
    }

    /// Whether there is a step to take back.
    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    /// Whether there is a step to repeat.
    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    fn restore(&mut self, values: Option<BTreeMap<String, ParamValue>>) -> bool {
        let Some(values) = values else { return false };
        self.values = values;
        self.rebuild();
        true
    }

    fn index_of(&self, name: &str) -> Option<usize> {
        self.specs.iter().position(|spec| spec.name == name)
    }

    fn field_mut(&mut self, name: &str) -> Option<&mut ParamField> {
        self.main
            .iter_mut()
            .chain(&mut self.advanced)
            .find(|field| field.name == name)
    }

    fn commit(&mut self, index: usize, value: Option<ParamValue>) {
        let before = self.values.clone();
        let name = self.specs[index].name.clone();
        match value {
            Some(value) => self.values.insert(name, value),
            None => self.values.remove(&name),
        };
        let key = self
            .session
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .wrapping_add(index as u64);
        self.history.commit(before, self.values.clone(), Some(key));
    }

    fn rebuild(&mut self) {
        let (mut main, mut advanced) = (Vec::new(), Vec::new());
        for spec in &self.specs {
            let field = self.field_for(spec);
            if spec.advanced {
                advanced.push(field);
            } else {
                main.push(field);
            }
        }
        self.main = main;
        self.advanced = advanced;
    }

    /// The field for a parameter, as the values say it should look.
    fn field_for(&self, spec: &ParamSpec) -> ParamField {
        let language = self.language;
        let default_text = spec
            .default
            .as_ref()
            .map(|value| value_text(value, language));
        let (text, state) = match self.values.get(&spec.name) {
            Some(stated) => match spec.kind.convert(stated) {
                Some(value) => (value_text(&value, language), FieldState::Set),
                None => (
                    value_text(stated, language),
                    FieldState::Invalid(
                        Msg::new("form.param.wrong_kind")
                            .with("found", kind_word(stated.kind()))
                            .with("expected", kind_word(&spec.kind.to_string())),
                    ),
                ),
            },
            None => match &default_text {
                Some(default) => (default.clone(), FieldState::Default),
                None => (
                    String::new(),
                    FieldState::Invalid(Msg::new("form.param.empty_required")),
                ),
            },
        };
        ParamField {
            name: spec.name.clone(),
            kind: spec.kind,
            summary: spec.summary.clone(),
            text,
            default_text,
            state,
        }
    }

    /// What `text` means for the parameter `spec`.
    fn interpret(&self, spec: &ParamSpec, text: &str) -> FieldEdit {
        let shown = text.trim();
        let empty = match spec.kind {
            ParamKind::Text => text.is_empty(),
            _ => shown.is_empty(),
        };
        if empty {
            return if spec.default.is_some() {
                FieldEdit::Reset
            } else {
                FieldEdit::Invalid(Msg::new("form.param.empty_required"))
            };
        }
        let refused = |key: &'static str| {
            FieldEdit::Invalid(Msg::new(key).with("text", Arg::Text(shown.to_owned())))
        };
        match spec.kind {
            ParamKind::Int => match parse_whole(text) {
                Ok(value) => FieldEdit::Set(ParamValue::Int(value)),
                Err(NumberFault::TooLarge) => refused("form.param.too_large"),
                Err(_) => refused("form.param.not_whole"),
            },
            ParamKind::Float => match parse_decimal(text, self.language) {
                Ok(value) => FieldEdit::Set(ParamValue::Float(value)),
                Err(NumberFault::TooLarge) => refused("form.param.too_large"),
                Err(NumberFault::Ambiguous) => refused("form.param.ambiguous"),
                Err(_) => refused("form.param.not_a_number"),
            },
            ParamKind::Bool => match shown.to_lowercase().as_str() {
                "true" | "yes" | "ja" | "1" => FieldEdit::Set(ParamValue::Bool(true)),
                "false" | "no" | "nein" | "0" => FieldEdit::Set(ParamValue::Bool(false)),
                _ => refused("form.param.not_a_switch"),
            },
            ParamKind::Text => match self.max_text_bytes {
                Some(maximum) if text.len() > maximum => FieldEdit::Invalid(
                    Msg::new("form.param.too_long")
                        .with("length", Arg::Count(text.len() as u64))
                        .with("maximum", Arg::Count(maximum as u64)),
                ),
                _ => FieldEdit::Set(ParamValue::Text(text.to_owned())),
            },
        }
    }
}

fn unknown(name: &str) -> Msg {
    Msg::new("form.param.unknown").with("name", Arg::Text(name.to_owned()))
}

/// The kind of a value as a word of the interface (`int` is "whole number"); a kind the
/// texts do not know stands as it is.
fn kind_word(kind: &str) -> Arg {
    match kind {
        "int" => Arg::Word("form.kind.int".into()),
        "float" => Arg::Word("form.kind.float".into()),
        "bool" => Arg::Word("form.kind.bool".into()),
        "text" => Arg::Word("form.kind.text".into()),
        other => Arg::Code(other.to_owned()),
    }
}
