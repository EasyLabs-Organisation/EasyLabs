//! Reads a formula into the list of its parts, operands first, each with its place.
//!
//! `easylabs-formula` keeps its parsed form private, so this reader follows its grammar a
//! second time: the same characters, the same tokens, the same order of parts and the
//! same line and column for each part. It is only given formulas that
//! `easylabs_formula::compile` accepted, and [`super::verify`] checks the number of parts
//! and the place of the last one against `easylabs-formula` itself.

/// A line and a column of the formula, both counted from 1; columns count characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Place {
    pub line: u32,
    pub column: u32,
}

/// What one part of a formula computes.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Part {
    /// A number of the source, without sign.
    Number(f64),
    /// An input: `x`, `pred`, `target`, `step` or `total_steps`.
    Input(&'static str),
    /// The parameter at this place of [`Formula::params`].
    Param(usize),
    /// `-a`.
    Negate(usize),
    /// A function of one operand, element by element: `relu` to `sqrt`.
    Function(&'static str, usize),
    /// `a + b`, `a - b`, `a * b`, `a / b`.
    Binary(char, usize, usize),
    /// `min(a, b)` or `max(a, b)`.
    Pair(&'static str, usize, usize),
    /// `mean(a)` or `sum(a)`.
    Fold(&'static str, usize),
    /// `log_softmax(a)`.
    LogSoftmax(usize),
    /// `pick(a, target)`.
    Pick(usize, usize),
}

/// A formula after reading.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Formula {
    /// The parameters in the order of `easylabs-formula`: the declared ones, then `lr` if
    /// the expression names it.
    pub params: Vec<String>,
    /// The parts, operands first, the result last, each with its place.
    pub parts: Vec<(Part, Place)>,
}

/// The inputs of every kind of formula.
const INPUTS: [&str; 5] = ["x", "pred", "target", "step", "total_steps"];
/// The base learning rate of a schedule, a parameter without declaration.
const LEARNING_RATE: &str = "lr";

const FUNCTIONS: [&str; 8] = [
    "relu", "tanh", "sigmoid", "abs", "square", "exp", "log", "sqrt",
];
const PAIRS: [&str; 2] = ["min", "max"];
const FOLDS: [&str; 2] = ["mean", "sum"];
const LOG_SOFTMAX: &str = "log_softmax";
const PICK: &str = "pick";
/// The functions of a loss or metric. Unlike the names above, a parameter may have one of
/// these; in such a formula the name means the parameter.
const COMPARISONS: [&str; 2] = [LOG_SOFTMAX, PICK];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Token<'a> {
    Number(f64),
    Name(&'a str),
    Symbol(char),
    End,
}

/// Splits a formula into tokens with their places, as the lexer of `easylabs-formula`
/// does: blanks are space, tab and `\r`, a line ends at `\n`, `#` starts a comment, and a mark
/// of the encoding (U+FEFF) in front of the text is passed over.
fn tokens(source: &str) -> Result<Vec<(Token<'_>, Place)>, String> {
    let mut tokens = Vec::new();
    let mut rest = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut place = Place { line: 1, column: 1 };
    let advance = |place: &mut Place, text: &str| {
        let count = u32::try_from(text.chars().count()).unwrap_or(u32::MAX);
        place.column = place.column.saturating_add(count);
    };
    loop {
        let blank = rest
            .find(|c: char| !matches!(c, ' ' | '\t' | '\r'))
            .unwrap_or(rest.len());
        advance(&mut place, &rest[..blank]);
        rest = &rest[blank..];
        if let Some(after) = rest.strip_prefix('\n') {
            rest = after;
            place = Place {
                line: place.line.saturating_add(1),
                column: 1,
            };
            continue;
        }
        if rest.starts_with('#') {
            let end = rest.find('\n').unwrap_or(rest.len());
            advance(&mut place, &rest[..end]);
            rest = &rest[end..];
            continue;
        }
        let Some(first) = rest.chars().next() else {
            tokens.push((Token::End, place));
            return Ok(tokens);
        };
        let length = if first.is_ascii_digit() {
            let length = number_length(rest);
            let value = rest[..length]
                .parse::<f64>()
                .map_err(|_| format!("\"{}\" is not a number", &rest[..length]))?;
            tokens.push((Token::Number(value), place));
            length
        } else if first.is_ascii_alphabetic() || first == '_' {
            let length = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(rest.len());
            tokens.push((Token::Name(&rest[..length]), place));
            length
        } else if "+-*/(),=".contains(first) {
            tokens.push((Token::Symbol(first), place));
            1
        } else {
            return Err(format!("the character {first:?} is not part of a formula"));
        };
        advance(&mut place, &rest[..length]);
        rest = &rest[length..];
    }
}

/// The length of the number at the start of `text`: digits, a point with digits, an
/// exponent.
fn number_length(text: &str) -> usize {
    let bytes = text.as_bytes();
    let digits = |from: usize| {
        bytes
            .get(from..)
            .unwrap_or_default()
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count()
    };
    let mut length = digits(0);
    if bytes.get(length) == Some(&b'.') {
        length += 1 + digits(length + 1);
    }
    if matches!(bytes.get(length), Some(b'e' | b'E')) {
        let signed = usize::from(matches!(bytes.get(length + 1), Some(b'+' | b'-')));
        let exponent = digits(length + 1 + signed);
        if exponent > 0 {
            length += 1 + signed + exponent;
        }
    }
    length
}

/// Something that waits for its operands.
enum Pending {
    Negate(Place),
    Infix(char, Place),
    Group,
    Call(&'static str, Place),
}

fn precedence(operator: char) -> u8 {
    if matches!(operator, '+' | '-') { 1 } else { 2 }
}

/// The parts read so far and the operands not yet used.
struct Reading {
    parts: Vec<(Part, Place)>,
    operands: Vec<usize>,
}

impl Reading {
    fn push(&mut self, part: Part, place: Place) {
        self.parts.push((part, place));
        self.operands.push(self.parts.len() - 1);
    }

    fn pop(&mut self) -> Result<usize, String> {
        self.operands
            .pop()
            .ok_or_else(|| "an operand is missing".to_owned())
    }

    /// Turns pending signs and operators into parts while `binds` holds for the top one.
    fn reduce(
        &mut self,
        pending: &mut Vec<Pending>,
        binds: impl Fn(&Pending) -> bool,
    ) -> Result<(), String> {
        while pending.last().is_some_and(&binds) {
            match pending.pop() {
                Some(Pending::Negate(place)) => {
                    let operand = self.pop()?;
                    self.push(Part::Negate(operand), place);
                }
                Some(Pending::Infix(operator, place)) => {
                    let right = self.pop()?;
                    let left = self.pop()?;
                    self.push(Part::Binary(operator, left, right), place);
                }
                _ => return Ok(()),
            }
        }
        Ok(())
    }
}

/// Reads `source` into its parameters and parts; the last part is the result.
pub(super) fn read(source: &str) -> Result<Formula, String> {
    let tokens = tokens(source)?;
    let token = |at: usize| tokens.get(at).map(|(token, _)| *token);
    let mut at = 0;
    let mut params: Vec<String> = Vec::new();
    while token(at) == Some(Token::Name("param")) {
        let Some(Token::Name(name)) = token(at + 1) else {
            return Err("a declaration without a name".to_owned());
        };
        if token(at + 2) != Some(Token::Symbol('=')) {
            return Err(format!("the declaration of \"{name}\" has no `=`"));
        }
        params.push(name.to_owned());
        at += 3;
        if matches!(token(at), Some(Token::Symbol('+' | '-'))) {
            at += 1;
        }
        if !matches!(token(at), Some(Token::Number(_))) {
            return Err(format!("the declaration of \"{name}\" has no number"));
        }
        at += 1;
    }
    let mut reading = Reading {
        parts: Vec::new(),
        operands: Vec::new(),
    };
    let mut pending: Vec<Pending> = Vec::new();
    let mut expect_operand = true;
    while let Some((token, place)) = tokens.get(at).copied() {
        at += 1;
        if expect_operand {
            match token {
                Token::Symbol('+') => {}
                Token::Symbol('-') => pending.push(Pending::Negate(place)),
                Token::Symbol('(') => pending.push(Pending::Group),
                Token::Number(value) => {
                    reading.push(Part::Number(value), place);
                    expect_operand = false;
                }
                Token::Name(name) if name != "param" => {
                    if let Some(function) = known(name, &params) {
                        if tokens.get(at).map(|(token, _)| *token) != Some(Token::Symbol('(')) {
                            return Err(format!("the function \"{name}\" is not called"));
                        }
                        at += 1;
                        pending.push(Pending::Call(function, place));
                    } else {
                        let part = value_named(name, &mut params)?;
                        reading.push(part, place);
                        expect_operand = false;
                    }
                }
                other => return Err(format!("{other:?} stands where an operand is expected")),
            }
            continue;
        }
        if let Token::Symbol(operator @ ('+' | '-' | '*' | '/')) = token {
            reading.reduce(&mut pending, |waiting| match waiting {
                Pending::Negate(_) => true,
                Pending::Infix(other, _) => precedence(*other) >= precedence(operator),
                _ => false,
            })?;
            pending.push(Pending::Infix(operator, place));
            expect_operand = true;
            continue;
        }
        reading.reduce(&mut pending, |waiting| {
            matches!(waiting, Pending::Negate(_) | Pending::Infix(..))
        })?;
        match (token, pending.pop()) {
            (Token::End, None) => break,
            (Token::Symbol(','), Some(call @ Pending::Call(..))) => {
                pending.push(call);
                expect_operand = true;
            }
            (Token::Symbol(')'), Some(Pending::Group)) => {}
            (Token::Symbol(')'), Some(Pending::Call(function, place))) => {
                let operand = reading.pop()?;
                let part = if PAIRS.contains(&function) {
                    Part::Pair(function, reading.pop()?, operand)
                } else if FOLDS.contains(&function) {
                    Part::Fold(function, operand)
                } else if function == LOG_SOFTMAX {
                    Part::LogSoftmax(operand)
                } else if function == PICK {
                    Part::Pick(reading.pop()?, operand)
                } else {
                    Part::Function(function, operand)
                };
                reading.push(part, place);
            }
            (other, _) => return Err(format!("{other:?} stands where it cannot")),
        }
    }
    if reading.parts.is_empty() || reading.operands.len() != 1 || !pending.is_empty() {
        return Err("the formula has no single expression".to_owned());
    }
    Ok(Formula {
        params,
        parts: reading.parts,
    })
}

/// The part for the name `name`: an input, `lr` (added to the parameters at its first
/// use, as `easylabs-formula` does) or a declared parameter.
fn value_named(name: &str, params: &mut Vec<String>) -> Result<Part, String> {
    if let Some(input) = INPUTS.iter().find(|input| **input == name) {
        return Ok(Part::Input(input));
    }
    if let Some(index) = params.iter().position(|param| param == name) {
        return Ok(Part::Param(index));
    }
    if name == LEARNING_RATE {
        params.push(name.to_owned());
        return Ok(Part::Param(params.len() - 1));
    }
    Err(format!("the name \"{name}\" is not known"))
}

/// The function called `name` in a formula with the parameters `params`, with its name as a
/// constant.
fn known(name: &str, params: &[String]) -> Option<&'static str> {
    let every_kind = FUNCTIONS.iter().chain(&PAIRS).chain(&FOLDS);
    let hidden = params.iter().any(|param| param == name);
    let comparisons = COMPARISONS.iter().filter(|_| !hidden);
    every_kind
        .chain(comparisons)
        .find(|known| **known == name)
        .copied()
}

#[cfg(test)]
mod tests {
    use super::{Formula, Part, Place, read};

    fn at(line: u32, column: u32) -> Place {
        Place { line, column }
    }

    #[test]
    fn signs_bind_before_operators_and_operators_to_the_left() {
        let Formula { params, parts } = read("param a = -1  # a\n-x * a - 2 - 3").unwrap();
        assert_eq!(params, vec!["a".to_owned()]);
        assert_eq!(
            parts,
            vec![
                (Part::Input("x"), at(2, 2)),
                (Part::Negate(0), at(2, 1)),
                (Part::Param(0), at(2, 6)),
                (Part::Binary('*', 1, 2), at(2, 4)),
                (Part::Number(2.0), at(2, 10)),
                (Part::Binary('-', 3, 4), at(2, 8)),
                (Part::Number(3.0), at(2, 14)),
                (Part::Binary('-', 5, 6), at(2, 12)),
            ]
        );
        let Formula { parts, .. } = read("min(x, 1.5e-1) + mean(x)").unwrap();
        assert_eq!(
            parts,
            vec![
                (Part::Input("x"), at(1, 5)),
                (Part::Number(0.15), at(1, 8)),
                (Part::Pair("min", 0, 1), at(1, 1)),
                (Part::Input("x"), at(1, 23)),
                (Part::Fold("mean", 3), at(1, 18)),
                (Part::Binary('+', 2, 4), at(1, 16)),
            ]
        );
        assert!(read("x +").is_err());
    }

    #[test]
    fn a_mark_of_the_encoding_in_front_is_no_part_of_the_formula() {
        assert_eq!(read("\u{feff}x * 2").unwrap(), read("x * 2").unwrap());
    }

    #[test]
    fn a_parameter_hides_a_function_of_a_loss() {
        let Formula { parts, .. } = read("mean(pick(log_softmax(pred), target))").unwrap();
        assert_eq!(
            parts,
            vec![
                (Part::Input("pred"), at(1, 23)),
                (Part::LogSoftmax(0), at(1, 11)),
                (Part::Input("target"), at(1, 30)),
                (Part::Pick(1, 2), at(1, 6)),
                (Part::Fold("mean", 3), at(1, 1)),
            ]
        );
        let Formula { parts, .. } = read("param pick = 2\nmean(pick * pred)").unwrap();
        assert_eq!(parts[0], (Part::Param(0), at(2, 6)));
    }

    #[test]
    fn columns_count_characters_and_lr_follows_the_declared_parameters() {
        let Formula { params, parts } =
            read("param b = 1 # \u{e4}\u{f6}\r\n\t# \u{fc}\nlr * b").unwrap();
        assert_eq!(params, vec!["b".to_owned(), "lr".to_owned()]);
        assert_eq!(parts[0], (Part::Param(1), at(3, 1)));
        assert_eq!(parts[2], (Part::Binary('*', 0, 1), at(3, 4)));
    }
}
