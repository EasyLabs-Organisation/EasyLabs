//! Added tokens: tokens on top of the vocabulary of the model, found in the text before
//! anything else happens to it, as the library `tokenizers` does.

/// A token added on top of the vocabulary of the model, such as `<|im_start|>`.
///
/// The flags mean what they mean in the library `tokenizers`: a `special` token is left out
/// when decoding skips special tokens and is not found in text encoded with
/// [`crate::SpecialTokenText::AsText`]; a `normalized` token is looked for in the normalized
/// text, the others in the text as it was given; `lstrip` and `rstrip` make the token take
/// the white space on its left or right. `single_word` is not supported and refused when a
/// file is loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HfAddedToken {
    /// The id of the token.
    pub id: u32,
    /// The text of the token.
    pub content: String,
    /// Whether the token is only found as a whole word.
    pub single_word: bool,
    /// Whether the token takes the white space on its left.
    pub lstrip: bool,
    /// Whether the token takes the white space on its right.
    pub rstrip: bool,
    /// Whether the token is looked for in the normalized text.
    pub normalized: bool,
    /// Whether the token is special.
    pub special: bool,
}

impl HfAddedToken {
    /// Whether the flags of both tokens are the same; the id is not compared.
    pub(crate) fn same_flags(&self, other: &Self) -> bool {
        self.content == other.content
            && self.single_word == other.single_word
            && self.lstrip == other.lstrip
            && self.rstrip == other.rstrip
            && self.normalized == other.normalized
            && self.special == other.special
    }
}
