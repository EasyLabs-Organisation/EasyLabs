//! Asks GitHub itself, the way EasyLabs looks for an update: for the releases of a project, and for
//! a file of one of them, which lies on another host that GitHub sends the request on to.
//!
//! The tests of this crate talk to a server on this computer. Only the real way shows whether the
//! certificates of a system are found, above all with the OpenSSL that the programs for Linux bring
//! along, and whether GitHub still answers as EasyLabs expects.
//!
//! This program talks to the internet. Nothing else in the workspace runs it; start it by hand, for
//! example with a small file of a release of GitHub itself:
//!
//! ```text
//! cargo run --locked -p easylabs-update --example ask_github -- <owner>/<project> <release> <file>
//! cargo run --locked -p easylabs-update --example ask_github -- cli/cli v2.65.0 gh_2.65.0_checksums.txt
//! ```
//!
//! Exit code 0: both came, as an update needs them. 1: one did not, or the call was wrong.

use easylabs_components::library::{HttpsUrl, get_following};
use easylabs_update::{
    CheckOptions, Finding, MAX_REDIRECTS, ReleaseSource, Version, check, https_transport,
    package_transport,
};
use std::{io, process::ExitCode};

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [project, release, file] = arguments.as_slice() else {
        eprintln!("usage: ask_github <owner>/<project> <release> <file>");
        return ExitCode::FAILURE;
    };
    match ask(project, release, file) {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("ask_github: {reason}");
            ExitCode::FAILURE
        }
    }
}

/// Asks for the releases of `project` and loads `file` of its release `release`.
fn ask(project: &str, release: &str, file: &str) -> Result<(), String> {
    let list = format!("https://api.github.com/repos/{project}/releases");
    let source = ReleaseSource::parse(&list).map_err(|error| error.to_string())?;
    // No release is older, so the newest one is always a newer one.
    let oldest = Version::parse("0.0.0").map_err(|error| error.to_string())?;
    let options = CheckOptions::default();
    let report = check(&source, &https_transport(), &oldest, &options)
        .map_err(|error| format!("{} {error}", error.code()))?;
    let Finding::Newer(newest) = report.finding else {
        return Err(format!("{list} names no release that counts"));
    };
    println!("The newest release of {project} is {}.", newest.version);

    let address = format!("{}/download/{release}/{file}", source.releases_page());
    let url = HttpsUrl::parse(&address).map_err(|reason| format!("{address}: {reason}"))?;
    // The hosts the files of a release may come from.
    let hosts = [
        source.site().to_owned(),
        "*.githubusercontent.com".to_owned(),
    ];
    let mut response = get_following(&package_transport(), &hosts, url, None, MAX_REDIRECTS)
        .map_err(|error| format!("{} {error}", error.code()))?;
    if response.status != 200 {
        return Err(format!("{address} was answered with {}", response.status));
    }
    let bytes = io::copy(&mut response.body, &mut io::sink())
        .map_err(|error| format!("{address} broke off: {error}"))?;
    if response.content_length.is_some_and(|said| said != bytes) {
        return Err(format!("{address} came with {bytes} bytes, not whole"));
    }
    println!("{file} of {release} came whole, {bytes} bytes.");
    Ok(())
}
