//! `std.tied_embedding` and `std.tied_head`: an embedding whose table the output head
//! uses as well, as most small published language models do.
//!
//! The table is one trainable tensor of the embedding. The embedding hands it on through
//! the output `table`, and the head reads it through a wire. So the graph shows the
//! sharing, the model holds the table once, and the gradients of both uses add up in it.

use super::{
    causal::Guard,
    example,
    reference::{self, Answer, Bound},
    shapes::{INPUT, OUTPUT, float_input, refused, starting_scale, width},
};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, CheckCase, EngineError, ExampleInput,
    Feed, Forward, GraphPlan, HostTensor, Init, InputSpec, Layer, Ops, OutputSpec, ParamDecl,
    ParamGroup, ParamKind, ParamSpec, PortTypes, Tensors, port_type,
};
use easylabs_ir::{DType, Dim, Graph, NodeId, ParamValue, PortRef, TensorType};
use std::collections::{BTreeMap, BTreeSet};

/// The id of the shared embedding.
const EMBEDDING: &str = "std.tied_embedding";
/// The id of the shared output head.
const HEAD: &str = "std.tied_head";
/// The name of the table, as a trainable tensor of the embedding and as its output.
const TABLE: &str = "table";
/// The name of the trainable table within the embedding, as in `std.embedding`.
const WEIGHT: &str = "weight";

/// The type of a table of `rows` rows of `width` numbers.
fn table_type(rows: usize, width: usize) -> TensorType {
    TensorType {
        dtype: DType::F32,
        shape: vec![Dim::Fixed(rows), Dim::Fixed(width)],
    }
}

/// Replaces every token id by its row of a trainable table, and hands on the table.
struct TiedEmbedding {
    vocabulary: usize,
    width: usize,
}

impl Layer for TiedEmbedding {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        let ids = port_type(inputs, INPUT)?;
        if ids.dtype != DType::I64 {
            let reason = format!(
                "holds {} values, token ids ({}) are needed",
                ids.dtype,
                DType::I64
            );
            return Err(refused(INPUT, reason));
        }
        let mut shape = ids.shape.clone();
        shape.push(Dim::Fixed(self.width));
        Ok(PortTypes::from([
            (
                OUTPUT.to_owned(),
                TensorType {
                    dtype: DType::F32,
                    shape,
                },
            ),
            (TABLE.to_owned(), table_type(self.vocabulary, self.width)),
        ]))
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        Ok(vec![ParamDecl {
            name: WEIGHT.to_owned(),
            shape: vec![self.vocabulary, self.width],
            init: Init::Normal {
                deviation: starting_scale(self.width),
            },
            group: ParamGroup::Embedding,
        }])
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let ids = call.inputs.get(INPUT)?;
        let table = call.params.get(WEIGHT)?;
        let mut shape = ops.shape(ids)?;
        let count: usize = shape.iter().product();
        let flat = ops.reshape(ids, &[count])?;
        let rows = ops.select(table, 0, flat)?;
        shape.push(self.width);
        let mut outputs = Tensors::one(OUTPUT, ops.reshape(rows, &shape)?);
        outputs.insert(TABLE, table);
        Ok(outputs)
    }

    /// The row of the table for every token id and the whole table, copied as they are.
    fn reference(
        &self,
        inputs: &BTreeMap<String, HostTensor>,
        params: &BTreeMap<String, HostTensor>,
    ) -> Answer {
        let computed = (|| {
            let (_, ids) = reference::wholes(inputs, INPUT)?;
            let (_, table) = reference::floats(params, WEIGHT)?;
            let (vocabulary, width) = (self.vocabulary, self.width);
            let rows = reference::looked_up((WEIGHT, table), (INPUT, ids), vocabulary, width)?;
            Ok((rows, reference::exact(table)))
        })();
        match computed {
            Err(error) => Some(Err(error)),
            Ok((rows, table)) => {
                let (rows, table) = (reference::expected(&rows)?, reference::expected(&table)?);
                let outputs = [(OUTPUT.to_owned(), rows), (TABLE.to_owned(), table)];
                Some(Ok(BTreeMap::from(outputs)))
            }
        }
    }
}

/// Scores every token for every position by the product of the features with its row of
/// a table that comes in through a wire: `x table^T`, without a bias.
struct TiedHead;

impl TiedHead {
    /// The number of rows of the table, which has to hold rows as wide as the features.
    fn rows(inputs: &PortTypes) -> Result<(usize, &TensorType), BlockError> {
        let features = float_input(inputs, INPUT, 1)?;
        let width = width(INPUT, features)?;
        let table = float_input(inputs, TABLE, 2)?;
        match table.shape.as_slice() {
            [Dim::Fixed(rows), Dim::Fixed(columns)] if *columns == width && *rows > 0 => {
                Ok((*rows, features))
            }
            _ => Err(refused(
                TABLE,
                format!(
                    "has the type {table}, a table [vocabulary, {width}] of fixed lengths is \
                     needed for features of width {width}"
                ),
            )),
        }
    }
}

impl Layer for TiedHead {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        let (rows, features) = Self::rows(inputs)?;
        let mut shape = features.shape.clone();
        if let Some(last) = shape.last_mut() {
            *last = Dim::Fixed(rows);
        }
        Ok(PortTypes::from([(
            OUTPUT.to_owned(),
            TensorType {
                dtype: DType::F32,
                shape,
            },
        )]))
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        Ok(Vec::new())
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let input = call.inputs.get(INPUT)?;
        let table = call.inputs.get(TABLE)?;
        let shape = ops.shape(input)?;
        let table_shape = ops.shape(table)?;
        let (Some((&width, leading)), &[rows, columns]) =
            (shape.split_last(), table_shape.as_slice())
        else {
            return Err(refused(
                TABLE,
                format!("has shape {table_shape:?}, a table of two axes is needed"),
            ));
        };
        if columns != width {
            return Err(refused(
                TABLE,
                format!("has rows of {columns} numbers, the features have {width}"),
            ));
        }
        let count: usize = leading.iter().product();
        // The table is shared by all positions: a position whose gradient is zero has to
        // add an exact zero to its gradient, also when it holds a number that is not
        // finite (zero times infinity is NaN). Where the products do not keep such zeros
        // themselves, the guard does, and such a position gives NaN in every score.
        let mut guard = Guard::new(ops);
        let input = guard.enter(ops, input)?;
        let folded = ops.reshape(input, &[count, width])?;
        let turned = ops.transpose(table, 0, 1)?;
        let scores = ops.matmul(folded, turned)?;
        let mut result_shape = leading.to_vec();
        result_shape.push(rows);
        let scores = ops.reshape(scores, &result_shape)?;
        Ok(Tensors::one(OUTPUT, guard.leave(ops, scores)?))
    }

    /// For every position and token the sum over the features of feature times the entry of
    /// the row of that token, in `f64`.
    fn reference(
        &self,
        inputs: &BTreeMap<String, HostTensor>,
        _params: &BTreeMap<String, HostTensor>,
    ) -> Answer {
        let computed = (|| {
            let (shape, input) = reference::floats(inputs, INPUT)?;
            let (_, width) = reference::lines(shape, input.len())?;
            let (table_shape, table) = reference::floats(inputs, TABLE)?;
            let (_, columns) = reference::lines(table_shape, table.len())?;
            if columns != width {
                return Err(refused(
                    TABLE,
                    format!("has rows of {columns} numbers, the features have {width}"),
                ));
            }
            let (input, table) = (reference::exact(input), reference::exact(table));
            let score = |position: &[Bound], token: &[Bound]| {
                reference::dot(position.iter().copied(), token.iter().copied())
            };
            Ok(input
                .chunks(width)
                .flat_map(|position| table.chunks(width).map(move |token| score(position, token)))
                .collect())
        })();
        reference::answer(OUTPUT, computed)
    }
}

/// Requires the table of every shared output head of `graph` to hold no data of a batch.
///
/// The head scores every position with the same table. A table made from the data, such
/// as the rows an embedding gives for the tokens of a sequence wired where its table
/// belongs, would let each position see the tokens after it, and no check of types can
/// tell it apart: a sequence of fixed length gives a table of fixed lengths. So the wiring
/// decides. An output carries data if its node reads the batch or an output that carries
/// data; the table output of a shared embedding is the embedding's own trainable tensor
/// and carries none, whatever the embedding reads.
pub(crate) fn check_tables(graph: &Graph, plan: &GraphPlan) -> Result<(), EngineError> {
    let blocks: BTreeMap<&NodeId, String> = graph
        .nodes
        .iter()
        .map(|node| (&node.id, node.block.to_string()))
        .collect();
    let is = |node: &NodeId, id: &str| blocks.get(node).is_some_and(|block| block == id);
    let carries = |port: &PortRef, with_data: &BTreeSet<NodeId>| {
        with_data.contains(&port.node) && !(is(&port.node, EMBEDDING) && port.port == TABLE)
    };
    let mut with_data = BTreeSet::new();
    for node in &plan.nodes {
        if is(&node.id, HEAD)
            && let Some(Feed::Node(port)) = node.feeds.get(TABLE)
            && carries(port, &with_data)
        {
            return Err(EngineError::Block {
                place: format!("node \"{}\"", node.id),
                source: BlockError::Invalid {
                    reason: format!(
                        "its table comes from the data of the batch, through the output \
                         \"{}\" of node \"{}\": the shared output head scores every position \
                         with the same table, so a table made from the tokens of a sequence \
                         would let each position see the tokens after it; wire the output \
                         \"{TABLE}\" of a shared embedding ({EMBEDDING}) to it",
                        port.port, port.node
                    ),
                },
            });
        }
        let reads_data = node.feeds.values().any(|feed| match feed {
            Feed::Batch(_) => true,
            Feed::Node(port) => carries(port, &with_data),
        });
        if reads_data {
            with_data.insert(node.id.clone());
        }
    }
    Ok(())
}

/// The blocks of this file.
pub(super) fn blocks() -> Vec<Block> {
    let embedding = Block {
        spec: BlockSpec {
            params: vec![
                ParamSpec::required(
                    "vocab",
                    ParamKind::Int,
                    "How many different tokens there are.",
                ),
                ParamSpec::required(
                    "width",
                    ParamKind::Int,
                    "How many numbers describe one token.",
                ),
            ],
            inputs: vec![InputSpec::wired(INPUT, "Token ids.")],
            outputs: vec![
                OutputSpec::new(OUTPUT, "One row of numbers per token."),
                OutputSpec::new(TABLE, "The whole table, for an output head that shares it."),
            ],
            ..BlockSpec::native(
                EMBEDDING,
                BlockKind::Layer,
                "Shared embedding",
                "Turns every token into a list of numbers, like the embedding, and hands its \
                 table on to an output head that uses the same numbers to score the next \
                 token.",
            )
        },
        example: example::case(
            &[("vocab", ParamValue::Int(5)), ("width", ParamValue::Int(4))],
            &[(INPUT, example::tokens(5))],
        ),
        factory: BlockFactory::layer(|params| {
            Ok(Box::new(TiedEmbedding {
                vocabulary: params.size("vocab")?,
                width: params.size("width")?,
            }))
        }),
    };
    let mut head_example: CheckCase = example::case(&[], &[(INPUT, example::features(4))]);
    head_example.inputs.insert(
        TABLE.to_owned(),
        ExampleInput {
            tensor_type: table_type(5, 4),
            low: -1.0,
            high: 1.0,
        },
    );
    let head = Block {
        spec: BlockSpec {
            inputs: vec![
                InputSpec::wired(INPUT, "Features, one row per position."),
                InputSpec::wired(TABLE, "The table of a shared embedding: one row per token."),
            ],
            outputs: vec![OutputSpec::new(
                OUTPUT,
                "One score per token of the vocabulary, for every position.",
            )],
            ..BlockSpec::native(
                HEAD,
                BlockKind::Layer,
                "Shared output head",
                "Scores every token that could come next with the table of a shared \
                 embedding, without numbers of its own.",
            )
        },
        example: head_example,
        factory: BlockFactory::layer(|_| Ok(Box::new(TiedHead))),
    };
    vec![embedding, head]
}
