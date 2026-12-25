//! Where the ids of an encoded text came from, and the one rule about special tokens.
//!
//! The rule: **text from a user never gives the id of a special token**, in no setting and
//! on no path (an added token, a normalized added token, a token of the model reached as a
//! whole or by merges, a byte fallback or an `unk_token`). It is checked on the ids that
//! come out, not on the text that goes in: whatever the matcher, the normalizer or the
//! model did, the special ids of the result must be exactly those of the text the program
//! wrote itself (the frame of a chat), each from the same bytes.
//!
//! [`HfTokenizer::stray_special`] is the check. Text that is all from a user
//! ([`crate::SpecialTokenText::AsText`]) must give no special id at all; a chat must give
//! exactly the special ids of its frame, each in its place.

use super::{HfTokenizer, derived::normalize};
use crate::hf::components::Normalizer;
use std::ops::Range;

/// The special ids of a result and the special ids it should have, compared one by one:
/// the first place where they differ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stray {
    /// The special id found there, with the bytes it came from (if they were traced).
    pub(crate) found: Option<(u32, Option<Range<usize>>)>,
    /// The special id that should be there, with the bytes it comes from.
    pub(crate) expected: Option<(u32, Range<usize>)>,
}

impl Stray {
    /// The id to name in an error: the one found, else the one that went missing.
    pub(crate) fn id(&self) -> u32 {
        self.found
            .as_ref()
            .map(|(id, _)| *id)
            .or(self.expected.as_ref().map(|(id, _)| *id))
            .unwrap_or_default()
    }

    /// The bytes of the text the difference is at.
    pub(crate) fn place(&self) -> Option<Range<usize>> {
        match (&self.found, &self.expected) {
            (Some((_, Some(span))), _) => Some(span.clone()),
            (_, Some((_, span))) => Some(span.clone()),
            _ => None,
        }
    }
}

impl HfTokenizer {
    /// The rule of this module, in one place. `ids` is an encoded text and `spans`, if the
    /// encoding traced them, the bytes each id came from. `expected` are the special ids the
    /// parts of the text that the program wrote give, each with its bytes, in order.
    ///
    /// Returns `None` if the special ids of `ids` are exactly `expected`: the same ids, in
    /// the same order, each from the same bytes. Otherwise the first place where they
    /// differ: a special id from text of a user, a special id in another place, or a
    /// special id of the program that is missing (swallowed by a longer token). Without
    /// `spans`, only a result without any special id passes when `expected` is empty, and
    /// none passes otherwise.
    pub(crate) fn stray_special(
        &self,
        ids: &[u32],
        spans: Option<&[Range<usize>]>,
        expected: &[(u32, Range<usize>)],
    ) -> Option<Stray> {
        let mut found = ids
            .iter()
            .enumerate()
            .filter(|&(_, &id)| self.is_special(id))
            .map(|(at, &id)| (id, spans.and_then(|spans| spans.get(at)).cloned()));
        let mut wanted = expected.iter();
        loop {
            crate::work::add(1);
            match (found.next(), wanted.next()) {
                (None, None) => return None,
                (Some((id, Some(span))), Some((want, want_span)))
                    if id == *want && span == *want_span => {}
                (found, expected) => {
                    return Some(Stray {
                        found,
                        expected: expected.cloned(),
                    });
                }
            }
        }
    }

    /// Encodes `text` with special tokens recognised, as [`HfTokenizer::encode`] does, and
    /// gives for each id the bytes of `text` it came from: for an added token the bytes of
    /// its text (without the white space `lstrip` and `rstrip` take), for the ids the model
    /// writes the bytes of the piece it was given. `bounds` are the places where parts of
    /// different origin meet; a piece the normalizer changed across such a place is traced
    /// to the whole piece.
    pub(crate) fn encode_traced(
        &self,
        text: &str,
        bounds: &[usize],
    ) -> Result<(Vec<u32>, Vec<Range<usize>>), crate::TokenizerError> {
        self.check_size(text)?;
        let mut spans = Vec::new();
        let ids = self.encode_into(text, false, bounds, Some(&mut spans))?;
        Ok((ids, spans))
    }
}

/// Where the bytes of a normalized piece came from in the text.
///
/// The normalizer works on a piece as a whole. If normalizing the parts of the piece
/// between `bounds` one by one gives the same text, each part of the normalized text comes
/// from its own part of the text, and is traced there: byte by byte if the normalizer left
/// the part as it was, else to the whole part. If it does not give the same text, the
/// normalizer joined characters across a bound, and everything is traced to the whole
/// piece.
#[derive(Debug, Clone)]
pub(super) struct NormTrace {
    /// Each part: its bytes in the normalized text, its bytes in the text, and whether the
    /// normalizer left it as it was.
    parts: Vec<(Range<usize>, Range<usize>, bool)>,
}

impl NormTrace {
    /// The trace of `piece`, a range of `text`, normalized to `normalized`.
    pub(super) fn new(
        normalizer: Normalizer,
        text: &str,
        piece: Range<usize>,
        normalized: &str,
        bounds: &[usize],
    ) -> Self {
        let original = text.get(piece.clone()).unwrap_or_default();
        let whole = |same: bool| Self {
            parts: vec![(0..normalized.len(), piece.clone(), same)],
        };
        if normalizer == Normalizer::None || original == normalized {
            return whole(original == normalized);
        }
        let mut cuts: Vec<usize> = vec![piece.start];
        cuts.extend(
            bounds
                .iter()
                .copied()
                .filter(|&at| piece.start < at && at < piece.end && text.is_char_boundary(at)),
        );
        cuts.push(piece.end);
        let mut parts = Vec::new();
        let mut at = 0;
        for pair in cuts.windows(2) {
            let range = pair[0]..pair[1];
            let part = text.get(range.clone()).unwrap_or_default();
            let done = normalize(normalizer, part);
            let end = at + done.len();
            if normalized.get(at..end) != Some(&*done) {
                return whole(false);
            }
            parts.push((at..end, range, *done == *part));
            at = end;
        }
        if at != normalized.len() {
            return whole(false);
        }
        Self { parts }
    }

    /// The bytes of the text that the bytes `range` of the normalized piece came from.
    pub(super) fn map(&self, range: Range<usize>) -> Range<usize> {
        let find = |at: usize| {
            self.parts
                .iter()
                .find(|(normalized, _, _)| normalized.start <= at && at < normalized.end)
                .or(self.parts.last())
        };
        let last = range.end.saturating_sub(1).max(range.start);
        let start = match find(range.start) {
            Some((normalized, original, true)) => original.start + (range.start - normalized.start),
            Some((_, original, false)) => original.start,
            None => 0,
        };
        let end = match find(last) {
            Some((normalized, original, true)) => {
                (original.start + (range.end - normalized.start)).min(original.end)
            }
            Some((_, original, false)) => original.end,
            None => 0,
        };
        start..end.max(start)
    }
}

#[cfg(test)]
mod tests {
    use super::NormTrace;
    use crate::hf::components::Normalizer;

    /// Without a normalizer, or where it changes nothing, each byte is traced to itself.
    #[test]
    fn unchanged_text_is_traced_byte_by_byte() {
        let text = "ab<x>cd";
        for normalizer in [Normalizer::None, Normalizer::Nfc] {
            let trace = NormTrace::new(normalizer, text, 2..7, "<x>cd", &[4]);
            assert_eq!(trace.map(0..3), 2..5);
            assert_eq!(trace.map(3..5), 5..7);
        }
    }

    /// A part the normalizer changed is traced to the whole part; the parts beside it,
    /// split at a bound, keep their own bytes.
    #[test]
    fn a_changed_part_is_traced_to_the_whole_part() {
        // "<" + "e\u{301}" + ">" | "ok": the first part becomes "<é>".
        let text = "<e\u{301}>ok";
        let normalized = "<é>ok";
        let trace = NormTrace::new(Normalizer::Nfc, text, 0..text.len(), normalized, &[5]);
        assert_eq!(trace.map(0..4), 0..5, "the changed part, whole");
        assert_eq!(
            trace.map(4..6),
            5..7,
            "the part after the bound, byte by byte"
        );
        assert_eq!(trace.map(4..5), 5..6);
    }

    /// Where the normalizer joins characters across a bound, every range is traced to the
    /// whole piece: neither side can claim the joined character alone.
    #[test]
    fn characters_joined_across_a_bound_are_traced_to_the_whole_piece() {
        // "e" from one part, U+0301 from the next: NFC joins them into "é".
        let text = "xe\u{301}y";
        let normalized = "xéy";
        let trace = NormTrace::new(Normalizer::Nfc, text, 0..text.len(), normalized, &[2]);
        for range in [0..1, 1..3, 3..4, 0..4] {
            assert_eq!(trace.map(range), 0..text.len());
        }
    }
}
