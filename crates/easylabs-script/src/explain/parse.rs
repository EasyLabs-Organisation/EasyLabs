//! Explanations of errors found while the script is read.

use super::{Sources, did_you_mean, naming_with_similar, place};
use crate::catalog;
use crate::error::{Fault, Report, ScriptError};
use crate::similar;
use rhai::{LexError, ParseError, ParseErrorType};

/// A syntax error of the script language, explained.
pub(crate) fn parse_error(error: &ParseError, sources: &Sources<'_>) -> ScriptError {
    let (mut line, mut column) = place(error.position());
    if let ParseErrorType::MissingToken(token, description) = error.err_type()
        && token == ","
        && description.contains("arguments")
        && let Some((before, end)) = end_of_line_before(sources.source, line, column)
    {
        // The parser stopped at the next line; the bracket is missing at the end of this one.
        (line, column) = (Some(before), Some(end));
    } else if let Some((last, end)) = end_of_code(sources.source, line, column) {
        (line, column) = (Some(last), Some(end));
    }
    let detail = error.to_string();
    let (kind, what, hint) = classify(error.err_type(), sources, line, column);
    let report = Report::new(what, hint)
        .at(sources.source, line, column)
        .with_detail(detail);
    kind.with(match error.err_type() {
        ParseErrorType::VariableUndefined(name) if kind == Fault::UnknownVariable => {
            naming_with_similar(report, name, sources.similar_name(name))
        }
        _ => report,
    })
}

fn classify(
    error: &ParseErrorType,
    sources: &Sources<'_>,
    line: Option<u32>,
    column: Option<u32>,
) -> (Fault, String, String) {
    let refused = match error {
        ParseErrorType::Reserved(word)
        | ParseErrorType::BadInput(LexError::ImproperSymbol(word, _)) => refused_word(word),
        // After a point the parser expects a name, and it does not say which word it found
        // there instead, as in `f.curry(1)`.
        ParseErrorType::PropertyExpected => {
            word_at(sources.source, line, column).and_then(|word| refused_word(&word))
        }
        _ => None,
    };
    if let Some(refused) = refused {
        return refused;
    }
    match error {
        ParseErrorType::MissingToken(token, description) => {
            missing_token(token, description, sources, line, column)
        }
        ParseErrorType::VariableUndefined(name) => {
            match misspelled_keyword(name, sources.source, line, column) {
                Some(keyword) => (
                    Fault::Syntax,
                    format!("`{name}` is not a keyword, so the line does not make sense from here"),
                    format!("did you mean `{keyword}`?"),
                ),
                None => (
                    Fault::UnknownVariable,
                    format!("the variable `{name}` is not defined here"),
                    did_you_mean(
                        sources.similar_name(name),
                        "define it with `let` before using it; a function sees only its own \
                         inputs and variables, not those outside it",
                    ),
                ),
            }
        }
        // An expression cannot start with `|`, except for a function without a name.
        ParseErrorType::BadInput(LexError::UnexpectedInput(word))
            if matches!(word.as_str(), "|" | "||") =>
        {
            (
                Fault::NotAllowed,
                "a function without a name, `|x| ...`, is not allowed in scripts".to_owned(),
                catalog::FUNCTION_VALUE_HINT.to_owned(),
            )
        }
        ParseErrorType::Reserved(word) => (
            Fault::Syntax,
            format!("`{word}` is a reserved word of the script language"),
            "choose another name".to_owned(),
        ),
        ParseErrorType::ExprTooDeep => (
            Fault::TooDeep,
            "expressions or blocks are nested too deeply".to_owned(),
            "split the expression into several `let` steps; the limit `max_expression_depth` \
             comes from the safety profile of the project"
                .to_owned(),
        ),
        ParseErrorType::TooManyFunctions => (
            Fault::TooLarge,
            "the script defines more functions than the limits allow".to_owned(),
            "combine functions; the limit `max_functions` comes from the safety profile".to_owned(),
        ),
        ParseErrorType::LiteralTooLarge(what, limit) => (
            Fault::TooLarge,
            format!("a {what} written in the script is larger than the limit of {limit}"),
            "write shorter values in the source".to_owned(),
        ),
        ParseErrorType::UnexpectedEOF => (
            Fault::NeverClosed,
            "the script ends in the middle of a statement".to_owned(),
            "a closing `}` or `)` is probably missing; every `{` and `(` needs its partner"
                .to_owned(),
        ),
        ParseErrorType::FnDuplicatedDefinition(name, inputs) => (
            Fault::Syntax,
            format!("the function `{name}` with {inputs} inputs is defined twice"),
            "remove or rename one of the two definitions".to_owned(),
        ),
        other => (
            Fault::Syntax,
            format!("the script cannot be read here: {other}"),
            "check this line for a typing mistake, a missing `;` or an unclosed bracket".to_owned(),
        ),
    }
}

/// The explanation of a word that scripts may not use, if `word` is one.
fn refused_word(word: &str) -> Option<(Fault, String, String)> {
    if let Some(reason) = catalog::forbidden(word) {
        return Some((
            Fault::NotAllowed,
            format!("`{word}` is not allowed in scripts: scripts have no access to {reason}"),
            catalog::FORBIDDEN_HINT.to_owned(),
        ));
    }
    catalog::FUNCTION_VALUE_WORDS.contains(&word).then(|| {
        (
            Fault::NotAllowed,
            format!(
                "`{word}` is not allowed in scripts: a function cannot become a value that \
                 holds other values"
            ),
            catalog::FUNCTION_VALUE_HINT.to_owned(),
        )
    })
}

/// The parser expected `token`. Two of these messages point away from the cause, so they
/// are rewritten: a missing `,` between arguments is usually a missing `)`, and a missing
/// `;` is often a misspelled keyword at the start of the line.
fn missing_token(
    token: &str,
    description: &str,
    sources: &Sources<'_>,
    line: Option<u32>,
    column: Option<u32>,
) -> (Fault, String, String) {
    if token == "," && description.contains("arguments") {
        let call = description
            .rsplit('\'')
            .nth(1)
            .map(|name| format!(" of `{name}`"))
            .unwrap_or_default();
        return (
            Fault::NeverClosed,
            format!("the call{call} is not closed: after its last value a `)` or a `,` is needed"),
            "a closing `)` is probably missing; every `(` needs its partner".to_owned(),
        );
    }
    if token == ";" {
        // At the end of the script the parser still waits for the next statement of a block. A
        // word that stands last there is what the block returns, not a misspelled keyword.
        if ends_at(sources.source, line, column) {
            return (
                Fault::NeverClosed,
                "the script ends, but a `{` before it is still open".to_owned(),
                "a closing `}` is probably missing; every `{` and `(` needs its partner".to_owned(),
            );
        }
        let word = word_before(sources.source, line, column);
        let keyword = word
            .as_deref()
            .and_then(|word| similar::closest(word, catalog::KEYWORDS.iter().copied()));
        if let (Some(word), Some(keyword)) = (word, keyword) {
            return (
                Fault::Syntax,
                format!("`{word}` is not a keyword, so the line does not make sense from here"),
                format!("did you mean `{keyword}`?"),
            );
        }
        return (
            Fault::Syntax,
            "two pieces of code stand next to each other without an operator or `;` between them"
                .to_owned(),
            "end the previous statement with `;`, or add the missing operator such as `+` or `,`"
                .to_owned(),
        );
    }
    let kind = match token {
        "," | ")" | "]" | "}" => Fault::NeverClosed,
        _ => Fault::Syntax,
    };
    (
        kind,
        format!("`{token}` is missing here ({description})"),
        format!("add `{token}` at this place or check the line before it"),
    )
}

/// The keyword `name` is likely a misspelling of: it starts its line at `column` and another
/// name follows it, as in `fm step(x) {`, which can only make sense with a keyword.
fn misspelled_keyword(
    name: &str,
    source: &str,
    line: Option<u32>,
    column: Option<u32>,
) -> Option<&'static str> {
    let text = source.lines().nth(line?.checked_sub(1)? as usize)?;
    let start = column?.checked_sub(1)? as usize;
    let mut characters = text.chars();
    let before: String = characters.by_ref().take(start).collect();
    let word: String = characters.by_ref().take(name.chars().count()).collect();
    let rest: String = characters.collect();
    let followed_by_name = rest.starts_with([' ', '\t'])
        && rest
            .trim_start()
            .starts_with(|character: char| character.is_ascii_alphabetic() || character == '_');
    if !before.trim().is_empty() || word != name || !followed_by_name {
        return None;
    }
    similar::closest(name, catalog::KEYWORDS.iter().copied())
}

/// `line` without the comment behind its code and without the blank space before that.
fn code_of(line: &str) -> &str {
    let mut quote = None;
    let mut characters = line.char_indices();
    while let Some((index, character)) = characters.next() {
        match quote {
            // What stands behind a backslash does not end the text.
            Some('"' | '\'') if character == '\\' => {
                characters.next();
            }
            Some(open) if character == open => quote = None,
            Some(_) => {}
            None if matches!(character, '"' | '\'' | '`') => quote = Some(character),
            None if line[index..].starts_with("//") => return line[..index].trim_end(),
            None => {}
        }
    }
    line.trim_end()
}

/// The last of `lines` that holds code, counted from 1, and the column right after its end.
fn last_code(lines: &[&str]) -> Option<(u32, u32)> {
    let (last, code) = lines
        .iter()
        .map(|line| code_of(line))
        .enumerate()
        .rev()
        .find(|(_, code)| !code.is_empty())?;
    let end = code.chars().count() + 1;
    Some((u32::try_from(last + 1).ok()?, u32::try_from(end).ok()?))
}

/// When `column` is the first character of its line, the last line before it that holds
/// code, and the column right after its end.
fn end_of_line_before(source: &str, line: Option<u32>, column: Option<u32>) -> Option<(u32, u32)> {
    let index = line?.checked_sub(1)? as usize;
    let lines: Vec<&str> = source.lines().collect();
    let text = lines.get(index)?;
    let start = column?.checked_sub(1)? as usize;
    if !text.chars().take(start).all(char::is_whitespace) {
        return None;
    }
    last_code(&lines[..index])
}

/// Whether nothing but blank space and comments follow the character at this place.
fn ends_at(source: &str, line: Option<u32>, column: Option<u32>) -> bool {
    let Some(index) = line.and_then(|line| line.checked_sub(1)) else {
        return false;
    };
    let mut lines = source.lines().skip(index as usize).map(code_of);
    let text = lines.next().unwrap_or_default();
    let mut rest = text.chars().skip(column.unwrap_or_default() as usize);
    rest.all(char::is_whitespace) && lines.all(str::is_empty)
}

/// The last line of `source` that holds code and the column right after its end, when this
/// place is behind all of it: the parser stops where the script ends, a person looks where its
/// code does.
fn end_of_code(source: &str, line: Option<u32>, column: Option<u32>) -> Option<(u32, u32)> {
    let before = column.map_or(0, |column| column.saturating_sub(1));
    if !ends_at(source, line, Some(before)) {
        return None;
    }
    let lines: Vec<&str> = source.lines().collect();
    last_code(&lines)
}

/// The word that starts at this place.
fn word_at(source: &str, line: Option<u32>, column: Option<u32>) -> Option<String> {
    let text = source.lines().nth(line?.checked_sub(1)? as usize)?;
    let word: String = text
        .chars()
        .skip(column?.checked_sub(1)? as usize)
        .take_while(|character| character.is_ascii_alphanumeric() || *character == '_')
        .collect();
    (!word.is_empty()).then_some(word)
}

/// The first word of the line, when the error points right after it.
fn word_before(source: &str, line: Option<u32>, column: Option<u32>) -> Option<String> {
    let text = source.lines().nth(line?.checked_sub(1)? as usize)?;
    let before: String = text
        .chars()
        .take(column?.saturating_sub(1) as usize)
        .collect();
    let mut words = before.split_whitespace();
    let first = words.next()?;
    let is_name = first
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || character == '_');
    (is_name && words.next().is_none()).then(|| first.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_word_before_an_error_is_the_first_word_of_the_line() {
        let source = "let a = 1;\nfm step(x) {";
        assert_eq!(word_before(source, Some(2), Some(4)), Some("fm".to_owned()));
        assert_eq!(word_before(source, Some(1), Some(9)), None);
        assert_eq!(word_before(source, Some(9), Some(1)), None);
    }

    #[test]
    fn the_word_at_an_error_is_the_one_that_starts_there() {
        let source = "let a = \"\u{e4}\";\n\"\u{e4}\".curry(1);";
        assert_eq!(word_at(source, Some(2), Some(5)), Some("curry".to_owned()));
        assert_eq!(word_at(source, Some(2), Some(10)), None);
        assert_eq!(word_at(source, Some(2), Some(40)), None);
        assert_eq!(word_at(source, Some(9), Some(1)), None);
        assert_eq!(word_at(source, None, None), None);
    }

    #[test]
    fn the_end_of_a_script_is_where_its_code_ends() {
        let source = "fn f(x) {\n    x * 2  \n\n";
        for place in [(4, None), (3, None), (3, Some(1)), (2, Some(11))] {
            let (line, column) = (Some(place.0), place.1);
            assert_eq!(
                end_of_code(source, line, column),
                Some((2, 10)),
                "{place:?}"
            );
            assert!(ends_at(source, line, column), "{place:?}");
        }
        // The last character is code, and the script ends after it.
        assert_eq!(end_of_code(source, Some(2), Some(9)), None);
        assert!(ends_at(source, Some(2), Some(9)));
        assert!(!ends_at(source, Some(2), Some(7)));
        assert!(!ends_at(source, Some(1), None));
        assert_eq!(end_of_code("", Some(1), None), None);
    }

    #[test]
    fn the_code_of_a_line_ends_before_its_comment() {
        for (line, code) in [
            ("    a / b  ", "    a / b"),
            ("    a / b  // the \"share\"", "    a / b"),
            ("    // nothing", ""),
            ("let a = \"//\"; // \u{e4}", "let a = \"//\";"),
            ("let a = \"\\\"//\"; // b", "let a = \"\\\"//\";"),
            ("let a = '\"'; // b", "let a = '\"';"),
            ("", ""),
        ] {
            assert_eq!(code_of(line), code, "{line}");
        }
    }

    #[test]
    fn comments_below_the_code_do_not_move_its_end() {
        let source = "fn f(x) {\n    x * 2 // twice\n// The end.\n";
        for place in [(4, Some(1)), (4, None), (3, Some(12))] {
            let (line, column) = (Some(place.0), place.1);
            assert_eq!(
                end_of_code(source, line, column),
                Some((2, 10)),
                "{place:?}"
            );
        }
        assert!(ends_at(source, Some(2), Some(10)));
        assert_eq!(end_of_code(source, Some(2), Some(5)), None);
    }

    #[test]
    fn a_name_before_another_name_at_the_start_of_a_line_is_a_misspelled_keyword() {
        let source = "let a = 1;\nfm step(x) {\n    a + grd\n}";
        assert_eq!(
            misspelled_keyword("fm", source, Some(2), Some(1)),
            Some("fn")
        );
        assert_eq!(misspelled_keyword("grd", source, Some(3), Some(9)), None);
        assert_eq!(misspelled_keyword("fm", source, Some(2), Some(2)), None);
    }
}
