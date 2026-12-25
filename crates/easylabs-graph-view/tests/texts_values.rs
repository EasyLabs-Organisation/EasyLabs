//! A value put into a text is never read as a placeholder itself: a group called
//! `{count}` keeps its name.

use easylabs_graph_model::{Arg, Msg};
use easylabs_graph_view::CanvasTexts;
use easylabs_ir::Language;

#[test]
fn a_value_that_looks_like_a_placeholder_stays_as_it_is() {
    let english = CanvasTexts::builtin(Language::En).expect("loads");
    let message = Msg::new("graph_view.group.collapsed")
        .with("title", Arg::Text("{count}".to_owned()))
        .with("count", Arg::Count(5));
    assert_eq!(english.render(&message), "{count}, collapsed, 5 blocks");
    let german = CanvasTexts::builtin(Language::De).expect("loads");
    assert_eq!(german.render(&message), "{count}, eingeklappt, 5 Bausteine");
}

#[test]
fn a_value_holding_another_value_name_is_not_filled_in_again() {
    let english = CanvasTexts::builtin(Language::En).expect("loads");
    let message = Msg::new("graph_view.group.collapsed")
        .with("title", Arg::Text("{title} and {count}".to_owned()))
        .with("count", Arg::Count(1));
    assert_eq!(
        english.render(&message),
        "{title} and {count}, collapsed, 1 block"
    );
}
