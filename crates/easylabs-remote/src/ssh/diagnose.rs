//! Reads what the SSH client says when it cannot do its job.
//!
//! The client ends with exit code 255 when the connection or the login failed, and says
//! why in fixed English sentences, which go to a file of its own (see `client_log.rs`).
//! This crate recognises the ones that need an answer of their own (unknown or changed
//! machine key, refused login, a login by password only) and the ones that mean "the
//! network failed". One of its messages repeats words the server chose ("Received
//! disconnect from ...: <text>"); that line is left out.
//!
//! The text itself never becomes part of an error: it can name the machine, the account,
//! the key file and folders of this computer. Its last lines are kept apart, as untrusted
//! text, for the person who asks for them ([`SshRuntime::last_client_message`]).
//!
//! [`SshRuntime::last_client_message`]: super::SshRuntime::last_client_message

use crate::{AuthMethods, RemoteError, RemoteText};

/// The exit code `ssh` uses for its own failures.
pub(crate) const SSH_FAILURE: i32 = 255;

/// The last lines of what the client said (at most three, without the frame of `@` around
/// its warnings), as untrusted text. `None` if it said nothing.
pub(crate) fn summary(said: &str) -> Option<RemoteText> {
    let lines: Vec<&str> = said
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("@@@") && !line.starts_with("@ "))
        .collect();
    let start = lines.len().saturating_sub(3);
    let text = lines[start..].join(" | ");
    (!text.is_empty()).then(|| RemoteText::new(text))
}

/// The methods inside the brackets of `Permission denied (publickey,password).`
fn denied_methods(lower: &str) -> Option<&str> {
    let start = lower.find("permission denied")?;
    let rest = &lower[start..];
    let open = rest.find('(')?;
    let close = rest[open..].find(')')? + open;
    Some(&rest[open + 1..close])
}

/// What a failed connection means, from the message of the client. `None` if the message
/// is not one this crate knows.
pub(crate) fn diagnose(client: &str) -> Option<RemoteError> {
    let lower = client
        .to_lowercase()
        .lines()
        .filter(|line| !line.trim_start().starts_with("received disconnect from"))
        .collect::<Vec<_>>()
        .join("\n");
    if lower.contains("remote host identification has changed")
        || (lower.contains("host key for") && lower.contains("has changed"))
        || lower.contains("offending")
    {
        return Some(RemoteError::HostKeyChanged);
    }
    if lower.contains("host key verification failed")
        || (lower.contains("no ") && lower.contains("host key is known"))
    {
        return Some(RemoteError::HostKeyUnknown);
    }
    if lower.contains("permission denied") {
        let methods = AuthMethods::from_list(denied_methods(&lower).unwrap_or_default());
        let password_only =
            !methods.public_key && (methods.password || methods.keyboard_interactive);
        return Some(if password_only {
            RemoteError::PasswordRequired
        } else {
            RemoteError::AuthRejected { methods }
        });
    }
    const NETWORK: &[&str] = &[
        "connection refused",
        "connection timed out",
        "operation timed out",
        "no route to host",
        "network is unreachable",
        "could not resolve hostname",
        "name or service not known",
        "no such host is known",
        "connection closed by",
        "connection reset",
        "broken pipe",
        "kex_exchange_identification",
        "client_loop: send disconnect",
        "timeout, server",
    ];
    if NETWORK.iter().any(|phrase| lower.contains(phrase)) {
        return Some(RemoteError::Network {
            reason: "the SSH client could not reach the machine, or the connection broke; EasyLabs reads no SSH configuration file, so a short name (Host) or a jump host of such a file does not work here",
            kind: None,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{diagnose, summary};
    use crate::{AuthMethods, RemoteError};

    fn code(text: &str) -> Option<&'static str> {
        diagnose(text).map(|error| error.code())
    }

    #[test]
    fn an_unknown_machine_key_is_its_own_error() {
        let said = "No ED25519 host key is known for lab.example and you have requested strict checking.\r\nHost key verification failed.\r\n";
        assert_eq!(code(said), Some("EL-REMOTE-102"));
        assert_eq!(code("Host key verification failed."), Some("EL-REMOTE-102"));
    }

    #[test]
    fn a_changed_machine_key_is_its_own_error_and_wins_over_the_unknown_one() {
        let said = "@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@\n@    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @\n@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@\nIT IS POSSIBLE THAT SOMEONE IS DOING SOMETHING NASTY!\nOffending ECDSA key in known_hosts:5\nHost key for lab.example has changed and you have requested strict checking.\nHost key verification failed.\n";
        assert_eq!(code(said), Some("EL-REMOTE-103"));
        let kept = summary(said).expect("a summary");
        assert!(kept.untrusted().contains("Host key verification failed."));
        assert!(!kept.untrusted().contains("@@@"));
    }

    #[test]
    fn a_refused_key_and_a_password_only_machine_differ() {
        assert_eq!(
            code("anna@lab.example: Permission denied (publickey)."),
            Some("EL-REMOTE-104")
        );
        assert_eq!(
            code("anna@lab.example: Permission denied (publickey,password)."),
            Some("EL-REMOTE-104")
        );
        assert_eq!(
            code("anna@lab.example: Permission denied (password)."),
            Some("EL-REMOTE-105")
        );
        assert_eq!(
            code("anna@lab.example: Permission denied (keyboard-interactive,password)."),
            Some("EL-REMOTE-105")
        );
        let Some(RemoteError::AuthRejected { methods }) =
            diagnose("Permission denied (publickey,password).")
        else {
            panic!("expected a refusal");
        };
        assert_eq!(
            methods,
            AuthMethods {
                public_key: true,
                password: true,
                ..AuthMethods::default()
            }
        );
        // A method nobody knows is counted, never copied.
        let Some(RemoteError::AuthRejected { methods }) =
            diagnose("Permission denied (publickey,\u{202e}evil).")
        else {
            panic!("expected a refusal");
        };
        assert!(methods.public_key && methods.other);
        assert!(!format!("{methods} {methods:?}").contains("evil"));
    }

    #[test]
    fn network_failures_are_recognised() {
        for said in [
            "ssh: connect to host lab.example port 22: Connection refused",
            "ssh: connect to host lab.example port 22: Connection timed out",
            "ssh: connect to host lab.example port 22: No route to host",
            "ssh: Could not resolve hostname lab.example: Name or service not known",
            "ssh: Could not resolve hostname lab.example: No such host is known.",
            "Connection closed by 10.0.0.7 port 22",
            "client_loop: send disconnect: Connection reset",
            "packet_write_wait: Connection to 10.0.0.7 port 22: Broken pipe",
            "Timeout, server lab.example not responding.",
            "kex_exchange_identification: read: Connection reset by peer",
        ] {
            assert_eq!(code(said), Some("EL-REMOTE-020"), "{said}");
        }
    }

    #[test]
    fn words_the_server_chose_are_no_message_of_the_client() {
        let chosen = "Received disconnect from 10.0.0.7 port 22:2: Host key verification failed.";
        assert_eq!(code(chosen), None);
        assert_eq!(
            code(&format!(
                "{chosen}\r\nConnection closed by 10.0.0.7 port 22"
            )),
            Some("EL-REMOTE-020")
        );
    }

    #[test]
    fn other_messages_are_not_guessed() {
        assert_eq!(code(""), None);
        assert_eq!(code("something the program printed itself"), None);
    }

    #[test]
    fn the_summary_keeps_the_last_three_lines() {
        assert_eq!(
            summary("a\nb\n\nc\nd\n").expect("a summary").untrusted(),
            "b | c | d"
        );
        assert!(summary("\n  \n").is_none());
    }

    #[test]
    fn no_word_of_the_client_reaches_an_error() {
        // Names of the machine, the account, the key file and its folders, and characters
        // that change other text: in what the client says, never in the error.
        let said = [
            "Load key \"D:\\\\keys\\\\lab one\\\\id_lab\": invalid format\r\nConnection closed by 10.0.0.7 port 22",
            "Warning: Identity file D:\\keys\\lab one\\id_lab not accessible\r\nanna@lab.example: Permission denied (publickey).",
            "anna@lab.example: Permission denied (publickey).",
            "Host key for lab.example has changed and you have requested strict checking.",
            "No ED25519 host key is known for lab.example \u{202e}and you have requested strict checking.",
            "ssh: connect to host 10.0.0.7 port 22: Connection refused",
            "anna@lab.example: Permission denied (password).",
        ];
        for text in said {
            let error = diagnose(text).expect("a known message");
            let shown = format!("{error} {error:?}");
            for name in [
                "lab one",
                "id_lab",
                "anna",
                "lab.example",
                "10.0.0.7",
                "\u{202e}",
            ] {
                assert!(!shown.contains(name), "{name} in {shown}");
            }
        }
    }
}
