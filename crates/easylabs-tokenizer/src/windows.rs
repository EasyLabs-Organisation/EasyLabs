//! Cutting an encoded text into training windows.

use crate::TokenizerError;

/// One training example: `input` and the same ids shifted by one as `target`.
///
/// `target[i]` is the id that follows `input[i]` in the text, the next-token prediction a
/// language model learns. Both slices borrow the encoded text; nothing is copied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenWindow<'a> {
    /// Where the window starts in the encoded text.
    pub start: usize,
    /// The ids `start..start + context`.
    pub input: &'a [u32],
    /// The ids `start + 1..start + context + 1`.
    pub target: &'a [u32],
}

/// The windows of fixed length that an encoded text holds.
///
/// Window `i` starts at `i * stride`, its input is `context` ids long and its target is
/// the input shifted by one, so a window needs `context + 1` ids. Only whole windows are
/// made: a rest too short for one is left out, and a text of `context` ids or fewer gives
/// no window at all (not an error). A stride below the context makes the windows overlap, a
/// stride above it skips ids; a stride equal to the context cuts the text into pieces that
/// follow each other.
///
/// The windows are indexed, so a caller can visit them in any order, for example shuffled,
/// without a copy of the data.
#[derive(Debug, Clone, Copy)]
pub struct TokenWindows<'a> {
    ids: &'a [u32],
    context: usize,
    stride: usize,
    count: usize,
}

impl<'a> TokenWindows<'a> {
    /// The windows of `ids` for a context length and a stride, both at least 1.
    pub fn new(ids: &'a [u32], context: usize, stride: usize) -> Result<Self, TokenizerError> {
        if context == 0 {
            return Err(TokenizerError::ZeroContext);
        }
        if stride == 0 {
            return Err(TokenizerError::ZeroStride);
        }
        // A window needs `context + 1` ids; `ids.len() <= context` also covers a context so
        // large that `context + 1` would overflow.
        let count = if ids.len() <= context {
            0
        } else {
            (ids.len() - context - 1) / stride + 1
        };
        Ok(Self {
            ids,
            context,
            stride,
            count,
        })
    }

    /// How many windows there are.
    pub fn len(&self) -> usize {
        self.count
    }

    /// Whether there is no window.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Window number `index`; `None` from `len()` on.
    pub fn get(&self, index: usize) -> Option<TokenWindow<'a>> {
        if index >= self.count {
            return None;
        }
        // `index < count` means `index * stride + context + 1 <= ids.len()`: no overflow.
        let start = index * self.stride;
        let end = start + self.context;
        Some(TokenWindow {
            start,
            input: self.ids.get(start..end)?,
            target: self.ids.get(start + 1..=end)?,
        })
    }

    /// The windows in order.
    pub fn iter(&self) -> TokenWindowIter<'a> {
        TokenWindowIter {
            windows: *self,
            front: 0,
            back: self.count,
        }
    }
}

impl<'a> IntoIterator for &TokenWindows<'a> {
    type Item = TokenWindow<'a>;
    type IntoIter = TokenWindowIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// The iterator of [`TokenWindows::iter`]; it knows its length and runs from both ends.
#[derive(Debug, Clone)]
pub struct TokenWindowIter<'a> {
    windows: TokenWindows<'a>,
    front: usize,
    back: usize,
}

impl<'a> Iterator for TokenWindowIter<'a> {
    type Item = TokenWindow<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.front >= self.back {
            return None;
        }
        let window = self.windows.get(self.front);
        self.front += 1;
        window
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = self.back.saturating_sub(self.front);
        (left, Some(left))
    }
}

impl DoubleEndedIterator for TokenWindowIter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        if self.front >= self.back {
            return None;
        }
        self.back -= 1;
        self.windows.get(self.back)
    }
}

impl ExactSizeIterator for TokenWindowIter<'_> {}
