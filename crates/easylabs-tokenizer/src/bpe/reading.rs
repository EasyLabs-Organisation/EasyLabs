//! Reading the training texts into a linked list of byte tokens.

use crate::{TokenizerError, TokenizerLimits};

/// Marks "no neighbour".
pub(super) const NONE: u32 = u32::MAX;
/// How many bytes are read between two reports of the reading stage.
const REPORT_INTERVAL_BYTES: usize = 1 << 20;

/// The texts as a linked list: the token at each position, and the positions before and after.
pub(super) struct TextList {
    pub(super) ids: Vec<u32>,
    pub(super) next: Vec<u32>,
    pub(super) previous: Vec<u32>,
}

/// The texts, read into the linked list.
pub(super) fn read_texts<'a>(
    texts: impl IntoIterator<Item = &'a str>,
    limits: &TokenizerLimits,
    mut report: impl FnMut() -> Result<(), TokenizerError>,
) -> Result<TextList, TokenizerError> {
    let (mut ids, mut next, mut previous): (Vec<u32>, Vec<u32>, Vec<u32>) =
        (Vec::new(), Vec::new(), Vec::new());
    let positions = (u32::MAX - 1) as usize;
    let mut since_report = 0_usize;
    for text in texts {
        let total = ids.len().saturating_add(text.len());
        if total > limits.max_text_bytes {
            return Err(TokenizerError::TextTooLarge {
                bytes: total,
                limit: limits.max_text_bytes,
            });
        }
        if total > positions {
            return Err(TokenizerError::TextBeyondIndexRange {
                bytes: total,
                maximum: positions,
            });
        }
        let start = ids.len();
        crate::work::add(text.len());
        for (offset, byte) in text.bytes().enumerate() {
            // Every position is below `positions`, which was checked above.
            let here = (start + offset) as u32;
            ids.push(u32::from(byte));
            previous.push(if offset == 0 { NONE } else { here - 1 });
            next.push(if offset + 1 == text.len() {
                NONE
            } else {
                here + 1
            });
        }
        since_report += text.len();
        if since_report >= REPORT_INTERVAL_BYTES {
            since_report = 0;
            report()?;
        }
    }
    Ok(TextList {
        ids,
        next,
        previous,
    })
}
