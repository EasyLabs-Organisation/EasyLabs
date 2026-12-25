//! The first step of reading a formula: characters to tokens, each with its position.

use crate::{FormulaError, Position};
use std::fmt;

/// A number written in the source.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Literal {
    /// The number as an `f64`.
    pub value: f64,
    /// Whether the `f64` is the number that is written: it is for 0.5 and 12, and it is only
    /// the nearest one for 0.1.
    pub exact: bool,
}

/// One word of a formula.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Token<'a> {
    /// A number without sign.
    Number(Literal),
    /// A name: letters, digits and `_`, not starting with a digit.
    Name(&'a str),
    /// `+`
    Plus,
    /// `-`
    Minus,
    /// `*`
    Star,
    /// `/`
    Slash,
    /// `(`
    LeftParen,
    /// `)`
    RightParen,
    /// `,`
    Comma,
    /// `=`
    Equals,
    /// The end of the source.
    End,
}

impl fmt::Display for Token<'_> {
    /// The token as the object of a sentence: `the name "x"`.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Number(number) => write!(formatter, "the number {}", number.value),
            Self::Name(name) => write!(formatter, "the name \"{name}\""),
            Self::Plus => formatter.write_str("`+`"),
            Self::Minus => formatter.write_str("`-`"),
            Self::Star => formatter.write_str("`*`"),
            Self::Slash => formatter.write_str("`/`"),
            Self::LeftParen => formatter.write_str("`(`"),
            Self::RightParen => formatter.write_str("`)`"),
            Self::Comma => formatter.write_str("`,`"),
            Self::Equals => formatter.write_str("`=`"),
            Self::End => formatter.write_str("the end of the formula"),
        }
    }
}

/// A token and where it starts.
pub(crate) type Placed<'a> = (Token<'a>, Position);

/// Reads the tokens of a source one at a time, so that the first fault in reading order is
/// the one that is reported.
pub(crate) struct Lexer<'a> {
    /// What is left of the source.
    rest: &'a str,
    /// The position of the first character of `rest`.
    position: Position,
    /// A token that was read ahead.
    peeked: Option<Placed<'a>>,
}

impl<'a> Lexer<'a> {
    /// A reader at the start of `source`. The mark some editors and tools of Windows put in
    /// front of a text (U+FEFF, "UTF-8 with BOM") is not part of the formula: nobody sees it,
    /// so nobody could remove it.
    pub fn new(source: &'a str) -> Self {
        Self {
            rest: source.strip_prefix('\u{feff}').unwrap_or(source),
            position: Position::START,
            peeked: None,
        }
    }

    /// The next token, without taking it.
    pub fn peek(&mut self) -> Result<Placed<'a>, FormulaError> {
        match self.peeked {
            Some(placed) => Ok(placed),
            None => {
                let placed = self.read()?;
                self.peeked = Some(placed);
                Ok(placed)
            }
        }
    }

    /// Takes the next token.
    pub fn next(&mut self) -> Result<Placed<'a>, FormulaError> {
        match self.peeked.take() {
            Some(placed) => Ok(placed),
            None => self.read(),
        }
    }

    /// Takes the comment that follows on the current line, if there is one, and returns
    /// its text. Only meaningful while no token is read ahead.
    pub fn trailing_comment(&mut self) -> Option<&'a str> {
        if self.peeked.is_some() {
            return None;
        }
        self.skip_while(|character| character == ' ' || character == '\t');
        self.rest.starts_with('#').then(|| {
            self.advance(1);
            self.skip_while(|character| character != '\n').trim()
        })
    }

    /// Moves over the first `bytes` bytes of the rest, which hold no line end.
    fn advance(&mut self, bytes: usize) -> &'a str {
        let (taken, rest) = self.rest.split_at(bytes);
        let characters = u32::try_from(taken.chars().count()).unwrap_or(u32::MAX);
        self.position.column = self.position.column.saturating_add(characters);
        self.rest = rest;
        taken
    }

    /// Moves over the characters at the start of the rest that `belongs` holds for, none of
    /// which is a line end, and returns them.
    fn skip_while(&mut self, belongs: impl Fn(char) -> bool) -> &'a str {
        let end = self
            .rest
            .find(|character| !belongs(character))
            .unwrap_or(self.rest.len());
        self.advance(end)
    }

    /// Moves over spaces, line ends and comments.
    fn skip_blank(&mut self) {
        loop {
            self.skip_while(|character| matches!(character, ' ' | '\t' | '\r'));
            if let Some(rest) = self.rest.strip_prefix('\n') {
                self.rest = rest;
                self.position = Position {
                    line: self.position.line.saturating_add(1),
                    column: 1,
                };
            } else if self.rest.starts_with('#') {
                self.skip_while(|character| character != '\n');
            } else {
                return;
            }
        }
    }

    /// Reads one token from the rest.
    fn read(&mut self) -> Result<Placed<'a>, FormulaError> {
        self.skip_blank();
        let position = self.position;
        let Some(first) = self.rest.chars().next() else {
            return Ok((Token::End, position));
        };
        let sign = match first {
            '+' => Some(Token::Plus),
            '-' => Some(Token::Minus),
            '*' => Some(Token::Star),
            '/' => Some(Token::Slash),
            '(' => Some(Token::LeftParen),
            ')' => Some(Token::RightParen),
            ',' => Some(Token::Comma),
            '=' => Some(Token::Equals),
            _ => None,
        };
        let token = if let Some(sign) = sign {
            self.advance(1);
            sign
        } else if first.is_ascii_digit() {
            Token::Number(self.number(position)?)
        } else if first.is_ascii_alphabetic() || first == '_' {
            Token::Name(self.skip_while(is_name_character))
        } else {
            return Err(FormulaError::UnexpectedCharacter {
                position,
                character: first,
            });
        };
        Ok((token, position))
    }

    /// Reads a number: digits, optionally a point with digits, optionally an exponent.
    fn number(&mut self, position: Position) -> Result<Literal, FormulaError> {
        let rest = self.rest;
        let bytes = rest.as_bytes();
        let digits_from = |start: usize| {
            bytes
                .get(start..)
                .unwrap_or_default()
                .iter()
                .take_while(|byte| byte.is_ascii_digit())
                .count()
        };
        let invalid = |length: usize, reason: &'static str| FormulaError::InvalidNumber {
            position,
            text: rest.get(..length).unwrap_or(rest).to_owned(),
            reason,
        };

        let mut length = digits_from(0);
        if bytes.get(length) == Some(&b'.') {
            let fraction = digits_from(length + 1);
            if fraction == 0 {
                return Err(invalid(length + 1, "needs a digit after its decimal point"));
            }
            length += 1 + fraction;
        }
        if matches!(bytes.get(length), Some(b'e' | b'E')) {
            let signed = matches!(bytes.get(length + 1), Some(b'+' | b'-'));
            let exponent = digits_from(length + 1 + usize::from(signed));
            if exponent > 0 {
                length += 1 + usize::from(signed) + exponent;
            }
        }
        let continues = bytes
            .get(length)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.'));
        if continues {
            return Err(invalid(
                length,
                "is followed directly by a letter, a digit or a point; an operator is missing",
            ));
        }
        let text = rest.get(..length).unwrap_or_default();
        let value = text
            .parse::<f64>()
            .map_err(|_| invalid(length, "cannot be read as a number"))?;
        if !value.is_finite() {
            return Err(invalid(length, "is too large to compute with"));
        }
        // A number whose digits are not all 0 must not be read as 0, nor lose digits below
        // the smallest normal `f64`.
        let mantissa = text.split(['e', 'E']).next().unwrap_or_default();
        let written_as_zero = mantissa.bytes().all(|byte| matches!(byte, b'0' | b'.'));
        if !written_as_zero && value.abs() < f64::MIN_POSITIVE {
            return Err(invalid(
                length,
                "is not 0, but too small to compute with; write 0 or a larger number",
            ));
        }
        self.advance(length);
        Ok(Literal {
            value,
            exact: held_exactly(text),
        })
    }
}

/// Whether an `f64` holds the number `text` exactly; `text` is a number as the lexer reads
/// it, within the normal range of `f64`. A number with more digits than are looked at here
/// counts as one an `f64` rounds.
fn held_exactly(text: &str) -> bool {
    let (mantissa, exponent) = text.split_once(['e', 'E']).unwrap_or((text, "0"));
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let fraction = fraction.trim_end_matches('0');
    // The number is `digits` times `tens` powers of ten.
    let (Ok(mut digits), Ok(exponent), Ok(places)) = (
        format!("{whole}{fraction}").parse::<u128>(),
        exponent.parse::<i64>(),
        i64::try_from(fraction.len()),
    ) else {
        return false;
    };
    if digits == 0 {
        return true;
    }
    let mut tens = exponent.saturating_sub(places);
    while tens > 0 {
        let Some(more) = digits.checked_mul(10) else {
            return false;
        };
        digits = more;
        tens -= 1;
    }
    // A tenth is half a fifth: halves are exact in binary, a fifth has to go into the digits.
    while tens < 0 {
        if !digits.is_multiple_of(5) {
            return false;
        }
        digits /= 5;
        tens += 1;
    }
    let bits = u128::BITS - digits.leading_zeros() - digits.trailing_zeros();
    bits <= f64::MANTISSA_DIGITS
}

/// Whether a character can be part of a name.
fn is_name_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(source: &str) -> Vec<Placed<'_>> {
        let mut lexer = Lexer::new(source);
        let mut tokens = Vec::new();
        loop {
            let placed = lexer.next().unwrap();
            tokens.push(placed);
            if placed.0 == Token::End {
                return tokens;
            }
        }
    }

    fn at(line: u32, column: u32) -> Position {
        Position { line, column }
    }

    /// A number an `f64` holds exactly.
    fn exact(value: f64) -> Token<'static> {
        Token::Number(Literal { value, exact: true })
    }

    #[test]
    fn a_number_knows_whether_an_f64_holds_it() {
        for (text, held) in [
            ("0", true),
            ("0.0e9", true),
            ("0.5", true),
            ("12.3750", true),
            ("250e-2", true),
            ("1e9", true),
            ("1E+22", true),
            ("9007199254740992", true),
            ("9007199254740993", false),
            ("1e23", false),
            ("0.1", false),
            ("1e-3", false),
            ("0.3000", false),
            // It reads as 0.5, and it is not 0.5.
            ("0.50000000000000000000001", false),
            // 41 digits, more than are looked at.
            ("10000000000000000000000000000000000000000", false),
        ] {
            let Token::Number(number) = tokens(text)[0].0 else {
                panic!("{text} is a number");
            };
            assert_eq!(number.exact, held, "{text}");
            assert_eq!(text.parse::<f64>(), Ok(number.value), "{text}");
        }
    }

    #[test]
    fn tokens_carry_the_position_of_their_first_character() {
        assert_eq!(
            tokens("a_1 +\n  2.5e-1*(x)"),
            [
                (Token::Name("a_1"), at(1, 1)),
                (Token::Plus, at(1, 5)),
                (exact(0.25), at(2, 3)),
                (Token::Star, at(2, 9)),
                (Token::LeftParen, at(2, 10)),
                (Token::Name("x"), at(2, 11)),
                (Token::RightParen, at(2, 12)),
                (Token::End, at(2, 13)),
            ]
        );
    }

    #[test]
    fn a_letter_e_without_digits_is_not_an_exponent() {
        let mut lexer = Lexer::new("2e");
        assert_eq!(lexer.next().unwrap_err().code(), "EL-FORMULA-005");
        assert_eq!(tokens("2 e")[1], (Token::Name("e"), at(1, 3)));
    }

    #[test]
    fn peeking_does_not_take_the_token() {
        let mut lexer = Lexer::new("x ,");
        assert_eq!(lexer.peek().unwrap(), (Token::Name("x"), at(1, 1)));
        assert_eq!(lexer.next().unwrap(), (Token::Name("x"), at(1, 1)));
        assert_eq!(lexer.next().unwrap(), (Token::Comma, at(1, 3)));
    }

    #[test]
    fn a_trailing_comment_is_taken_from_the_current_line_only() {
        let mut lexer = Lexer::new("1 \t#  the first  \r\n# the second\n2");
        assert_eq!(lexer.next().unwrap().0, exact(1.0));
        assert_eq!(lexer.trailing_comment(), Some("the first"));
        assert_eq!(lexer.trailing_comment(), None);
        assert_eq!(lexer.next().unwrap(), (exact(2.0), at(3, 1)));
        assert_eq!(lexer.trailing_comment(), None);
    }

    #[test]
    fn columns_count_characters_not_bytes() {
        let mut lexer = Lexer::new("# \u{e4}\u{f6}\u{fc}\n\u{d7}");
        assert_eq!(
            lexer.next().unwrap_err(),
            FormulaError::UnexpectedCharacter {
                position: at(2, 1),
                character: '\u{d7}',
            }
        );
        let mut lexer = Lexer::new("x # \u{e4}\u{f6}\u{fc} \u{d7}");
        lexer.next().unwrap();
        assert_eq!(lexer.next().unwrap(), (Token::End, at(1, 10)));
    }
}
