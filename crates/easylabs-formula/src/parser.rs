//! The second step of reading a formula: tokens to a [`Program`].
//!
//! The grammar, with `#` starting a comment that runs to the end of its line:
//!
//! ```text
//! formula     := { declaration } expression
//! declaration := "param" NAME "=" [ "+" | "-" ] NUMBER      (alone on its line)
//! expression  := term { ( "+" | "-" ) term }
//! term        := factor { ( "*" | "/" ) factor }
//! factor      := ( "+" | "-" ) factor | primary
//! primary     := NUMBER | NAME | NAME "(" expression { "," expression } ")"
//!              | "(" expression ")"
//! ```
//!
//! The expression is read with two explicit stacks (operands and pending operators)
//! instead of one function per rule, so that nesting costs memory on the heap, not depth
//! on the call stack.

use crate::{
    FormulaError, Position,
    language::{
        Elementwise, FormulaKind, Function, Input, LEARNING_RATE, PARAM_KEYWORD, is_reserved,
    },
    lexer::{Lexer, Literal, Placed, Token},
    program::{Operation, Parameter, PartId, Program},
};
use easylabs_api::Binary;
use easylabs_ir::FormulaLimits;

/// Something that waits for its operands while an expression is read.
enum Pending {
    /// A minus sign in front of an operand.
    Negate(Position),
    /// An operator between two operands.
    Infix(Binary, Position),
    /// An opening bracket that groups.
    Group(Position),
    /// The opening bracket of a call.
    Call {
        /// The called function.
        function: Function,
        /// The name of the function.
        name: &'static str,
        /// Where the name stands.
        position: Position,
        /// Where the bracket stands.
        bracket: Position,
        /// The number of arguments that are complete.
        arguments: usize,
    },
}

/// How strongly an operator between two operands binds.
fn precedence(operator: Binary) -> u8 {
    match operator {
        Binary::Add | Binary::Subtract => 1,
        _ => 2,
    }
}

/// Reads `source` as a formula for a block of `kind`.
pub(crate) fn parse(
    source: &str,
    kind: FormulaKind,
    limits: &FormulaLimits,
) -> Result<Program, FormulaError> {
    let mut parser = Parser {
        lexer: Lexer::new(source),
        kind,
        limits,
        program: Program::new(),
        operands: Vec::new(),
        pending: Vec::new(),
    };
    parser.declarations()?;
    parser.expression()?;
    Ok(parser.program)
}

struct Parser<'a, 'l> {
    lexer: Lexer<'a>,
    kind: FormulaKind,
    limits: &'l FormulaLimits,
    program: Program,
    /// The parts that are complete and not yet used as an operand.
    operands: Vec<PartId>,
    /// The operators, signs and brackets that wait for operands.
    pending: Vec<Pending>,
}

/// The error for a token that stands where the grammar needs something else.
fn unexpected(expected: impl Into<String>, (token, position): Placed<'_>) -> FormulaError {
    let found = match token {
        Token::Name(PARAM_KEYWORD) => {
            format!("the word \"{PARAM_KEYWORD}\" (parameters are declared before the expression)")
        }
        other => other.to_string(),
    };
    FormulaError::Syntax {
        position,
        expected: expected.into(),
        found,
    }
}

impl Parser<'_, '_> {
    /// Reads the declarations of parameters at the start of the source.
    fn declarations(&mut self) -> Result<(), FormulaError> {
        while let (Token::Name(PARAM_KEYWORD), _) = self.lexer.peek()? {
            self.lexer.next()?;
            let (name, position) = match self.lexer.next()? {
                (Token::Name(name), position) => (name, position),
                other => return Err(unexpected("the name of a parameter", other)),
            };
            let refused = |reason| FormulaError::Parameter {
                position,
                name: name.to_owned(),
                reason,
            };
            if is_reserved(name) {
                return Err(refused(
                    "has the name of an input, a function or a word of the language",
                ));
            }
            if self.program.parameter(name).is_some() {
                return Err(refused("is declared twice"));
            }
            match self.lexer.next()? {
                (Token::Equals, _) => {}
                other => return Err(unexpected("`=` and the default value", other)),
            }
            let (default, line) = self.signed_number()?;
            let summary = match self.lexer.trailing_comment() {
                Some(comment) if !comment.is_empty() => comment.to_owned(),
                _ => format!("The parameter \"{name}\" of the formula."),
            };
            let following = self.lexer.peek()?;
            if following.1.line == line && following.0 != Token::End {
                return Err(unexpected(
                    "a new line after the declaration of a parameter",
                    following,
                ));
            }
            self.program.parameters.push(Parameter {
                name: name.to_owned(),
                default: Some(default),
                summary,
            });
        }
        Ok(())
    }

    /// Reads the default value of a parameter, a number with an optional sign, and returns
    /// it with the line it stands on.
    fn signed_number(&mut self) -> Result<(f64, u32), FormulaError> {
        let expected = "a number as the default value";
        let (negative, placed) = match self.lexer.next()? {
            (Token::Minus, _) => (true, self.lexer.next()?),
            (Token::Plus, _) => (false, self.lexer.next()?),
            placed => (false, placed),
        };
        match placed {
            (Token::Number(number), position) => {
                let value = self.within_range(number, position)?.value;
                Ok((if negative { -value } else { value }, position.line))
            }
            other => Err(unexpected(expected, other)),
        }
    }

    /// Holds a number of the source to the largest constant of the project.
    fn within_range(&self, number: Literal, position: Position) -> Result<Literal, FormulaError> {
        if number.value.abs() <= f64::from(self.limits.max_constant) {
            Ok(number)
        } else {
            Err(FormulaError::ConstantOutOfRange {
                position,
                value: number.value,
                limit: self.limits.max_constant,
            })
        }
    }

    /// Appends a part to the program and makes it the newest operand.
    fn emit(&mut self, operation: Operation, position: Position) -> Result<(), FormulaError> {
        if self.program.parts().len() >= self.limits.max_nodes {
            return Err(FormulaError::TooManyNodes {
                position,
                limit: self.limits.max_nodes,
            });
        }
        let part = self.program.push(operation, position);
        self.operands.push(part);
        Ok(())
    }

    /// Takes the newest operand. The grammar guarantees that there is one; should that
    /// ever not hold, the formula is refused instead of misread.
    fn operand(&mut self, position: Position) -> Result<PartId, FormulaError> {
        self.operands.pop().ok_or_else(|| FormulaError::Syntax {
            position,
            expected: "an operand".to_owned(),
            found: "none".to_owned(),
        })
    }

    /// Reads the expression: alternately an operand and what follows one.
    fn expression(&mut self) -> Result<(), FormulaError> {
        self.program.start = self.lexer.peek()?.1;
        loop {
            self.operand_with_prefixes()?;
            if self.after_operand()? {
                return Ok(());
            }
        }
    }

    /// Reads signs, opening brackets and calls up to and including one number or name.
    fn operand_with_prefixes(&mut self) -> Result<(), FormulaError> {
        loop {
            match self.lexer.next()? {
                (Token::Plus, _) => {}
                (Token::Minus, position) => self.pending.push(Pending::Negate(position)),
                (Token::LeftParen, position) => self.pending.push(Pending::Group(position)),
                (Token::Number(number), position) => {
                    let number = self.within_range(number, position)?;
                    return self.emit(Operation::Number(number), position);
                }
                (Token::Name(name), position) if name != PARAM_KEYWORD => {
                    if let Some((name, function)) = self.function_named(name, position)? {
                        self.open_call(function, name, position)?;
                    } else {
                        let operation = self.value_named(name, position)?;
                        return self.emit(operation, position);
                    }
                }
                other => return Err(unexpected("a number, a name or `(`", other)),
            }
        }
    }

    /// The function called `name`, if a formula of this kind has one.
    ///
    /// A declared parameter hides a function that only a loss or metric has: a formula that
    /// called a number `pick` before there was such a function keeps its meaning.
    fn function_named(
        &mut self,
        name: &str,
        position: Position,
    ) -> Result<Option<(&'static str, Function)>, FormulaError> {
        if let Some(found) = Function::from_name(name) {
            return Ok(Some(found));
        }
        let Some((name, function)) =
            Function::of_comparison(name).filter(|_| self.program.parameter(name).is_none())
        else {
            return Ok(None);
        };
        if self.kind.compares() {
            return Ok(Some((name, function)));
        }
        if matches!(self.lexer.peek(), Ok((Token::LeftParen, _))) {
            return Err(FormulaError::OnlyInComparisons {
                position,
                function: name,
                kind: self.kind.block_kind(),
            });
        }
        Ok(None)
    }

    /// Takes the opening bracket after the name of a function.
    fn open_call(
        &mut self,
        function: Function,
        name: &'static str,
        position: Position,
    ) -> Result<(), FormulaError> {
        match self.lexer.next()? {
            (Token::LeftParen, bracket) => {
                self.pending.push(Pending::Call {
                    function,
                    name,
                    position,
                    bracket,
                    arguments: 0,
                });
                Ok(())
            }
            other => Err(unexpected(
                format!("`(` after the function name \"{name}\""),
                other,
            )),
        }
    }

    /// The input or parameter called `name`.
    fn value_named(&mut self, name: &str, position: Position) -> Result<Operation, FormulaError> {
        let input = Input::from_name(name).filter(|input| self.kind.inputs().contains(input));
        if let Some(input) = input {
            return Ok(Operation::Input(input));
        }
        if let Some(parameter) = self.program.parameter(name) {
            return Ok(Operation::Parameter(parameter));
        }
        if name == LEARNING_RATE && self.kind == FormulaKind::Schedule {
            self.program.parameters.push(Parameter {
                name: LEARNING_RATE.to_owned(),
                default: None,
                summary: "The base learning rate.".to_owned(),
            });
            return Ok(Operation::Parameter(self.program.parameters.len() - 1));
        }
        let called = matches!(self.lexer.peek(), Ok((Token::LeftParen, _)));
        Err(if called {
            FormulaError::UnknownFunction {
                position,
                name: name.to_owned(),
                known: self.kind.functions(),
            }
        } else {
            FormulaError::UnknownName {
                position,
                name: name.to_owned(),
                kind: self.kind.block_kind(),
                known: self.known_names(),
            }
        })
    }

    /// The names a formula of this kind can use as values, separated by commas.
    fn known_names(&self) -> String {
        let inputs = self.kind.inputs().iter().map(|input| input.name());
        let rate = (self.kind == FormulaKind::Schedule).then_some(LEARNING_RATE);
        let declared = self
            .program
            .parameters
            .iter()
            .map(|parameter| parameter.name.as_str())
            .filter(|name| *name != LEARNING_RATE);
        let names: Vec<&str> = inputs.chain(rate).chain(declared).collect();
        names.join(", ")
    }

    /// Reads what follows an operand: operators, commas and closing brackets, up to and
    /// including one operator that needs a further operand. Returns whether the formula
    /// has ended.
    fn after_operand(&mut self) -> Result<bool, FormulaError> {
        loop {
            let placed = self.lexer.next()?;
            let operator = match placed.0 {
                Token::Plus => Some(Binary::Add),
                Token::Minus => Some(Binary::Subtract),
                Token::Star => Some(Binary::Multiply),
                Token::Slash => Some(Binary::Divide),
                _ => None,
            };
            if let Some(operator) = operator {
                self.reduce_while(|pending| match pending {
                    Pending::Negate(_) => true,
                    Pending::Infix(waiting, _) => precedence(*waiting) >= precedence(operator),
                    Pending::Group(_) | Pending::Call { .. } => false,
                })?;
                self.pending.push(Pending::Infix(operator, placed.1));
                return Ok(false);
            }
            self.reduce_while(|pending| {
                matches!(pending, Pending::Negate(_) | Pending::Infix(..))
            })?;
            match (placed.0, self.pending.last_mut()) {
                (Token::End, None) => return Ok(true),
                (Token::End, Some(Pending::Group(bracket) | Pending::Call { bracket, .. })) => {
                    return Err(FormulaError::NeverClosed { position: *bracket });
                }
                (Token::Comma, Some(Pending::Call { arguments, .. })) => {
                    *arguments += 1;
                    return Ok(false);
                }
                (Token::RightParen, Some(Pending::Group(_))) => {
                    self.pending.pop();
                }
                (Token::RightParen, Some(Pending::Call { .. })) => self.close_call()?,
                (Token::RightParen, None) => {
                    return Err(FormulaError::NeverOpened { position: placed.1 });
                }
                (_, None) => return Err(unexpected("an operator", placed)),
                (_, Some(Pending::Group(_))) => {
                    return Err(unexpected("an operator or `)`", placed));
                }
                (_, Some(_)) => return Err(unexpected("an operator, `,` or `)`", placed)),
            }
        }
    }

    /// Turns the pending signs and operators on top of the stack into parts, as long as
    /// `binds` holds for them.
    fn reduce_while(&mut self, binds: impl Fn(&Pending) -> bool) -> Result<(), FormulaError> {
        while self.pending.last().is_some_and(&binds) {
            match self.pending.pop() {
                Some(Pending::Negate(position)) => {
                    let operand = self.operand(position)?;
                    self.emit(
                        Operation::Elementwise(Elementwise::Negate, operand),
                        position,
                    )?;
                }
                Some(Pending::Infix(operator, position)) => {
                    let right = self.operand(position)?;
                    let left = self.operand(position)?;
                    self.emit(Operation::Binary(operator, left, right), position)?;
                }
                Some(Pending::Group(_) | Pending::Call { .. }) | None => return Ok(()),
            }
        }
        Ok(())
    }

    /// Completes the call whose opening bracket is on top of the pending stack.
    fn close_call(&mut self) -> Result<(), FormulaError> {
        let Some(Pending::Call {
            function,
            name,
            position,
            arguments,
            ..
        }) = self.pending.pop()
        else {
            return Ok(());
        };
        let found = arguments + 1;
        if found != function.arity() {
            return Err(FormulaError::ArgumentCount {
                position,
                function: name,
                expected: function.arity(),
                found,
            });
        }
        let operation = match function {
            Function::Elementwise(apply) => Operation::Elementwise(apply, self.operand(position)?),
            Function::Fold(reduction) => Operation::Fold(reduction, self.operand(position)?),
            Function::Pair(operator) => {
                let right = self.operand(position)?;
                let left = self.operand(position)?;
                Operation::Binary(operator, left, right)
            }
            Function::LogSoftmax => Operation::LogSoftmax(self.operand(position)?),
            Function::Pick => {
                let target = self.operand(position)?;
                let values = self.operand(position)?;
                Operation::Pick(values, target)
            }
        };
        self.emit(operation, position)
    }
}
