//! Where the list of releases is asked for, and where their pages and files are.
//!
//! All of it comes from one constant, [`RELEASES_URL`]. The download page and the files of a
//! release are built from it and from the checked version; no address of an answer is ever
//! used, so an answer cannot send the person anywhere else.

use crate::{RELEASES_ASKED, UpdateError, Version};
use easylabs_components::library::HttpsUrl;

/// The address of the list of releases of the public project, in the form of the public
/// releases interface of GitHub: `https://api.<site>/repos/<owner>/<name>/releases`.
///
/// The download page of a release is then `https://<site>/<owner>/<name>/releases/tag/<name
/// of the release>`.
///
/// A host under `.invalid`, a name that never resolves, stands for an address that is not set
/// up: every check then ends with [`UpdateError::NotSetUp`] before anything is sent.
// One line whatever its length, so that another address changes this line and nothing else.
#[rustfmt::skip]
pub const RELEASES_URL: &str = "https://api.github.com/repos/EasyLabs-Organisation/EasyLabs/releases";

/// The hosts GitHub keeps the files of its releases on: every name that ends like this.
const FILE_HOSTS: &str = ".githubusercontent.com";

/// The longest owner or name of a project, in bytes.
const MAX_SEGMENT_BYTES: usize = 100;

/// The checked address of a list of releases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseSource {
    api: HttpsUrl,
    site: String,
    owner: String,
    name: String,
}

impl ReleaseSource {
    /// The list of releases of this program, from [`RELEASES_URL`].
    pub fn project() -> Result<Self, UpdateError> {
        Self::parse(RELEASES_URL)
    }

    /// Reads `address`, which must have the form of [`RELEASES_URL`]. A host under
    /// `.invalid` means the address is not set up yet.
    pub fn parse(address: &str) -> Result<Self, UpdateError> {
        let invalid = |reason: &str| UpdateError::SourceInvalid {
            reason: reason.to_owned(),
        };
        let api = HttpsUrl::parse(address).map_err(|reason| invalid(&reason))?;
        if api.host() == "invalid" || api.host().ends_with(".invalid") {
            return Err(UpdateError::NotSetUp);
        }
        let Some(site) = api
            .host()
            .strip_prefix("api.")
            .filter(|site| site.contains('.'))
        else {
            return Err(invalid(
                "the host must be \"api.\" followed by the host of the project pages",
            ));
        };
        let segments: Vec<&str> = api.path().split('/').collect();
        let ["", "repos", owner, name, "releases"] = segments[..] else {
            return Err(invalid(
                "the path must be /repos/<owner>/<name>/releases, without a query",
            ));
        };
        for segment in [owner, name] {
            let allowed =
                |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.');
            if segment.is_empty()
                || segment.len() > MAX_SEGMENT_BYTES
                || segment.starts_with('.')
                || !segment.bytes().all(allowed)
            {
                return Err(invalid(
                    "the owner and the name are made of ASCII letters, digits, -, _ and .",
                ));
            }
        }
        Ok(Self {
            site: site.to_owned(),
            owner: owner.to_owned(),
            name: name.to_owned(),
            api,
        })
    }

    /// The host that is asked, for the person to see.
    pub fn host(&self) -> &str {
        self.api.host()
    }

    /// The host of the pages and the files of the releases, for the person to see.
    pub fn site(&self) -> &str {
        &self.site
    }

    /// The address that is asked: the list with the number of releases per page.
    pub fn request_url(&self) -> HttpsUrl {
        let address = format!("{}?per_page={RELEASES_ASKED}", self.api);
        // The parts were checked when the source was read; the query adds only ASCII.
        HttpsUrl::parse(&address).unwrap_or_else(|_| self.api.clone())
    }

    /// The page of the releases of the project, newest first. It holds nothing an answer
    /// said, so it is the one page a program may open for the person.
    pub fn releases_page(&self) -> String {
        format!(
            "https://{}/{}/{}/releases",
            self.site, self.owner, self.name
        )
    }

    /// The address of the file `name` of the release `version`.
    pub(crate) fn file_url(&self, version: &Version, name: &str) -> Result<HttpsUrl, UpdateError> {
        let address = format!(
            "https://{}/{}/{}/releases/download/v{version}/{name}",
            self.site, self.owner, self.name
        );
        HttpsUrl::parse(&address).map_err(|reason| UpdateError::SourceInvalid { reason })
    }

    /// Whether a file of a release may come from `host`: from the pages of the project, or
    /// from where GitHub sends such a request on to.
    pub(crate) fn may_send_files(&self, host: &str) -> bool {
        host == self.site || host.ends_with(FILE_HOSTS)
    }

    /// The download page of the release named `tag`, a name that [`crate::Version::parse_tag`]
    /// accepted (so it holds only ASCII letters, digits, `.`, `-` and `+`).
    pub(crate) fn release_page(&self, tag: &str) -> String {
        format!(
            "https://{}/{}/{}/releases/tag/{tag}",
            self.site, self.owner, self.name
        )
    }
}
