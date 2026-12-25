//! The texts of the window offer only what the window does: a hint that sends a person to a
//! button or an area that does not do it costs them the search.

use easylabs_gui::UiTexts;
use easylabs_i18n::Language;

#[test]
fn no_variant_is_promised_for_a_built_in_block() {
    // The core copies only a block file of the project; a block of the engine has none, and
    // asking for its variant is refused.
    for (language, no_source, promise) in [
        (Language::En, "no source", "Make a variant"),
        (Language::De, "keine Quelle", "Lege eine Variante an"),
    ] {
        let texts = UiTexts::new(language).unwrap();
        let built_in = texts.text("design.inspector.source_native");
        assert!(built_in.contains(no_source), "{language:?}: {built_in}");
        assert!(!built_in.contains(promise), "{language:?}: {built_in}");
        let hint = texts.text("design.inspector.variant_hint");
        assert!(hint.contains(no_source), "{language:?}: {hint}");
    }
}

#[test]
fn the_library_is_said_to_show_and_make_blocks_and_not_to_edit_them() {
    // The library shows models and datasets, blocks, components and the computer; it has no
    // editor for a block. The hint below the list of blocks offers no editor either: it names
    // the button there that makes a new one.
    for (language, block) in [(Language::En, "block"), (Language::De, "baustein")] {
        let texts = UiTexts::new(language).unwrap();
        let hint = texts.text("area_hint.library");
        assert!(hint.to_lowercase().contains(block), "{language:?}: {hint}");
        let own = texts.text("design.blocks.own_hint");
        let new = texts.actions().text("action_title.create_block");
        assert!(own.contains(&new), "{language:?}: {own}");
        assert!(
            !own.to_lowercase().contains("editor"),
            "{language:?}: {own}"
        );
    }
}

#[test]
fn the_advice_on_a_file_too_large_names_the_layout_that_shows_the_limit() {
    // The simple layout leaves the limits of the area Data out.
    for language in [Language::En, Language::De] {
        let texts = UiTexts::new(language).unwrap();
        let advice = texts.general().explain("EL-GUI-102", &[]).fix;
        for key in ["setting.arrangement_expert", "data.settings.title"] {
            let name = texts.text(key);
            assert!(
                advice.contains(&name),
                "{language:?}: “{name}” is not in: {advice}"
            );
        }
    }
}

#[test]
fn the_steps_of_a_first_graph_ask_for_what_the_list_beside_it_holds() {
    // The list on the left holds blocks, and none of its groups is called "layers".
    for (language, block, layer) in [
        (Language::En, "block", "layer"),
        (Language::De, "baustein", "schicht"),
    ] {
        let texts = UiTexts::new(language).unwrap();
        for key in ["design.tip.layer", "design.check_step.layer"] {
            let step = texts.text(key).to_lowercase();
            assert!(step.contains(block), "{language:?}: {step}");
            assert!(!step.contains(layer), "{language:?}: {step}");
        }
    }
}
