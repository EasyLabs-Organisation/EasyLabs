//! The answer of the server is not trusted. Each way it can be wrong ends in one calm
//! result: never a panic, never a wait without end, never an address of the answer.

mod support;

use easylabs_update::{
    CheckOptions, Coverage, Finding, MAX_BODY_BYTES, MAX_NOTES_CHARS, MAX_TITLE_CHARS, NewRelease,
    RELEASES_ASKED, ReleaseDate, Report, Skipped, UpdateError, Version, check, judge,
};
use serde_json::json;
use support::{MemoryTransport, Reply, list, release, source};

fn version(text: &str) -> Version {
    Version::parse(text).unwrap()
}

fn ask(body: Vec<u8>, current: &str) -> Result<Report, UpdateError> {
    let transport = MemoryTransport::always(body);
    let report = check(
        &source(),
        &transport,
        &version(current),
        &CheckOptions::default(),
    );
    assert_eq!(transport.requests().len(), 1, "exactly one request");
    report
}

fn newer(report: &Report) -> &NewRelease {
    match &report.finding {
        Finding::Newer(release) => release,
        other => panic!("no newer release: {other:?}"),
    }
}

// --- What is found --------------------------------------------------------------------

#[test]
fn a_newer_release_is_found_with_its_title_date_and_notes() {
    let body = list(&[
        release("v0.3.0", "Spring", "## Changes\n- Faster\n- New lesson"),
        release("v0.2.0", "Winter", "Old"),
    ]);
    let report = ask(body, "0.2.0").unwrap();
    assert_eq!(report.current, version("0.2.0"));
    let found = newer(&report);
    assert_eq!(found.version, version("0.3.0"));
    assert_eq!(found.title.as_deref(), Some("Spring"));
    assert_eq!(
        found.date,
        Some(ReleaseDate {
            year: 2026,
            month: 12,
            day: 1
        })
    );
    assert_eq!(found.notes, "## Changes\n- Faster\n- New lesson");
    assert!(!found.notes_cut);
    assert_eq!(report.skipped, Skipped::default());
}

#[test]
fn the_newest_counts_whatever_the_order_of_the_list() {
    let body = list(&[
        release("v1.0.5", "Patch of the old line", ""),
        release("v2.1.0", "Newest", ""),
        release("v2.0.0", "", ""),
        release("1.9.9", "", ""),
    ]);
    let report = ask(body, "1.0.0").unwrap();
    assert_eq!(newer(&report).version, version("2.1.0"));
}

#[test]
fn the_same_version_is_up_to_date() {
    let body = list(&[release("v0.2.0", "", ""), release("v0.1.0", "", "")]);
    let report = ask(body, "0.2.0").unwrap();
    assert_eq!(
        report.finding,
        Finding::UpToDate {
            latest: version("0.2.0")
        }
    );
    // Build identifiers do not make a version newer.
    let body = list(&[release("v0.2.0+build.7", "", "")]);
    assert!(matches!(
        ask(body, "0.2.0").unwrap().finding,
        Finding::UpToDate { .. }
    ));
}

#[test]
fn a_version_newer_than_every_release_is_ahead() {
    let body = list(&[release("v0.1.0", "", "")]);
    assert_eq!(
        ask(body, "0.2.0-dev.0").unwrap().finding,
        Finding::Ahead {
            latest: version("0.1.0")
        }
    );
}

#[test]
fn a_pre_release_of_this_program_is_older_than_its_release() {
    let body = list(&[release("v0.1.0", "First", "")]);
    assert_eq!(
        newer(&ask(body, "0.1.0-dev.0").unwrap()).version,
        version("0.1.0")
    );
}

#[test]
fn an_empty_list_means_nothing_is_published() {
    let report = ask(b"[]".to_vec(), "0.1.0").unwrap();
    assert_eq!(report.finding, Finding::NothingPublished);
    let report = ask(b" \r\n [ ] \n".to_vec(), "0.1.0").unwrap();
    assert_eq!(report.finding, Finding::NothingPublished);
}

// --- What is skipped -------------------------------------------------------------------

#[test]
fn drafts_and_pre_releases_are_skipped_and_counted() {
    let mut draft = release("v9.0.0", "Draft", "");
    draft["draft"] = json!(true);
    let mut flagged = release("v8.0.0", "Flagged", "");
    flagged["prerelease"] = json!(true);
    let body = list(&[
        draft,
        flagged,
        release("v7.0.0-rc.1", "Candidate", ""),
        release("v1.0.0", "Stable", ""),
    ]);
    let report = ask(body.clone(), "0.9.0").unwrap();
    assert_eq!(newer(&report).version, version("1.0.0"));
    assert_eq!(
        report.skipped,
        Skipped {
            drafts: 1,
            prereleases: 2,
            invalid: 0,
        }
    );
    assert_eq!(
        report.coverage,
        Coverage {
            entries: 4,
            may_go_on: false
        }
    );
    // Asked for, pre-releases count; drafts never.
    let transport = MemoryTransport::always(body);
    let options = CheckOptions {
        include_prereleases: true,
        ..CheckOptions::default()
    };
    let report = check(&source(), &transport, &version("0.9.0"), &options).unwrap();
    assert_eq!(newer(&report).version, version("8.0.0"));
    assert_eq!(report.skipped.drafts, 1);
    assert_eq!(report.skipped.prereleases, 0);
}

#[test]
fn names_that_are_not_versions_are_skipped_and_counted() {
    let body = list(&[
        release("latest", "", ""),
        release("v1.2", "", ""),
        release("nightly-2026-12-01", "", ""),
        release("v01.0.0", "", ""),
        release("v99999999999999999999999.0.0", "Huge", ""),
        release("v1.0.0\u{202E}", "", ""),
        release("v0.5.0", "Real", ""),
    ]);
    let report = ask(body, "0.4.0").unwrap();
    assert_eq!(newer(&report).version, version("0.5.0"));
    assert_eq!(report.skipped.invalid, 6);
}

#[test]
fn entries_of_the_wrong_kind_are_skipped_and_counted() {
    let body = serde_json::to_vec(&json!([
        42,
        "v9.0.0",
        null,
        [release("v9.0.0", "", "")],
        { "tag_name": 9 },
        { "tag_name": ["v9.0.0"] },
        { "name": "No tag" },
        { "tag_name": "v9.0.0", "draft": "no" },
        { "tag_name": "v9.0.0", "prerelease": 0 },
        { "tag_name": "v1.0.0", "name": 5, "body": { "text": "x" }, "published_at": true },
    ]))
    .unwrap();
    let report = ask(body, "0.1.0").unwrap();
    let found = newer(&report);
    assert_eq!(found.version, version("1.0.0"));
    assert_eq!(found.title, None);
    assert_eq!(found.notes, "");
    assert_eq!(found.date, None);
    assert_eq!(report.skipped.invalid, 9);
}

#[test]
fn an_entry_that_names_a_field_twice_is_skipped() {
    let body = br#"[{"tag_name":"v1.0.0","tag_name":"v9.0.0"},{"tag_name":"v0.2.0"}]"#.to_vec();
    let report = ask(body, "0.1.0").unwrap();
    assert_eq!(newer(&report).version, version("0.2.0"));
    assert_eq!(report.skipped.invalid, 1);
}

#[test]
fn every_entry_of_the_answer_is_looked_at_and_a_full_answer_says_the_list_may_go_on() {
    let mut releases: Vec<serde_json::Value> = (0..120)
        .map(|index| release(&format!("v0.{index}.0"), "", ""))
        .collect();
    // However far down the answer, the newest counts.
    releases.push(release("v99.0.0", "", ""));
    releases.push(release("v98.0.0", "", ""));
    let report = ask(list(&releases), "0.1.0").unwrap();
    assert_eq!(newer(&report).version, version("99.0.0"));
    assert_eq!(report.skipped, Skipped::default());
    assert_eq!(
        report.coverage,
        Coverage {
            entries: 122,
            may_go_on: true
        }
    );
    // An answer with fewer entries than were asked for is the whole list.
    let short: Vec<serde_json::Value> = (0..RELEASES_ASKED - 1)
        .map(|index| release(&format!("v0.{index}.0"), "", ""))
        .collect();
    assert!(!ask(list(&short), "0.1.0").unwrap().coverage.may_go_on);
    let full: Vec<serde_json::Value> = (0..RELEASES_ASKED)
        .map(|index| release(&format!("v0.{index}.0"), "", ""))
        .collect();
    assert!(ask(list(&full), "0.1.0").unwrap().coverage.may_go_on);
}

#[test]
fn a_list_without_a_version_that_counts_is_not_called_empty() {
    let mut draft = release("v9.0.0", "", "");
    draft["draft"] = json!(true);
    for (entries, counted) in [
        (vec![release("nightly", "", "")], 1),
        (vec![release("v2.0.0-rc.1", "", ""), draft.clone()], 2),
        (
            (0..19)
                .map(|index| release(&format!("v1.1.0-beta.{index}"), "", ""))
                .collect(),
            19,
        ),
    ] {
        let report = ask(list(&entries), "1.0.0").unwrap();
        assert_eq!(report.finding, Finding::NoneThatCounts, "{entries:?}");
        assert_eq!(report.coverage.entries, counted);
    }
    assert_eq!(
        ask(b"[]".to_vec(), "1.0.0").unwrap().finding,
        Finding::NothingPublished
    );
}

#[test]
fn unknown_fields_are_ignored_whatever_they_hold() {
    let body = format!(
        r#"[{{"tag_name":"v1.0.0","huge":1e400,"deep":{},"id":123456789012345678901234567890,"list":[1,2,{{"a":null}}]}}]"#,
        "[".repeat(64) + &"]".repeat(64)
    );
    let report = ask(body.into_bytes(), "0.1.0").unwrap();
    assert_eq!(newer(&report).version, version("1.0.0"));
}

// --- What is shown ---------------------------------------------------------------------

#[test]
fn titles_and_notes_are_cleaned_and_shortened() {
    let title = format!("Spring\u{202E}gnirpS {}", "long ".repeat(100));
    let notes = format!(
        "First\u{0007} line\u{200B}\r\n<b>bold</b> [link](https://elsewhere.example)\n{}",
        "more ".repeat(2000)
    );
    let body = list(&[release("v1.0.0", &title, &notes)]);
    let report = ask(body, "0.1.0").unwrap();
    let found = newer(&report);
    let shown_title = found.title.as_deref().unwrap();
    assert!(shown_title.starts_with("SpringgnirpS long"));
    assert!(shown_title.chars().count() <= MAX_TITLE_CHARS);
    assert!(shown_title.ends_with('…'));
    assert!(
        found
            .notes
            .starts_with("First line\n<b>bold</b> [link](https://elsewhere.example)\nmore more")
    );
    assert!(found.notes.chars().count() <= MAX_NOTES_CHARS);
    assert!(found.notes_cut);
    for hidden in ['\u{202E}', '\u{0007}', '\u{200B}', '\r'] {
        assert!(!shown_title.contains(hidden) && !found.notes.contains(hidden));
    }
}

#[test]
fn an_empty_or_hidden_title_is_no_title() {
    let body = list(&[release("v1.0.0", " \u{202E}\u{200B} ", "")]);
    assert_eq!(newer(&ask(body, "0.1.0").unwrap()).title, None);
}

#[test]
fn only_a_valid_day_is_shown() {
    for (published, expected) in [
        (json!("2026-12-01T10:30:00Z"), Some((2026, 12, 1))),
        (json!("2027-02-28T00:00:00Z"), Some((2027, 2, 28))),
        (json!("2026-13-01T10:30:00Z"), None),
        (json!("2026-00-10T10:30:00Z"), None),
        (json!("2026-12-32T10:30:00Z"), None),
        (json!("26-12-01"), None),
        (json!("2026-12-01"), None),
        (json!("yesterday"), None),
        (json!(1_733_000_000), None),
        (json!(null), None),
    ] {
        let mut entry = release("v1.0.0", "", "");
        entry["published_at"] = published.clone();
        let report = ask(list(&[entry]), "0.1.0").unwrap();
        let date = newer(&report)
            .date
            .map(|day| (day.year, day.month, day.day));
        assert_eq!(date, expected, "{published}");
    }
}

#[test]
fn no_address_of_the_answer_is_ever_used() {
    for evil in [
        "https://evil.example/download",
        "javascript:alert(1)",
        "file:///C:/Windows/System32/calc.exe",
        "https://releases.example@evil.example/",
        "https://releases.example/easylabs-team/easylabs/releases/tag/v2.0.0\u{202E}exe.",
    ] {
        let mut entry = release("v2.0.0", "Two", "");
        entry["html_url"] = json!(evil);
        entry["url"] = json!(evil);
        entry["assets"][0]["browser_download_url"] = json!(evil);
        let report = ask(list(&[entry]), "1.0.0").unwrap();
        assert_eq!(
            newer(&report).page,
            "https://releases.example/easylabs-team/easylabs/releases/tag/v2.0.0",
            "{evil}"
        );
    }
}

#[test]
fn the_page_keeps_the_name_of_the_release_as_published() {
    let body = list(&[release("1.4.0", "", "")]);
    assert_eq!(
        newer(&ask(body, "1.0.0").unwrap()).page,
        "https://releases.example/easylabs-team/easylabs/releases/tag/1.4.0"
    );
}

// --- What fails ------------------------------------------------------------------------

#[test]
fn broken_json_is_unreadable() {
    for body in [
        &b"[{\"tag_name\": \"v1.0.0\""[..],
        b"",
        b"   ",
        b"[1,]",
        b"\xff\xfe[]",
        b"[\"\xc3\x28\"]",
        b"<html><body>Rate limit</body></html>",
        b"[{\"tag_name\": \"v1.0.0\", \"name\": 1e400}]",
        b"[] trailing",
    ] {
        assert!(
            matches!(
                ask(body.to_vec(), "0.1.0"),
                Err(UpdateError::Unreadable { .. })
            ),
            "{:?}: {:?}",
            String::from_utf8_lossy(body),
            ask(body.to_vec(), "0.1.0")
        );
    }
}

#[test]
fn json_that_is_not_a_list_has_the_wrong_shape() {
    for body in [
        &br#"{"message":"Not Found","documentation_url":"https://docs.example"}"#[..],
        b"\"v1.0.0\"",
        b"42",
        b"null",
        b"true",
    ] {
        assert_eq!(
            ask(body.to_vec(), "0.1.0"),
            Err(UpdateError::WrongShape),
            "{}",
            String::from_utf8_lossy(body)
        );
    }
}

/// Every release lists its files, and its notes can be long: a full answer stays readable even if
/// each release brings much more than one of EasyLabs does.
#[test]
fn a_full_answer_with_long_notes_is_within_the_bound() {
    let notes = "x".repeat(100_000);
    let entries: Vec<serde_json::Value> = (0..RELEASES_ASKED)
        .map(|patch| release(&format!("v0.0.{patch}"), "", &notes))
        .chain([release("v2.0.0", "", &notes)])
        .collect();
    let report = ask(list(&entries), "1.0.0").unwrap();
    assert!(matches!(report.finding, Finding::Newer(_)), "{report:?}");
}

#[test]
fn an_answer_larger_than_the_bound_is_refused() {
    let limit = usize::try_from(MAX_BODY_BYTES).unwrap();
    let mut body = b"[".to_vec();
    body.extend(std::iter::repeat_n(b' ', limit));
    body.push(b']');
    let expected = Err(UpdateError::TooLarge {
        limit_kib: MAX_BODY_BYTES / 1024,
    });
    assert_eq!(ask(body.clone(), "0.1.0"), expected);
    // Also when the server announces less than it sends, or announces too much.
    let transport = MemoryTransport::new(move |_, _| Reply::Announced(200, body.clone(), 10));
    let options = CheckOptions::default();
    assert_eq!(
        check(&source(), &transport, &version("0.1.0"), &options),
        expected
    );
    let transport = MemoryTransport::new(|_, _| Reply::Announced(200, b"[]".to_vec(), u64::MAX));
    assert_eq!(
        check(&source(), &transport, &version("0.1.0"), &options),
        expected
    );
    // Exactly at the bound is fine.
    let mut body = b"[".to_vec();
    body.extend(std::iter::repeat_n(b' ', limit - 2));
    body.push(b']');
    assert_eq!(body.len(), limit);
    assert_eq!(
        ask(body, "0.1.0").unwrap().finding,
        Finding::NothingPublished
    );
}

fn status(code: u16) -> Result<Report, UpdateError> {
    let transport = MemoryTransport::new(move |_, _| {
        Reply::Status(code, br#"{"message":"API rate limit exceeded"}"#.to_vec())
    });
    check(
        &source(),
        &transport,
        &version("0.1.0"),
        &CheckOptions::default(),
    )
}

#[test]
fn each_status_has_its_own_calm_message() {
    assert_eq!(status(403), Err(UpdateError::Busy { status: 403 }));
    assert_eq!(status(429), Err(UpdateError::Busy { status: 429 }));
    assert_eq!(status(404), Err(UpdateError::NotFound { status: 404 }));
    assert_eq!(status(410), Err(UpdateError::NotFound { status: 410 }));
    for code in [500, 502, 503, 504, 599] {
        assert_eq!(
            status(code),
            Err(UpdateError::ServerTrouble { status: code })
        );
    }
    for code in [100, 201, 204, 206, 300, 304, 400, 401, 418, 451, 600, 999] {
        assert_eq!(
            status(code),
            Err(UpdateError::UnexpectedStatus { status: code }),
            "{code}"
        );
    }
}

#[test]
fn an_answer_that_breaks_off_or_stalls_is_a_calm_failure() {
    let options = CheckOptions::default();
    let transport = MemoryTransport::new(|_, _| {
        Reply::Breaks(b"[{\"tag_".to_vec(), std::io::ErrorKind::ConnectionReset)
    });
    assert!(matches!(
        check(&source(), &transport, &version("0.1.0"), &options),
        Err(UpdateError::BrokenOff { .. })
    ));
    let transport =
        MemoryTransport::new(|_, _| Reply::Breaks(b"[".to_vec(), std::io::ErrorKind::TimedOut));
    assert_eq!(
        check(&source(), &transport, &version("0.1.0"), &options),
        Err(UpdateError::TimedOut)
    );
}

// --- Redirects -------------------------------------------------------------------------

fn redirected(locations: Vec<&'static str>, last: Reply) -> (Result<Report, UpdateError>, usize) {
    let last = std::sync::Mutex::new(Some(last));
    let transport = MemoryTransport::new(move |_, index| match locations.get(index) {
        Some(location) => Reply::Redirect(301, (*location).to_owned()),
        None => last
            .lock()
            .unwrap()
            .take()
            .unwrap_or(Reply::Status(500, Vec::new())),
    });
    let report = check(
        &source(),
        &transport,
        &version("0.1.0"),
        &CheckOptions::default(),
    );
    (report, transport.requests().len())
}

#[test]
fn a_redirect_on_the_same_host_over_https_is_followed() {
    let body = list(&[release("v0.2.0", "", "")]);
    let (report, requests) = redirected(
        vec!["https://api.releases.example/repositories/123/releases?per_page=50"],
        Reply::ok(body.clone()),
    );
    assert_eq!(newer(&report.unwrap()).version, version("0.2.0"));
    assert_eq!(requests, 2);
    let (report, _) = redirected(vec!["/repositories/123/releases"], Reply::ok(body));
    assert!(report.is_ok());
}

#[test]
fn a_redirect_to_another_host_is_not_followed() {
    let (report, requests) = redirected(
        vec!["https://evil.example/releases"],
        Reply::ok(list(&[release("v9.0.0", "", "")])),
    );
    assert_eq!(
        report,
        Err(UpdateError::RedirectElsewhere {
            host: "evil.example".to_owned()
        })
    );
    assert_eq!(requests, 1, "the other host was never asked");
    // A host that merely ends like the real one is another host.
    let (report, _) = redirected(
        vec!["https://xapi.releases.example/x"],
        Reply::ok(b"[]".to_vec()),
    );
    assert!(matches!(report, Err(UpdateError::RedirectElsewhere { .. })));
}

#[test]
fn a_redirect_to_plain_http_is_not_followed() {
    for location in [
        "http://api.releases.example/repos/easylabs-team/easylabs/releases",
        "HTTP://api.releases.example/x",
    ] {
        let (report, requests) = redirected(vec![location], Reply::ok(b"[]".to_vec()));
        assert_eq!(report, Err(UpdateError::RedirectNotHttps), "{location}");
        assert_eq!(requests, 1);
    }
}

#[test]
fn a_redirect_to_a_strange_address_is_not_followed() {
    for location in [
        "//evil.example/x",
        "ftp://api.releases.example/x",
        "https://user@api.releases.example/x",
        "https://api.releases.example:444/x",
        "javascript:alert(1)",
        "relative/path",
        "/path with space",
    ] {
        let (report, requests) = redirected(vec![location], Reply::ok(b"[]".to_vec()));
        assert!(
            matches!(report, Err(UpdateError::RedirectRefused { .. })),
            "{location}: {report:?}"
        );
        assert_eq!(requests, 1);
    }
    // A redirect without an address.
    let transport = MemoryTransport::new(|_, _| Reply::Status(302, Vec::new()));
    assert!(matches!(
        check(
            &source(),
            &transport,
            &version("0.1.0"),
            &CheckOptions::default()
        ),
        Err(UpdateError::RedirectRefused { .. })
    ));
}

#[test]
fn redirects_in_a_circle_end_after_the_bound() {
    let transport = MemoryTransport::new(|_, _| {
        Reply::Redirect(
            307,
            "https://api.releases.example/repos/easylabs-team/easylabs/releases".to_owned(),
        )
    });
    let report = check(
        &source(),
        &transport,
        &version("0.1.0"),
        &CheckOptions::default(),
    );
    assert_eq!(report, Err(UpdateError::TooManyRedirects { limit: 3 }));
    assert_eq!(transport.requests().len(), 4);
}

// --- Without the network ----------------------------------------------------------------

#[test]
fn judging_an_answer_sends_nothing() {
    let report = judge(
        &list(&[release("v1.0.0", "One", "Notes")]),
        &source(),
        &version("0.9.0"),
        &CheckOptions::default(),
    )
    .unwrap();
    assert_eq!(newer(&report).version, version("1.0.0"));
}

#[test]
fn the_request_asks_the_list_with_its_page_size_and_nothing_else() {
    let transport = MemoryTransport::always(b"[]".to_vec());
    check(
        &source(),
        &transport,
        &version("0.1.0"),
        &CheckOptions::default(),
    )
    .unwrap();
    let requests = transport.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].url.to_string(),
        "https://api.releases.example/repos/easylabs-team/easylabs/releases?per_page=50"
    );
    assert_eq!(requests[0].range_from, None);
}

#[test]
fn a_server_that_trickles_is_stopped_by_the_bound_of_the_whole_check() {
    // 200 bytes, one every 10 ms: about two seconds, never silent long enough for the bound
    // of a single wait.
    let mut body = b"[".to_vec();
    body.extend(std::iter::repeat_n(b' ', 198));
    body.push(b']');
    let transport = MemoryTransport::new(move |_, _| {
        Reply::Trickles(body.clone(), std::time::Duration::from_millis(10))
    });
    let options = CheckOptions {
        whole_time: std::time::Duration::from_millis(200),
        ..CheckOptions::default()
    };
    assert_eq!(
        check(&source(), &transport, &version("0.1.0"), &options),
        Err(UpdateError::TimedOut)
    );
}

#[test]
fn the_whole_check_has_a_bound_unless_asked_otherwise() {
    let bound = CheckOptions::default().whole_time;
    assert!(bound > std::time::Duration::ZERO);
    assert!(bound <= std::time::Duration::from_secs(120));
}

#[test]
fn a_bound_too_large_for_the_clock_is_no_crash() {
    let transport = MemoryTransport::always(list(&[release("v1.0.0", "", "")]));
    let options = CheckOptions {
        whole_time: std::time::Duration::MAX,
        ..CheckOptions::default()
    };
    let report = check(&source(), &transport, &version("0.1.0"), &options).unwrap();
    assert_eq!(newer(&report).version, version("1.0.0"));
}
