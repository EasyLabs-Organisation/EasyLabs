//! The systems whose packages EasyLabs can put in its own place, and the names in them.

use crate::{LIST_FILE, Version};

/// The worker for other machines, where a package brings it beside the programs.
const MACHINE_WORKER: &str = "remote/linux-x86_64/easylabs-worker";

/// The program with the window of a Mac.
const MAC_WINDOW: &str = "Contents/MacOS/easylabs-gui";

/// What kind of file the package of a system is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PackageKind {
    /// A ZIP file.
    Zip,
    /// A tar file packed with gzip.
    TarGz,
    /// A disk image, which only the system can open.
    Image,
}

impl PackageKind {
    /// The end of its name.
    pub(crate) fn ending(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::TarGz => "tar.gz",
            Self::Image => "dmg",
        }
    }
}

/// A system EasyLabs can replace itself on. Another one needs its entry here, a package of
/// that name and the way its files are replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct System {
    name: &'static str,
    package: PackageKind,
    window: &'static str,
    command_line: &'static str,
    worker: &'static str,
    machine_worker: &'static str,
    list_file: &'static str,
    sealed: &'static [&'static str],
}

impl System {
    /// Windows on x86_64.
    pub const WINDOWS: Self = Self {
        name: "windows-x86_64",
        package: PackageKind::Zip,
        window: "easylabs-gui.exe",
        command_line: "easylabs.exe",
        worker: "easylabs-worker.exe",
        machine_worker: MACHINE_WORKER,
        list_file: LIST_FILE,
        sealed: &[],
    };

    /// Linux on x86_64.
    pub const LINUX: Self = Self {
        name: "linux-x86_64",
        package: PackageKind::TarGz,
        window: "easylabs-gui",
        command_line: "easylabs",
        worker: "easylabs-worker",
        machine_worker: MACHINE_WORKER,
        list_file: LIST_FILE,
        sealed: &[],
    };

    /// macOS on Apple chips. There the program is one folder, `EasyLabs.app`, with one signature
    /// over everything in it; every path is one in that folder.
    pub const MACOS: Self = Self {
        name: "macos-arm64",
        package: PackageKind::Image,
        window: MAC_WINDOW,
        command_line: "Contents/MacOS/easylabs",
        worker: "Contents/MacOS/easylabs-worker",
        machine_worker: "Contents/Resources/remote/linux-x86_64/easylabs-worker",
        list_file: "Contents/Resources/easylabs-files.json",
        sealed: &[MAC_WINDOW, "Contents/_CodeSignature/CodeResources"],
    };

    /// Every system EasyLabs can replace itself on.
    const ALL: [Self; 3] = [Self::WINDOWS, Self::LINUX, Self::MACOS];

    /// The system this program was built for, if EasyLabs can replace itself on it.
    pub fn here() -> Option<Self> {
        if cfg!(all(windows, target_arch = "x86_64")) {
            Some(Self::WINDOWS)
        } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            Some(Self::LINUX)
        } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            Some(Self::MACOS)
        } else {
            None
        }
    }

    /// The system of that name ([`System::name`]), if EasyLabs can replace itself on it.
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|system| system.name == name)
    }

    /// Its name, as the packages carry it: `windows-x86_64`.
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// The program with the window.
    pub fn window(&self) -> &'static str {
        self.window
    }

    /// The command line.
    pub fn command_line(&self) -> &'static str {
        self.command_line
    }

    /// The three programs of EasyLabs: the window, the command line and the worker.
    pub fn programs(&self) -> [&'static str; 3] {
        [self.window, self.command_line, self.worker]
    }

    /// Whether the file `path` of a package is started as a program: one of the three, or the
    /// worker for other machines.
    pub(crate) fn is_started(&self, path: &str) -> bool {
        self.programs().contains(&path) || path == self.machine_worker
    }

    /// Where the list of its files ([`crate::PackageList`]) lies in the folder of the program.
    pub fn list_file(&self) -> &'static str {
        self.list_file
    }

    /// Whether the list of the files cannot name the file `path`: the signature over the whole
    /// program seals the list, and is itself in this file.
    pub(crate) fn is_sealed(&self, path: &str) -> bool {
        self.sealed.contains(&path)
    }

    /// The files the list cannot name ([`System::is_sealed`]).
    pub(crate) fn sealed(&self) -> &'static [&'static str] {
        self.sealed
    }

    /// Whether the program is one folder that is whole only with every file of one version.
    pub(crate) fn is_bundle(&self) -> bool {
        self.package == PackageKind::Image
    }

    /// What kind of file its package is.
    pub(crate) fn package(&self) -> PackageKind {
        self.package
    }

    /// The name of the package of `version`.
    pub fn package_name(&self, version: &Version) -> String {
        let ending = self.package.ending();
        format!("EasyLabs-{version}-{}.{ending}", self.name)
    }

    /// The name of the signed file beside the package of `version`.
    pub fn statement_name(&self, version: &Version) -> String {
        format!("{}.signed", self.package_name(version))
    }
}
