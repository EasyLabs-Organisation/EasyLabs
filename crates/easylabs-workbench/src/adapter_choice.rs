//! Which matrices of a model an adapter (LoRA) is added to, chosen by what they do instead of
//! by the names of tensors.
//!
//! The targets are made from the graph: each names one matrix of one block, and only blocks
//! the graph has are named, because a target that chooses nothing is refused. The engine is
//! the authority on the names; a test asks it about every template.

use easylabs_ir::{BlockId, Graph, LoraSpec, LoraTarget};

/// The rank an adapter gets unless a person chooses another: enough for a small change of a
/// model, with few numbers to train.
pub const USUAL_ADAPTER_RANK: u32 = 8;

/// The blocks that attend, all with the same four matrices.
const ATTENTION: [&str; 2] = ["std.attention", "std.grouped_attention"];
/// The other blocks whose matrices weigh and add up numbers.
const LINEAR: [(&str, &[&str]); 3] = [
    ("std.linear", &["weight"]),
    ("std.ffn", &["expand_weight", "project_weight"]),
    ("std.swiglu", &["gate", "up", "down"]),
];
/// The last layer of a model. It is left as it is while there is another one: it often has
/// only a few outputs, fewer than the usual rank.
const OUTPUT: (&str, &[&str]) = ("std.head", &["weight"]);

/// A choice of matrices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdapterChoice {
    /// The query and the value of every attention: the usual start for a language model.
    QueryValue,
    /// All four matrices of every attention.
    AllAttention,
    /// Every matrix that weighs and adds up numbers, those of the attention among them, but
    /// not the last layer.
    AllLinear,
}

impl AdapterChoice {
    /// Every choice, the one that trains least first.
    pub const ALL: [Self; 3] = [Self::QueryValue, Self::AllAttention, Self::AllLinear];

    /// The choice to begin with for `graph`: the attention if it has one, else every layer.
    pub fn usual(graph: &Graph) -> Self {
        if Self::QueryValue.targets(graph).is_empty() {
            Self::AllLinear
        } else {
            Self::QueryValue
        }
    }

    /// The targets of this choice in `graph`; none if the graph has no such matrix.
    pub fn targets(self, graph: &Graph) -> Vec<LoraTarget> {
        let of = |block: &str, matrices: &[&str]| {
            let used = graph.nodes.iter().any(|node| node.block.as_str() == block);
            let matrices = if used { matrices } else { &[] };
            matrices
                .iter()
                .map(|matrix| LoraTarget {
                    tensor: format!("*/{matrix}"),
                    block: Some(BlockId::new(block)),
                })
                .collect::<Vec<_>>()
        };
        let attention = |matrices: &[&str]| {
            ATTENTION
                .iter()
                .flat_map(|block| of(block, matrices))
                .collect::<Vec<_>>()
        };
        match self {
            Self::QueryValue => attention(&["query", "value"]),
            Self::AllAttention => attention(&["query", "key", "value", "out"]),
            Self::AllLinear => {
                let mut targets = attention(&["query", "key", "value", "out"]);
                for (block, matrices) in LINEAR {
                    targets.extend(of(block, matrices));
                }
                if targets.is_empty() {
                    targets = of(OUTPUT.0, OUTPUT.1);
                }
                targets
            }
        }
    }

    /// The choice that `targets` are in `graph`; none for targets of a person's own.
    pub fn of(targets: &[LoraTarget], graph: &Graph) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|choice| !targets.is_empty() && choice.targets(graph) == targets)
    }
}

/// An adapter with careful values, for a profile that allows ranks up to `max_rank`. Its
/// targets are still to come: they depend on the graph.
pub fn usual_adapter(max_rank: u32) -> LoraSpec {
    let rank = USUAL_ADAPTER_RANK.min(max_rank);
    LoraSpec {
        rank,
        alpha: usual_alpha(rank),
        targets: Vec::new(),
    }
}

/// The scale that goes with `rank`: twice as large, so that the addition has the same strength
/// whatever the rank.
pub fn usual_alpha(rank: u32) -> f64 {
    2.0 * f64::from(rank)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A graph with one node of each of `blocks`.
    fn graph(blocks: &[&str]) -> Graph {
        let nodes: Vec<String> = blocks
            .iter()
            .enumerate()
            .map(|(index, block)| format!(r#"{{"id": "n{index}", "block": "{block}"}}"#))
            .collect();
        let text = format!(
            r#"{{"schema_version": 1, "name": "main", "nodes": [{}],
                "outputs": [{{"node": "n0", "port": "out"}}]}}"#,
            nodes.join(", ")
        );
        Graph::from_json(text.as_bytes()).unwrap()
    }

    fn written(targets: &[LoraTarget]) -> Vec<String> {
        targets
            .iter()
            .map(|target| {
                let block = target.block.as_ref().map_or("", BlockId::as_str);
                format!("{block} {}", target.tensor)
            })
            .collect()
    }

    #[test]
    fn with_attention_the_query_and_the_value_come_first() {
        let graph = graph(&["std.attention", "std.ffn", "std.head"]);
        assert_eq!(AdapterChoice::usual(&graph), AdapterChoice::QueryValue);
        assert_eq!(
            written(&AdapterChoice::QueryValue.targets(&graph)),
            ["std.attention */query", "std.attention */value"]
        );
        assert_eq!(
            written(&AdapterChoice::AllLinear.targets(&graph)),
            [
                "std.attention */query",
                "std.attention */key",
                "std.attention */value",
                "std.attention */out",
                "std.ffn */expand_weight",
                "std.ffn */project_weight",
            ]
        );
    }

    #[test]
    fn without_attention_every_layer_but_the_last_is_adapted() {
        let layers = graph(&["std.linear", "std.linear", "std.head"]);
        assert_eq!(AdapterChoice::usual(&layers), AdapterChoice::AllLinear);
        assert!(AdapterChoice::QueryValue.targets(&layers).is_empty());
        assert!(AdapterChoice::AllAttention.targets(&layers).is_empty());
        assert_eq!(
            written(&AdapterChoice::AllLinear.targets(&layers)),
            ["std.linear */weight"]
        );
        // A model that is only its last layer adapts that one.
        let alone = graph(&["std.head"]);
        assert_eq!(
            written(&AdapterChoice::AllLinear.targets(&alone)),
            ["std.head */weight"]
        );
        assert!(
            AdapterChoice::AllLinear
                .targets(&graph(&["own.block"]))
                .is_empty()
        );
    }

    #[test]
    fn targets_are_known_again_as_the_choice_they_are() {
        let graph = graph(&["std.attention", "std.linear"]);
        for choice in AdapterChoice::ALL {
            let targets = choice.targets(&graph);
            assert_eq!(AdapterChoice::of(&targets, &graph), Some(choice));
            assert_eq!(AdapterChoice::of(&targets[1..], &graph), None, "{choice:?}");
        }
        assert_eq!(AdapterChoice::of(&[], &graph), None);
    }

    #[test]
    fn the_usual_rank_stays_within_the_profile() {
        assert_eq!(usual_adapter(16).rank, USUAL_ADAPTER_RANK);
        let small = usual_adapter(4);
        assert_eq!((small.rank, small.alpha), (4, 8.0));
    }
}
