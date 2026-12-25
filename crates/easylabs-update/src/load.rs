//! Loading a release: first the small signed text beside its package, then, only with that
//! text, the package itself.
//!
//! Both come from the pages of the project, at an address built from [`crate::RELEASES_URL`]
//! and the version. Such a request may be sent on to the hosts GitHub keeps the files of its
//! releases on, and to no other. A package has the size and the checksum the signed text
//! names, or nothing of it stays on the disk; the next load begins anew.

use crate::{
    Clock, InstallError, MAX_STATEMENT_BYTES, ReleaseSource, Signatures, Statement, System,
    UpdateError, Version, WHOLE_TIME,
    check::{Wanted, found, read_whole},
};
use easylabs_components::{
    CancelSignal,
    library::{HttpsSettings, HttpsTransport, Transport},
};
use easylabs_ir::{
    StreamError, VerifiedFile, VerifyError, WriteLimits, WriteOptions, verify_file, write_atomic_by,
};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read, Write},
    path::Path,
    time::Duration,
};

/// The largest package that is loaded, in bytes.
pub const MAX_PACKAGE_BYTES: u64 = 512 * 1024 * 1024;

/// The longest loading a package may take, on a slow line, too. A silence ends it much sooner
/// (see [`package_settings`]).
pub const PACKAGE_TIME: Duration = Duration::from_secs(2 * 60 * 60);

/// How many bytes of a package are taken at a time.
const BLOCK_BYTES: usize = 64 * 1024;

/// The bounds of the transport of a package: every wait has a limit, and nothing is read
/// beyond [`MAX_PACKAGE_BYTES`].
pub fn package_settings() -> HttpsSettings {
    HttpsSettings {
        connect_timeout: Duration::from_secs(15),
        answer_timeout: Duration::from_secs(30),
        stall_timeout: Duration::from_secs(30),
        max_body_bytes: MAX_PACKAGE_BYTES + 1,
    }
}

/// The transport of the program for the files of a release: HTTPS only, certificates checked
/// by the system, with [`package_settings`].
pub fn package_transport() -> HttpsTransport {
    HttpsTransport::new(package_settings())
}

/// The releases of a project, for as long as they are wanted.
#[derive(Clone, Copy)]
pub struct Releases<'a> {
    /// Where they are.
    pub source: &'a ReleaseSource,
    /// What sends the requests; [`package_transport`] in the program.
    pub transport: &'a dyn Transport,
    /// The clock their bounds go by.
    pub clock: &'a dyn Clock,
    /// Ends a load before its next request, and before the next bytes it takes.
    pub stop: &'a CancelSignal,
}

impl Releases<'_> {
    /// What the release `asked` says about its package for `system`, if `signatures` says that
    /// it is ours. Sends one request, plus one for each redirect it follows.
    ///
    /// # Errors
    ///
    /// [`InstallError::NotOurs`] for a release without a signed text, or with one that is not
    /// ours; [`InstallError::OtherRelease`] for a text of ours that is not about `asked`, not
    /// for `system` or not newer than `current`; [`InstallError::NewerForm`], and
    /// [`InstallError::Net`].
    pub fn statement(
        &self,
        asked: &Version,
        current: &Version,
        system: &System,
        signatures: &dyn Signatures,
    ) -> Result<Statement, InstallError> {
        let wanted = Wanted::within(WHOLE_TIME, self.clock, self.stop);
        let url = self.source.file_url(asked, &system.statement_name(asked))?;
        let allowed = |host: &str| self.source.may_send_files(host);
        let file = found(url, &allowed, self.transport, &wanted)
            .and_then(|response| read_whole(response, MAX_STATEMENT_BYTES as u64, &wanted));
        wanted.still()?;
        let file = file.map_err(|error| match error {
            // Nothing there, or no such text: nobody signed this release.
            UpdateError::NotFound { .. } | UpdateError::TooLarge { .. } => InstallError::NotOurs,
            error => error.into(),
        })?;
        let statement = Statement::read(&file, signatures)?;
        statement.fits(asked, current, system)?;
        Ok(statement)
    }

    /// Loads the package `statement` was signed for to the file `to`, whose folder has to
    /// exist, and opens it as the file that was signed; an older file at `to` is replaced.
    /// `told` gets the bytes loaded so far and those of the whole package.
    ///
    /// # Errors
    ///
    /// [`InstallError::OtherFile`] if what arrives is not that package,
    /// [`InstallError::Damaged`] if it is larger than [`MAX_PACKAGE_BYTES`],
    /// [`InstallError::Disk`], and [`InstallError::Net`]. Nothing of what arrived stays then.
    pub fn package(
        &self,
        statement: &Statement,
        system: &System,
        to: &Path,
        told: &mut dyn FnMut(u64, u64),
    ) -> Result<VerifiedFile, InstallError> {
        if statement.bytes > MAX_PACKAGE_BYTES {
            return Err(InstallError::damaged(format!(
                "it has more than {MAX_PACKAGE_BYTES} bytes"
            )));
        }
        let wanted = Wanted::within(PACKAGE_TIME, self.clock, self.stop);
        let url = self
            .source
            .file_url(&statement.version, &system.package_name(&statement.version))?;
        let allowed = |host: &str| self.source.may_send_files(host);
        let response = found(url, &allowed, self.transport, &wanted)?;
        if response
            .content_length
            .is_some_and(|length| length != statement.bytes)
        {
            return Err(InstallError::OtherFile);
        }
        let mut body = response.body;
        let mut why = None;
        let replace = WriteOptions { overwrite: true };
        let limits = WriteLimits::new(statement.bytes);
        let written = write_atomic_by(to, replace, &limits, |file| {
            copy(&mut body, file, statement, &wanted, told).map_err(|ended| match ended {
                Ended::Disk(error) => StreamError::Write(error),
                Ended::Load(error) => {
                    why = Some(error);
                    StreamError::Source(io::Error::other("the load ended early"))
                }
            })
        });
        if let Some(error) = why {
            return Err(error);
        }
        written.map_err(InstallError::disk)?;
        let checked = verify_file(
            to,
            &statement.sha256,
            Some(statement.bytes),
            MAX_PACKAGE_BYTES,
        );
        wanted.still()?;
        checked.map_err(|error| match error {
            // Somebody changed it since it was written.
            VerifyError::SizeMismatch { .. } | VerifyError::ChecksumMismatch { .. } => {
                InstallError::OtherFile
            }
            error => InstallError::disk(error),
        })
    }
}

/// Why a package was not copied to its end.
enum Ended {
    /// It is not wanted any more, broke off or is not the signed one.
    Load(InstallError),
    /// It could not be written.
    Disk(io::Error),
}

/// Copies `body` to `file` and fails unless it is the package `statement` was signed for.
fn copy(
    body: &mut dyn Read,
    file: &mut dyn Write,
    statement: &Statement,
    wanted: &Wanted<'_>,
    told: &mut dyn FnMut(u64, u64),
) -> Result<(), Ended> {
    let mut hasher = Sha256::new();
    let mut block = vec![0; BLOCK_BYTES];
    let mut done = 0;
    told(done, statement.bytes);
    loop {
        let count = wanted
            .read(body, &mut block)
            .map_err(|error| Ended::Load(error.into()))?;
        done += count as u64;
        if count == 0 || done > statement.bytes {
            break;
        }
        hasher.update(&block[..count]);
        file.write_all(&block[..count]).map_err(Ended::Disk)?;
        told(done, statement.bytes);
    }
    let sha256 = format!("{:x}", hasher.finalize());
    if done == statement.bytes && sha256 == statement.sha256 {
        Ok(())
    } else {
        Err(Ended::Load(InstallError::OtherFile))
    }
}
