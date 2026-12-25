//! Reading a lesson file or the glossary file: every value after the form is known.

use crate::{
    Answer, Glossary, GlossaryEntry, Group, LearnError, LearnLimits, Lesson, Origin, Step,
    StepKind, Text,
    decode::{decode, is_code, printable},
    raw::{RawAnswer, RawEntry, RawGlossary, RawLesson, RawStep, RawText},
    text::text_fault,
};
use easylabs_ir::{Language, check_identifier};
use std::collections::BTreeSet;

/// Turns the written form into checked values; knows the file and the limits.
pub(crate) struct Reader<'a> {
    pub(crate) source: &'a str,
    pub(crate) limits: Option<&'a LearnLimits>,
}

impl Reader<'_> {
    fn too_large(&self, place: &str, found: usize, limit: usize) -> LearnError {
        LearnError::TooLarge {
            file: self.source.to_owned(),
            place: place.to_owned(),
            found: u64::try_from(found).unwrap_or(u64::MAX),
            limit: u64::try_from(limit).unwrap_or(u64::MAX),
        }
    }

    /// Checks the length of a list against the limit `pick` chooses.
    fn list(
        &self,
        place: &str,
        length: usize,
        pick: fn(&LearnLimits) -> usize,
    ) -> Result<(), LearnError> {
        match self.limits.map(pick) {
            Some(limit) if length > limit => Err(self.too_large(place, length, limit)),
            _ => Ok(()),
        }
    }

    pub(crate) fn file_size(&self, bytes: usize) -> Result<(), LearnError> {
        match self.limits.map(|limits| limits.max_file_bytes) {
            Some(limit) if u64::try_from(bytes).unwrap_or(u64::MAX) > limit => {
                Err(LearnError::TooLarge {
                    file: self.source.to_owned(),
                    place: "the file".to_owned(),
                    found: u64::try_from(bytes).unwrap_or(u64::MAX),
                    limit,
                })
            }
            _ => Ok(()),
        }
    }

    fn one_language(
        &self,
        value: Option<String>,
        place: &str,
        language: Language,
    ) -> Result<String, LearnError> {
        let Some(value) = value else {
            return Err(LearnError::MissingLanguage {
                file: self.source.to_owned(),
                place: place.to_owned(),
                language,
            });
        };
        if let Some(reason) = text_fault(&value) {
            return Err(LearnError::InvalidText {
                file: self.source.to_owned(),
                place: place.to_owned(),
                language,
                reason,
            });
        }
        if let Some(limit) = self.limits.map(|limits| limits.max_text_bytes)
            && value.len() > limit
        {
            return Err(self.too_large(place, value.len(), limit));
        }
        Ok(value)
    }

    pub(crate) fn text(&self, raw: RawText, place: &str) -> Result<Text, LearnError> {
        let en = self.one_language(raw.en, place, Language::En)?;
        let de = self.one_language(raw.de, place, Language::De)?;
        Ok(Text::new(en, de))
    }

    pub(crate) fn name(&self, value: &str, place: &str) -> Result<String, LearnError> {
        let limit = self
            .limits
            .map_or(usize::MAX, |limits| limits.max_identifier_bytes);
        check_identifier(value, limit).map_err(|fault| LearnError::InvalidName {
            file: self.source.to_owned(),
            place: place.to_owned(),
            value: printable(value),
            reason: fault.to_string(),
        })?;
        Ok(value.to_owned())
    }

    fn names(&self, values: &[String], place: &str) -> Result<Vec<String>, LearnError> {
        self.list(place, values.len(), |limits| limits.max_list_entries)?;
        values
            .iter()
            .enumerate()
            .map(|(index, value)| self.name(value, &format!("{place}[{index}]")))
            .collect()
    }

    fn duplicate(&self, what: &'static str, id: &str) -> LearnError {
        LearnError::Duplicate {
            file: self.source.to_owned(),
            what,
            id: id.to_owned(),
        }
    }

    fn answer(&self, raw: RawAnswer, place: &str) -> Result<Answer, LearnError> {
        Ok(Answer {
            text: self.text(raw.text, &format!("{place}.text"))?,
            correct: raw.correct,
            reason: self.text(raw.reason, &format!("{place}.reason"))?,
        })
    }

    fn step(&self, raw: RawStep, place: &str) -> Result<Step, LearnError> {
        let text_at = |name: &str| format!("{place}.{name}");
        let (id, step_place, kind) = match raw {
            RawStep::Explain {
                id,
                place: area,
                text,
            } => (
                id,
                area,
                StepKind::Explain {
                    text: self.text(text, &text_at("text"))?,
                },
            ),
            RawStep::Terms {
                id,
                place: area,
                text,
                terms,
            } => {
                let text = text
                    .map(|text| self.text(text, &text_at("text")))
                    .transpose()?;
                let terms = self.names(&terms, &text_at("terms"))?;
                (id, area, StepKind::Terms { text, terms })
            }
            RawStep::Task {
                id,
                place: area,
                text,
                condition,
            } => {
                let at = text_at("condition");
                if let Some(reason) = condition.fault() {
                    return Err(LearnError::InvalidCondition {
                        file: self.source.to_owned(),
                        place: at,
                        reason: reason.to_owned(),
                    });
                }
                match &condition {
                    crate::Condition::GraphHasBlock { block, .. } => {
                        self.name(block.as_str(), &format!("{at}.block"))?;
                    }
                    crate::Condition::CommandRan { command } => {
                        self.name(command, &format!("{at}.command"))?;
                    }
                    _ => {}
                }
                let text = self.text(text, &text_at("text"))?;
                (id, area, StepKind::Task { text, condition })
            }
            RawStep::Question {
                id,
                place: area,
                text,
                correct_answers,
                answers,
            } => {
                self.list(&text_at("answers"), answers.len(), |limits| {
                    limits.max_answers
                })?;
                let text = self.text(text, &text_at("text"))?;
                let answers = answers
                    .into_iter()
                    .enumerate()
                    .map(|(index, answer)| {
                        self.answer(answer, &format!("{place}.answers[{index}]"))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                self.answer_count(place, correct_answers, &answers)?;
                let question = crate::Question {
                    text,
                    correct_answers,
                    answers,
                };
                (id, area, StepKind::Question(question))
            }
        };
        Ok(Step {
            id: self.name(&id, &format!("{place}.id"))?,
            place: step_place,
            kind,
        })
    }

    fn answer_count(
        &self,
        place: &str,
        declared: usize,
        answers: &[Answer],
    ) -> Result<(), LearnError> {
        let right = answers.iter().filter(|answer| answer.correct).count();
        let reason = if answers.len() < 2 {
            Some(format!(
                "a question needs at least two answers, it has {}",
                answers.len()
            ))
        } else if right != declared {
            Some(format!(
                "{declared} right answers are declared, {right} are marked right"
            ))
        } else if right == 0 {
            Some("no answer is marked right".to_owned())
        } else if right == answers.len() {
            Some("every answer is marked right".to_owned())
        } else {
            None
        };
        match reason {
            Some(reason) => Err(LearnError::AnswerCount {
                file: self.source.to_owned(),
                place: place.to_owned(),
                reason,
            }),
            None => Ok(()),
        }
    }

    /// Checks every value of a lesson file and gives the lesson.
    pub(crate) fn lesson(&self, raw: RawLesson, origin: Origin) -> Result<Lesson, LearnError> {
        let id = self.name(&raw.id, "id")?;
        let requires = self.names(&raw.requires, "requires")?;
        if requires.contains(&id) {
            return Err(LearnError::PrerequisiteCycle { lessons: vec![id] });
        }
        let mut seen = BTreeSet::new();
        if let Some(twice) = requires
            .iter()
            .find(|required| !seen.insert(required.as_str()))
        {
            return Err(self.duplicate("prerequisite", twice));
        }
        self.list("outcomes", raw.outcomes.len(), |limits| {
            limits.max_list_entries
        })?;
        self.list("steps", raw.steps.len(), |limits| limits.max_steps)?;
        let title = self.text(raw.title, "title")?;
        let goal = self.text(raw.goal, "goal")?;
        let needs = self.text(raw.needs, "needs")?;
        let outcomes = raw
            .outcomes
            .into_iter()
            .enumerate()
            .map(|(index, outcome)| self.text(outcome, &format!("outcomes[{index}]")))
            .collect::<Result<Vec<_>, _>>()?;
        let steps = raw
            .steps
            .into_iter()
            .enumerate()
            .map(|(index, step)| self.step(step, &format!("steps[{index}]")))
            .collect::<Result<Vec<_>, _>>()?;
        if steps.is_empty() {
            return Err(LearnError::NotThisFormat {
                file: self.source.to_owned(),
                detail: "a lesson needs at least one step".to_owned(),
            });
        }
        let mut seen = BTreeSet::new();
        if let Some(twice) = steps.iter().find(|step| !seen.insert(step.id.as_str())) {
            return Err(self.duplicate("step", &twice.id));
        }
        Ok(Lesson {
            id,
            origin,
            title,
            goal,
            outcomes,
            needs,
            requires,
            steps,
        })
    }

    fn entry(&self, raw: RawEntry, place: &str) -> Result<GlossaryEntry, LearnError> {
        let at = |name: &str| format!("{place}.{name}");
        let blocks = raw
            .blocks
            .into_iter()
            .enumerate()
            .map(|(index, block)| {
                self.name(block.as_str(), &format!("{place}.blocks[{index}]"))?;
                Ok(block)
            })
            .collect::<Result<Vec<_>, LearnError>>()?;
        for (index, code) in raw.codes.iter().enumerate() {
            if !is_code(code) {
                return Err(LearnError::InvalidName {
                    file: self.source.to_owned(),
                    place: format!("{place}.codes[{index}]"),
                    value: printable(code),
                    reason: "an error code has the form EL-<CRATE>-<NNN>".to_owned(),
                });
            }
        }
        Ok(GlossaryEntry {
            id: self.name(&raw.id, &at("id"))?,
            group: self.name(&raw.group, &at("group"))?,
            term: self.text(raw.term, &at("term"))?,
            summary: self.text(raw.summary, &at("summary"))?,
            detail: self.text(raw.detail, &at("detail"))?,
            see_also: self.names(&raw.see_also, &at("see_also"))?,
            blocks,
            codes: raw.codes,
        })
    }

    /// Checks every value of the glossary file and gives the glossary.
    pub(crate) fn glossary(&self, raw: RawGlossary) -> Result<Glossary, LearnError> {
        let groups = raw
            .groups
            .into_iter()
            .enumerate()
            .map(|(index, group)| {
                Ok(Group {
                    id: self.name(&group.id, &format!("groups[{index}].id"))?,
                    title: self.text(group.title, &format!("groups[{index}].title"))?,
                })
            })
            .collect::<Result<Vec<_>, LearnError>>()?;
        let entries = raw
            .entries
            .into_iter()
            .enumerate()
            .map(|(index, entry)| self.entry(entry, &format!("entries[{index}]")))
            .collect::<Result<Vec<_>, _>>()?;
        let mut seen = BTreeSet::new();
        if let Some(twice) = groups.iter().find(|group| !seen.insert(group.id.as_str())) {
            return Err(self.duplicate("group", &twice.id));
        }
        let mut seen = BTreeSet::new();
        if let Some(twice) = entries.iter().find(|entry| !seen.insert(entry.id.as_str())) {
            return Err(self.duplicate("glossary entry", &twice.id));
        }
        Ok(Glossary { groups, entries })
    }
}

/// Reads an own lesson from the text of its file, under `limits`. `source` names the file
/// in messages. The lesson is checked on its own; whether its prerequisites and glossary
/// terms exist is checked when it joins a [`Catalog`](crate::Catalog).
pub fn read_lesson(source: &str, text: &str, limits: &LearnLimits) -> Result<Lesson, LearnError> {
    let reader = Reader {
        source,
        limits: Some(limits),
    };
    reader.file_size(text.len())?;
    reader.lesson(decode(source, text)?, Origin::Own)
}

/// Reads a built-in lesson, which is not held to limits.
pub(crate) fn read_builtin_lesson(source: &str, text: &str) -> Result<Lesson, LearnError> {
    let reader = Reader {
        source,
        limits: None,
    };
    reader.lesson(decode(source, text)?, Origin::BuiltIn)
}

/// Reads the glossary, which is built in and not held to limits.
pub(crate) fn read_glossary(source: &str, text: &str) -> Result<Glossary, LearnError> {
    let reader = Reader {
        source,
        limits: None,
    };
    reader.glossary(decode(source, text)?)
}
