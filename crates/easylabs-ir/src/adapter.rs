//! A low-rank adapter (LoRA): a small trainable addition to chosen matrices of a trained
//! model, whose own numbers stay as they are.
//!
//! For a chosen matrix `W` of `d_in` rows and `d_out` columns (EasyLabs keeps a matrix as
//! `[inputs, outputs]`), the model computes with `W + (alpha / rank) * A * B`, where `A`
//! has `d_in` rows and `rank` columns and `B` has `rank` rows and `d_out` columns. `A`
//! starts with small random numbers and `B` with zeros, so the model starts out exactly as
//! it was. Only `A` and `B` train; every other number of the model is frozen.

use crate::{BlockId, FileKind, FormatError, GraphLimits, checks::Checker};
use serde::{Deserialize, Serialize};

/// The adapter a recipe asks for: its rank, its scale and the matrices it adapts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoraSpec {
    /// The rank `r`: the columns of `A` and the rows of `B`. At least 1 and at most the
    /// shorter side of every chosen matrix. A larger rank can learn more and trains more
    /// numbers: `r * (d_in + d_out)` per matrix.
    pub rank: u32,
    /// The scale `alpha`: the addition is multiplied by `alpha / rank`. A finite number
    /// above 0.
    pub alpha: f64,
    /// Which trainable tensors get an addition. Every target has to choose at least one,
    /// and every chosen tensor has to be a matrix.
    pub targets: Vec<LoraTarget>,
}

/// A choice of trainable tensors by name and, optionally, by the block of their node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoraTarget {
    /// The names of the tensors as the model gives them, `<node>/<name>`, where `*` stands
    /// for any run of characters, none included: `l1/weight`, `*/weight`, `l*_attn/*`.
    pub tensor: String,
    /// If given, only tensors of nodes built from this block, such as `std.linear`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<BlockId>,
}

impl LoraTarget {
    /// Whether this target chooses the trainable tensor `name` of a node built from
    /// `block`.
    pub fn chooses(&self, name: &str, block: &BlockId) -> bool {
        self.block.as_ref().is_none_or(|wanted| wanted == block) && wildcard(&self.tensor, name)
    }
}

/// Whether `pattern`, in which `*` stands for any run of characters, matches all of `text`.
fn wildcard(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    let middle: Vec<&str> = parts.collect();
    let Some((last, between)) = middle.split_last() else {
        // No `*`: the whole text has to be the pattern.
        return rest.is_empty();
    };
    // Each part between two stars is found as early as possible; the last part has to end
    // the text. Taking the earliest place never loses a match.
    for part in between {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.len() >= last.len() && rest.ends_with(last)
}

impl LoraSpec {
    /// Checks what can be checked without the model: a rank of at least 1, a finite scale
    /// above 0, at least one target, no more targets than a graph may have nodes, and
    /// readable names of bounded length. Whether the targets choose matrices of the model,
    /// and whether the rank fits them, is known to the engine.
    pub fn check(
        &self,
        file: FileKind,
        field: &str,
        limits: &GraphLimits,
    ) -> Result<(), FormatError> {
        let checker = Checker::new(file);
        if self.rank == 0 {
            return Err(checker.invalid(&format!("{field}.rank"), "it is 0, at least 1 is needed"));
        }
        if !(self.alpha.is_finite() && self.alpha > 0.0) {
            return Err(checker.invalid(
                &format!("{field}.alpha"),
                format!("it is {}, a finite number above 0 is needed", self.alpha),
            ));
        }
        let targets = format!("{field}.targets");
        checker.not_empty(&targets, &self.targets)?;
        checker.at_most(&targets, self.targets.len(), limits.max_nodes)?;
        for (index, target) in self.targets.iter().enumerate() {
            let place = format!("{targets}[{index}]");
            checker.text(
                &format!("{place}.tensor"),
                &target.tensor,
                limits.max_text_bytes,
            )?;
            if let Some(block) = &target.block {
                checker.identifier(
                    &format!("{place}.block"),
                    block.as_str(),
                    limits.max_identifier_bytes,
                )?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::wildcard;

    #[test]
    fn a_star_stands_for_any_run_of_characters() {
        let yes = [
            ("l1/weight", "l1/weight"),
            ("*", ""),
            ("*", "l1/weight"),
            ("*/weight", "l1/weight"),
            ("l*_attn/*", "l12_attn/query"),
            ("l*_attn/*", "l_attn/"),
            ("a*a", "aa"),
            ("a*a*a", "aaa"),
            ("*ab", "aab"),
            ("**", "x"),
            ("a*b*c", "a-b-b-c"),
        ];
        for (pattern, text) in yes {
            assert!(wildcard(pattern, text), "{pattern} {text}");
        }
        let no = [
            ("l1/weight", "l1/weight2"),
            ("l1/weight", "xl1/weight"),
            ("*/weight", "l1/bias"),
            ("a*a", "a"),
            ("a*a*a", "aa"),
            ("*ab", "ba"),
            ("a*b*c", "a-c-b"),
            ("", "x"),
        ];
        for (pattern, text) in no {
            assert!(!wildcard(pattern, text), "{pattern} {text}");
        }
    }
}
