//! The header text of a file being written, kept in a buffer that never holds more than the
//! limit for headers: a long name or metadata value is counted, not copied, once the header
//! cannot fit any more.

use crate::WeightsError;
use std::io::Write;

/// The header is padded with spaces to a multiple of this, so that the data begins at an
/// offset every element size divides.
pub(crate) const HEADER_ALIGNMENT: u64 = 8;

/// Header text being put together. Every byte is counted; bytes are kept only while the
/// count stays within `limit`.
pub(crate) struct HeaderText {
    bytes: Vec<u8>,
    length: u64,
    limit: u64,
}

impl HeaderText {
    /// An empty header that may grow to `limit` bytes.
    pub(crate) fn new(limit: u64) -> Self {
        Self {
            bytes: Vec::new(),
            length: 0,
            limit,
        }
    }

    /// Adds `text` as it is.
    pub(crate) fn push(&mut self, text: &str) {
        self.keep(text.as_bytes());
    }

    /// Adds `text` as a JSON string, escaped as the upstream writer escapes it.
    pub(crate) fn push_quoted(&mut self, text: &str) -> Result<(), WeightsError> {
        serde_json::to_writer(&mut *self, text).map_err(|error| WeightsError::HeaderSyntax {
            detail: error.to_string(),
        })
    }

    /// The text padded with spaces to a multiple of [`HEADER_ALIGNMENT`], or, if the
    /// padded text is longer than the limit, its length in bytes.
    pub(crate) fn finish(mut self) -> Result<Vec<u8>, u64> {
        let padded = self
            .length
            .checked_next_multiple_of(HEADER_ALIGNMENT)
            .unwrap_or(u64::MAX);
        if padded > self.limit {
            return Err(padded);
        }
        let spaces = (padded - self.length) as usize;
        self.bytes.extend(std::iter::repeat_n(b' ', spaces));
        Ok(self.bytes)
    }

    fn keep(&mut self, bytes: &[u8]) {
        self.length = self.length.saturating_add(bytes.len() as u64);
        if self.length <= self.limit {
            self.bytes.extend_from_slice(bytes);
        }
    }
}

impl Write for HeaderText {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.keep(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::HeaderText;

    #[test]
    fn a_long_value_is_counted_but_not_kept() {
        let value = "\u{1}".repeat(1 << 20);
        let mut text = HeaderText::new(64);
        text.push("{");
        text.push_quoted(&value).unwrap();
        // The buffer stopped at the limit while the count went on.
        assert!(text.bytes.len() <= 64);
        assert!(text.bytes.capacity() <= 128);
        let escaped = 2 + 6 * (1u64 << 20);
        assert_eq!(text.length, 1 + escaped);
        assert_eq!(text.finish(), Err((1 + escaped).next_multiple_of(8)));
    }

    #[test]
    fn a_header_within_the_limit_is_padded_to_eight() {
        let mut text = HeaderText::new(16);
        text.push("{");
        text.push_quoted("a\u{1}").unwrap();
        text.push("}");
        assert_eq!(text.finish(), Ok(br#"{"a\u0001"}     "#.to_vec()));
        let mut exact = HeaderText::new(8);
        exact.push("{}");
        assert_eq!(exact.finish(), Ok(b"{}      ".to_vec()));
        let mut over = HeaderText::new(7);
        over.push("{}");
        assert_eq!(over.finish(), Err(8));
    }
}
