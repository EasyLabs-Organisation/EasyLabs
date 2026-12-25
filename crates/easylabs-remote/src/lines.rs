//! Turns pieces of streamed text into complete lines.

use crate::RemoteError;

/// Collects text that arrives in arbitrary pieces and gives back complete lines, without
/// their line break (and without a `\r` before it).
#[derive(Debug, Default)]
pub(crate) struct Lines {
    buffer: String,
    max_bytes: usize,
}

impl Lines {
    pub(crate) fn new(max_bytes: usize) -> Self {
        Self {
            buffer: String::new(),
            max_bytes,
        }
    }

    /// Adds a piece and returns the lines it completed.
    pub(crate) fn push(&mut self, piece: &str) -> Result<Vec<String>, RemoteError> {
        self.buffer.push_str(piece);
        let mut lines = Vec::new();
        while let Some(end) = self.buffer.find('\n') {
            let mut line: String = self.buffer.drain(..=end).collect();
            line.pop();
            if line.ends_with('\r') {
                line.pop();
            }
            if line.len() > self.max_bytes {
                return Err(self.too_long());
            }
            lines.push(line);
        }
        if self.buffer.len() > self.max_bytes {
            return Err(self.too_long());
        }
        Ok(lines)
    }

    /// The text after the last line break, if any.
    pub(crate) fn take_rest(&mut self) -> Option<String> {
        (!self.buffer.is_empty()).then(|| std::mem::take(&mut self.buffer))
    }

    fn too_long(&self) -> RemoteError {
        RemoteError::protocol("a line of output is longer than the limit max_line_bytes")
    }
}

#[cfg(test)]
mod tests {
    use super::Lines;

    #[test]
    fn pieces_become_lines() {
        let mut lines = Lines::new(10);
        assert!(lines.push("ab").expect("piece").is_empty());
        assert_eq!(lines.push("c\r\nde\nf").expect("piece"), ["abc", "de"]);
        assert_eq!(lines.push("\n\n").expect("piece"), ["f", ""]);
        assert_eq!(lines.take_rest(), None);
        assert!(lines.push("01234567890").is_err());
        let mut lines = Lines::new(3);
        assert!(lines.push("abcd\n").is_err());
        let mut lines = Lines::new(3);
        lines.push("xy").expect("piece");
        assert_eq!(lines.take_rest().as_deref(), Some("xy"));
    }
}
