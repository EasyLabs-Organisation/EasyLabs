//! Finding added tokens in a text, as `AddedVocabulary::find_matches` of `tokenizers` 0.23
//! does: the matches from left to right without overlap, at each place the leftmost match
//! and of those the longest, the search going on after the end of each match.
//!
//! The longest token that starts at each place is found in one pass over the text from its
//! end to its start, with an Aho-Corasick automaton of the reversed tokens, so the work is
//! linear in the length of the text and of the tokens, however long the tokens are and
//! however often a token almost matches.

use super::{added::HfAddedToken, unicode::is_space};
use crate::work;

/// One state of the automaton: the edges to the next states, the link to the longest proper
/// suffix that is also a state, and the longest token that ends here.
#[derive(Debug, Clone, Default)]
struct Node {
    edges: Vec<(u8, u32)>,
    fail: u32,
    /// The token whose reversed text is exactly the path to this node.
    token: Option<usize>,
    /// The longest token among this node and its suffix links: its length and index.
    longest: Option<(usize, usize)>,
}

/// Finds added tokens in a text: at the leftmost place where one starts, the longest one.
#[derive(Debug, Clone)]
pub(crate) struct Matcher {
    nodes: Vec<Node>,
}

impl Matcher {
    /// A matcher for the patterns, each with the index of its added token. Returns the
    /// pattern that is empty or given twice, if one is.
    pub(crate) fn new<'p>(
        patterns: impl IntoIterator<Item = (&'p str, usize)>,
    ) -> Result<Self, &'p str> {
        let mut nodes = vec![Node::default()];
        for (pattern, token) in patterns {
            let mut at = 0;
            for &byte in pattern.as_bytes().iter().rev() {
                at = match edge(&nodes, at, byte) {
                    Some(next) => next,
                    None => {
                        let next = nodes.len();
                        nodes.push(Node::default());
                        if let Some(node) = nodes.get_mut(at) {
                            node.edges.push((byte, next as u32));
                        }
                        next
                    }
                };
            }
            match nodes.get_mut(at) {
                Some(node) if node.token.is_none() && at != 0 => {
                    node.token = Some(token);
                    node.longest = Some((pattern.len(), token));
                }
                _ => return Err(pattern),
            }
        }
        // Suffix links in breadth-first order, so a node's link is done before its own.
        let mut order = vec![0_usize];
        let mut next = 0;
        while let Some(&parent) = order.get(next) {
            next += 1;
            let edges = nodes.get(parent).map(|node| node.edges.clone());
            for (byte, child) in edges.unwrap_or_default() {
                let child = child as usize;
                let fail = if parent == 0 {
                    0
                } else {
                    let mut link = nodes.get(parent).map_or(0, |node| node.fail as usize);
                    loop {
                        if let Some(target) = edge(&nodes, link, byte) {
                            break target;
                        }
                        if link == 0 {
                            break 0;
                        }
                        link = nodes.get(link).map_or(0, |node| node.fail as usize);
                    }
                };
                let inherited = nodes.get(fail).and_then(|node| node.longest);
                if let Some(node) = nodes.get_mut(child) {
                    node.fail = fail as u32;
                    if node.longest.is_none() {
                        node.longest = inherited;
                    }
                }
                order.push(child);
            }
        }
        Ok(Self { nodes })
    }

    /// Whether the matcher has no pattern.
    pub(crate) fn is_empty(&self) -> bool {
        self.nodes.len() <= 1
    }

    /// For each place where a pattern starts, in ascending order: the place, the end of
    /// the longest pattern that starts there, and its token.
    fn starts(&self, text: &[u8]) -> Vec<(usize, usize, usize)> {
        let mut found = Vec::new();
        let mut state = 0;
        for (at, &byte) in text.iter().enumerate().rev() {
            work::add(1);
            state = loop {
                if let Some(next) = edge(&self.nodes, state, byte) {
                    break next;
                }
                if state == 0 {
                    break 0;
                }
                work::add(1);
                state = self.nodes.get(state).map_or(0, |node| node.fail as usize);
            };
            if let Some((length, token)) = self.nodes.get(state).and_then(|node| node.longest) {
                found.push((at, at + length, token));
            }
        }
        found.reverse();
        found
    }

    /// Cuts `text` as `AddedVocabulary::find_matches` of `tokenizers` 0.23 does: the
    /// matches from left to right without overlap; a match of a token for which `skip` holds
    /// is passed over (and the search goes on after it); `lstrip` and `rstrip` widen a
    /// match over white space (as the patterns `\s*$` and `^\s*` of the library, where `\s`
    /// is Unicode white space). Returns byte ranges, each with the index of its token or
    /// `None` for text between tokens. Empty ranges are left out.
    ///
    /// The white space `rstrip` takes belongs to its token: the search goes on after it.
    /// (The library goes on after the token itself, so a token found inside that white
    /// space gives it a second time; here every byte of the text is in exactly one piece,
    /// in order.)
    #[cfg(test)]
    pub(crate) fn split(
        &self,
        text: &str,
        tokens: &[HfAddedToken],
        skip: impl Fn(&HfAddedToken) -> bool,
    ) -> Vec<(Option<usize>, usize, usize)> {
        self.pieces(text, tokens, skip)
            .into_iter()
            .map(|piece| (piece.token, piece.start, piece.end))
            .collect()
    }

    /// [`Matcher::split`], with the bytes the text of each token takes: the range without
    /// the white space that `lstrip` and `rstrip` add to it.
    pub(crate) fn pieces(
        &self,
        text: &str,
        tokens: &[HfAddedToken],
        skip: impl Fn(&HfAddedToken) -> bool,
    ) -> Vec<Piece> {
        let mut pieces = Vec::new();
        let text_piece = |start: usize, end: usize| Piece {
            token: None,
            start,
            end,
            core: start..end,
        };
        if self.is_empty() {
            if !text.is_empty() {
                pieces.push(text_piece(0, text.len()));
            }
            return pieces;
        }
        let (mut search, mut done) = (0, 0);
        for (start, end, index) in self.starts(text.as_bytes()) {
            work::add(1);
            if start < search {
                continue;
            }
            search = end;
            let Some(token) = tokens.get(index) else {
                continue;
            };
            if skip(token) {
                continue;
            }
            let core_start = start;
            let (mut start, mut stop) = (start, end);
            if token.lstrip {
                // The white space before `done` belongs to the piece before; only the part
                // after it is looked at.
                start = if done >= start {
                    done
                } else {
                    let gap = &text[done..start];
                    let kept = gap.trim_end_matches(is_space).len();
                    work::add(gap.len() - kept);
                    done + kept
                };
            }
            if token.rstrip {
                let rest = &text[stop..];
                let length = rest.len() - rest.trim_start_matches(is_space).len();
                // Each byte of white space is measured once: the search goes on after it.
                work::add(length);
                stop += length;
                search = stop;
            }
            if done < start {
                pieces.push(text_piece(done, start));
            }
            pieces.push(Piece {
                token: Some(index),
                start,
                end: stop,
                core: core_start..end,
            });
            done = stop;
        }
        if done < text.len() {
            pieces.push(text_piece(done, text.len()));
        }
        pieces
    }
}

/// One piece of a text cut by [`Matcher::pieces`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Piece {
    /// The index of the added token, or `None` for text between tokens.
    pub(crate) token: Option<usize>,
    /// Where the piece starts, white space taken by `lstrip` included.
    pub(crate) start: usize,
    /// Where the piece ends, white space taken by `rstrip` included.
    pub(crate) end: usize,
    /// The bytes of the text of the token itself; for text between tokens, the piece.
    pub(crate) core: std::ops::Range<usize>,
}

/// The node an edge from `at` with `byte` leads to.
fn edge(nodes: &[Node], at: usize, byte: u8) -> Option<usize> {
    nodes
        .get(at)?
        .edges
        .iter()
        .find(|(edge, _)| *edge == byte)
        .map(|&(_, next)| next as usize)
}

#[cfg(test)]
mod tests;
