//! The shared output head scores every position with one table, so its table may hold no
//! data of a batch: otherwise each position would see the tokens after it.
//!
//! Types cannot tell such a table apart. A batch whose token ids form one sequence of a
//! fixed length gives an embedding of fixed lengths, `[5, 4]`, which fits a table of five
//! tokens as well as the table of the embedding does. So the session is refused from the
//! wiring, before anything is computed.

mod common;

use common::Setup;
use easylabs_api::{PortTypes, TARGET};
use easylabs_ir::{DType, DeviceChoice, Dim, Graph, TensorType};

/// A shared embedding of 5 tokens of width 4, a linear layer and a shared output head
/// whose table is wired to `table`; `extra` adds nodes.
fn graph(table: &str, extra: &str) -> Graph {
    let text = format!(
        r#"{{
          "schema_version": 1,
          "name": "tied",
          "nodes": [
            {{ "id": "ids", "block": "std.input_ids", "params": {{ "vocab": 5, "context": 8 }} }},
            {{
              "id": "emb",
              "block": "std.tied_embedding",
              "inputs": {{ "x": {{ "node": "ids", "port": "out" }} }},
              "params": {{ "vocab": 5, "width": 4 }}
            }},
            {{
              "id": "lin",
              "block": "std.linear",
              "inputs": {{ "x": {{ "node": "emb", "port": "out" }} }},
              "params": {{ "width": 4 }}
            }},
            {extra}
            {{
              "id": "head",
              "block": "std.tied_head",
              "inputs": {{ "x": {{ "node": "lin", "port": "out" }}, "table": {table} }}
            }}
          ],
          "outputs": [ {{ "node": "head", "port": "out" }} ]
        }}"#
    );
    Graph::from_json(text.as_bytes()).unwrap()
}

/// The graph with token ids that form one sequence of five tokens.
fn setup(graph: Graph) -> Setup {
    let ids = TensorType {
        dtype: DType::I64,
        shape: vec![Dim::Fixed(5)],
    };
    Setup {
        batch: PortTypes::from([("ids".to_owned(), ids.clone()), (TARGET.to_owned(), ids)]),
        ..Setup::new(graph)
    }
}

/// A linear layer over the table of the embedding: trainable tensors only.
const FROM_TABLE: &str = r#"{
  "id": "turned",
  "block": "std.linear",
  "inputs": { "x": { "node": "emb", "port": "table" } },
  "params": { "width": 4 }
},"#;

#[test]
fn a_table_made_from_the_data_of_the_batch_is_refused() {
    for (table, extra, through) in [
        // The rows of the tokens where the table belongs.
        (r#"{ "node": "emb", "port": "out" }"#, "", ("out", "emb")),
        // The same, after a layer.
        (r#"{ "node": "lin", "port": "out" }"#, "", ("out", "lin")),
    ] {
        let Err(error) = setup(graph(table, extra)).compile(DeviceChoice::Cpu) else {
            panic!("{table}: taken");
        };
        assert_eq!(error.code(), "EL-API-403", "{error}");
        let message = error.to_string();
        assert!(message.starts_with("node \"head\": "), "{message}");
        let reason = format!(
            "its table comes from the data of the batch, through the output \"{}\" of node \
             \"{}\": the shared output head scores every position with the same table, so a \
             table made from the tokens of a sequence would let each position see the tokens \
             after it; wire the output \"table\" of a shared embedding (std.tied_embedding) to \
             it",
            through.0, through.1
        );
        assert!(message.ends_with(&reason), "{message}");
    }
}

#[test]
fn a_table_of_trainable_tensors_is_taken() {
    // The table of the embedding, also after a layer of its own: it holds no data, though
    // the embedding that hands it on reads the batch.
    for (table, extra) in [
        (r#"{ "node": "emb", "port": "table" }"#, ""),
        (r#"{ "node": "turned", "port": "out" }"#, FROM_TABLE),
    ] {
        setup(graph(table, extra)).cpu();
    }
}
