//! Hints on the settings of a block, where a value is allowed but rarely what is meant, or
//! where a number is easy to misread. A hint refuses nothing: what is refused, the check of
//! the graph says.

use easylabs_egui_kit::Sign;
use easylabs_ir::{Graph, Node, ParamValue};
use easylabs_workbench::{Arg, Msg};

/// The block that weighs the experts of a mixture, and its parameters.
const ROUTER: &str = "std.moe_router";
const EXPERTS: &str = "experts";
const TOP_K: &str = "top_k";
const RENORMALIZE: &str = "renormalize";
/// The block that multiplies the output of one expert by its weight, and its input for the
/// weights of the router.
const SCALE: &str = "std.moe_scale";
const WEIGHTS: &str = "weights";

/// A line below the main settings of a node.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct BlockHint {
    /// What it means at a glance.
    pub(super) sign: Sign,
    /// The text, `design_hint.<name>`.
    pub(super) text: Msg,
}

/// The hints on `node` of `graph`, in the order they are shown.
pub(super) fn hints(node: &Node, graph: &Graph) -> Vec<BlockHint> {
    match node.block.as_str() {
        ROUTER => router(node),
        SCALE => vec![scale(node, graph)],
        _ => Vec::new(),
    }
}

/// That a router which keeps one expert with the weight 1 does not learn. How far `top_k` goes,
/// the line below its field says.
fn router(node: &Node) -> Vec<BlockHint> {
    // The switch is on unless the node says otherwise. With a single expert there is nothing
    // to choose, whatever the switch says.
    let renormalized = node.params.get(RENORMALIZE) != Some(&ParamValue::Bool(false));
    let chooses = whole(node, EXPERTS).is_some_and(|experts| experts > 1);
    if renormalized && chooses && whole(node, TOP_K) == Some(1) {
        return vec![BlockHint {
            sign: Sign::Attention,
            text: Msg::new("design_hint.router_not_learning"),
        }];
    }
    Vec::new()
}

/// How the experts are counted, up to the number of the router the weights come from if it is
/// wired.
fn scale(node: &Node, graph: &Graph) -> BlockHint {
    let router = node.inputs.get(WEIGHTS).and_then(|from| {
        graph
            .nodes
            .iter()
            .find(|known| known.id == from.node && known.block.as_str() == ROUTER)
    });
    let experts = router.and_then(|router| whole(router, EXPERTS));
    let text = match (router, experts) {
        (Some(router), Some(experts)) if experts > 0 => Msg::new("design_hint.scale_expert_of")
            .with("experts", Arg::Int(experts))
            .with("router", Arg::Code(router.id.to_string())),
        _ => Msg::new("design_hint.scale_expert"),
    };
    BlockHint {
        sign: Sign::Hint,
        text,
    }
}

/// The whole number the parameter `name` of `node` holds.
fn whole(node: &Node, name: &str) -> Option<i64> {
    node.params.get(name)?.as_int()
}

#[cfg(test)]
mod tests {
    use super::hints;
    use easylabs_egui_kit::Sign;
    use easylabs_ir::Graph;

    /// The signs and the keys of the hints on the node `id` of a router with the parameters
    /// `router` and one weight that reads from `from`.
    fn found(router: &str, from: &str, id: &str) -> Vec<(Sign, String)> {
        let text = format!(
            r#"{{"schema_version": 1, "name": "g", "nodes": [
                {{"id": "ids", "block": "std.input_ids"}},
                {{"id": "router", "block": "std.moe_router",
                  "inputs": {{"x": {{"node": "ids", "port": "out"}}}}, "params": {{{router}}}}},
                {{"id": "scale", "block": "std.moe_scale",
                  "inputs": {{"weights": {{"node": "{from}", "port": "out"}}}},
                  "params": {{"expert": 1}}}}
            ], "outputs": []}}"#
        );
        let graph = Graph::from_json(text.as_bytes()).unwrap();
        let node = graph
            .nodes
            .iter()
            .find(|node| node.id.as_str() == id)
            .unwrap();
        hints(node, &graph)
            .into_iter()
            .map(|hint| (hint.sign, hint.text.key().to_owned()))
            .collect()
    }

    #[test]
    fn a_router_that_keeps_one_expert_with_the_weight_one_is_warned_about() {
        let warning = (
            Sign::Attention,
            "design_hint.router_not_learning".to_owned(),
        );
        let router = |params: &str| found(params, "router", "router");
        for warned in [
            r#""experts": 4, "top_k": 1"#,
            r#""experts": 4, "top_k": 1, "renormalize": true"#,
        ] {
            assert_eq!(router(warned), std::slice::from_ref(&warning), "{warned}");
        }
        for fine in [
            r#""experts": 4, "top_k": 2"#,
            r#""experts": 4, "top_k": 1, "renormalize": false"#,
            r#""experts": 1, "top_k": 1"#,
            r#""experts": 4"#,
            r#""top_k": 1"#,
        ] {
            assert!(router(fine).is_empty(), "{fine}");
        }
    }

    #[test]
    fn a_weight_names_the_number_of_experts_of_its_router() {
        let params = r#""experts": 4, "top_k": 2"#;
        let scale = |params: &str, from: &str| found(params, from, "scale");
        let key = |name: &str| vec![(Sign::Hint, format!("design_hint.{name}"))];
        assert_eq!(scale(params, "router"), key("scale_expert_of"));
        assert_eq!(scale(params, "ids"), key("scale_expert"));
        assert_eq!(scale(r#""top_k": 2"#, "router"), key("scale_expert"));
        assert!(found(params, "router", "ids").is_empty());
    }
}
