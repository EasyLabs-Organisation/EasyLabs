//! Turns pieces of bytes from a pipe into complete lines.

use crate::RemoteError;

/// The start of every line meant for EasyLabs, whatever the version of its format.
const FRAME_START: &[u8] = b"@easylabs/";

/// Collects bytes that arrive in arbitrary pieces (a piece may end inside a multi-byte
/// character) and gives back complete lines, without their line break and without a `\r`
/// before it. Bytes that are not UTF-8 become U+FFFD, except in a line meant for EasyLabs:
/// that one has to be UTF-8, because its byte positions and its event line have to be
/// exactly what the machine wrote.
#[derive(Debug)]
pub(crate) struct ByteLines {
    buffer: Vec<u8>,
    max_bytes: usize,
}

impl ByteLines {
    pub(crate) fn new(max_bytes: usize) -> Self {
        Self {
            buffer: Vec::new(),
            max_bytes,
        }
    }

    /// Adds a piece and returns the lines it completed.
    pub(crate) fn push(&mut self, piece: &[u8]) -> Result<Vec<String>, RemoteError> {
        self.buffer.extend_from_slice(piece);
        let mut lines = Vec::new();
        while let Some(end) = self.buffer.iter().position(|byte| *byte == b'\n') {
            let mut line: Vec<u8> = self.buffer.drain(..=end).collect();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            if line.len() > self.max_bytes {
                return Err(self.too_long());
            }
            if line.starts_with(FRAME_START) {
                let text = String::from_utf8(line)
                    .map_err(|_| RemoteError::protocol("a line of the worker is not UTF-8"))?;
                lines.push(text);
                continue;
            }
            lines.push(String::from_utf8_lossy(&line).into_owned());
        }
        if self.buffer.len() > self.max_bytes {
            return Err(self.too_long());
        }
        Ok(lines)
    }

    /// The text after the last line break, if any.
    pub(crate) fn take_rest(&mut self) -> Option<String> {
        if self.buffer.is_empty() {
            return None;
        }
        let rest = std::mem::take(&mut self.buffer);
        if rest.starts_with(FRAME_START) {
            // Not a complete line, and so never a line for EasyLabs.
            return String::from_utf8(rest).ok();
        }
        Some(String::from_utf8_lossy(&rest).into_owned())
    }

    fn too_long(&self) -> RemoteError {
        RemoteError::protocol("a line of output is longer than the limit max_line_bytes")
    }
}

#[cfg(test)]
mod tests {
    use super::ByteLines;

    #[test]
    fn pieces_become_lines_even_inside_a_character() {
        let mut lines = ByteLines::new(32);
        let text = "grün\r\nzwei\n".as_bytes();
        // Split inside the two bytes of "ü".
        assert!(lines.push(&text[..3]).expect("piece").is_empty());
        assert_eq!(lines.push(&text[3..]).expect("piece"), ["grün", "zwei"]);
        assert_eq!(lines.take_rest(), None);
    }

    #[test]
    fn a_rest_without_a_line_break_is_kept_and_long_lines_are_refused() {
        let mut lines = ByteLines::new(3);
        lines.push(b"xy").expect("piece");
        assert_eq!(lines.take_rest().as_deref(), Some("xy"));
        assert!(lines.push(b"abcd\n").is_err());
        let mut lines = ByteLines::new(3);
        assert!(lines.push(b"abcd").is_err());
    }

    #[test]
    fn invalid_bytes_are_replaced() {
        let mut lines = ByteLines::new(8);
        assert_eq!(lines.push(b"a\xffb\n").expect("piece"), ["a\u{fffd}b"]);
    }

    #[test]
    fn a_line_of_the_worker_that_is_not_utf8_is_refused() {
        // Three bytes that become one U+FFFD of three bytes: the byte positions would
        // still fit, but the local copy would differ from the file of the machine.
        let mut line = b"@easylabs/1 event 20 {\"x\":\"".to_vec();
        line.extend_from_slice(b"\xf0\x90\x80");
        line.extend_from_slice(b"\"}\n");
        let mut lines = ByteLines::new(1000);
        assert!(lines.push(&line).is_err());
        let mut lines = ByteLines::new(1000);
        assert_eq!(
            lines.push(b"@easylabs/1 beat 3 alive\n").expect("piece"),
            ["@easylabs/1 beat 3 alive"]
        );
        let mut lines = ByteLines::new(1000);
        lines.push(b"@easylabs/1 end 3 fi\xff").expect("piece");
        assert_eq!(lines.take_rest(), None);
    }
}
