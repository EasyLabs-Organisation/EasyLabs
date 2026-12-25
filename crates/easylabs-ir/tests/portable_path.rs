//! The two tiers of path rules: paths a person writes, and the stricter paths a program
//! names itself (files of a component, files of a dataset it writes).

use easylabs_ir::{
    PathError, PortablePathFault, check_portable_path, check_relative_path, is_device_name,
};

const LONGEST_PATH: usize = 200;

#[test]
fn the_device_clock_is_refused_in_every_spelling() {
    for path in ["clock$", "CLOCK$", "data/Clock$.txt", "data/clock$ .json"] {
        let error = check_relative_path(path, LONGEST_PATH).unwrap_err();
        assert!(
            matches!(error, PathError::Invalid { .. }),
            "{path:?}: {error:?}"
        );
        assert_eq!(error.code(), "EL-IR-301", "{path:?}");
    }
    for path in ["clock", "clocks$", "data/clock$s.txt", "data/a.clock$"] {
        check_relative_path(path, LONGEST_PATH).unwrap();
    }
}

#[test]
fn device_names_are_public_for_other_crates() {
    for name in [
        "CON",
        "nul.txt",
        "Aux .json",
        "com0",
        "LPT\u{b9}",
        "clock$",
        "conout$",
    ] {
        assert!(is_device_name(name), "{name:?}");
    }
    for name in ["console", "a.nul", "com10", "clock", ""] {
        assert!(!is_device_name(name), "{name:?}");
    }
}

#[test]
fn a_person_may_write_spaces_and_letters_outside_ascii_a_program_may_not() {
    for (path, character) in [
        ("data/Gedichte \u{fc}ber B\u{e4}ume.txt", ' '),
        ("na\u{ef}ve.bin", '\u{ef}'),
        ("notes#1.txt", '#'),
        ("100%.txt", '%'),
        ("a&b.txt", '&'),
        ("it's.txt", '\''),
        ("a;b", ';'),
        ("a=b", '='),
        ("me@home", '@'),
        ("[draft]", '['),
        ("~backup", '~'),
    ] {
        check_relative_path(path, LONGEST_PATH).unwrap();
        assert_eq!(
            check_portable_path(path, LONGEST_PATH),
            Err(PortablePathFault::InvalidCharacter { character }),
            "{path:?}"
        );
    }
    for path in [
        "model.safetensors",
        "onnx/model_q4.onnx",
        ".gitattributes",
        "a/b/c/d-e_f+g.bin",
        "data/poems/train.txt",
    ] {
        check_relative_path(path, LONGEST_PATH).unwrap();
        assert_eq!(check_portable_path(path, LONGEST_PATH), Ok(()), "{path:?}");
    }
}

#[test]
fn the_strict_tier_refuses_what_the_person_tier_refuses_and_names_the_fault() {
    let cases = [
        ("", PortablePathFault::Empty),
        ("/etc/passwd", PortablePathFault::Absolute),
        ("//server/share/x", PortablePathFault::Absolute),
        ("C:\\Windows\\x.dll", PortablePathFault::Backslash),
        ("C:/x.dll", PortablePathFault::Colon),
        ("x.bin:Zone.Identifier", PortablePathFault::Colon),
        ("a//b", PortablePathFault::EmptyPart),
        ("a/", PortablePathFault::EmptyPart),
        ("../x", PortablePathFault::DotPart),
        ("a/./b", PortablePathFault::DotPart),
        (
            "weights./x",
            PortablePathFault::TrailingDotOrSpace {
                part: "weights.".to_owned(),
            },
        ),
        (
            "x.bin ",
            PortablePathFault::TrailingDotOrSpace {
                part: "x.bin ".to_owned(),
            },
        ),
        (
            "data/con .txt",
            PortablePathFault::ReservedName {
                part: "con .txt".to_owned(),
            },
        ),
        (
            "CLOCK$",
            PortablePathFault::ReservedName {
                part: "CLOCK$".to_owned(),
            },
        ),
        (
            "nul.tar.gz",
            PortablePathFault::ReservedName {
                part: "nul.tar.gz".to_owned(),
            },
        ),
        // A superscript device name holds a character outside the set.
        (
            "COM\u{b9}",
            PortablePathFault::InvalidCharacter {
                character: '\u{b9}',
            },
        ),
        (
            "a\u{0}b",
            PortablePathFault::InvalidCharacter { character: '\u{0}' },
        ),
        (
            "a<b",
            PortablePathFault::InvalidCharacter { character: '<' },
        ),
    ];
    for (path, fault) in cases {
        assert_eq!(
            check_portable_path(path, LONGEST_PATH),
            Err(fault),
            "{path:?}"
        );
        assert!(
            check_relative_path(path, LONGEST_PATH).is_err(),
            "{path:?} passes the rules for people"
        );
    }
    assert_eq!(
        check_portable_path(&"a".repeat(LONGEST_PATH + 1), LONGEST_PATH),
        Err(PortablePathFault::TooLong {
            found: LONGEST_PATH + 1,
            maximum: LONGEST_PATH,
        })
    );
}

#[test]
fn a_fault_of_the_strict_tier_reads_as_a_sentence_and_names_its_kind() {
    let fault = check_portable_path("data/con.txt", LONGEST_PATH).unwrap_err();
    assert_eq!(
        fault.to_string(),
        "the part \"con.txt\" is the name of a Windows device"
    );
    assert_eq!(
        serde_json::to_value(&fault).unwrap(),
        serde_json::json!({ "kind": "reserved_name", "part": "con.txt" })
    );
}
