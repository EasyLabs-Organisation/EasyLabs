//! Releases of this computer in the place of the published ones: for a walk through an update
//! with two whole packages, before anybody else meets it (`tools/package/try-update.ps1` and
//! `tools/package/try-update.sh`).
//!
//! Only a build with the feature `local-releases-for-tests` has this, and a build without debug
//! assertions, as every release is one, refuses that feature. In every other program the source
//! alone says where releases come from and whose signature counts.
//!
//! The variable [`VARIABLE`] names the port of a server on 127.0.0.1 that answers for the hosts
//! of the releases, and the public key that signs them: `<port> <128 hex digits>`. With the path
//! of a file after them, the window goes the way to the newer version by itself and writes to
//! that file what it presses and what it has to say ([`Clicks`]).

use crate::clicks::Clicks;
use easylabs_components::library::HttpsTransport;
use easylabs_gui::{SelfUpdate, Services, UpdateNetwork};
use easylabs_ir::{WriteOptions, write_atomic};
use easylabs_update::{Keys, ReleaseSource, ThisMachine, https_settings, package_settings};
use std::path::PathBuf;
use std::sync::Arc;

/// The scripts that make packages know a program with this module by the name of the variable.
const VARIABLE: &str = "EASYLABS_LOCAL_RELEASES";

/// The address of the list. Its host is a name of the examples, which nobody can own.
const ADDRESS: &str = "https://api.releases.example/repos/easylabs-team/easylabs/releases";

/// What the variable names.
struct Named {
    port: u16,
    keys: Keys,
    /// Where the window writes what it does by itself; `None` where a person does it.
    told: Option<PathBuf>,
}

/// What the variable names; `None` if it does not name both the port and the key.
fn named() -> Option<Named> {
    let named = std::env::var(VARIABLE).ok()?;
    let mut parts = named.splitn(3, ' ');
    Some(Named {
        port: parts.next()?.parse().ok()?,
        keys: Keys::of([parts.next()?]).ok()?,
        told: parts.next().map(PathBuf::from),
    })
}

/// `services` that ask this computer for the list of releases.
pub fn listed(services: Services) -> Services {
    let Some(named) = named() else {
        return services;
    };
    let transport = HttpsTransport::loopback_for_tests(https_settings(), named.port);
    services.with_update_network(UpdateNetwork {
        transport: Arc::new(transport),
        source: ReleaseSource::parse(ADDRESS),
    })
}

/// `update` that takes the files of a release from this computer, signed with the key named.
pub fn signed(update: SelfUpdate) -> SelfUpdate {
    let Some(named) = named() else {
        return update;
    };
    let files = HttpsTransport::loopback_for_tests(package_settings(), named.port);
    update.with(Arc::new(named.keys), Arc::new(files), Arc::new(ThisMachine))
}

/// Has the window of `ctx` go the way to the newer version by itself, if the variable says so.
pub fn by_itself(ctx: &egui::Context) {
    let Some(file) = named().and_then(|named| named.told) else {
        return;
    };
    // The whole of it each time, so that whoever reads it never finds half a line.
    let mut told = String::new();
    ctx.add_plugin(Clicks::new(move |line| {
        told.push_str(line);
        told.push('\n');
        let options = WriteOptions { overwrite: true };
        if let Err(error) = write_atomic(&file, told.as_bytes(), options) {
            eprintln!("{line} ({error})");
        }
    }));
}
