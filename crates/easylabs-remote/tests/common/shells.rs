//! Small readers of a command line the way three shells read it: a POSIX shell, `cmd.exe`
//! and PowerShell. They are strict on purpose: anything they do not know counts against
//! the line. The tests use them to show that a line sent to the machine is one command
//! with exactly the expected words, whichever of the three reads it.

/// The words of a POSIX shell line, or why the line is more than one plain command
/// (an unquoted operator, expansion or line break).
pub fn posix_words(line: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut started = false;
    let mut chars = line.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '\'' => {
                started = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(inner) => current.push(inner),
                        None => return Err("an open single quote".to_owned()),
                    }
                }
            }
            '"' => return Err("a double quote (its inside would be expanded)".to_owned()),
            '\\' => {
                started = true;
                match chars.next() {
                    Some(next) if next != '\n' => current.push(next),
                    _ => return Err("a backslash at the end or before a line break".to_owned()),
                }
            }
            ' ' | '\t' => {
                if started {
                    words.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            plain if plain.is_ascii_alphanumeric() || "._-/:=,+@%".contains(plain) => {
                started = true;
                current.push(plain);
            }
            other => return Err(format!("an unquoted {other:?}")),
        }
    }
    if started {
        words.push(current);
    }
    Ok(words)
}

/// One command as `cmd.exe` reads it: its tokens and the targets of its redirections.
#[derive(Debug, Default)]
pub struct CmdCommand {
    pub tokens: Vec<String>,
    pub redirected_to: Vec<String>,
}

/// The commands `cmd.exe` would see in a line: `&`, `&&`, `|`, `||` and line breaks
/// outside double quotes separate them; `^` escapes the next character; `<` and `>` take
/// the next token as a file. `%` and `!` outside quotes are reported, because `cmd`
/// would fill in variables there.
pub fn cmd_commands(line: &str) -> Result<Vec<CmdCommand>, String> {
    let mut commands = vec![CmdCommand::default()];
    let mut token = String::new();
    let mut quoted = false;
    let mut redirect_next = false;
    let mut chars = line.chars().peekable();
    let finish = |token: &mut String, commands: &mut Vec<CmdCommand>, redirect: &mut bool| {
        if !token.is_empty() {
            let command = commands.last_mut().expect("a command");
            if *redirect {
                command.redirected_to.push(std::mem::take(token));
                *redirect = false;
            } else {
                command.tokens.push(std::mem::take(token));
            }
        }
    };
    while let Some(character) = chars.next() {
        if quoted {
            if character == '"' {
                quoted = false;
            }
            if matches!(character, '\n' | '\r' | '\0') {
                return Err("a line break inside quotes".to_owned());
            }
            token.push(character);
            continue;
        }
        match character {
            '"' => {
                quoted = true;
                token.push(character);
            }
            '^' => match chars.next() {
                Some(next) => token.push(next),
                None => return Err("a ^ at the end".to_owned()),
            },
            '%' | '!' => return Err(format!("an unquoted {character:?}")),
            ' ' | '\t' | ',' | ';' | '=' => {
                finish(&mut token, &mut commands, &mut redirect_next);
            }
            '&' | '|' | '\n' | '\r' => {
                finish(&mut token, &mut commands, &mut redirect_next);
                if matches!(chars.peek(), Some('&' | '|')) {
                    chars.next();
                }
                commands.push(CmdCommand::default());
            }
            '<' | '>' => {
                // A digit right before (2>) belongs to the operator.
                if token.chars().all(|c| c.is_ascii_digit()) && !token.is_empty() {
                    token.clear();
                }
                finish(&mut token, &mut commands, &mut redirect_next);
                if matches!(chars.peek(), Some('>')) {
                    chars.next();
                }
                if matches!(chars.peek(), Some('&')) {
                    chars.next();
                    // `>&2` names a stream, not a file.
                    while matches!(chars.peek(), Some(c) if c.is_ascii_digit()) {
                        chars.next();
                    }
                } else {
                    redirect_next = true;
                }
            }
            other => token.push(other),
        }
    }
    finish(&mut token, &mut commands, &mut redirect_next);
    if quoted {
        // An open quote runs to the end of the line; that is still one token.
    }
    commands.retain(|command| !command.tokens.is_empty() || !command.redirected_to.is_empty());
    Ok(commands)
}

/// A token as PowerShell reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PsToken {
    /// A string in single quotes (`'`, `‘`, `’`, `‚`, `‛`), its value.
    Literal(String),
    /// A string in double quotes, which PowerShell would expand.
    Expandable(String),
    /// A bare word or an operator.
    Bare(String),
    /// `;` or a line break: a new statement.
    Separator,
}

fn single_quote(c: char) -> bool {
    matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}')
}

fn double_quote(c: char) -> bool {
    matches!(c, '"' | '\u{201C}' | '\u{201D}' | '\u{201E}')
}

/// The tokens PowerShell would see in a line.
pub fn ps_tokens(line: &str) -> Result<Vec<PsToken>, String> {
    let mut tokens = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(character) = chars.next() {
        if single_quote(character) {
            let mut value = String::new();
            loop {
                match chars.next() {
                    Some(c) if single_quote(c) => {
                        if matches!(chars.peek(), Some(next) if single_quote(*next)) {
                            chars.next();
                            value.push(c);
                        } else {
                            break;
                        }
                    }
                    Some(c) => value.push(c),
                    None => return Err("an open single quote".to_owned()),
                }
            }
            tokens.push(PsToken::Literal(value));
        } else if double_quote(character) {
            let mut value = String::new();
            loop {
                match chars.next() {
                    Some(c) if double_quote(c) => break,
                    Some(c) => value.push(c),
                    None => return Err("an open double quote".to_owned()),
                }
            }
            tokens.push(PsToken::Expandable(value));
        } else if matches!(character, ';' | '\n' | '\r') {
            tokens.push(PsToken::Separator);
        } else if character.is_whitespace() {
        } else {
            let mut value = String::from(character);
            while let Some(next) = chars.peek() {
                if next.is_whitespace()
                    || single_quote(*next)
                    || double_quote(*next)
                    || matches!(next, ';')
                {
                    break;
                }
                value.push(*next);
                chars.next();
            }
            tokens.push(PsToken::Bare(value));
        }
    }
    Ok(tokens)
}

/// Checks that PowerShell sees in `line` exactly the strings `expected`, each a literal
/// in single quotes, in one statement, and nothing else. Two literals next to each other
/// are a syntax error in PowerShell, so such a line is not run at all; one literal alone
/// is only printed.
pub fn ps_only_literals(line: &str, expected: &[String]) -> Result<(), String> {
    let tokens = ps_tokens(line)?;
    let literals: Vec<PsToken> = expected
        .iter()
        .map(|word| PsToken::Literal(word.clone()))
        .collect();
    if tokens == literals {
        Ok(())
    } else {
        Err(format!("PowerShell would read {tokens:?}"))
    }
}
