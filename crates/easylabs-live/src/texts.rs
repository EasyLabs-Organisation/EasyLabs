//! The texts of the templates and of the built-in blocks, in both languages. They come from
//! `easylabs-std`; this crate holds none of its own.

use easylabs_core::TemplateInfo as CoreTemplate;
use easylabs_ir::Language;
use easylabs_std::{Bilingual, Level, Library};
use easylabs_workbench::{BlockTexts, Difficulty, LocalizedText, TemplateInfo};

/// `text` with every built-in block it names called by its title in `language`. The window
/// shows titles; the command line shows the same texts to people who write the files of a
/// project, where the ids stand.
fn with_titles(text: &str, library: &Library, language: Language) -> String {
    let (open, close) = match language {
        Language::En => ('“', '”'),
        Language::De => ('„', '“'),
    };
    let mut said = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("std.") {
        let (before, from) = rest.split_at(start);
        let end = from
            .find(|letter: char| !(letter.is_ascii_alphanumeric() || "._".contains(letter)))
            .unwrap_or(from.len());
        // A full stop behind the id ends the sentence.
        let id = from[..end].trim_end_matches('.');
        said.push_str(before);
        if let Some(block) = library.block_text(id, language) {
            said.push(open);
            said.push_str(&block.title);
            said.push(close);
        } else {
            said.push_str(id);
        }
        rest = &from[id.len()..];
    }
    said.push_str(rest);
    said
}

fn both(text: &Bilingual) -> LocalizedText {
    LocalizedText {
        en: text.en.clone(),
        de: text.de.clone(),
    }
}

/// A template as the window lists it.
pub(crate) fn template(template: &CoreTemplate) -> TemplateInfo {
    TemplateInfo {
        id: template.id.to_owned(),
        title: both(template.title),
        summary: both(template.summary),
        explanation: both(template.description),
        own_text: template.own_text,
        difficulty: match template.level {
            Level::Beginner => Difficulty::Beginner,
            Level::Intermediate => Difficulty::Intermediate,
            Level::Advanced => Difficulty::Advanced,
        },
    }
}

/// The texts of the built-in block `id`, or `None` unless both languages have them: the
/// title, the sentence for beginners, and what each parameter and each input is.
pub(crate) fn built_in_block(id: &str) -> Option<BlockTexts> {
    let library = Library::builtin().ok()?;
    let en = library.block_text(id, Language::En)?;
    let de = library.block_text(id, Language::De)?;
    let text = |en: &str, de: &str| LocalizedText {
        en: with_titles(en, library, Language::En),
        de: with_titles(de, library, Language::De),
    };
    let params = en.params.iter().filter_map(|param| {
        let german = de.param(&param.name)?;
        Some((param.name.clone(), text(&param.text, &german.text)))
    });
    let inputs = en.inputs.iter().filter_map(|input| {
        let german = de.inputs.iter().find(|other| other.name == input.name)?;
        Some((input.name.clone(), text(&input.text, &german.text)))
    });
    Some(BlockTexts {
        title: text(&en.title, &de.title),
        summary: text(&en.beginner, &de.beginner),
        params: params.collect(),
        inputs: inputs.collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_template_is_shown_with_the_texts_of_the_library() {
        let library = Library::builtin().unwrap();
        let listed = easylabs_core::templates().unwrap();
        assert_eq!(listed.len(), library.templates().len());
        for core in listed {
            let shown = template(&core);
            let known = library.template(core.id).unwrap();
            for (language, title, explanation) in [
                (Language::En, &shown.title.en, &shown.explanation.en),
                (Language::De, &shown.title.de, &shown.explanation.de),
            ] {
                assert_eq!(title, known.title(language), "{}", core.id);
                assert_eq!(explanation, known.description(language), "{}", core.id);
                assert!(!title.is_empty() && !explanation.is_empty(), "{}", core.id);
            }
            assert_ne!(shown.title.de, shown.title.en, "{}", core.id);
            assert_ne!(shown.explanation.de, shown.explanation.en, "{}", core.id);
            assert_eq!(shown.difficulty as u8, known.level() as u8, "{}", core.id);
            assert_eq!(shown.summary.en, known.summary(Language::En), "{}", core.id);
            assert_eq!(shown.summary.de, known.summary(Language::De), "{}", core.id);
            assert_eq!(shown.own_text, known.takes_own_text(), "{}", core.id);
        }
    }

    #[test]
    fn a_block_with_texts_in_the_library_has_them_in_both_languages() {
        let library = Library::builtin().unwrap();
        for known in library.block_texts(Language::En) {
            let id = &known.id;
            let texts = built_in_block(id).unwrap_or_else(|| panic!("{id} has no texts"));
            assert_eq!(texts.title.en, known.title, "{id}");
            assert_eq!(texts.params.len(), known.params.len(), "{id}");
            assert_eq!(texts.inputs.len(), known.inputs.len(), "{id}");
            assert_ne!(texts.summary.de, texts.summary.en, "{id}");
        }
        assert_eq!(built_in_block("std.unknown"), None);
    }

    /// The id of a block is a word for the files of a project; the window has a title for each.
    #[test]
    fn no_text_for_the_window_calls_a_block_by_its_id() {
        let library = Library::builtin().unwrap();
        for known in library.block_texts(Language::En) {
            let texts = built_in_block(&known.id).unwrap();
            let lines = texts.params.values().chain(texts.inputs.values());
            for line in lines.chain([&texts.title, &texts.summary]) {
                for text in [&line.en, &line.de] {
                    assert!(!text.contains("std."), "{}: {text}", known.id);
                }
            }
        }
        let router = built_in_block("std.moe_router").unwrap();
        let experts = &router.params["experts"];
        assert!(
            experts.en.contains("one “Expert weight” per"),
            "{experts:?}"
        );
        assert!(
            experts.de.contains("ein „Experten-Gewicht“ je"),
            "{experts:?}"
        );
    }

    #[test]
    fn what_is_no_built_in_block_stays_as_it_is_written() {
        let library = Library::builtin().unwrap();
        for (text, said) in [
            ("From std.embedding.", "From “Embedding”."),
            ("std.gelu and std.linear", "“GELU” and “Linear”"),
            (
                "std.unknown, std. and stdlib",
                "std.unknown, std. and stdlib",
            ),
            ("Two µ before std.head", "Two µ before “Output head”"),
            ("", ""),
        ] {
            assert_eq!(with_titles(text, library, Language::En), said);
        }
    }
}
