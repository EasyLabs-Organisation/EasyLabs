//! The address of the list of releases: while it is not set up nothing is sent; once set, it
//! names the list and, with the checked name of a release, its download page. What holds for
//! either kind of address is tested with addresses of the tests, so it is tested whichever
//! kind the program ships with.

mod support;

use easylabs_update::{
    CheckOptions, Finding, RELEASES_URL, ReleaseSource, Report, UpdateError, Version, check,
};
use support::{ADDRESS, MemoryTransport, NOT_SET_UP, list, release, source};

/// Checks for updates with the outcome of reading an address, as the program does it: the
/// answer, and the addresses that were asked. The transport would answer every question with
/// one release, version 999.0.0.
fn checked(
    source: Result<ReleaseSource, UpdateError>,
) -> (Result<Report, UpdateError>, Vec<String>) {
    let transport = MemoryTransport::always(list(&[release("v999.0.0", "Far ahead", "")]));
    let outcome = source.and_then(|source| {
        check(
            &source,
            &transport,
            &Version::current(),
            &CheckOptions::default(),
        )
    });
    let asked = transport
        .requests()
        .iter()
        .map(|request| request.url.to_string())
        .collect();
    (outcome, asked)
}

#[test]
fn an_address_that_is_not_set_up_sends_nothing() {
    let (outcome, asked) = checked(ReleaseSource::parse(NOT_SET_UP));
    assert_eq!(outcome, Err(UpdateError::NotSetUp));
    assert!(asked.is_empty(), "nothing was sent: {asked:?}");
}

/// The address the program ships with is one of two things. In a source tree without a public
/// project it is not set up, and a check asks nobody. In a published one it is the list of
/// that project on GitHub, a check asks exactly that list, and the download page lies in the
/// same project.
#[test]
fn the_shipped_address_is_not_set_up_or_the_list_of_a_project_on_github() {
    let (outcome, asked) = checked(ReleaseSource::project());
    if RELEASES_URL.contains(".invalid/") {
        assert_eq!(outcome, Err(UpdateError::NotSetUp));
        assert!(asked.is_empty(), "nothing was sent: {asked:?}");
        return;
    }
    let path = RELEASES_URL
        .strip_prefix("https://api.github.com/repos/")
        .expect("a list of releases on GitHub");
    assert_eq!(asked, [format!("{RELEASES_URL}?per_page=50")]);
    let report = outcome.expect("the shipped address can be used");
    let Finding::Newer(newer) = report.finding else {
        panic!("{:?}", report.finding);
    };
    let page = format!("https://github.com/{path}/tag/v999.0.0");
    assert_eq!(newer.page, page);
}

#[test]
fn any_host_under_invalid_counts_as_not_set_up() {
    for address in [
        NOT_SET_UP,
        "https://api.something.invalid/repos/a/b/releases",
        "https://api.SOMETHING.INVALID/repos/a/b/releases",
    ] {
        assert_eq!(
            ReleaseSource::parse(address),
            Err(UpdateError::NotSetUp),
            "{address}"
        );
    }
}

#[test]
fn an_address_of_the_wrong_form_is_refused() {
    for address in [
        "http://api.releases.example/repos/a/b/releases",
        "https://releases.example/repos/a/b/releases",
        "https://api.releases.example/repos/a/releases",
        "https://api.releases.example/repos/a/b/c/releases",
        "https://api.releases.example/repos/a/b/tags",
        "https://api.releases.example/a/b/releases",
        "https://api.releases.example/repos/a/b/releases?page=2",
        "https://api.releases.example/repos/a/b/releases/",
        "https://api.releases.example/repos/../b/releases",
        "https://api.releases.example/repos/a%2F/b/releases",
        "https://user@api.releases.example/repos/a/b/releases",
        "https://api.releases.example:8443/repos/a/b/releases",
        "https://api.releases.example/repos//b/releases",
        "",
    ] {
        assert!(
            matches!(
                ReleaseSource::parse(address),
                Err(UpdateError::SourceInvalid { .. })
            ),
            "{address:?} was accepted: {:?}",
            ReleaseSource::parse(address)
        );
    }
}

/// The person reads this host before they agree to load a program from it.
#[test]
fn the_files_of_a_release_come_from_the_host_of_its_pages() {
    let address = "https://api.github.com/repos/some-owner/easylabs/releases";
    let github = ReleaseSource::parse(address).unwrap();
    assert_eq!(github.site(), "github.com");
    assert!(github.releases_page().starts_with("https://github.com/"));
}

#[test]
fn a_set_address_names_the_list_with_its_page_size() {
    let source = source();
    assert_eq!(source.host(), "api.releases.example");
    assert_eq!(
        source.request_url().to_string(),
        format!("{ADDRESS}?per_page=50")
    );
    let github =
        ReleaseSource::parse("https://api.github.com/repos/some-owner/easy.labs_2/releases")
            .unwrap();
    assert_eq!(github.host(), "api.github.com");
}

#[test]
fn the_page_of_the_releases_is_fixed_by_the_address() {
    assert_eq!(
        source().releases_page(),
        "https://releases.example/easylabs-team/easylabs/releases"
    );
}

#[test]
fn the_download_page_is_built_from_the_constant_and_the_checked_name() {
    let body = list(&[release("v2.0.0", "Two", "")]);
    let transport = MemoryTransport::always(body);
    let report = check(
        &source(),
        &transport,
        &Version::parse("1.0.0").unwrap(),
        &CheckOptions::default(),
    )
    .unwrap();
    let Finding::Newer(newer) = report.finding else {
        panic!("{:?}", report.finding);
    };
    assert_eq!(
        newer.page,
        "https://releases.example/easylabs-team/easylabs/releases/tag/v2.0.0"
    );
}
