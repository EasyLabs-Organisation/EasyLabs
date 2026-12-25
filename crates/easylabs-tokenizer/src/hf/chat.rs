//! Chat templates, without a template engine.
//!
//! A chat template is a Jinja program. Instead of running it, this crate knows two templates
//! by their exact text (the SHA-256 of it) and writes what they write with plain code. Any
//! other template is reported as not supported; raw text can still be encoded.

use super::{HfTokenizer, SpecialTokenText, json::shown};
use crate::TokenizerError;
use std::ops::Range;

/// The SHA-256 of the chat template of SmolLM2-135M-Instruct (`chat_template` in
/// `tokenizer_config.json`).
const SMOLLM2_SHA256: &str = "872be49dbb638044ad01b60388f48d469ff2980e5f0dccdc22ec907db54d0788";
/// The SHA-256 of the chat template of Qwen3.5 (`chat_template.jinja`, the same text as
/// `chat_template` in `tokenizer_config.json`).
const QWEN35_SHA256: &str = "273d8e0e683b885071fb17e08d71e5f2a5ddfb5309756181681de4f5a1822d80";
/// The system prompt SmolLM2 puts first when the chat has none.
const SMOLLM2_SYSTEM: &str = "You are a helpful AI assistant named SmolLM, trained by Hugging Face";

/// A chat template this crate reproduces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatTemplate {
    /// The ChatML template of SmolLM2: a default system prompt if the chat has none, then
    /// each message as `<|im_start|>role\ncontent<|im_end|>\n`.
    SmolLm2,
    /// The ChatML template of Qwen3.5, for text messages without tools: contents trimmed,
    /// the thought of an answer after the last question in `<think>` tags, the system
    /// message only first.
    Qwen35,
}

/// Who wrote a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatRole {
    /// Instructions for the model.
    System,
    /// The person.
    User,
    /// The model.
    Assistant,
}

impl ChatRole {
    /// The name the templates write.
    fn name(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::User => "user",
            Self::Assistant => "assistant",
        }
    }
}

/// One message of a chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    /// Who wrote it.
    pub role: ChatRole,
    /// The text.
    pub content: String,
}

/// The options of a template, as `apply_chat_template` of `transformers` takes them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChatOptions {
    /// Whether the start of an answer of the model is written at the end.
    pub add_generation_prompt: bool,
    /// Qwen3.5 only: whether the answer may start with a thought. Without it, the
    /// generation prompt holds an empty thought.
    pub enable_thinking: bool,
}

impl ChatTemplate {
    /// The template with this text. Line ends are taken as `transformers` reads a
    /// `.jinja` file: `\r\n` and `\r` count as `\n`. An unknown text is an error that
    /// names its SHA-256.
    pub fn recognize(template: &str) -> Result<Self, TokenizerError> {
        let text = template.replace("\r\n", "\n").replace('\r', "\n");
        let fingerprint = easylabs_ir::fingerprint(text.as_bytes());
        match fingerprint.as_str() {
            SMOLLM2_SHA256 => Ok(Self::SmolLm2),
            QWEN35_SHA256 => Ok(Self::Qwen35),
            _ => Err(TokenizerError::ChatTemplateUnsupported {
                detail: format!(
                    "the template with SHA-256 {fingerprint} is not one of the known ones \
                     (SmolLM2, Qwen3.5); only raw text can be encoded"
                ),
            }),
        }
    }

    /// Writes the chat as the template does.
    pub fn render(
        self,
        messages: &[ChatMessage],
        options: &ChatOptions,
    ) -> Result<String, TokenizerError> {
        self.render_within(messages, options, usize::MAX)
    }

    /// Writes the chat as [`ChatTemplate::render`] does, but refuses it with
    /// [`TokenizerError::TextTooLarge`] if the text would have more than `max_bytes` bytes.
    /// At most `max_bytes` bytes are copied; the error names the size of the whole text.
    pub fn render_within(
        self,
        messages: &[ChatMessage],
        options: &ChatOptions,
        max_bytes: usize,
    ) -> Result<String, TokenizerError> {
        self.render_parts_within(messages, options, max_bytes)
            .map(|(text, _)| text)
    }

    /// [`ChatTemplate::render_within`], and the parts of the text in order: text the
    /// template writes (`None`) or text of the message with that place (`Some`), each as a
    /// byte range of the text.
    fn render_parts_within(
        self,
        messages: &[ChatMessage],
        options: &ChatOptions,
        max_bytes: usize,
    ) -> Result<(String, Vec<Part>), TokenizerError> {
        let mut out = Out::new(max_bytes);
        match self {
            Self::SmolLm2 => smollm2(messages, options, &mut out),
            Self::Qwen35 => qwen35(messages, options, &mut out)?,
        }
        out.finish()
    }

    /// Writes the chat and encodes it, special tokens recognised, as
    /// `apply_chat_template(..., tokenize=True)` does. A chat whose text would be longer than
    /// `max_text_bytes` of the limits of `tokenizer` is refused while it is written.
    pub fn encode(
        self,
        tokenizer: &HfTokenizer,
        messages: &[ChatMessage],
        options: &ChatOptions,
    ) -> Result<Vec<u32>, TokenizerError> {
        let limit = tokenizer.limits().max_text_bytes;
        let text = self.render_within(messages, options, limit)?;
        tokenizer.encode(&text, SpecialTokenText::Recognize)
    }

    /// [`ChatTemplate::encode`] for messages from elsewhere: a chat in which the text of a
    /// message brings in a special token is refused with
    /// [`TokenizerError::ChatSpecialTokenInMessage`], so that a message cannot write the
    /// frame of the chat. Chats that pass give the ids of [`ChatTemplate::encode`].
    ///
    /// The chat is checked on its ids, not on the text of the messages: the whole chat is
    /// encoded as [`ChatTemplate::encode`] does, with each id traced to the bytes it came
    /// from, and its special ids must be exactly those of the text the template writes
    /// around the messages, each from the same bytes of that text. So no special id comes
    /// from the text of a message, alone or together with the text before or after it,
    /// after the template trimmed it, through the normalizer or through the model; and no
    /// message hides, moves or swallows a special token of the frame.
    pub fn encode_refusing_special_text(
        self,
        tokenizer: &HfTokenizer,
        messages: &[ChatMessage],
        options: &ChatOptions,
    ) -> Result<Vec<u32>, TokenizerError> {
        refuse_special_text_in_messages(tokenizer, messages)?;
        let limit = tokenizer.limits().max_text_bytes;
        let (text, parts) = self.render_parts_within(messages, options, limit)?;
        let runs = runs(parts);
        // The special tokens the frame writes: those of each run of the frame encoded on its
        // own, each with its bytes in the whole text.
        let mut expected: Vec<(u32, Range<usize>)> = Vec::new();
        for (from, range) in &runs {
            if from.is_some() {
                continue;
            }
            let (ids, spans) = tokenizer.encode_traced(&text[range.clone()], &[])?;
            for (id, span) in ids.into_iter().zip(spans) {
                if tokenizer.is_special(id) {
                    expected.push((id, range.start + span.start..range.start + span.end));
                }
            }
        }
        let bounds: Vec<usize> = runs.iter().map(|(_, range)| range.start).collect();
        let (ids, spans) = tokenizer.encode_traced(&text, &bounds)?;
        let Some(stray) = tokenizer.stray_special(&ids, Some(&spans), &expected) else {
            return Ok(ids);
        };
        // The message the token came from, or else the message written last before the
        // place, or else the first message.
        let place = stray.place().unwrap_or(0..0);
        let touched = runs.iter().find_map(|(from, range)| {
            let overlaps = range.start < place.end.max(place.start + 1) && place.start < range.end;
            from.filter(|_| overlaps)
        });
        let before = runs
            .iter()
            .filter(|(_, range)| range.start <= place.start)
            .filter_map(|(from, _)| *from)
            .next_back();
        let first = runs.iter().find_map(|(from, _)| *from);
        Err(TokenizerError::ChatSpecialTokenInMessage {
            message: touched.or(before).or(first).unwrap_or_default(),
            token: shown(tokenizer.token(stray.id()).unwrap_or_default()),
        })
    }
}

/// Refuses the first message whose text, as given, holds a special token.
pub(crate) fn refuse_special_text_in_messages(
    tokenizer: &HfTokenizer,
    messages: &[ChatMessage],
) -> Result<(), TokenizerError> {
    for (index, message) in messages.iter().enumerate() {
        let ids = tokenizer.encode(&message.content, SpecialTokenText::Recognize)?;
        if let Some(&id) = ids.iter().find(|&&id| tokenizer.is_special(id)) {
            return Err(TokenizerError::ChatSpecialTokenInMessage {
                message: index,
                token: shown(tokenizer.token(id).unwrap_or_default()),
            });
        }
    }
    Ok(())
}

/// A part of a written chat: from the template (`None`) or from the message with that
/// place, and where it stands in the text.
type Part = (Option<usize>, Range<usize>);

/// `parts` joined into runs: every stretch of text the template writes, with the empty
/// texts of messages inside it, is one run; every message text that is not empty is a run
/// of its own.
fn runs(parts: Vec<Part>) -> Vec<Part> {
    let mut runs: Vec<Part> = Vec::new();
    for (from, range) in parts {
        if range.is_empty() {
            continue;
        }
        match (runs.last_mut(), from) {
            (Some((None, last)), None) if last.end == range.start => last.end = range.end,
            _ => runs.push((from, range)),
        }
    }
    runs
}

/// The written text, copied only while it stays within the bound. Past the bound only its
/// size is counted, so that the error can name it.
struct Out {
    text: String,
    parts: Vec<Part>,
    bytes: usize,
    limit: usize,
}

impl Out {
    fn new(limit: usize) -> Self {
        Self {
            text: String::new(),
            parts: Vec::new(),
            bytes: 0,
            limit,
        }
    }

    /// Writes text of the template.
    fn push(&mut self, part: &str) {
        self.write(part, None);
    }

    /// Writes text of the message with place `from`.
    fn content(&mut self, part: &str, from: usize) {
        self.write(part, Some(from));
    }

    fn write(&mut self, part: &str, from: Option<usize>) {
        self.bytes = self.bytes.saturating_add(part.len());
        if self.bytes <= self.limit {
            crate::work::add(part.len());
            let start = self.text.len();
            self.text.push_str(part);
            self.parts.push((from, start..self.text.len()));
        }
    }

    /// `<|im_start|>role\ncontent<|im_end|>\n`, one message in ChatML; `from` is the place
    /// of the message, or `None` for a message the template writes itself.
    fn message(&mut self, role: &str, content: &str, from: Option<usize>) {
        for part in ["<|im_start|>", role, "\n"] {
            self.push(part);
        }
        self.write(content, from);
        self.push("<|im_end|>\n");
    }

    fn finish(self) -> Result<(String, Vec<Part>), TokenizerError> {
        if self.bytes > self.limit {
            return Err(TokenizerError::TextTooLarge {
                bytes: self.bytes,
                limit: self.limit,
            });
        }
        Ok((self.text, self.parts))
    }
}

fn smollm2(messages: &[ChatMessage], options: &ChatOptions, out: &mut Out) {
    if messages
        .first()
        .is_some_and(|first| first.role != ChatRole::System)
    {
        out.message("system", SMOLLM2_SYSTEM, None);
    }
    for (index, message) in messages.iter().enumerate() {
        out.message(message.role.name(), &message.content, Some(index));
    }
    if options.add_generation_prompt {
        out.push("<|im_start|>assistant\n");
    }
}

/// White space as Python's `str.strip` sees it: Unicode white space and the separators
/// U+001C to U+001F.
fn is_python_space(character: char) -> bool {
    character.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&character)
}

/// Jinja's `trim`, which is Python's `str.strip()`.
fn trim(text: &str) -> &str {
    text.trim_matches(is_python_space)
}

fn refused(detail: &str) -> TokenizerError {
    TokenizerError::ChatMessagesRefused {
        detail: detail.to_owned(),
    }
}

fn qwen35(
    messages: &[ChatMessage],
    options: &ChatOptions,
    out: &mut Out,
) -> Result<(), TokenizerError> {
    if messages.is_empty() {
        return Err(refused("no messages were given"));
    }
    // The last question: the last user message that is not a tool response.
    let last_query = messages
        .iter()
        .rposition(|message| {
            let content = trim(&message.content);
            message.role == ChatRole::User
                && !(content.starts_with("<tool_response>")
                    && content.ends_with("</tool_response>"))
        })
        .ok_or_else(|| refused("there is no question of the user"))?;
    for (index, message) in messages.iter().enumerate() {
        let content = trim(&message.content);
        match message.role {
            ChatRole::System if index == 0 => out.message("system", content, Some(index)),
            ChatRole::System => return Err(refused("a system message must come first")),
            ChatRole::User => out.message("user", content, Some(index)),
            ChatRole::Assistant => {
                let (reasoning, answer) = match content.split_once("</think>") {
                    Some((before, _)) => {
                        let after = content.rsplit("</think>").next().unwrap_or("");
                        let thought = before.trim_end_matches('\n');
                        let thought = thought.rsplit("<think>").next().unwrap_or("");
                        (
                            trim(thought.trim_start_matches('\n')),
                            after.trim_start_matches('\n'),
                        )
                    }
                    None => ("", content),
                };
                if index > last_query {
                    out.push("<|im_start|>assistant\n<think>\n");
                    out.content(reasoning, index);
                    out.push("\n</think>\n\n");
                    out.content(answer, index);
                    out.push("<|im_end|>\n");
                } else {
                    out.message("assistant", answer, Some(index));
                }
            }
        }
    }
    if options.add_generation_prompt {
        out.push("<|im_start|>assistant\n");
        out.push(if options.enable_thinking {
            "<think>\n"
        } else {
            "<think>\n\n</think>\n\n"
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests;
