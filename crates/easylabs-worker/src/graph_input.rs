//! Where the data enters a graph: its token input `std.input_ids`, and the fields of a
//! batch that feed it.

use crate::{codes, failure::failure};
use easylabs_api::{PortTypes, TARGET};
use easylabs_core::Failure;
use easylabs_ir::{DType, Dim, Graph, NodeId, ParamValue, TensorType};

/// The block the data is fed into.
const TOKEN_INPUT: &str = "std.input_ids";
/// The batch field the token input reads.
pub(crate) const IDS: &str = "ids";
/// The values a byte can have; plain text is fed byte by byte.
const BYTE_VALUES: i64 = 256;

/// The token input of a graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TokenInput {
    /// The node.
    pub(crate) node: NodeId,
    /// The number of token ids the model knows: 0 up to this number.
    pub(crate) vocab: i64,
    /// The longest sequence the model reads; plain text is cut into sequences of this length.
    pub(crate) context: usize,
}

impl TokenInput {
    /// Checks that the input takes every byte value, which plain text needs.
    pub(crate) fn check_bytes(&self) -> Result<(), Failure> {
        if self.vocab >= BYTE_VALUES {
            return Ok(());
        }
        Err(refused(
            &self.node,
            &format!(
                "the vocabulary has {} entries; text is fed byte by byte and needs \
                 {BYTE_VALUES}",
                self.vocab
            ),
        ))
    }
}

/// The failure for the token input `node`, which cannot be fed for `reason`.
fn refused(node: &NodeId, reason: &str) -> Failure {
    let mut refused = failure(codes::GRAPH, format!("node \"{node}\": {reason}"));
    refused.node = Some(node.clone());
    refused
}

/// The one token input of `graph`.
pub(crate) fn token_input(graph: &Graph) -> Result<TokenInput, Failure> {
    let inputs: Vec<_> = graph
        .nodes
        .iter()
        .filter(|node| node.block.as_str() == TOKEN_INPUT)
        .collect();
    let [node] = inputs.as_slice() else {
        let mut refused = failure(
            codes::GRAPH,
            format!(
                "the graph has {} nodes of the block {TOKEN_INPUT}; the data feeds exactly one",
                inputs.len()
            ),
        );
        // The first one too many, if there are too many.
        refused.node = inputs.get(1).map(|node| node.id.clone());
        return Err(refused);
    };
    let refused = |reason: String| refused(&node.id, &reason);
    let whole = |name: &str| match node.params.get(name) {
        Some(ParamValue::Int(value)) => Ok(*value),
        _ => Err(refused(format!(
            "the parameter \"{name}\" has to be a whole number"
        ))),
    };
    let vocab = whole("vocab")?;
    let context = whole("context")?;
    let context = usize::try_from(context)
        .ok()
        .filter(|context| *context > 0)
        .ok_or_else(|| refused(format!("the context is {context}, at least 1 is needed")))?;
    Ok(TokenInput {
        node: node.id.clone(),
        vocab,
        context,
    })
}

/// The type of a batch field of token ids: `i64[rows, length]`.
fn tokens(rows: usize, length: usize) -> TensorType {
    TensorType {
        dtype: DType::I64,
        shape: vec![Dim::Fixed(rows), Dim::Fixed(length)],
    }
}

/// The fields of a training batch: the token ids and, per position, the right answer.
pub(crate) fn training_batch(rows: usize, length: usize) -> PortTypes {
    PortTypes::from([
        (IDS.to_owned(), tokens(rows, length)),
        (TARGET.to_owned(), tokens(rows, length)),
    ])
}

#[cfg(test)]
mod tests {
    use super::token_input;
    use crate::codes;
    use easylabs_ir::Graph;

    fn graph(vocab: &str, context: &str) -> Graph {
        let text = format!(
            r#"{{"schema_version":1,"name":"g","nodes":[
                {{"id":"ids","block":"std.input_ids","params":{{"vocab":{vocab},"context":{context}}}}}
            ],"outputs":[{{"node":"ids","port":"out"}}]}}"#
        );
        Graph::from_json(text.as_bytes()).unwrap()
    }

    #[test]
    fn the_token_input_is_found_with_its_context() {
        let input = token_input(&graph("256", "16")).unwrap();
        assert_eq!(input.node.as_str(), "ids");
        assert_eq!(input.context, 16);
        assert_eq!(input.vocab, 256);
        // A model of fewer tokens has an input, too; only plain text cannot be fed to it.
        assert_eq!(token_input(&graph("29", "16")).unwrap().vocab, 29);
    }

    #[test]
    fn a_second_token_input_is_refused_with_its_node() {
        let mut two = graph("256", "16");
        let mut second = two.nodes[0].clone();
        second.id = "more".into();
        two.nodes.push(second);
        let refused = token_input(&two).unwrap_err();
        assert_eq!(refused.code, codes::GRAPH);
        assert_eq!(refused.node.unwrap().as_str(), "more");
        two.nodes.clear();
        assert_eq!(token_input(&two).unwrap_err().node, None);
    }

    #[test]
    fn a_vocabulary_without_every_byte_or_a_bad_context_is_refused_with_its_node() {
        for (vocab, context) in [("255", "16"), ("256", "0"), ("256", "1.5")] {
            let refused = token_input(&graph(vocab, context))
                .and_then(|input| input.check_bytes())
                .unwrap_err();
            assert_eq!(refused.code, codes::GRAPH);
            assert_eq!(refused.node.unwrap().as_str(), "ids");
        }
    }
}
