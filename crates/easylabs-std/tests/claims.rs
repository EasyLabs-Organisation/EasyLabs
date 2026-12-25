//! The examples and rules the texts teach, in both languages, checked against the blocks
//! that compute them.
//!
//! A test that only reads the texts cannot tell a right statement from a wrong one that
//! stands in both languages. Each test here computes an example with the block and checks
//! that the texts state that very example.

mod common;

use common::{library, registry, split_bytes};
use easylabs_api::{Forward, Ops, SchedulePoint, Tensors};
use easylabs_engine::BurnEngine;
use easylabs_ir::{DeviceChoice, Language, ParamValue};
use easylabs_std::{BlockText, Library, Template};
use std::collections::{BTreeMap, BTreeSet};

const LANGUAGES: [Language; 2] = [Language::En, Language::De];

fn cpu() -> Box<dyn Ops> {
    BurnEngine::new().ops(DeviceChoice::Cpu, 0).unwrap()
}

fn values(pairs: &[(&str, ParamValue)]) -> BTreeMap<String, ParamValue> {
    pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), value.clone()))
        .collect()
}

/// A tensor: its shape and its values.
type Given<'a> = (&'a str, &'a [usize], &'a [f32]);

/// The output `out` of the layer `id`, as shape and values.
fn layer(
    id: &str,
    params: &[(&str, ParamValue)],
    inputs: &[Given<'_>],
    trainable: &[Given<'_>],
) -> (Vec<usize>, Vec<f32>) {
    let registry = registry();
    let mut ops = cpu();
    let ops = ops.as_mut();
    let mut block = registry
        .get(&id.into())
        .unwrap()
        .build_layer(&values(params))
        .unwrap();
    let mut tensors = |given: &[Given<'_>]| {
        let mut tensors = Tensors::new();
        for (name, shape, numbers) in given {
            tensors.insert(name, ops.tensor_f32(shape, numbers).unwrap());
        }
        tensors
    };
    let (inputs, params) = (tensors(inputs), tensors(trainable));
    let call = Forward {
        inputs: &inputs,
        params: &params,
        training: false,
    };
    let output = block.forward(ops, &call).unwrap().get("out").unwrap();
    (ops.shape(output).unwrap(), ops.read(output).unwrap())
}

fn text(library: &Library, id: &str, language: Language) -> BlockText {
    library.block_text(id, language).unwrap().clone()
}

/// Every whole number written in `text`.
fn numbers(text: &str) -> BTreeSet<u64> {
    text.split(|c: char| !c.is_ascii_digit())
        .filter_map(|part| part.parse().ok())
        .collect()
}

fn close(left: &[f32], right: &[f32], allowance: f32) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(one, other)| (one - other).abs() <= allowance)
}

#[test]
fn add_brings_both_inputs_to_a_common_shape() {
    let (shape, sum) = layer(
        "std.add",
        &[],
        &[
            ("a", &[2, 1], &[1.0, 2.0]),
            ("b", &[1, 3], &[10.0, 20.0, 30.0]),
        ],
        &[],
    );
    assert_eq!(shape, [2, 3]);
    assert_eq!(sum, [11.0, 21.0, 31.0, 12.0, 22.0, 32.0]);
    let library = library();
    for (language, example) in [
        (Language::En, "[2, 1] and [1, 3] give [2, 3]"),
        (Language::De, "[2, 1] und [1, 3] ergeben [2, 3]"),
    ] {
        let add = text(&library, "std.add", language);
        let b = add.inputs.iter().find(|port| port.name == "b").unwrap();
        assert!(b.text.contains(example), "{language:?}: {}", b.text);
        // The residual path is no guarantee for the gradient: x + f(x) with f(x) = -x
        // has the derivative 0, and the texts say so.
        assert!(add.advanced.contains("f(x) = −x"), "{language:?}");
    }
}

#[test]
fn the_cosine_schedule_reaches_its_floor_also_after_a_single_step() {
    let registry = registry();
    let block = registry.get(&"std.cosine".into()).unwrap();
    let schedule_of = |warmup: i64| {
        block
            .build_schedule(&values(&[
                ("lr", ParamValue::Float(1.0)),
                ("floor", ParamValue::Float(0.0)),
                ("warmup", ParamValue::Int(warmup)),
            ]))
            .unwrap()
    };
    let mut ops = cpu();
    let mut schedule = schedule_of(2);
    let rates: Vec<f32> = (0..3)
        .map(|step| {
            schedule
                .learning_rate(
                    ops.as_mut(),
                    &SchedulePoint {
                        step,
                        total_steps: 3,
                    },
                )
                .unwrap()
        })
        .collect();
    assert_eq!(rates, [0.5, 1.0, 0.0]);
    let at_start = SchedulePoint {
        step: 0,
        total_steps: 3,
    };
    assert!(
        schedule_of(3)
            .learning_rate(ops.as_mut(), &at_start)
            .is_err()
    );
    let library = library();
    for (language, example, refused) in [
        (
            Language::En,
            "the rates are 0.5, 1 and 0",
            "refused at its first step",
        ),
        (
            Language::De,
            "sind die Raten 0,5, 1 und 0",
            "beim ersten Schritt abgelehnt",
        ),
    ] {
        let cosine = text(&library, "std.cosine", language);
        assert!(cosine.advanced.contains(example), "{language:?}");
        assert!(
            cosine.mistakes.iter().any(|m| m.contains(refused)),
            "{language:?}"
        );
        assert!(
            cosine
                .formula
                .contains("p = 1 if a single step follows the warm-up"),
            "{language:?}: {}",
            cosine.formula
        );
    }
}

#[test]
fn layer_norm_gives_a_spread_of_about_one_and_zero_for_equal_values() {
    let norm = |values: &[f32]| {
        layer(
            "std.layernorm",
            &[],
            &[("x", &[1, 2], values)],
            &[("gain", &[2], &[1.0, 1.0]), ("bias", &[2], &[0.0, 0.0])],
        )
        .1
    };
    assert_eq!(norm(&[2.0, 2.0]), [0.0, 0.0]);
    let spread = (1.0f32 / (1.0 + 1e-5)).sqrt();
    assert!(close(&norm(&[1.0, 3.0]), &[-spread, spread], 1e-6));
    let library = library();
    for (language, about) in [(Language::En, "about 1"), (Language::De, "etwa 1")] {
        let text = text(&library, "std.layernorm", language);
        assert!(text.beginner.contains(about), "{language:?}");
        assert!(text.advanced.contains("[2, 2]"), "{language:?}");
    }
}

#[test]
fn a_norm_does_not_take_out_every_shift() {
    let ones = [1.0f32, 1.0];
    let zeros = [0.0f32, 0.0];
    // [0, 0] with a bias of [1, -1] keeps its shape through a layer norm.
    let (_, layer_norm) = layer(
        "std.layernorm",
        &[],
        &[("x", &[1, 2], &[1.0, -1.0])],
        &[("gain", &[2], &ones), ("bias", &[2], &zeros)],
    );
    assert!(close(&layer_norm, &[1.0, -1.0], 1e-4), "{layer_norm:?}");
    // A shift shared by all features is taken out by a layer norm, not by an RMS norm.
    let (_, shared) = layer(
        "std.layernorm",
        &[],
        &[("x", &[1, 2], &[5.0, 5.0])],
        &[("gain", &[2], &ones), ("bias", &[2], &zeros)],
    );
    assert_eq!(shared, zeros);
    let (_, rms) = layer(
        "std.rmsnorm",
        &[],
        &[("x", &[1, 2], &[5.0, 5.0])],
        &[("gain", &[2], &ones)],
    );
    assert!(close(&rms, &ones, 1e-4), "{rms:?}");
    let library = library();
    for language in LANGUAGES {
        let linear = text(&library, "std.linear", language);
        let bias = linear.params.iter().find(|p| p.name == "bias").unwrap();
        assert!(
            bias.typical.contains("[1, −1]"),
            "{language:?}: {}",
            bias.typical
        );
    }
}

/// The value of the parameter `param` of the first node of `block` in the graph of
/// `template`.
fn graph_param(library: &Library, template: &str, block: &str, param: &str) -> u64 {
    let graph = library.template(template).unwrap().graph();
    let node = graph
        .nodes
        .iter()
        .find(|node| node.block.as_str() == block)
        .unwrap_or_else(|| panic!("{template} has no {block}"));
    match node.params.get(param) {
        Some(ParamValue::Int(value)) => *value as u64,
        other => panic!("{template}: {block}.{param} is {other:?}"),
    }
}

#[test]
fn the_sizes_the_texts_name_are_those_of_the_templates() {
    let library = library();
    let typical = |id: &str, param: &str, language: Language| {
        library
            .param_text(id, param, language)
            .unwrap()
            .typical
            .clone()
    };
    for template in library.templates() {
        let id = template.id();
        let vocab = graph_param(&library, id, "std.input_ids", "vocab");
        let context = graph_param(&library, id, "std.input_ids", "context");
        let head = graph_param(&library, id, "std.head", "vocab");
        assert_eq!(
            vocab,
            graph_param(&library, id, "std.embedding", "vocab"),
            "{id}"
        );
        if template.classes().is_empty() {
            assert_eq!(head, vocab, "{id}: a language model answers with a token");
        } else {
            assert_eq!(head as usize, template.classes().len(), "{id}");
        }
        for language in LANGUAGES {
            for (block, param, value) in [
                ("std.input_ids", "vocab", vocab),
                ("std.embedding", "vocab", vocab),
                ("std.input_ids", "context", context),
                ("std.position", "context", context),
                ("std.head", "vocab", head),
            ] {
                let text = typical(block, param, language);
                assert!(
                    numbers(&text).contains(&value),
                    "{id}: {block}.{param} = {value} is missing in {language:?}: {text}"
                );
            }
        }
    }
}

/// `number` as the texts in `language` write it, with a mark between the thousands.
fn written(number: usize, language: Language) -> String {
    let mark = match language {
        Language::En => ',',
        Language::De => '.',
    };
    match number / 1_000 {
        0 => number.to_string(),
        thousands => format!("{thousands}{mark}{:03}", number % 1_000),
    }
}

/// Every number in `text`, as it is written there.
fn written_numbers(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !c.is_ascii_digit() && c != ',' && c != '.')
        .map(|part| part.trim_matches(|c: char| !c.is_ascii_digit()))
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

#[test]
fn simple_sentences_states_the_numbers_of_its_text_in_each_language() {
    let library = library();
    let template = library.template("simple-sentences").unwrap();
    let context = graph_param(&library, "simple-sentences", "std.input_ids", "context") as usize;
    let vocab = graph_param(&library, "simple-sentences", "std.input_ids", "vocab") as usize;
    for (language, open, close) in [(Language::En, '"', '"'), (Language::De, '„', '“')] {
        let text = |split| std::str::from_utf8(split_bytes(template, language, split)).unwrap();
        let (train, held_back) = (text("train"), text("validation"));
        // One sentence a line, none of them twice, and none that is held back is trained on.
        let sentences: Vec<&str> = train.lines().chain(held_back.lines()).collect();
        assert_eq!(
            sentences.iter().collect::<BTreeSet<_>>().len(),
            sentences.len()
        );
        assert!(sentences.iter().all(|sentence| sentence.ends_with('.')));
        let words: BTreeSet<String> = sentences
            .iter()
            .flat_map(|sentence| sentence.split(|c: char| !c.is_alphabetic()))
            .filter(|word| !word.is_empty())
            .map(str::to_lowercase)
            .collect();

        let (trained, tested) = (train.lines().count(), held_back.lines().count());
        let states = |place: &str, text: &str, numbers: &[usize]| {
            let numbers = numbers.iter().map(|number| written(*number, language));
            let numbers: BTreeSet<String> = numbers.collect();
            assert_eq!(written_numbers(text), numbers, "{place}: {text}");
        };
        states("summary", template.summary(language), &[trained]);
        let description = template.description(language);
        states("description", description, &[trained, context, vocab]);
        let learn = template.learn(language).join(" ");
        states("learn", &learn, &[context, tested]);
        let origin = template.data_origin(language);
        let sizes = [words.len(), trained, train.len(), tested, held_back.len()];
        states("data_origin", origin, &sizes);

        // The sentence it quotes is one of them.
        let (_, quoted) = origin.split_once(open).unwrap();
        let (quoted, _) = quoted.split_once(close).unwrap();
        assert!(train.lines().any(|sentence| sentence == quoted), "{quoted}");
        // The model looks back about as far as one sentence with the end of its line.
        let sentence = train.len() / trained;
        assert!(context.abs_diff(sentence) <= 4, "{sentence}");
    }
}

/// The scores the model `graph` gives with the recipe of `template`, before any training, at
/// the end of two inputs that have only their last byte in common.
fn scores_after_the_same_byte(template: &Template, graph: &easylabs_ir::Graph) -> [Vec<f32>; 2] {
    use easylabs_api::{CompileRequest, Engine, HostValues};
    use easylabs_std::{SampleData, batch_types};
    let recipe = template.recipe();
    let mut session = BurnEngine::new()
        .compile(&CompileRequest {
            graph,
            registry: &registry(),
            limits: &common::limits(),
            batch: &batch_types(),
            loss: &recipe.loss,
            optimizer: &recipe.optimizer,
            schedule: &recipe.schedule,
            total_steps: recipe.steps,
            device: recipe.device,
            seed: recipe.seed,
        })
        .unwrap();
    let inputs = [*b"The", *b"Die"]
        .map(|ids| format!("{{\"ids\":{ids:?},\"target\":{ids:?}}}\n"))
        .concat();
    let inputs = SampleData::from_json_lines(inputs.as_bytes()).unwrap();
    let report = session.eval(&inputs.batch(&[0, 1]).unwrap()).unwrap();
    let HostValues::F32(scores) = report.outputs[0].values() else {
        panic!("the output holds no scores");
    };
    // Two inputs of three positions each: the last ones are the third and the sixth.
    let width = scores.len() / 6;
    [2, 5].map(|position| scores[position * width..(position + 1) * width].to_vec())
}

/// The name the window writes on the block `id`, the way the texts quote it.
fn on_the_block(library: &Library, id: &str, language: Language) -> String {
    let title = &library.block_text(id, language).unwrap().title;
    match language {
        Language::En => format!("\"{title}\""),
        Language::De => format!("„{title}“"),
    }
}

/// The graph shows a block by its title. The name it has in the file of the graph and the id of
/// its kind stand only small beside it, so nobody finds a block by them.
#[test]
fn the_texts_of_the_templates_call_a_block_what_the_window_writes_on_it() {
    let library = library();
    for template in library.templates() {
        for language in LANGUAGES {
            let texts = [
                template.description(language).to_owned(),
                template.learn(language).join(" "),
                template.next_steps(language).join(" "),
            ]
            .join(" ");
            for node in &template.graph().nodes {
                let name = node.id.as_str();
                for wrong in [
                    format!("\"{name}\""),
                    format!("„{name}“"),
                    node.block.as_str().to_owned(),
                ] {
                    let id = template.id();
                    assert!(!texts.contains(&wrong), "{id}: {language:?}: {wrong}");
                }
            }
        }
    }
    for (id, blocks) in [
        ("tiny-mlp", &["std.gelu", "std.linear"][..]),
        (
            "tiny-transformer",
            &[
                "std.position",
                "std.embedding",
                "std.layernorm",
                "std.add",
                "std.attention",
            ],
        ),
        (
            "signal-classifier",
            &["std.attention", "std.layernorm", "std.add", "std.ffn"],
        ),
        (
            "char-lm",
            &["std.attention", "std.rmsnorm", "std.add", "std.layernorm"],
        ),
        ("moe-experts", &["std.moe_scale", "std.add", "std.ffn"]),
    ] {
        let template = library.template(id).unwrap();
        for language in LANGUAGES {
            let next = template.next_steps(language).join(" ");
            for block in blocks {
                let name = on_the_block(&library, block, language);
                assert!(next.contains(&name), "{id}: {language:?}: {name}: {next}");
            }
        }
    }
}

#[test]
fn the_experiments_simple_sentences_suggests_can_be_made() {
    use easylabs_api::plan_graph;
    use easylabs_ir::NodeId;
    use easylabs_std::batch_types;
    let library = library();
    let template = library.template("simple-sentences").unwrap();
    // The six blocks between the position and the last norm are the whole transformer block:
    // without them, the norm reads what they read.
    let whole = template.graph();
    assert_eq!(node(whole, "pos").block.as_str(), "std.position");
    assert_eq!(node(whole, "norm").block.as_str(), "std.layernorm");
    assert_eq!(node(whole, "b1_norm1").inputs["x"].node.as_str(), "pos");
    assert_eq!(node(whole, "norm").inputs["x"].node.as_str(), "b1_res2");
    let mut without = whole.clone();
    without
        .nodes
        .retain(|node| !node.id.as_str().starts_with("b1_"));
    assert_eq!(whole.nodes.len() - without.nodes.len(), 6);
    for node in &mut without.nodes {
        if node.id.as_str() == "norm" {
            node.inputs.get_mut("x").unwrap().node = NodeId::new("pos");
        }
    }
    let limits = common::limits();
    plan_graph(&without, &registry(), &limits, &batch_types()).unwrap();
    // The whole model sees the bytes before the last one, the other model sees only that one.
    let [one, other] = scores_after_the_same_byte(template, whole);
    assert!(!close(&one, &other, 1e-4), "it does not look back");
    let [one, other] = scores_after_the_same_byte(template, &without);
    assert!(close(&one, &other, 1e-6), "it still looks back");

    assert_eq!(template.recipe().steps, 300);
    assert!(limits.training.max_steps >= 1_000);
    for (language, [between, last, connect, steps]) in [
        (
            Language::En,
            [
                "the six blocks between ",
                " and the last ",
                "connect these two",
                "from 300 to 1,000",
            ],
        ),
        (
            Language::De,
            [
                "die sechs Bausteine zwischen ",
                " und der letzten ",
                "verbinde diese beiden",
                "von 300 auf 1.000",
            ],
        ),
    ] {
        let next = template.next_steps(language).join(" ");
        let [position, norm] =
            ["std.position", "std.layernorm"].map(|id| on_the_block(&library, id, language));
        let blocks = format!("{between}{position}{last}{norm}");
        for words in [blocks.as_str(), connect, steps] {
            assert!(next.contains(words), "{language:?}: {words}: {next}");
        }
    }
}

#[test]
fn a_single_layer_of_attention_sees_the_tokens_before_a_position_without_their_order() {
    // One head of width 1. Queries and keys of 0 give every visible position the same
    // share, values and output that copy the input: every position gives the mean of
    // itself and the positions before it.
    let attend = |inputs: &[f32]| {
        let one = [1.0f32];
        layer(
            "std.attention",
            &[("heads", ParamValue::Int(1))],
            &[("x", &[inputs.len(), 1], inputs)],
            &[
                ("query", &[1, 1], &[0.0]),
                ("key", &[1, 1], &[0.0]),
                ("value", &[1, 1], &one),
                ("out", &[1, 1], &one),
            ],
        )
        .1
    };
    assert_eq!(attend(&[1.0, 3.0]), [1.0, 2.0]);
    assert_eq!(attend(&[3.0, 1.0]), [3.0, 2.0]);
    assert_eq!(attend(&[1.0, 3.0, 5.0])[2], attend(&[3.0, 1.0, 5.0])[2]);
    let library = library();
    for (language, example, prefix) in [
        (
            Language::En,
            "[1, 3] gives [1, 2], [3, 1] gives [3, 2]",
            "prefix",
        ),
        (
            Language::De,
            "[1, 3] ergibt [1, 2], [3, 1] ergibt [3, 2]",
            "Präfix",
        ),
    ] {
        let attention = text(&library, "std.attention", language).mistakes.join(" ");
        assert!(attention.contains(example), "{language:?}: {attention}");
        assert!(attention.contains("[1, 3, 5] "), "{language:?}");
        let position = text(&library, "std.position", language).mistakes.join(" ");
        assert!(position.contains(prefix), "{language:?}: {position}");
    }
}

#[test]
fn experts_without_a_router_can_still_specialise() {
    // An expert with GELU(10 x) answers to a context feature of 1, one with GELU(-10 x)
    // to -1; neither answers to the other.
    let (_, gelu) = layer("std.gelu", &[], &[("x", &[2], &[10.0, -10.0])], &[]);
    assert!(close(&gelu, &[10.0, 0.0], 1e-5), "{gelu:?}");
    let library = library();
    let template = library.template("moe-experts").unwrap();
    for language in LANGUAGES {
        let learn = template.learn(language).join(" ");
        assert!(learn.contains("GELU(10·x)"), "{language:?}: {learn}");
        assert!(learn.contains("GELU(−10·x)"), "{language:?}: {learn}");
    }
}

#[test]
fn gelu_lets_positive_values_through_only_almost_unchanged() {
    let (_, gelu) = layer("std.gelu", &[], &[("x", &[2], &[1.0, 3.0])], &[]);
    assert!(close(&gelu, &[0.8413, 2.9960], 1e-4), "{gelu:?}");
    let library = library();
    for (language, example) in [(Language::En, "0.84"), (Language::De, "0,84")] {
        let gelu = text(&library, "std.gelu", language);
        assert!(
            gelu.beginner.contains(example),
            "{language:?}: {}",
            gelu.beginner
        );
    }
}

#[test]
fn the_shapes_of_the_ports_are_the_usual_ones_and_the_texts_name_the_others() {
    use easylabs_api::PortTypes;
    use easylabs_ir::{DType, Dim, TensorType};
    let registry = registry();
    let tensor = |dtype, shape: &[Dim]| TensorType {
        dtype,
        shape: shape.to_vec(),
    };
    let seq = Dim::Symbol("seq".to_owned());
    // std.input_ids takes a single sequence.
    let input = registry
        .get(&"std.input_ids".into())
        .unwrap()
        .build_layer(&values(&[
            ("vocab", ParamValue::Int(29)),
            ("context", ParamValue::Int(16)),
        ]))
        .unwrap();
    let ids = PortTypes::from([(
        "ids".to_owned(),
        tensor(DType::I64, std::slice::from_ref(&seq)),
    )]);
    input.infer(&ids).unwrap();
    // std.attention takes two axes.
    let attention = registry
        .get(&"std.attention".into())
        .unwrap()
        .build_layer(&values(&[("heads", ParamValue::Int(2))]))
        .unwrap();
    let x = PortTypes::from([(
        "x".to_owned(),
        tensor(DType::F32, &[seq.clone(), Dim::Fixed(4)]),
    )]);
    attention.infer(&x).unwrap();
    // std.cross_entropy takes any number of leading axes.
    let loss = registry.loss(&easylabs_ir::BlockUse {
        id: "std.cross_entropy".into(),
        params: Default::default(),
    });
    let fixed = |shape: &[usize]| shape.iter().map(|n| Dim::Fixed(*n)).collect::<Vec<_>>();
    loss.unwrap()
        .accepts(
            &tensor(DType::F32, &fixed(&[2, 3, 4, 5])),
            &tensor(DType::I64, &fixed(&[2, 3, 4])),
        )
        .unwrap();
    let library = library();
    for (language, leading) in [
        (Language::En, "leading axes"),
        (Language::De, "vordere Achsen"),
    ] {
        let port = |id: &str, name: &str| {
            text(&library, id, language)
                .inputs
                .into_iter()
                .find(|port| port.name == name)
                .unwrap()
                .text
        };
        assert!(
            port("std.input_ids", "ids").contains("[seq]"),
            "{language:?}"
        );
        assert!(
            port("std.attention", "x").contains("[seq, width]"),
            "{language:?}"
        );
        assert!(
            port("std.cross_entropy", "prediction").contains(leading),
            "{language:?}"
        );
    }
}

#[test]
fn the_comparison_of_char_lm_with_tiny_mlp_is_named_for_what_it_is() {
    let library = library();
    let (mlp, char_lm) = (
        library.template("tiny-mlp").unwrap(),
        library.template("char-lm").unwrap(),
    );
    // The two differ in far more than looking back.
    assert_ne!(mlp.recipe().optimizer.id, char_lm.recipe().optimizer.id);
    assert_ne!(mlp.recipe().steps, char_lm.recipe().steps);
    assert_ne!(
        mlp.sample_data("train").unwrap().positions(),
        char_lm.sample_data("train").unwrap().positions()
    );
    // The experiment char-lm suggests instead can be made in its graph: the attention of each
    // block reads the first norm and feeds the input b of the first residual add.
    let graph = char_lm.graph();
    for block in ["b1", "b2"] {
        let attention = graph
            .nodes
            .iter()
            .find(|node| node.id.as_str() == format!("{block}_attn"))
            .unwrap();
        assert_eq!(
            attention.inputs["x"].node.as_str(),
            format!("{block}_norm1")
        );
        let residual = graph
            .nodes
            .iter()
            .find(|node| node.id.as_str() == format!("{block}_res1"))
            .unwrap();
        assert_eq!(residual.inputs["b"].node.as_str(), format!("{block}_attn"));
    }
    // The other experiment takes out the second block: six blocks from the third norm to the last
    // add, between the add before them and the last norm.
    let of_kind = |block: &str| -> Vec<&str> {
        graph
            .nodes
            .iter()
            .filter(|node| node.block.as_str() == block)
            .map(|node| node.id.as_str())
            .collect()
    };
    assert_eq!(of_kind("std.attention").len(), 2);
    let (norms, adds) = (of_kind("std.rmsnorm"), of_kind("std.add"));
    assert_eq!((norms[2], norms.last()), ("b2_norm1", Some(&"norm")));
    assert_eq!(adds, ["b1_res1", "b1_res2", "b2_res1", "b2_res2"]);
    assert_eq!(node(graph, "b2_norm1").inputs["x"].node.as_str(), "b1_res2");
    assert_eq!(node(graph, "norm").inputs["x"].node.as_str(), "b2_res2");
    let second = |node: &&easylabs_ir::Node| node.id.as_str().starts_with("b2_");
    assert_eq!(graph.nodes.iter().filter(second).count(), 6);

    for (language, optimizer) in [(Language::En, "optimizer"), (Language::De, "Optimierer")] {
        let next = mlp.next_steps(language).join(" ");
        assert!(next.contains(optimizer), "{language:?}: {next}");
        let next = char_lm.next_steps(language).join(" ");
        assert!(next.contains(optimizer), "{language:?}: {next}");
        let [attention, norm, add] = ["std.attention", "std.rmsnorm", "std.add"]
            .map(|id| on_the_block(&library, id, language));
        let words = match language {
            Language::En => [
                format!("remove both {attention} blocks"),
                format!("connect the {norm} before it to the {add} after it, at the input \"b\""),
                format!("the six blocks from the third {norm} to the last {add}"),
                format!("connect the {add} before them to the last {norm}"),
            ],
            Language::De => [
                format!("entferne beide Bausteine {attention}"),
                format!("die {norm} davor mit dem {add} dahinter, am Eingang „b“"),
                format!("die sechs Bausteine von der dritten {norm} bis zum letzten {add}"),
                format!("das {add} davor mit der letzten {norm}"),
            ],
        };
        for words in words {
            assert!(next.contains(&words), "{language:?}: {words}: {next}");
        }
    }
}

/// The weights of `std.moe_router` with `top_k` and `renormalize` for the features `x`
/// `[rows, width]` and the matrix `weight` `[width, experts]`, one row per position.
fn router(
    top_k: i64,
    renormalize: bool,
    x: &[f32],
    weight: &[f32],
    width: usize,
    experts: usize,
) -> Vec<Vec<f32>> {
    let rows = x.len() / width;
    let (_, weights) = layer(
        "std.moe_router",
        &[
            ("experts", ParamValue::Int(experts as i64)),
            ("top_k", ParamValue::Int(top_k)),
            ("renormalize", ParamValue::Bool(renormalize)),
        ],
        &[("x", &[rows, width], x)],
        &[("weight", &[width, experts], weight)],
    );
    weights.chunks_exact(experts).map(<[f32]>::to_vec).collect()
}

/// Numbers between -1 and 1 that follow no pattern a test could rely on.
fn spread(count: usize, start: u32) -> Vec<f32> {
    (0..count as u32)
        .map(|index| {
            let mixed = (index + start).wrapping_mul(2_654_435_761) >> 8;
            (mixed % 2001) as f32 / 1000.0 - 1.0
        })
        .collect()
}

#[test]
fn the_router_of_moe_experts_keeps_two_and_only_then_learns_its_scores() {
    let library = library();
    let template = library.template("moe-experts").unwrap();
    let node = template
        .graph()
        .nodes
        .iter()
        .find(|node| node.block.as_str() == "std.moe_router")
        .unwrap();
    // The router of the template: four experts, the best two kept, renormalize left at its
    // default, which is on.
    assert_eq!(node.params["experts"], ParamValue::Int(4));
    assert_eq!(node.params["top_k"], ParamValue::Int(2));
    assert!(!node.params.contains_key("renormalize"));
    let registry = registry();
    let spec = &registry.get(&"std.moe_router".into()).unwrap().spec;
    let default = spec.param("renormalize").unwrap().default.clone();
    assert_eq!(default, Some(ParamValue::Bool(true)));

    let (width, experts) = (16, 4);
    let x = spread(5 * width, 7);
    let weight = spread(width * experts, 91);
    // A matrix the scores come from, changed: the weights have to follow it, or no
    // gradient could reach it.
    let changed: Vec<f32> = weight.iter().map(|w| 1.5 * w).collect();
    let kept = |row: &[f32]| row.iter().filter(|w| **w > 0.0).count();
    let sum = |row: &[f32]| row.iter().sum::<f32>();

    // top_k = 2: two weights above 0 that add up to 1, and they follow the scores.
    let two = router(2, true, &x, &weight, width, experts);
    for row in &two {
        assert_eq!(kept(row), 2, "{row:?}");
        assert!((sum(row) - 1.0).abs() < 1e-6, "{row:?}");
    }
    assert_ne!(two, router(2, true, &x, &changed, width, experts));

    // top_k = 1 with renormalize: the one weight is exactly 1 whatever the scores are, so
    // no change of the matrix changes anything, and the router gets no gradient.
    for matrix in [&weight, &changed, &spread(width * experts, 3)] {
        for row in router(1, true, &x, matrix, width, experts) {
            assert_eq!(kept(&row), 1, "{row:?}");
            assert!(row.iter().all(|w| *w == 0.0 || *w == 1.0), "{row:?}");
        }
    }

    // top_k = 1 without renormalize: the kept expert counts with its share of all four,
    // which follows the scores.
    let one = router(1, false, &x, &weight, width, experts);
    for (row, features) in one.iter().zip(x.chunks_exact(width)) {
        let scores: Vec<f64> = (0..experts)
            .map(|expert| {
                (0..width)
                    .map(|i| f64::from(features[i]) * f64::from(weight[i * experts + expert]))
                    .sum()
            })
            .collect();
        let best = (0..experts)
            .max_by(|a, b| scores[*a].total_cmp(&scores[*b]))
            .unwrap();
        let total: f64 = scores.iter().map(|s| (s - scores[best]).exp()).sum();
        assert_eq!(kept(row), 1, "{row:?}");
        assert!((f64::from(row[best]) - 1.0 / total).abs() < 1e-6, "{row:?}");
        assert!(row[best] < 1.0, "{row:?}");
    }
    assert_ne!(one, router(1, false, &x, &changed, width, experts));

    // top_k = 4: every expert counts at every position.
    for row in router(4, true, &x, &weight, width, experts) {
        assert_eq!(kept(&row), 4, "{row:?}");
        assert!((sum(&row) - 1.0).abs() < 1e-6, "{row:?}");
    }

    for (language, words) in [
        (
            Language::En,
            [
                "keeps the best two",
                "add up to 1",
                "\"Experts per position\" is 2",
                "16 × 4",
                "with a single one and \"Weights add up to 1\" switched on",
                "always exactly 1",
            ],
        ),
        (
            Language::De,
            [
                "behält die besten zwei",
                "zusammen 1 ergeben",
                "„Experten je Position“ ist 2",
                "16 × 4",
                "Bei nur einem und eingeschaltetem „Gewichte ergeben zusammen 1“",
                "immer genau 1",
            ],
        ),
    ] {
        let all = format!(
            "{} {}",
            template.description(language),
            template.learn(language).join(" ")
        );
        for word in words {
            assert!(all.contains(word), "{language:?}: {word}: {all}");
        }
        let next = template.next_steps(language).join(" ");
        let settings = match language {
            Language::En => [
                "Set \"Experts per position\" of the router to 4",
                "Set \"Experts per position\" to 1 and, under \"More settings\", switch \
                 \"Weights add up to 1\" off",
            ],
            Language::De => [
                "Setze „Experten je Position“ beim Router auf 4",
                "Setze „Experten je Position“ auf 1 und schalte unter „Weitere Einstellungen“ den \
                 Schalter „Gewichte ergeben zusammen 1“ aus",
            ],
        };
        for words in settings {
            assert!(next.contains(words), "{language:?}: {words}: {next}");
        }
    }
}

/// The node of `graph` called `id`.
fn node<'a>(graph: &'a easylabs_ir::Graph, id: &str) -> &'a easylabs_ir::Node {
    graph
        .nodes
        .iter()
        .find(|node| node.id.as_str() == id)
        .unwrap_or_else(|| panic!("no node {id}"))
}

#[test]
fn every_expert_of_moe_experts_is_weighed_by_the_router_and_still_computed() {
    use easylabs_ir::NodeId;
    let library = library();
    let template = library.template("moe-experts").unwrap();
    let graph = template.graph();
    assert_eq!(node(graph, "router").inputs["x"].node.as_str(), "norm2");
    // The nodes every output of the graph needs: the engine runs each of them for every
    // position of every example.
    let mut needed = BTreeSet::new();
    let mut open: Vec<NodeId> = graph.outputs.iter().map(|o| o.node.clone()).collect();
    while let Some(id) = open.pop() {
        if needed.insert(id.as_str().to_owned()) {
            open.extend(
                node(graph, id.as_str())
                    .inputs
                    .values()
                    .map(|p| p.node.clone()),
            );
        }
    }
    for expert in 1..=4 {
        let id = format!("expert{expert}");
        let found = node(graph, &id);
        assert_eq!(found.block.as_str(), "std.ffn");
        assert_eq!(found.inputs["x"].node.as_str(), "norm2");
        // Its output goes into exactly one std.moe_scale, which takes the weight of its
        // number from the router.
        let readers: Vec<&easylabs_ir::Node> = graph
            .nodes
            .iter()
            .filter(|n| n.inputs.values().any(|p| p.node.as_str() == id))
            .collect();
        assert_eq!(readers.len(), 1, "{id}");
        let scale = readers[0];
        assert_eq!(scale.block.as_str(), "std.moe_scale", "{id}");
        assert_eq!(scale.params["expert"], ParamValue::Int(expert), "{id}");
        assert_eq!(scale.inputs["weights"].node.as_str(), "router", "{id}");
        assert!(needed.contains(&id), "{id} is not needed");
        assert!(needed.contains(scale.id.as_str()), "{id}");
    }
    assert!(needed.contains("router"));
    // std.moe_scale takes the expert output and the weights, both wired.
    let registry = registry();
    let spec = &registry.get(&"std.moe_scale".into()).unwrap().spec;
    let inputs: Vec<&str> = spec.inputs.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(inputs, ["x", "weights"]);
    for (language, words) in [
        (
            Language::En,
            ["still computed at every position", "two inputs"],
        ),
        (
            Language::De,
            ["trotzdem an jeder Position berechnet", "zwei Eingänge"],
        ),
    ] {
        let all = format!(
            "{} {}",
            template.description(language),
            template.learn(language).join(" ")
        );
        for word in words {
            assert!(all.contains(word), "{language:?}: {word}: {all}");
        }
        for block in ["std.moe_router", "std.moe_scale", "std.add"] {
            let name = on_the_block(&library, block, language);
            assert!(all.contains(&name), "{language:?}: {name}: {all}");
        }
    }
}

#[test]
fn the_layer_of_experts_has_the_trainable_numbers_the_texts_name() {
    use easylabs_api::plan_graph;
    use easylabs_ir::{Graph, NodeId, PortRef};
    use easylabs_std::batch_types;
    let library = library();
    let template = library.template("moe-experts").unwrap();
    let registry = registry();
    let count = |graph: &Graph| {
        plan_graph(graph, &registry, &common::limits(), &batch_types())
            .unwrap()
            .parameter_count
    };
    let layer = |id: &str| {
        id == "router"
            || id.starts_with("expert")
            || id.starts_with("scale")
            || id.starts_with("sum")
    };
    let with_layer = |replacement: Option<easylabs_ir::Node>| {
        let mut graph = template.graph().clone();
        graph.nodes.retain(|node| !layer(node.id.as_str()));
        let feeds = match replacement {
            Some(node) => {
                let id = node.id.clone();
                let at = graph
                    .nodes
                    .iter()
                    .position(|n| n.id.as_str() == "res2")
                    .unwrap();
                graph.nodes.insert(at, node);
                id
            }
            None => NodeId::new("res1"),
        };
        if feeds.as_str() == "res1" {
            graph.nodes.retain(|node| node.id.as_str() != "res2");
            for node in &mut graph.nodes {
                if node.id.as_str() == "norm3" {
                    node.inputs.get_mut("x").unwrap().node = feeds.clone();
                }
            }
        } else {
            for node in &mut graph.nodes {
                if node.id.as_str() == "res2" {
                    node.inputs.get_mut("b").unwrap().node = feeds.clone();
                }
            }
        }
        graph
    };
    let read_norm2 = || {
        std::collections::BTreeMap::from([(
            "x".to_owned(),
            PortRef {
                node: NodeId::new("norm2"),
                port: "out".to_owned(),
            },
        )])
    };
    let whole = count(template.graph());
    let without = count(&with_layer(None));
    let ffn = count(&with_layer(Some(easylabs_ir::Node {
        id: NodeId::new("experts"),
        block: "std.ffn".into(),
        inputs: read_norm2(),
        params: std::collections::BTreeMap::from([("ratio".to_owned(), ParamValue::Int(8))]),
    })));
    // The four experts without the router and their weights: the old way of adding them.
    let mut unweighed = template.graph().clone();
    unweighed
        .nodes
        .retain(|node| node.id.as_str() != "router" && !node.id.as_str().starts_with("scale"));
    for node in &mut unweighed.nodes {
        for source in node.inputs.values_mut() {
            if let Some(number) = source.node.as_str().strip_prefix("scale") {
                source.node = NodeId::new(format!("expert{number}"));
            }
        }
    }
    let experts = count(&unweighed) - without;
    assert_eq!(whole - without, 4_352);
    assert_eq!(experts, 4_288);
    assert_eq!(whole - count(&unweighed), 64);
    assert_eq!(ffn - without, 4_240);
    for (language, wide, numbers) in [
        (
            Language::En,
            "with 8 as \"Factor for the inner width\"",
            ["4,240", "4,352", "4,288", " 64 "],
        ),
        (
            Language::De,
            "mit 8 als „Faktor für die innere Breite“",
            ["4.240", "4.352", "4.288", " 64 "],
        ),
    ] {
        let next = template.next_steps(language).join(" ");
        for words in numbers.into_iter().chain([wide]) {
            assert!(next.contains(words), "{language:?}: {words}: {next}");
        }
    }
}
