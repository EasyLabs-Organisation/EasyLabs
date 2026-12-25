//! A very strict reader of a remote command line.
//!
//! A real login shell would expand `$`, run `;`, split on spaces and more. Here, outside of
//! single quotes only plain word characters and the `\'` that follows a closed quote are
//! accepted; anything else means the client did not quote something, and it is reported
//! as a violation.

const PLAIN: &str = "._-/:=,+@%";

pub fn split(line: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut started = false;
    let mut chars = line.chars();
    while let Some(character) = chars.next() {
        match character {
            '\'' => {
                started = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(inner) => current.push(inner),
                        None => return Err("a single quote is not closed".to_owned()),
                    }
                }
            }
            '\\' => match chars.next() {
                Some('\'') => {
                    started = true;
                    current.push('\'');
                }
                other => return Err(format!("an unquoted backslash before {other:?}")),
            },
            ' ' => {
                if started {
                    words.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            plain if plain.is_ascii_alphanumeric() || PLAIN.contains(plain) => {
                started = true;
                current.push(plain);
            }
            other => return Err(format!("an unquoted shell character {other:?}")),
        }
    }
    if started {
        words.push(current);
    }
    Ok(words)
}
