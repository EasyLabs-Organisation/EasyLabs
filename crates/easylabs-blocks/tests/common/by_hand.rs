//! A loss, a schedule and a layer of a project as someone writes them by hand: each a source
//! and a description beside it. Shared by the tests of the command line, of the gateway of
//! the window and of the window.
#![allow(dead_code)]

use std::{fs, path::Path};

/// A description of a block as someone writes it by hand, with a checksum still to be taken
/// over; `more` holds its parameters, ports, example and origin.
pub fn description(id: &str, kind: &str, language: &str, file: &str, more: &str) -> String {
    format!(
        "{{ \"schema_version\": 1, \"id\": \"{id}\", \"kind\": \"{kind}\", \
         \"title\": \"Block {id}\", \"summary\": \"A block of the project.\", \
         \"source\": {{ \"language\": \"{language}\", \"file\": \"{file}\", \
         \"sha256\": \"{}\" }}, {more} }}",
        "0".repeat(64)
    )
}

pub const NO_PORTS: &str = r#""inputs": [], "outputs": []"#;
pub const PORTS: &str = r#""inputs": [{ "name": "x", "summary": "The values.", "from": "node" }],
    "outputs": [{ "name": "out", "summary": "The result." }]"#;

/// Puts a loss, a schedule and a layer into the folder `blocks` of `lab`, each as its source
/// and its description.
pub fn write_blocks(lab: &Path, language: &str) {
    let formulas = [
        (
            "my.loss",
            "loss",
            "mean(square(pred - 1))",
            format!(r#""params": [], {NO_PORTS}, "example": null, "origin": null"#),
        ),
        (
            "my.schedule",
            "schedule",
            "param rate = 0.02\nrate * (1 - step / total_steps)",
            format!(r#""params": [], {NO_PORTS}, "example": null, "origin": null"#),
        ),
        (
            "my.layer",
            "layer",
            "relu(x) - 0.2 * relu(-x)",
            format!(r#""params": [], {PORTS}, "example": null, "origin": null"#),
        ),
    ];
    let example = |inputs: &str, sizes: &str| {
        format!(
            r#""example": {{ "params": {{}}, "inputs": {{ {inputs} }}, "sizes": {{ {sizes} }},
            "steps": 8, "learning_rate": 0.1 }}, "origin": null"#
        )
    };
    let scripts = [
        (
            "my.loss",
            "loss",
            "fn accepts(prediction, target) { target.dtype == \"i64\" }\n\
             fn loss(prediction, target) {\n    let places = shape(target);\n    \
             -mean(gather(log_softmax(prediction, -1), -1, \
             reshape(target, [places[0], places[1], 1])))\n}\n",
            format!(
                r#""params": [], {NO_PORTS}, {}"#,
                example(
                    r#""prediction": { "type": { "dtype": "f32", "shape": ["batch", "length", 5] },
                        "low": -2.0, "high": 2.0 },
                    "target": { "type": { "dtype": "i64", "shape": ["batch", "length"] },
                        "low": 0.0, "high": 5.0 }"#,
                    r#""batch": 2, "length": 3"#
                )
            ),
        ),
        (
            "my.schedule",
            "schedule",
            "fn learning_rate(step, total_steps) {\n    \
             0.02 * (total_steps - step).to_float() / total_steps\n}\n",
            format!(r#""params": [], {NO_PORTS}, {}"#, example("", "")),
        ),
        (
            "my.layer",
            "layer",
            "fn infer(inputs) { #{ out: inputs.x } }\n\
             fn forward(inputs, params) { #{ out: tanh(inputs.x) } }\n",
            format!(
                r#""params": [], {PORTS}, {}"#,
                example(
                    r#""x": { "type": { "dtype": "f32", "shape": ["batch", 4] },
                        "low": -1.0, "high": 1.0 }"#,
                    r#""batch": 3"#
                )
            ),
        ),
    ];
    let (blocks, ending) = match language {
        "formula" => (formulas, "formula"),
        _ => (scripts, "rhai"),
    };
    let folder = lab.join("blocks");
    fs::create_dir_all(&folder).unwrap();
    for (id, kind, source, more) in blocks {
        let file = format!("{id}.{ending}");
        fs::write(folder.join(&file), source).unwrap();
        fs::write(
            folder.join(format!("{id}.block.json")),
            description(id, kind, language, &file, &more),
        )
        .unwrap();
    }
}
