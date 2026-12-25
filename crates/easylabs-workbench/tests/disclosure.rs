//! How much of a node the inspector shows: main parameters, "Advanced", "Source".

use easylabs_ir::NodeId;
use easylabs_workbench::{Disclosure, Disclosures};

#[test]
fn only_the_main_parameters_are_open_at_first() {
    let disclosures = Disclosures::default();
    let node = NodeId::new("linear_1");
    assert!(disclosures.is_open(&node, Disclosure::Main));
    assert!(!disclosures.is_open(&node, Disclosure::Advanced));
    assert!(!disclosures.is_open(&node, Disclosure::Source));
}

#[test]
fn each_node_keeps_its_own_state() {
    let mut disclosures = Disclosures::default();
    let (first, second) = (NodeId::new("a"), NodeId::new("b"));
    disclosures.open(&first, Disclosure::Advanced);
    assert!(disclosures.is_open(&first, Disclosure::Advanced));
    assert!(!disclosures.is_open(&second, Disclosure::Advanced));
    disclosures.open(&first, Disclosure::Source);
    disclosures.close(&first, Disclosure::Advanced);
    assert!(!disclosures.is_open(&first, Disclosure::Advanced));
    assert!(disclosures.is_open(&first, Disclosure::Source));
}

#[test]
fn toggling_flips_and_says_what_it_is_now() {
    let mut disclosures = Disclosures::default();
    let node = NodeId::new("a");
    assert!(disclosures.toggle(&node, Disclosure::Advanced));
    assert!(!disclosures.toggle(&node, Disclosure::Advanced));
    assert!(!disclosures.is_open(&node, Disclosure::Advanced));
}

#[test]
fn the_main_parameters_cannot_be_closed() {
    let mut disclosures = Disclosures::default();
    let node = NodeId::new("a");
    disclosures.close(&node, Disclosure::Main);
    assert!(disclosures.is_open(&node, Disclosure::Main));
    assert!(disclosures.toggle(&node, Disclosure::Main));
}

#[test]
fn a_node_that_is_gone_is_forgotten() {
    let mut disclosures = Disclosures::default();
    let (first, second) = (NodeId::new("a"), NodeId::new("b"));
    disclosures.open(&first, Disclosure::Advanced);
    disclosures.open(&second, Disclosure::Advanced);
    disclosures.forget(&first);
    assert!(!disclosures.is_open(&first, Disclosure::Advanced));
    assert!(disclosures.is_open(&second, Disclosure::Advanced));
    disclosures.retain_nodes(|node| node.as_str() == "a");
    assert!(!disclosures.is_open(&second, Disclosure::Advanced));
}

#[test]
fn a_node_renamed_keeps_its_state() {
    let mut disclosures = Disclosures::default();
    let (old, new) = (NodeId::new("a"), NodeId::new("renamed"));
    disclosures.open(&old, Disclosure::Source);
    disclosures.rename(&old, &new);
    assert!(disclosures.is_open(&new, Disclosure::Source));
    assert!(!disclosures.is_open(&old, Disclosure::Source));
}
