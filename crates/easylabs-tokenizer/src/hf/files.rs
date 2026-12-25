//! The tokenizer files of a model folder together: [`HfModelFiles`].

use super::{
    HfLimits, HfTokenizer, HfUnknownBytes,
    chat::{ChatMessage, ChatOptions, ChatTemplate},
    components::Step,
    config::{SpecialTokensMap, TokenizerConfig},
    json::shown,
};
use crate::TokenizerError;
use easylabs_ir::ReadError;
use std::{collections::HashMap, path::Path};

/// The tokenizer of a Hugging Face model folder: `tokenizer.json` (required), and if they
/// are there `tokenizer_config.json`, `special_tokens_map.json` and `chat_template.jinja`.
/// A file counts as missing only if its name is not in the folder; a folder or a link
/// under one of these names is refused. The check comes right before the file is opened;
/// a link put in place between the two is not caught.
///
/// Loading adds the tokens of the config, checks that every token the files name is an
/// added token and that the files agree with each other, and recognises the chat template
/// (the `.jinja` file wins over the config). A template that is not recognised does not
/// stop loading; [`HfModelFiles::encode_chat`] then reports it and raw text can still be
/// encoded.
#[derive(Debug, Clone)]
pub struct HfModelFiles {
    tokenizer: HfTokenizer,
    config: TokenizerConfig,
    special_map: SpecialTokensMap,
    template: Result<ChatTemplate, TokenizerError>,
    bos: Option<u32>,
    eos: Option<u32>,
    pad: Option<u32>,
    unk: Option<u32>,
}

fn unsupported(part: &str, found: String) -> TokenizerError {
    TokenizerError::HfUnsupported {
        part: part.to_owned(),
        found,
    }
}

/// Why the name `name` in the model folder cannot be read as a file.
fn not_a_file(name: &str, found: &str) -> TokenizerError {
    TokenizerError::Read(ReadError::File {
        detail: format!("{name} in the model folder is {found}; only regular files are read"),
    })
}

/// Whether the model folder holds the file `name`. Only a name that is not there counts
/// as missing. A folder, a link (also one to a regular file) or anything else under the
/// name is refused, so that a file is never read from outside the folder and a broken
/// file is never taken as an absent one.
fn present(folder: &Path, name: &str) -> Result<bool, TokenizerError> {
    let path = folder.join(name);
    match std::fs::symlink_metadata(&path) {
        Ok(found) if found.file_type().is_symlink() => Err(not_a_file(name, "a link")),
        Ok(found) if found.is_file() => Ok(true),
        Ok(found) if found.is_dir() => Err(not_a_file(name, "a folder")),
        Ok(_) => Err(not_a_file(name, "neither a file nor a folder")),
        Err(error) if easylabs_ir::nothing_at(&path, &error) => Ok(false),
        Err(error) => Err(TokenizerError::Read(ReadError::File {
            detail: format!("{name}: {error}"),
        })),
    }
}

/// The bytes of the file `name` of the model folder, or `None` if it is not there.
fn optional(
    folder: &Path,
    name: &str,
    limits: &HfLimits,
) -> Result<Option<Vec<u8>>, TokenizerError> {
    if present(folder, name)? {
        Ok(Some(easylabs_ir::read_bounded(
            &folder.join(name),
            limits.max_file_bytes,
        )?))
    } else {
        Ok(None)
    }
}

impl HfModelFiles {
    /// Reads the files of the folder `folder`, each under the bounds of `limits`.
    ///
    /// The files are read only from the folder itself: a file that is a link, a folder or
    /// anything else is refused. The folder itself must not be a link (a symbolic link or a
    /// junction) either: it is refused with [`TokenizerError::HfModelFolderIsLink`], as the
    /// import of old projects refuses such a folder, because a folder that came with an
    /// archive or a project from elsewhere could point anywhere. Links in the folders above
    /// it are the choice of the caller and are followed.
    pub fn load(folder: &Path, limits: &HfLimits) -> Result<Self, TokenizerError> {
        if std::fs::symlink_metadata(folder).is_ok_and(|found| found.file_type().is_symlink()) {
            return Err(TokenizerError::HfModelFolderIsLink);
        }
        // A missing tokenizer.json is reported by the reader as before.
        present(folder, "tokenizer.json")?;
        let mut tokenizer = HfTokenizer::load(&folder.join("tokenizer.json"), limits)?;
        let config = match optional(folder, "tokenizer_config.json", limits)? {
            Some(bytes) => TokenizerConfig::from_json(&bytes, limits)?,
            None => TokenizerConfig::default(),
        };
        let special_map = match optional(folder, "special_tokens_map.json", limits)? {
            Some(bytes) => SpecialTokensMap::from_json(&bytes, limits)?,
            None => SpecialTokensMap::default(),
        };
        tokenizer.add_config_tokens(&config)?;
        agree_on_the_pipeline(&tokenizer, &config)?;
        let named = named_tokens(&tokenizer, &config, &special_map)?;
        let template = match optional(folder, "chat_template.jinja", limits)? {
            Some(bytes) => match String::from_utf8(bytes) {
                Ok(text) => ChatTemplate::recognize(&text),
                Err(_) => Err(TokenizerError::ChatTemplateUnsupported {
                    detail: "chat_template.jinja is not UTF-8".to_owned(),
                }),
            },
            None if config.chat_template_is_list => Err(TokenizerError::ChatTemplateUnsupported {
                detail: "a list of named templates".to_owned(),
            }),
            None => match &config.chat_template {
                Some(text) => ChatTemplate::recognize(text),
                None => Err(TokenizerError::ChatTemplateUnsupported {
                    detail: "the files hold no chat template".to_owned(),
                }),
            },
        };
        Ok(Self {
            tokenizer,
            config,
            special_map,
            template,
            bos: named[0],
            eos: named[1],
            pad: named[2],
            unk: named[3],
        })
    }

    /// The tokenizer, with the tokens of the config added.
    pub fn tokenizer(&self) -> &HfTokenizer {
        &self.tokenizer
    }

    /// Sets what encoding does with a byte that has no token; see
    /// [`HfTokenizer::set_unknown_bytes`].
    pub fn set_unknown_bytes(&mut self, rule: HfUnknownBytes) {
        self.tokenizer.set_unknown_bytes(rule);
    }

    /// The settings of `tokenizer_config.json` (empty if the file is missing).
    pub fn config(&self) -> &TokenizerConfig {
        &self.config
    }

    /// The settings of `special_tokens_map.json` (empty if the file is missing).
    pub fn special_tokens_map(&self) -> &SpecialTokensMap {
        &self.special_map
    }

    /// The id of `bos_token`.
    pub fn bos_id(&self) -> Option<u32> {
        self.bos
    }

    /// The id of `eos_token`.
    pub fn eos_id(&self) -> Option<u32> {
        self.eos
    }

    /// The id of `pad_token`.
    pub fn pad_id(&self) -> Option<u32> {
        self.pad
    }

    /// The id of `unk_token`.
    pub fn unk_id(&self) -> Option<u32> {
        self.unk
    }

    /// `model_max_length` of the config.
    pub fn model_max_length(&self) -> Option<u64> {
        self.config.model_max_length
    }

    /// The chat template, or why there is none this crate can use.
    pub fn chat_template(&self) -> Result<ChatTemplate, TokenizerError> {
        self.template.clone()
    }

    /// Writes the chat with the template and encodes it, special tokens recognised, as
    /// `apply_chat_template(..., tokenize=True)` does ([`ChatTemplate::encode`]). A chat
    /// whose text would be longer than `max_text_bytes` of the limits is refused while it
    /// is written, not after.
    pub fn encode_chat(
        &self,
        messages: &[ChatMessage],
        options: &ChatOptions,
    ) -> Result<Vec<u32>, TokenizerError> {
        self.chat_template()?
            .encode(&self.tokenizer, messages, options)
    }

    /// [`HfModelFiles::encode_chat`] for messages from elsewhere
    /// ([`ChatTemplate::encode_refusing_special_text`]): a chat in which the text of a
    /// message brings in a special token, such as `<|im_start|>`, alone or together with
    /// the text the template writes around it, is refused with
    /// [`TokenizerError::ChatSpecialTokenInMessage`], so that a message cannot write the
    /// frame of the chat. Chats that pass give the ids of `encode_chat`.
    pub fn encode_chat_refusing_special_text(
        &self,
        messages: &[ChatMessage],
        options: &ChatOptions,
    ) -> Result<Vec<u32>, TokenizerError> {
        // A message that holds a special token as given is refused even without a template.
        super::chat::refuse_special_text_in_messages(&self.tokenizer, messages)?;
        self.chat_template()?
            .encode_refusing_special_text(&self.tokenizer, messages, options)
    }
}

/// `add_prefix_space` and `pretokenize_regex` of the config must say what `tokenizer.json`
/// does; otherwise `transformers` may build another pipeline.
fn agree_on_the_pipeline(
    tokenizer: &HfTokenizer,
    config: &TokenizerConfig,
) -> Result<(), TokenizerError> {
    const PART: &str = "tokenizer_config.json";
    let steps = tokenizer.steps();
    if let Some(wanted) = config.add_prefix_space {
        let file = steps.iter().any(|step| {
            matches!(
                step,
                Step::ByteLevel {
                    add_prefix_space: true,
                    ..
                }
            )
        });
        if wanted != file {
            return Err(unsupported(
                PART,
                format!("add_prefix_space {wanted}, but tokenizer.json says {file}"),
            ));
        }
    }
    if let Some(pattern) = &config.pretokenize_regex {
        let same = steps
            .iter()
            .any(|step| matches!(step, Step::Split(known) if known.text() == pattern));
        if !same {
            return Err(unsupported(
                PART,
                format!(
                    "pretokenize_regex \"{}\" is not the split pattern of tokenizer.json",
                    shown(pattern)
                ),
            ));
        }
    }
    Ok(())
}

/// The names under which a file lists several tokens. They are lists, not roles: each of
/// their tokens must be an added token, but the two files may list different ones.
const LISTS: [&str; 2] = ["additional_special_tokens", "extra_special_tokens"];

/// Checks every named token of both files and gives the ids of bos, eos, pad and unk.
///
/// Every token either file names must be an added token, with the flags it has there. A
/// role both files name (`mask_token`, a name in a map of `extra_special_tokens`, ...)
/// must name the same token in both.
fn named_tokens(
    tokenizer: &HfTokenizer,
    config: &TokenizerConfig,
    map: &SpecialTokensMap,
) -> Result<[Option<u32>; 4], TokenizerError> {
    let by_content: HashMap<&str, _> = tokenizer
        .added_tokens()
        .iter()
        .map(|token| (token.content.as_str(), token))
        .collect();
    let added = |part: &str, content: &str| {
        by_content.get(content).copied().ok_or_else(|| {
            unsupported(
                part,
                format!(
                    "the named token \"{}\" is not an added token",
                    shown(content)
                ),
            )
        })
    };
    const CONFIG: &str = "tokenizer_config.json";
    const MAP: &str = "special_tokens_map.json";
    let first = [
        ("bos_token", &config.bos_token),
        ("eos_token", &config.eos_token),
        ("pad_token", &config.pad_token),
        ("unk_token", &config.unk_token),
    ];
    let mut config_roles: HashMap<&str, &str> = HashMap::new();
    for (name, token) in first {
        if let Some(token) = token {
            config_roles.insert(name, token);
        }
    }
    for (name, token) in &config.other_named_tokens {
        added(CONFIG, token)?;
        if !LISTS.contains(&name.as_str()) {
            config_roles.insert(name, token);
        }
    }
    let mut map_roles: HashMap<&str, &str> = HashMap::new();
    for (name, token) in &map.named_tokens {
        added(MAP, token)?;
        if LISTS.contains(&name.as_str()) {
            continue;
        }
        if let Some(other) = config_roles.get(name.as_str())
            && other != token
        {
            return Err(unsupported(
                MAP,
                format!(
                    "{name} \"{}\" differs from {CONFIG}, which says \"{}\"",
                    shown(token),
                    shown(other)
                ),
            ));
        }
        map_roles.insert(name, token);
    }
    let mut ids = [None; 4];
    for ((name, _), id) in first.iter().zip(ids.iter_mut()) {
        let (part, token) = match (config_roles.get(name), map_roles.get(name)) {
            (Some(token), _) => (CONFIG, *token),
            (None, Some(token)) => (MAP, *token),
            (None, None) => continue,
        };
        *id = Some(added(part, token)?.id);
    }
    for (part, flags) in [(CONFIG, &config.named_flags), (MAP, &map.named_flags)] {
        for (content, [single_word, lstrip, rstrip, normalized]) in flags {
            let same = by_content.get(content.as_str()).is_some_and(|token| {
                token.single_word == *single_word
                    && token.lstrip == *lstrip
                    && token.rstrip == *rstrip
                    && token.normalized == *normalized
            });
            if !same {
                return Err(unsupported(
                    part,
                    format!(
                        "the flags of \"{}\" differ from the added token",
                        shown(content)
                    ),
                ));
            }
        }
    }
    Ok(ids)
}
