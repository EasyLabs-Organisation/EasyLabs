//! Versions after Semantic Versioning 2.0.0, checked against the examples of the
//! specification (<https://semver.org/spec/v2.0.0.html>, items 2, 9, 10 and 11).

use easylabs_update::{CURRENT_VERSION, Version};
use std::cmp::Ordering;

fn version(text: &str) -> Version {
    Version::parse(text).unwrap_or_else(|fault| panic!("{text}: {fault}"))
}

#[test]
fn the_examples_of_valid_versions_are_read_and_written_back_unchanged() {
    for text in [
        // Item 2 and 11.
        "1.9.0",
        "1.10.0",
        "1.11.0",
        "0.0.0",
        // Item 9.
        "1.0.0-alpha",
        "1.0.0-alpha.1",
        "1.0.0-0.3.7",
        "1.0.0-x.7.z.92",
        "1.0.0-x-y-z.--",
        // Item 10.
        "1.0.0-alpha+001",
        "1.0.0+20130313144700",
        "1.0.0-beta+exp.sha.5114f85",
        "1.0.0+21AF26D3----117B344092BD",
        // The version of this program.
        "0.1.0-dev.0",
        "18446744073709551615.0.0",
    ] {
        assert_eq!(version(text).to_string(), text);
    }
}

#[test]
fn invalid_versions_are_refused() {
    for text in [
        "",
        "1",
        "1.0",
        "1.0.0.0",
        "01.0.0",
        "1.01.0",
        "1.0.01",
        "1.0.0-01",
        "1.0.0-alpha.01",
        "1.0.0-",
        "1.0.0+",
        "1.0.0-alpha..1",
        "1.0.0-alpha.",
        "1.0.0+build..1",
        "1.0.0-a$",
        "1.0.0-ä",
        "1.0.0 ",
        " 1.0.0",
        "-1.0.0",
        "+1.0.0",
        "1.-0.0",
        "1.0.0-alpha+beta+gamma",
        "v1.0.0",
        "1.0.0\u{202E}",
        "1.0.0\n",
        "a.b.c",
        // Too large for 64 bits.
        "18446744073709551616.0.0",
        "1.0.0-18446744073709551616",
        "99999999999999999999999999999999.0.0",
    ] {
        assert!(Version::parse(text).is_err(), "{text:?} was accepted");
    }
}

#[test]
fn precedence_follows_the_order_of_the_specification() {
    // Item 11: 1.0.0 < 2.0.0 < 2.1.0 < 2.1.1, and the pre-release example.
    let ordered = [
        "1.0.0-alpha",
        "1.0.0-alpha.1",
        "1.0.0-alpha.beta",
        "1.0.0-beta",
        "1.0.0-beta.2",
        "1.0.0-beta.11",
        "1.0.0-rc.1",
        "1.0.0",
        "2.0.0",
        "2.1.0",
        "2.1.1",
    ];
    for (index, lower) in ordered.iter().enumerate() {
        for higher in &ordered[index + 1..] {
            assert_eq!(
                version(lower).precedence(&version(higher)),
                Ordering::Less,
                "{lower} < {higher}"
            );
            assert_eq!(
                version(higher).precedence(&version(lower)),
                Ordering::Greater,
                "{higher} > {lower}"
            );
        }
        assert_eq!(version(lower).precedence(&version(lower)), Ordering::Equal);
    }
}

#[test]
fn numbers_are_compared_as_numbers_not_as_text() {
    let pairs = [
        ("1.9.0", "1.10.0"),
        ("1.10.0", "1.11.0"),
        ("0.9.99", "0.10.0"),
        ("1.0.0-2", "1.0.0-10"),
        ("1.0.0-alpha.9", "1.0.0-alpha.10"),
        // Numeric identifiers count less than alphanumeric ones.
        ("1.0.0-999", "1.0.0-a"),
        // Alphanumeric identifiers are compared in ASCII order.
        ("1.0.0-Beta", "1.0.0-alpha"),
        ("1.0.0-a-b", "1.0.0-ab"),
        ("0.1.0-dev.0", "0.1.0"),
        ("0.1.0-dev.0", "0.1.0-dev.1"),
        ("17.0.0", "18446744073709551615.0.0"),
    ];
    for (lower, higher) in pairs {
        assert_eq!(
            version(lower).precedence(&version(higher)),
            Ordering::Less,
            "{lower} < {higher}"
        );
    }
}

#[test]
fn build_identifiers_do_not_count_for_precedence() {
    let plain = version("1.0.0");
    for other in ["1.0.0+001", "1.0.0+20130313144700", "1.0.0+exp.sha.5114f85"] {
        assert_eq!(
            plain.precedence(&version(other)),
            Ordering::Equal,
            "{other}"
        );
        assert_ne!(plain, version(other), "{other} is written differently");
    }
    assert_eq!(
        version("1.0.0-beta+exp").precedence(&version("1.0.0-beta")),
        Ordering::Equal
    );
}

#[test]
fn the_name_of_a_release_may_carry_the_prefix_v() {
    assert_eq!(Version::parse_tag("v1.2.3").unwrap(), version("1.2.3"));
    assert_eq!(Version::parse_tag("1.2.3").unwrap(), version("1.2.3"));
    assert_eq!(
        Version::parse_tag("v0.2.0-rc.1").unwrap(),
        version("0.2.0-rc.1")
    );
    for text in [
        "vv1.2.3",
        "V1.2.3",
        "v",
        "v 1.2.3",
        "version-1.2.3",
        "release 1.2.3",
        "1.2.3-",
        "latest",
        "v1.2",
    ] {
        assert!(Version::parse_tag(text).is_err(), "{text:?} was accepted");
    }
    // A name longer than 64 bytes is not read at all.
    let long = format!("v1.0.0-{}", "a".repeat(60));
    assert!(Version::parse_tag(&long).is_err());
    assert!(
        Version::parse(&long[1..]).is_ok(),
        "only the name is bounded"
    );
}

#[test]
fn pre_releases_are_recognised() {
    assert!(version("1.0.0-rc.1").is_prerelease());
    assert!(version("0.1.0-dev.0").is_prerelease());
    assert!(!version("1.0.0").is_prerelease());
    assert!(!version("1.0.0+build").is_prerelease());
}

#[test]
fn the_version_of_this_program_is_a_valid_version() {
    let current = Version::current();
    assert_eq!(current.to_string(), CURRENT_VERSION);
    assert_eq!(Version::parse(CURRENT_VERSION).unwrap(), current);
}
