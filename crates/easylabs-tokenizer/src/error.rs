//! The errors of the tokenizer crate.

use easylabs_ir::{MigrateError, ReadError, WriteError};

/// Why a tokenizer could not be built, loaded, saved or used. Each kind has a stable code
/// `EL-TOK-<NNN>`; the errors that come from `easylabs-ir` keep their own `EL-IR-<NNN>` code.
///
/// 001 to 013 are about building and using a tokenizer, 103 to 112 about its file. 101, 102
/// and 111 are not used: reading, migrating and writing report the codes of `easylabs-ir`.
/// 201 is the bound on the bytes of the whole vocabulary; from 202 on the codes are about
/// the files of the Hugging Face library `tokenizers` (see [`crate::HfTokenizer`]).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TokenizerError {
    /// The text is larger than the caller allows.
    #[error("the text has {bytes} bytes, the limit is {limit}")]
    TextTooLarge {
        /// The size of the text.
        bytes: usize,
        /// The bound of the caller.
        limit: usize,
    },
    /// The vocabulary would be larger than the caller allows, or larger than token ids can
    /// number.
    #[error("the vocabulary would have {size} tokens, the limit is {limit}")]
    VocabularyTooLarge {
        /// The number of tokens asked for.
        size: usize,
        /// The bound: the smaller of the caller's bound and what a 32-bit id can number.
        limit: usize,
    },
    /// The target size is below what the bytes and special tokens alone need.
    #[error(
        "the target vocabulary size {requested} is below {minimum}: 256 bytes plus the special tokens"
    )]
    VocabularyTooSmall {
        /// The target size asked for.
        requested: usize,
        /// 256 plus the number of special tokens.
        minimum: usize,
    },
    /// A special token has an empty name.
    #[error("special token {index} has an empty name")]
    SpecialTokenEmpty {
        /// The position in the list of special tokens.
        index: usize,
    },
    /// Two special tokens have the same name.
    #[error("the special token \"{name}\" is listed twice")]
    SpecialTokenDuplicate {
        /// The name listed twice, shortened if it is long.
        name: String,
    },
    /// The name of a special token is longer than the caller allows.
    #[error("the name of special token {index} has {bytes} bytes, the limit is {limit}")]
    SpecialTokenTooLong {
        /// The position in the list of special tokens.
        index: usize,
        /// The length of the name.
        bytes: usize,
        /// The bound of the caller.
        limit: usize,
    },
    /// A token id is not in the vocabulary.
    #[error("the token id {id} is not in the vocabulary of {vocabulary_size} tokens")]
    UnknownId {
        /// The id.
        id: u32,
        /// The number of tokens.
        vocabulary_size: usize,
    },
    /// The bytes of the decoded tokens are not valid UTF-8, and the decoder was told to
    /// report that.
    #[error(
        "the decoded bytes are not valid UTF-8 (the first {valid_up_to} bytes are); \
         decode with the replacing option to get U+FFFD instead"
    )]
    InvalidUtf8 {
        /// How many bytes at the start are valid.
        valid_up_to: usize,
    },
    /// A special token id was met while decoding, and the decoder was told to report that.
    #[error("the token id {id} is a special token, which has no text")]
    SpecialTokenInText {
        /// The id.
        id: u32,
    },
    /// The progress callback asked to stop the training.
    #[error("the training was cancelled after {merges_done} merges")]
    Cancelled {
        /// How many merges were done.
        merges_done: usize,
    },
    /// The context length of a window is zero.
    #[error("the context length must be at least 1")]
    ZeroContext,
    /// The stride of the windows is zero.
    #[error("the stride must be at least 1")]
    ZeroStride,
    /// The text is longer than the training can number its positions.
    #[error("the text has {bytes} bytes, the training numbers at most {maximum}")]
    TextBeyondIndexRange {
        /// The size of the text.
        bytes: usize,
        /// The most the training can hold.
        maximum: usize,
    },
    /// All tokens together would stand for more bytes than the caller allows, or the memory
    /// for them could not be reserved.
    #[error("the tokens of the vocabulary would take {bytes} bytes, the limit is {limit}")]
    VocabularyBytesTooLarge {
        /// The bytes all tokens would take, counted up to the token that went over.
        bytes: usize,
        /// The bound of the caller.
        limit: usize,
    },
    /// A part of the Hugging Face files is one this crate does not implement. Loading stops
    /// here rather than giving ids that differ from the library `tokenizers`.
    #[error("the part `{part}` of the tokenizer files is not supported: {found}")]
    HfUnsupported {
        /// The part: a key of `tokenizer.json` such as `pre_tokenizer`, or a file name.
        part: String,
        /// What was found there.
        found: String,
    },
    /// The file is JSON, but not shaped like a file of the library `tokenizers`.
    #[error("the file is not a tokenizer file of the library `tokenizers`: {detail}")]
    HfNotThisFormat {
        /// What was found.
        detail: String,
    },
    /// A list or map of the file has more entries than the caller allows.
    #[error("`{part}` has more than {limit} entries ({count} counted so far)")]
    HfTooManyEntries {
        /// The list or map, such as `model.vocab`.
        part: String,
        /// The entries counted when the bound was passed.
        count: usize,
        /// The bound of the caller.
        limit: usize,
    },
    /// A token of the file is longer than the caller allows.
    #[error("a token of {bytes} bytes is in the file, the limit is {limit}")]
    HfTokenTooLong {
        /// The length of the token.
        bytes: usize,
        /// The bound of the caller.
        limit: usize,
    },
    /// The same token is listed twice.
    #[error("the token \"{token}\" is listed twice")]
    HfDuplicateToken {
        /// The token, shortened if it is long.
        token: String,
    },
    /// Two tokens of the vocabulary have the same id.
    #[error("two tokens of the vocabulary have the id {id}")]
    HfIdConflict {
        /// The id.
        id: u32,
    },
    /// The ids of the vocabulary are not the numbers from 0 to its size.
    #[error(
        "the vocabulary of {size} tokens has the id {id}, but ids must run from 0 to {size} - 1"
    )]
    HfIdGap {
        /// An id outside the range.
        id: u32,
        /// The number of tokens.
        size: usize,
    },
    /// A merge names a token that is not in the vocabulary, or its result is not.
    #[error("merge {merge} needs the token \"{token}\", which is not in the vocabulary")]
    HfMergeUnknownToken {
        /// The position of the merge in the list.
        merge: usize,
        /// The token, shortened if it is long.
        token: String,
    },
    /// The same pair is merged twice.
    #[error("merge {merge} repeats merge {first}")]
    HfDuplicateMerge {
        /// The position of the second merge.
        merge: usize,
        /// The position of the first merge.
        first: usize,
    },
    /// An added token states another id than the library `tokenizers` gives it.
    #[error("the added token \"{token}\" states the id {stated}, but would get {expected}")]
    HfAddedTokenId {
        /// The content of the token, shortened if it is long.
        token: String,
        /// The id the file states.
        stated: u32,
        /// The id the library gives it.
        expected: u32,
    },
    /// The text holds a byte that has no token in the vocabulary that this text may use, and
    /// the tokenizer refuses such text ([`crate::HfUnknownBytes::Refuse`], the default). In
    /// text from a user ([`crate::SpecialTokenText::AsText`]), a byte whose only token is a
    /// special one counts as a byte without a token.
    #[error(
        "the text holds the byte {byte}, which has no token in the vocabulary that this text may use"
    )]
    HfMissingByte {
        /// The byte.
        byte: u8,
    },
    /// A character of the text has no token, and the model names an `unk_token` for it that is
    /// not in its vocabulary. The library `tokenizers` fails on such text as well.
    #[error(
        "the text needs the unk_token \"{token}\", which is not in the vocabulary of the model"
    )]
    HfUnkNotInVocabulary {
        /// The `unk_token`, shortened if it is long.
        token: String,
    },
    /// The text of a message brings a special token into the chat, alone or together with
    /// the text the template writes around it, and the caller asked for such chats to be
    /// refused (see [`crate::ChatTemplate::encode_refusing_special_text`]).
    #[error("message {message} brings the special token \"{token}\" into the chat")]
    ChatSpecialTokenInMessage {
        /// The place of the message in the chat, counted from 0.
        message: usize,
        /// The special token, shortened if it is long.
        token: String,
    },
    /// Text that is treated as text from a user ([`crate::SpecialTokenText::AsText`]) came
    /// out with the id of a special token. The encoding never gives one; this error is the
    /// check on its result, so that a fault cannot let such an id through.
    #[error(
        "the text would become the special token \"{token}\", which text from a user may not give"
    )]
    HfSpecialTokenFromText {
        /// The special token, shortened if it is long.
        token: String,
    },
    /// The model folder given to [`crate::HfModelFiles::load`] is a link (a symbolic link or
    /// a junction), so its files may lie anywhere. Only a real folder is read.
    #[error("the model folder is a link; only a real folder is read")]
    HfModelFolderIsLink,
    /// A string in the description of the pipeline, such as a split pattern, is longer than
    /// the caller allows.
    #[error("a pattern of {bytes} bytes is in the file, the limit is {limit}")]
    HfPatternTooLong {
        /// The length of the string.
        bytes: usize,
        /// The bound of the caller.
        limit: usize,
    },
    /// The decoded text would be longer than the caller allows.
    #[error("the decoded text would have {bytes} bytes, the limit is {limit}")]
    DecodedTooLarge {
        /// The size the text would have, counted up to the token that went over.
        bytes: usize,
        /// The bound of the caller.
        limit: usize,
    },
    /// There is no chat template, or it is not one of the templates this crate reproduces.
    /// Raw text can still be encoded.
    #[error("the chat template is not supported: {detail}")]
    ChatTemplateUnsupported {
        /// What was found.
        detail: String,
    },
    /// The messages break a rule of the chat template.
    #[error("the chat template refuses the messages: {detail}")]
    ChatMessagesRefused {
        /// The rule.
        detail: String,
    },

    /// The file could not be read, or is not JSON the strict reader accepts. The code is
    /// the code of the [`ReadError`].
    #[error(transparent)]
    Read(#[from] ReadError),
    /// The file is of a schema version this build cannot bring up to date. The code is the
    /// code of the [`MigrateError`].
    #[error(transparent)]
    Migrate(#[from] MigrateError),
    /// The file is JSON, but not a tokenizer file: it is not an object, or a field is
    /// missing, unknown or of the wrong kind.
    #[error("the file is not a tokenizer file: {detail}")]
    NotThisFormat {
        /// What was found.
        detail: String,
    },
    /// The file says the tokenizer works on bytes only and lists merges as well.
    #[error("a byte tokenizer has no merges, but the file lists {merges}")]
    ByteWithMerges {
        /// How many merges the file lists.
        merges: usize,
    },
    /// A merge names a token that does not exist.
    #[error("merge {merge} names the token {token}, which is not in the vocabulary")]
    MergeUnknownToken {
        /// The position of the merge in the list.
        merge: usize,
        /// The token it names.
        token: u32,
    },
    /// A merge names a token that is only defined by itself or by a later merge. That is
    /// the one way a cycle can be written down in this format: a merge is numbered by its
    /// position, so a token that goes in a circle has to be named before it exists.
    #[error(
        "merge {merge} names the token {token}, which is defined by this merge or a later one (a cycle)"
    )]
    MergeCycle {
        /// The position of the merge in the list.
        merge: usize,
        /// The token it names.
        token: u32,
    },
    /// A merge names a special token.
    #[error("merge {merge} names the special token {token}; special tokens are never merged")]
    MergeSpecialToken {
        /// The position of the merge in the list.
        merge: usize,
        /// The token it names.
        token: u32,
    },
    /// The same pair is merged twice.
    #[error("merge {merge} repeats merge {first}")]
    DuplicateMerge {
        /// The position of the second merge.
        merge: usize,
        /// The position of the first merge.
        first: usize,
    },
    /// A merged token would have more bytes than the caller allows.
    #[error("merge {merge} makes a token of {bytes} bytes, the limit is {limit}")]
    TokenTooLong {
        /// The position of the merge in the list.
        merge: usize,
        /// The length the token would have.
        bytes: usize,
        /// The bound of the caller.
        limit: usize,
    },
    /// The file is, or would be, larger than the caller allows.
    #[error("the tokenizer file would have {bytes} bytes, the limit is {limit}")]
    FileTooLarge {
        /// The size of the file.
        bytes: usize,
        /// The bound.
        limit: usize,
    },
    /// The file could not be written. The code is the code of the [`WriteError`].
    #[error(transparent)]
    Write(#[from] WriteError),
    /// The tokenizer could not be turned into JSON.
    #[error("the tokenizer could not be written as JSON: {detail}")]
    Serialize {
        /// What the JSON library said.
        detail: String,
    },
}

impl TokenizerError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::TextTooLarge { .. } => "EL-TOK-001",
            Self::VocabularyTooLarge { .. } => "EL-TOK-002",
            Self::VocabularyTooSmall { .. } => "EL-TOK-003",
            Self::SpecialTokenEmpty { .. } => "EL-TOK-004",
            Self::SpecialTokenDuplicate { .. } => "EL-TOK-005",
            Self::SpecialTokenTooLong { .. } => "EL-TOK-006",
            Self::UnknownId { .. } => "EL-TOK-007",
            Self::InvalidUtf8 { .. } => "EL-TOK-008",
            Self::SpecialTokenInText { .. } => "EL-TOK-009",
            Self::Cancelled { .. } => "EL-TOK-010",
            Self::ZeroContext => "EL-TOK-011",
            Self::ZeroStride => "EL-TOK-012",
            Self::TextBeyondIndexRange { .. } => "EL-TOK-013",
            Self::VocabularyBytesTooLarge { .. } => "EL-TOK-201",
            Self::HfUnsupported { .. } => "EL-TOK-202",
            Self::HfNotThisFormat { .. } => "EL-TOK-203",
            Self::HfTooManyEntries { .. } => "EL-TOK-204",
            Self::HfTokenTooLong { .. } => "EL-TOK-205",
            Self::HfDuplicateToken { .. } => "EL-TOK-206",
            Self::HfIdConflict { .. } => "EL-TOK-207",
            Self::HfIdGap { .. } => "EL-TOK-208",
            Self::HfMergeUnknownToken { .. } => "EL-TOK-209",
            Self::HfDuplicateMerge { .. } => "EL-TOK-210",
            Self::HfAddedTokenId { .. } => "EL-TOK-211",
            Self::HfMissingByte { .. } => "EL-TOK-212",
            Self::HfPatternTooLong { .. } => "EL-TOK-213",
            Self::DecodedTooLarge { .. } => "EL-TOK-214",
            Self::ChatTemplateUnsupported { .. } => "EL-TOK-215",
            Self::ChatMessagesRefused { .. } => "EL-TOK-216",
            Self::HfUnkNotInVocabulary { .. } => "EL-TOK-217",
            Self::ChatSpecialTokenInMessage { .. } => "EL-TOK-218",
            Self::HfSpecialTokenFromText { .. } => "EL-TOK-219",
            Self::HfModelFolderIsLink => "EL-TOK-220",
            Self::Read(error) => error.code(),
            Self::Migrate(error) => error.code(),
            Self::NotThisFormat { .. } => "EL-TOK-103",
            Self::ByteWithMerges { .. } => "EL-TOK-104",
            Self::MergeUnknownToken { .. } => "EL-TOK-105",
            Self::MergeCycle { .. } => "EL-TOK-106",
            Self::MergeSpecialToken { .. } => "EL-TOK-107",
            Self::DuplicateMerge { .. } => "EL-TOK-108",
            Self::TokenTooLong { .. } => "EL-TOK-109",
            Self::FileTooLarge { .. } => "EL-TOK-110",
            Self::Write(error) => error.code(),
            Self::Serialize { .. } => "EL-TOK-112",
        }
    }
}
