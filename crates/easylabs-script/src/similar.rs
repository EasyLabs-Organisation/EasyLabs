//! Suggestions for misspelled names.

pub(crate) use easylabs_api::closest_name as closest;

/// Every name in `source` that looks like an identifier, in order, outside comments and
/// text in quotes.
pub(crate) fn identifiers(source: &str) -> Vec<&str> {
    let mut names = Vec::new();
    for line in source.lines() {
        let code = line.split("//").next().unwrap_or_default();
        let mut in_text = false;
        let mut start = None;
        for (index, character) in code.char_indices() {
            if character == '"' {
                in_text = !in_text;
            }
            let part_of_name = !in_text && (character.is_ascii_alphanumeric() || character == '_');
            match (part_of_name, start) {
                (true, None) => start = Some(index),
                (false, Some(begin)) => {
                    names.push(&code[begin..index]);
                    start = None;
                }
                _ => {}
            }
        }
        if let Some(begin) = start {
            names.push(&code[begin..]);
        }
    }
    names.retain(|name| {
        name.chars()
            .next()
            .is_some_and(|first| !first.is_ascii_digit())
    });
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_skip_comments_text_and_numbers() {
        let source = "let x1 = 2; // velocity\nlet t = \"grad\" + y_2;";
        assert_eq!(identifiers(source), ["let", "x1", "let", "t", "y_2"]);
    }
}
