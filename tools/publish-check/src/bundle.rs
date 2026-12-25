//! The licence bundle: one text file that goes with the programs that are handed on and
//! holds the licence texts and notices of everything of others that is built into them.
//!
//! It is made from `Cargo.lock` and the package sources in the local cargo cache:
//!
//! - which packages: those of [`crate::selection`], with the licence statement of
//!   `cargo metadata`;
//! - for each, the licence and notice files that are inside the package (`LICENSE*`,
//!   `LICENCE*`, `COPYING*`, `NOTICE*`, `UNLICENSE*`, `COPYRIGHT*`, `OFL*`, `UFL*`, files with
//!   "license" in their name, the text next to a font file, the `license-file` of the
//!   manifest), word for word, in every folder of the package;
//! - where a package contains no text of a licence its statement needs, the standard text of
//!   that licence, taken from another package of the lock file: the most common file that
//!   holds only that licence and no copyright line of its own. No licence text is written
//!   here; when no package has one, the package is reported as open;
//! - the fonts of `assets/fonts` with their licence files, described by the table of section 1
//!   of `THIRD-PARTY-NOTICES.md`, and the parts of that file between the markers
//!   [`TAKEN_OVER_BEGIN`] and [`TAKEN_OVER_END`] (code and data taken over into a crate of the
//!   programs).
//!
//! There is one bundle for each system the programs are handed on for ([`System`]).
//!
//! Texts that are the same word for word are printed once and referred to. The output does not
//! depend on the computer: no paths, no dates, sorted throughout.

use crate::licences::{self, Fit, Package, Row, Term};
use crate::selection::{self, Key, System};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

/// Where the parts of the notices that the bundle carries begin; the name of the workspace
/// crate that contains the taken-over code follows on the same line.
pub const TAKEN_OVER_BEGIN: &str = "<!-- licence-bundle: begin";
/// Where such a part ends.
pub const TAKEN_OVER_END: &str = "<!-- licence-bundle: end -->";

/// A licence or notice file, as found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LicenceFile {
    /// The path inside the package or folder, with `/` between folders.
    pub path: String,
    /// The bytes of the file.
    pub bytes: Vec<u8>,
}

/// A package of the lock file with what the bundle needs of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// Name, version, licence statement and whether it is in the programs.
    pub package: Package,
    /// The `source` of `cargo metadata`, e.g. `registry+https://github.com/rust-lang/crates.io-index`.
    pub origin: String,
    /// The `repository` of the manifest.
    pub repository: Option<String>,
    /// The `authors` of the manifest.
    pub authors: Vec<String>,
    /// The licence and notice files: in every folder for a package of the programs, at the
    /// top of the package for the others (only used as standard texts).
    pub files: Vec<LicenceFile>,
}

/// A font folder under `assets/fonts`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontFolder {
    /// The folder, relative to the workspace, e.g. `assets/fonts/inter`.
    pub folder: String,
    /// The font files in it.
    pub fonts: Vec<String>,
    /// Its licence files.
    pub files: Vec<LicenceFile>,
    /// Its row in the font table of the notices: typeface, release, source, copyright.
    pub notice: Option<[String; 4]>,
}

/// Everything the bundle is made from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inputs {
    /// The system the programs are for.
    pub system: System,
    /// The licence of EasyLabs itself (`LICENSE`).
    pub own_licence: String,
    /// Every package of the lock file that is not part of the workspace.
    pub packages: Vec<Source>,
    /// The workspace crates that are part of the programs.
    pub crates: BTreeSet<String>,
    /// The font folders.
    pub fonts: Vec<FontFolder>,
    /// The parts of the notices between the markers: (crate, text).
    pub taken_over: Vec<(String, String)>,
}

/// A text of the bundle, printed once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    /// The text, with `\n` line ends.
    pub body: String,
    /// The licences it was recognised as.
    pub kinds: BTreeSet<&'static str>,
    /// Who refers to it: (package or font, file or "standard text of X").
    pub users: Vec<(String, String)>,
    /// For a standard text: the package and file it was taken from.
    pub taken_from: Option<String>,
    /// Whether the file was not valid UTF-8 (then shown with replacement characters).
    pub lossy: bool,
}

/// A reference from an entry to a text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextRef {
    /// The number of the text in [`Bundle::texts`].
    pub text: usize,
    /// The file in the package, or `None` for an added standard text.
    pub file: Option<String>,
    /// For an added standard text: the licence it stands for.
    pub standard_for: Option<String>,
}

/// A package in the bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The package.
    pub package: Package,
    /// Where its source code is published.
    pub source_url: String,
    /// The download of exactly this version, when it comes from crates.io.
    pub download_url: Option<String>,
    /// The repository of the manifest.
    pub repository: Option<String>,
    /// The authors of the manifest, shown when a standard text was added.
    pub authors: Vec<String>,
    /// Its texts.
    pub texts: Vec<TextRef>,
    /// Licences of the chosen alternative for which no text was found anywhere.
    pub missing: Vec<String>,
    /// Why its licence statement is not accepted, if it is not.
    pub refused: Option<String>,
    /// Whether the chosen alternative includes MPL-2.0.
    pub mpl: bool,
}

/// A font folder in the bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontEntry {
    /// The folder.
    pub folder: FontFolder,
    /// Its texts.
    pub texts: Vec<TextRef>,
    /// The licences its texts were recognised as.
    pub kinds: BTreeSet<&'static str>,
}

/// The bundle.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bundle {
    /// The system the programs are for.
    pub system: System,
    /// The licence of EasyLabs.
    pub own_licence: String,
    /// The fonts.
    pub fonts: Vec<FontEntry>,
    /// The parts taken over from the notices: (crate, text).
    pub taken_over: Vec<(String, String)>,
    /// The packages of the programs, sorted like the notices list.
    pub entries: Vec<Entry>,
    /// The texts.
    pub texts: Vec<Text>,
    /// The number of packages in the lock file.
    pub lock_packages: usize,
}

/// What keeps the bundle from being complete.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProblemKind {
    /// A package or font of the bundle has no licence text at all.
    NoText,
    /// A licence statement is not on the list of licences compatible with MIT.
    NotAccepted,
    /// A licence of the chosen alternative has no text in the package and no standard text.
    TextMissing,
    /// A licence file is not valid UTF-8.
    NotText,
    /// A font folder has no row in the font table of the notices.
    FontNotListed,
    /// The notices list and the bundle name different packages.
    NoticesDiffer,
}

/// One problem.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Problem {
    /// The kind.
    pub kind: ProblemKind,
    /// The package or font.
    pub subject: String,
    /// What is wrong.
    pub detail: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self.kind {
            ProblemKind::NoText => "no licence text",
            ProblemKind::NotAccepted => "licence not accepted",
            ProblemKind::TextMissing => "licence text missing",
            ProblemKind::NotText => "not a text file",
            ProblemKind::FontNotListed => "font not in the notices",
            ProblemKind::NoticesDiffer => "notices differ",
        };
        write!(f, "[{kind}] {}: {}", self.subject, self.detail)
    }
}

const CODE_EXTENSIONS: &[&str] = &[
    "rs", "a", "lib", "dll", "so", "dylib", "o", "obj", "c", "h", "cc", "cpp", "hpp", "cxx", "py",
    "js", "ts", "json", "toml", "yml", "yaml", "sh", "ps1", "bat", "cmd", "svg", "png", "jpg",
    "gif", "ttf", "otf", "wasm", "go", "java", "pl", "s", "asm", "cmake", "mk", "xml", "css", "in",
    "ll", "proto", "glsl", "wgsl", "hlsl", "spv", "bin", "gz", "zip", "tar", "xz", "zst", "lock",
];
const NAME_STARTS: &[&str] = &[
    "license",
    "licence",
    "copying",
    "notice",
    "unlicense",
    "copyright",
    "ofl",
    "ufl",
];
const FONT_EXTENSIONS: &[&str] = &["ttf", "otf"];

fn extension(name: &str) -> Option<String> {
    name.rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
}

/// Whether a file name is that of a licence or notice file.
pub fn is_licence_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let ext = extension(&lower);
    if ext.as_deref().is_some_and(|e| CODE_EXTENSIONS.contains(&e)) {
        return false;
    }
    if NAME_STARTS.iter().any(|start| lower.starts_with(start)) {
        return true;
    }
    let plain = matches!(ext.as_deref(), None | Some("txt") | Some("md"));
    plain && (lower.contains("license") || lower.contains("licence"))
}

/// The licence and notice files under `dir`; with `deep`, in every folder.
pub fn licence_files(dir: &Path, deep: bool) -> std::io::Result<Vec<LicenceFile>> {
    let mut out = Vec::new();
    collect(dir, "", deep, &mut out)?;
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

fn collect(
    dir: &Path,
    prefix: &str,
    deep: bool,
    out: &mut Vec<LicenceFile>,
) -> std::io::Result<()> {
    let mut names: Vec<(String, bool, PathBuf)> = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        names.push((name, entry.file_type()?.is_dir(), entry.path()));
    }
    let font_stems: BTreeSet<String> = names
        .iter()
        .filter(|(name, dir, _)| {
            !dir && extension(name).is_some_and(|e| FONT_EXTENSIONS.contains(&e.as_str()))
        })
        .filter_map(|(name, _, _)| name.rsplit_once('.').map(|(stem, _)| stem.to_string()))
        .collect();
    for (name, is_dir, path) in names {
        if is_dir {
            if deep && name != ".git" && name != "target" {
                collect(&path, &format!("{prefix}{name}/"), deep, out)?;
            }
            continue;
        }
        // The text next to a font file of the same name is that font's notice.
        let font_notice = extension(&name).as_deref() == Some("txt")
            && name
                .rsplit_once('.')
                .is_some_and(|(stem, _)| font_stems.contains(stem));
        if is_licence_name(&name) || font_notice {
            out.push(LicenceFile {
                path: format!("{prefix}{name}"),
                bytes: std::fs::read(&path)?,
            });
        }
    }
    Ok(())
}

/// The text of a file with `\n` line ends, without a byte order mark and trailing blank
/// lines. `Err` holds the text with replacement characters when it is not valid UTF-8.
pub fn normalise(bytes: &[u8]) -> Result<String, String> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let (text, valid) = match std::str::from_utf8(bytes) {
        Ok(text) => (text.to_string(), true),
        Err(_) => (String::from_utf8_lossy(bytes).into_owned(), false),
    };
    let mut text = text.replace("\r\n", "\n").replace('\r', "\n");
    let trimmed = text.trim_end().len();
    text.truncate(trimmed);
    text.push('\n');
    if valid { Ok(text) } else { Err(text) }
}

/// The licences a text is recognised as, by phrases of their standard wording.
pub fn classify(text: &str) -> BTreeSet<&'static str> {
    let t = text
        .to_lowercase()
        .replace(['\u{2018}', '\u{2019}'], "'")
        .replace(['\u{201c}', '\u{201d}'], "\"")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let has = |phrase: &str| t.contains(phrase);
    let mut out = BTreeSet::new();
    if has("apache license") && has("terms and conditions for use, reproduction, and distribution")
    {
        out.insert("Apache-2.0");
    }
    let unicode = if has("unicode license v3") {
        out.insert("Unicode-3.0");
        true
    } else if has("unicode, inc. license agreement") {
        out.insert("Unicode-DFS-2016");
        true
    } else {
        false
    };
    let boost = has("boost software license - version 1.0");
    if !unicode && !boost && has("permission is hereby granted, free of charge") {
        // Also the variant that adds "(including the next paragraph)".
        if has("the above copyright notice and this permission notice")
            && has("shall be included in all copies")
        {
            out.insert("MIT");
        } else if has("the software is provided \"as is\"") {
            out.insert("MIT-0");
        }
    }
    if has("university of illinois/ncsa open source license") {
        out.insert("NCSA");
    } else if has("redistribution and use in source and binary forms") {
        if has("neither the name") || has("may be used to endorse or promote") {
            out.insert("BSD-3-Clause");
        } else if has("redistributions in binary form must reproduce") {
            out.insert("BSD-2-Clause");
        } else {
            out.insert("BSD-1-Clause");
        }
    }
    if has("distribute this software for any purpose with or without fee is hereby granted") {
        if has(
            "provided that the above copyright notice and this permission notice appear in all copies",
        ) {
            out.insert("ISC");
        } else {
            out.insert("0BSD");
        }
    }
    if has("this software is provided 'as-is', without any express or implied warranty")
        && has("altered source versions must be plainly marked")
    {
        out.insert("Zlib");
    }
    if has("this is free and unencumbered software released into the public domain") {
        out.insert("Unlicense");
    }
    if boost {
        out.insert("BSL-1.0");
    }
    if has("mozilla public license") && has("exhibit a - source code form license notice") {
        out.insert("MPL-2.0");
    }
    if has("cc0 1.0 universal") && has("statement of purpose") {
        out.insert("CC0-1.0");
    }
    if has("sil open font license") && has("version 1.1") {
        out.insert("OFL-1.1");
    }
    if has("ubuntu font licence") && has("version 1.0") {
        out.insert("Ubuntu-font-1.0");
    }
    if has("community data license agreement - permissive - version 2.0") {
        out.insert("CDLA-Permissive-2.0");
    }
    // The preamble of the GNU licences; other licences only name them. Their title comes
    // first; the preamble of one names the others.
    if has("everyone is permitted to copy and distribute verbatim copies of this license document")
    {
        let first = |phrase: &str| t.find(phrase).unwrap_or(usize::MAX);
        let lesser = first("gnu lesser general public license")
            .min(first("gnu library general public license"));
        let general = first("gnu general public license");
        if lesser < general {
            out.insert("LGPL");
        } else if general < usize::MAX {
            out.insert("GPL");
        }
    }
    out
}

/// Whether a text names no copyright holder of its own: no line with "copyright" or "©" and
/// a year (four digits starting with 19 or 20). Placeholders like `[yyyy]` do not count.
pub fn is_generic(text: &str) -> bool {
    !text.lines().any(|line| {
        let lower = line.to_lowercase();
        (lower.contains("copyright") || lower.contains('\u{a9}')) && has_year(&lower)
    })
}

fn has_year(text: &str) -> bool {
    let bytes = text.as_bytes();
    let digit = |at: usize| bytes.get(at).is_some_and(u8::is_ascii_digit);
    (0..bytes.len()).any(|at| {
        (at == 0 || !digit(at - 1))
            && (bytes[at..].starts_with(b"19") || bytes[at..].starts_with(b"20"))
            && digit(at + 2)
            && digit(at + 3)
            && !digit(at + 4)
    })
}

/// The standard text of each licence: from the files at the top of every package of the lock
/// file that hold only that licence and no copyright line, the most common one; between
/// equally common ones, the first in the order of the packages. Value: (text, package, file).
pub fn standard_texts(packages: &[Source]) -> BTreeMap<&'static str, (String, String, String)> {
    // licence -> text -> (count, first package, its label, its file)
    type Seen = BTreeMap<String, (usize, usize, String, String)>;
    let mut seen: BTreeMap<&'static str, Seen> = BTreeMap::new();
    for (position, source) in packages.iter().enumerate() {
        for file in source.files.iter().filter(|f| !f.path.contains('/')) {
            let Ok(text) = normalise(&file.bytes) else {
                continue;
            };
            let kinds = classify(&text);
            if kinds.len() != 1 || !is_generic(&text) {
                continue;
            }
            let Some(kind) = kinds.into_iter().next() else {
                continue;
            };
            let label = format!("{} {}", source.package.name, source.package.version);
            let slot = seen.entry(kind).or_default().entry(text).or_insert((
                0,
                position,
                label,
                file.path.clone(),
            ));
            slot.0 += 1;
        }
    }
    seen.into_iter()
        .filter_map(|(kind, texts)| {
            let (text, (_, _, label, file)) = texts.into_iter().min_by(|a, b| {
                (std::cmp::Reverse(a.1.0), a.1.1, &a.1.3).cmp(&(
                    std::cmp::Reverse(b.1.0),
                    b.1.1,
                    &b.1.3,
                ))
            })?;
            Some((kind, (text, label, file)))
        })
        .collect()
}

struct Texts {
    texts: Vec<Text>,
    index: BTreeMap<String, usize>,
}

impl Texts {
    fn add(&mut self, bytes: &[u8], user: (String, String)) -> usize {
        let (body, lossy) = match normalise(bytes) {
            Ok(text) => (text, false),
            Err(text) => (text, true),
        };
        self.add_text(body, lossy, user)
    }

    fn add_text(&mut self, body: String, lossy: bool, user: (String, String)) -> usize {
        let at = match self.index.get(&body) {
            Some(at) => *at,
            None => {
                self.texts.push(Text {
                    kinds: classify(&body),
                    body: body.clone(),
                    users: Vec::new(),
                    taken_from: None,
                    lossy,
                });
                self.index.insert(body, self.texts.len() - 1);
                self.texts.len() - 1
            }
        };
        self.texts[at].users.push(user);
        at
    }
}

fn crates_io(origin: &str) -> bool {
    origin == "registry+https://github.com/rust-lang/crates.io-index"
        || origin.starts_with("sparse+https://index.crates.io")
}

/// Makes the bundle from its inputs.
pub fn assemble(inputs: &Inputs) -> Bundle {
    let mut texts = Texts {
        texts: Vec::new(),
        index: BTreeMap::new(),
    };
    let standard = standard_texts(&inputs.packages);

    let mut fonts = Vec::new();
    for folder in &inputs.fonts {
        let mut refs = Vec::new();
        let mut kinds = BTreeSet::new();
        for file in &folder.files {
            let at = texts.add(&file.bytes, (folder.folder.clone(), file.path.clone()));
            kinds.extend(texts.texts[at].kinds.iter().copied());
            refs.push(TextRef {
                text: at,
                file: Some(file.path.clone()),
                standard_for: None,
            });
        }
        fonts.push(FontEntry {
            folder: folder.clone(),
            texts: refs,
            kinds,
        });
    }

    let mut entries = Vec::new();
    for source in inputs.packages.iter().filter(|s| s.package.shipped) {
        let package = &source.package;
        let label = format!("{} {}", package.name, package.version);
        let mut refs = Vec::new();
        let mut covered: BTreeSet<&'static str> = BTreeSet::new();
        for file in &source.files {
            let at = texts.add(&file.bytes, (label.clone(), file.path.clone()));
            covered.extend(texts.texts[at].kinds.iter().copied());
            refs.push(TextRef {
                text: at,
                file: Some(file.path.clone()),
                standard_for: None,
            });
        }
        let refused = licences::refusal(package);
        let chosen = package
            .license
            .as_deref()
            .and_then(licences::alternatives)
            .and_then(|alternatives| choose(&alternatives, &covered));
        let mut missing = Vec::new();
        let mut mpl = false;
        let mut added = false;
        for term in chosen.iter().flatten() {
            mpl |= term.id.eq_ignore_ascii_case("MPL-2.0");
            if covered.iter().any(|k| k.eq_ignore_ascii_case(&term.id)) {
                continue;
            }
            let known = standard
                .iter()
                .find(|(kind, _)| kind.eq_ignore_ascii_case(&term.id));
            match known {
                Some((kind, (body, from, file))) => {
                    let at = texts.add_text(
                        body.clone(),
                        false,
                        (label.clone(), format!("standard text of {kind}")),
                    );
                    texts.texts[at].taken_from = Some(format!("{from}, file {file}"));
                    refs.push(TextRef {
                        text: at,
                        file: None,
                        standard_for: Some(kind.to_string()),
                    });
                    added = true;
                }
                None => missing.push(term.id.clone()),
            }
        }
        let (source_url, download_url) = if crates_io(&source.origin) {
            (
                format!(
                    "https://crates.io/crates/{}/{}",
                    package.name, package.version
                ),
                Some(format!(
                    "https://static.crates.io/crates/{0}/{0}-{1}.crate",
                    package.name, package.version
                )),
            )
        } else {
            (source.origin.clone(), None)
        };
        entries.push(Entry {
            package: package.clone(),
            source_url,
            download_url,
            repository: source.repository.clone(),
            authors: if added {
                source.authors.clone()
            } else {
                Vec::new()
            },
            texts: refs,
            missing,
            refused,
            mpl,
        });
    }
    entries.sort_by(|a, b| {
        (a.package.name.to_lowercase(), &a.package.version)
            .cmp(&(b.package.name.to_lowercase(), &b.package.version))
    });

    let taken_over = inputs
        .taken_over
        .iter()
        .filter(|(krate, _)| inputs.crates.contains(krate))
        .cloned()
        .collect();
    Bundle {
        system: inputs.system,
        own_licence: normalise(inputs.own_licence.as_bytes()).unwrap_or_else(|text| text),
        fonts,
        taken_over,
        entries,
        texts: texts.texts,
        lock_packages: inputs.packages.len(),
    }
}

/// The alternative of a licence statement the bundle provides texts for: among those that fit
/// MIT distribution, the one with the fewest licences without a text in the package, the
/// first of those. `None` when no alternative fits.
fn choose(alternatives: &[Vec<Term>], covered: &BTreeSet<&'static str>) -> Option<Vec<Term>> {
    alternatives
        .iter()
        .filter(|terms| !matches!(licences::fit_terms(terms), Fit::Refused(_)))
        .min_by_key(|terms| {
            terms
                .iter()
                .filter(|t| !covered.iter().any(|k| k.eq_ignore_ascii_case(&t.id)))
                .count()
        })
        .cloned()
}

/// Everything that keeps the bundle from being complete, compared with the notices text. Its
/// marks speak of the programs for Windows; of a bundle for another system the notices have to
/// name every package.
pub fn problems(bundle: &Bundle, notices: Option<&str>) -> Vec<Problem> {
    let mut out = Vec::new();
    let mut push = |kind, subject: String, detail: String| {
        out.push(Problem {
            kind,
            subject,
            detail,
        })
    };
    for entry in &bundle.entries {
        let subject = format!("{} {}", entry.package.name, entry.package.version);
        if entry.texts.is_empty() {
            push(
                ProblemKind::NoText,
                subject.clone(),
                "neither a licence file in the package nor a standard text".into(),
            );
        }
        if let Some(reason) = &entry.refused {
            push(ProblemKind::NotAccepted, subject.clone(), reason.clone());
        }
        for id in &entry.missing {
            push(
                ProblemKind::TextMissing,
                subject.clone(),
                format!(
                    "no text of {id} in the package, and no standard text of it in any package of the lock file"
                ),
            );
        }
        for reference in &entry.texts {
            if bundle.texts[reference.text].lossy {
                push(
                    ProblemKind::NotText,
                    subject.clone(),
                    format!(
                        "{} is not valid UTF-8",
                        reference.file.as_deref().unwrap_or_default()
                    ),
                );
            }
        }
    }
    for font in &bundle.fonts {
        let subject = font.folder.folder.clone();
        if font.texts.is_empty() {
            push(
                ProblemKind::NoText,
                subject.clone(),
                "no licence file next to the fonts".into(),
            );
        }
        if font.folder.notice.is_none() {
            push(
                ProblemKind::FontNotListed,
                subject.clone(),
                "no row in the font table of THIRD-PARTY-NOTICES.md".into(),
            );
        }
        for kind in &font.kinds {
            if let Fit::Refused(reason) = licences::fit(kind) {
                push(ProblemKind::NotAccepted, subject.clone(), reason);
            }
        }
    }
    if let Some(notices) = notices {
        match licences::listed_rows(notices) {
            None => push(
                ProblemKind::NoticesDiffer,
                "THIRD-PARTY-NOTICES.md".into(),
                "the generated package list is missing".into(),
            ),
            Some(rows) => {
                for (subject, detail) in differences(bundle, &rows) {
                    push(ProblemKind::NoticesDiffer, subject, detail);
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Where the package list of the notices and the bundle do not agree: the package and what is
/// wrong. The marks of the list speak of the programs for Windows; of a bundle for another system
/// it has to name every package.
fn differences(bundle: &Bundle, rows: &BTreeMap<Key, Row>) -> Vec<(String, String)> {
    let named = |key: &Key, detail: &str| (format!("{} {}", key.0, key.1), detail.to_owned());
    let bundled: BTreeSet<Key> = bundle
        .entries
        .iter()
        .map(|e| (e.package.name.clone(), e.package.version.clone()))
        .collect();
    if bundle.system != System::Windows {
        return bundled
            .iter()
            .filter(|key| !rows.contains_key(*key))
            .map(|key| {
                named(
                    key,
                    "in the bundle, but not in the package list of the notices",
                )
            })
            .collect();
    }
    let listed: BTreeSet<Key> = rows
        .iter()
        .filter(|(_, row)| row.shipped == Some(true))
        .map(|(key, _)| key.clone())
        .collect();
    let unmarked = rows
        .iter()
        .filter(|(_, row)| row.shipped.is_none())
        .map(|(key, row)| {
            let detail = format!(
                "line {} of the notices says neither yes nor no for the Windows programs",
                row.line
            );
            named(key, &detail)
        });
    let not_listed = bundled.difference(&listed).map(|key| {
        named(
            key,
            "in the bundle, but the notices do not list it as part of the Windows programs",
        )
    });
    let not_bundled = listed.difference(&bundled).map(|key| {
        named(
            key,
            "listed in the notices as part of the Windows programs, but not in the bundle",
        )
    });
    unmarked.chain(not_listed).chain(not_bundled).collect()
}

const RULE: &str =
    "------------------------------------------------------------------------------------------";
const DOUBLE_RULE: &str =
    "==========================================================================================";

fn kinds_label(kinds: &BTreeSet<&'static str>) -> String {
    if kinds.is_empty() {
        "notice or other text".into()
    } else {
        kinds.iter().copied().collect::<Vec<_>>().join(" + ")
    }
}

fn field(out: &mut String, name: &str, value: &str) {
    let label = if name.is_empty() {
        String::new()
    } else {
        format!("{name}:")
    };
    out.push_str(&format!("  {label:<13}{value}\n"));
}

fn text_lines(out: &mut String, refs: &[TextRef]) {
    for (index, reference) in refs.iter().enumerate() {
        let name = if index == 0 { "Texts:" } else { "" };
        let what = match (&reference.file, &reference.standard_for) {
            (Some(file), _) => file.clone(),
            (None, Some(kind)) => {
                format!("standard text of {kind} (the package contains no text of this licence)")
            }
            (None, None) => String::new(),
        };
        out.push_str(&format!("  {name:<13}[T{}] {what}\n", reference.text + 1));
    }
}

/// The text of the bundle.
pub fn render(bundle: &Bundle) -> String {
    let system = bundle.system.name();
    let programs = bundle.system.programs();
    let target = bundle.system.target();
    let mut out = String::new();
    out.push_str("EasyLabs - third-party licences\n");
    out.push_str("===============================\n\n");
    out.push_str(&format!(
        "The EasyLabs programs for {system} ({programs},\n\
         built for {target}) contain work of other people, and the fonts that come with\n\
         them are the work of other people. This file names that work and holds, word for\n\
         word, the licence texts and notices that come with it.\n\n\
         It is generated from Cargo.lock by `easylabs-publish-check bundle`; the same lock file\n\
         gives the same file.\n\n"
    ));
    out.push_str("Contents\n\n");
    out.push_str("  1. EasyLabs\n");
    out.push_str(&format!("  2. Fonts ({})\n", bundle.fonts.len()));
    out.push_str(&format!(
        "  3. Code and data taken over into EasyLabs ({})\n",
        bundle.taken_over.len()
    ));
    out.push_str(&format!(
        "  4. Rust packages built into the programs ({})\n",
        bundle.entries.len()
    ));
    out.push_str(&format!("  5. Licence texts ({})\n\n", bundle.texts.len()));
    out.push_str(
        "Sections 2 and 4 refer to the texts of section 5 as [T1], [T2], ...; texts that are the\n\
         same word for word are printed once. Section 4 names each package with its version, its\n\
         licence as the package states it and where its source code is published. Where a package\n\
         contains no text of a licence it is under, the standard text of that licence is given\n\
         and marked as such; it was taken from another package, as noted at the text, and the\n\
         copyright holders are then the authors of the package.\n\n",
    );

    out.push_str(&format!("{DOUBLE_RULE}\n1. EasyLabs\n{DOUBLE_RULE}\n\n"));
    out.push_str(&bundle.own_licence);
    out.push('\n');

    out.push_str(&format!("{DOUBLE_RULE}\n2. Fonts\n{DOUBLE_RULE}\n\n"));
    for (index, font) in bundle.fonts.iter().enumerate() {
        let title = match &font.folder.notice {
            Some([typeface, release, _, _]) => format!("{typeface} {release}"),
            None => font.folder.folder.clone(),
        };
        out.push_str(&format!("2.{} {title}\n", index + 1));
        field(&mut out, "Folder", &font.folder.folder);
        field(&mut out, "Files", &font.folder.fonts.join(", "));
        field(&mut out, "Licence", &kinds_label(&font.kinds));
        if let Some([_, _, upstream, copyright]) = &font.folder.notice {
            field(&mut out, "Source", upstream);
            field(&mut out, "Copyright", copyright);
        }
        text_lines(&mut out, &font.texts);
        out.push('\n');
    }

    out.push_str(&format!(
        "{DOUBLE_RULE}\n3. Code and data taken over into EasyLabs\n{DOUBLE_RULE}\n\n"
    ));
    if bundle.taken_over.is_empty() {
        out.push_str("None of the code and data taken over that THIRD-PARTY-NOTICES.md names is part of\nthese programs.\n\n");
    }
    for (krate, text) in &bundle.taken_over {
        out.push_str(&format!("In the crate {krate}:\n\n"));
        out.push_str(text);
        out.push('\n');
    }

    out.push_str(&format!(
        "{DOUBLE_RULE}\n4. Rust packages built into the programs\n{DOUBLE_RULE}\n\n"
    ));
    for (index, entry) in bundle.entries.iter().enumerate() {
        let package = &entry.package;
        out.push_str(&format!(
            "4.{} {} {}\n",
            index + 1,
            package.name,
            package.version
        ));
        field(&mut out, "Licence", &package.stated());
        field(&mut out, "Source code", &entry.source_url);
        if let Some(repository) = &entry.repository {
            field(&mut out, "Repository", repository);
        }
        if !entry.authors.is_empty() {
            field(&mut out, "Authors", &entry.authors.join(", "));
        }
        text_lines(&mut out, &entry.texts);
        if entry.mpl
            && let Some(download) = &entry.download_url
        {
            field(
                &mut out,
                "MPL-2.0",
                "This package is used unmodified. Its Source Code Form, exactly this version,",
            );
            field(&mut out, "", &format!("is available at {download}"));
            field(&mut out, "", "and on the crates.io page named above.");
        }
        if !entry.missing.is_empty() {
            field(
                &mut out,
                "Missing",
                &format!("no text found for {}", entry.missing.join(", ")),
            );
        }
        out.push('\n');
    }

    out.push_str(&format!(
        "{DOUBLE_RULE}\n5. Licence texts\n{DOUBLE_RULE}\n\n"
    ));
    for (index, text) in bundle.texts.iter().enumerate() {
        out.push_str(&format!("[T{}] {}\n", index + 1, kinds_label(&text.kinds)));
        if let Some(from) = &text.taken_from {
            out.push_str(&format!("Standard text, taken from {from}.\n"));
        }
        if text.lossy {
            out.push_str(
                "The file is not valid UTF-8; characters that are not are shown as U+FFFD.\n",
            );
        }
        out.push_str("Used by:\n");
        for (who, file) in &text.users {
            out.push_str(&format!("  - {who}: {file}\n"));
        }
        out.push_str(&format!("{RULE}\n"));
        out.push_str(&text.body);
        out.push_str(&format!("{RULE}\n\n"));
    }
    out
}

fn text_of(item: &serde_json::Value, key: &str) -> Option<String> {
    item.get(key).and_then(|v| v.as_str()).map(str::to_string)
}

/// Reads the font table of section 1 of the notices: folder to (typeface, release, source,
/// copyright), from rows whose last cell names a file under `assets/fonts/`.
pub fn font_rows(notices: &str) -> BTreeMap<String, [String; 4]> {
    let mut out = BTreeMap::new();
    for line in notices.lines().filter(|l| l.starts_with('|')) {
        let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
        if cells.len() < 5 {
            continue;
        }
        let file = cells[cells.len() - 1].trim_matches('`');
        let Some(rest) = file.strip_prefix("assets/fonts/") else {
            continue;
        };
        let Some((folder, _)) = rest.split_once('/') else {
            continue;
        };
        out.insert(
            format!("assets/fonts/{folder}"),
            [
                cells[0].to_string(),
                cells[1].to_string(),
                cells[2].to_string(),
                cells[3].to_string(),
            ],
        );
    }
    out
}

/// The parts of the notices between [`TAKEN_OVER_BEGIN`] and [`TAKEN_OVER_END`].
pub fn taken_over_parts(notices: &str) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    let mut current: Option<(String, String)> = None;
    for line in notices.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix(TAKEN_OVER_BEGIN) {
            let krate = rest.trim_end_matches("-->").trim();
            if krate.is_empty() || current.is_some() {
                return Err(format!("unexpected marker `{trimmed}` in the notices"));
            }
            current = Some((krate.to_string(), String::new()));
            continue;
        }
        if trimmed == TAKEN_OVER_END {
            let part = current
                .take()
                .ok_or_else(|| format!("`{TAKEN_OVER_END}` without a beginning in the notices"))?;
            out.push(part);
            continue;
        }
        if let Some((_, text)) = current.as_mut() {
            text.push_str(line);
            text.push('\n');
        }
    }
    if current.is_some() {
        return Err(format!("a part of the notices has no `{TAKEN_OVER_END}`"));
    }
    Ok(out)
}

/// Reads everything the bundle for `system` is made from in the workspace `root`: `cargo
/// metadata`, `cargo tree`, the package sources in the cargo cache, `LICENSE`, `assets/fonts`
/// and `THIRD-PARTY-NOTICES.md`.
pub fn read_inputs(root: &Path, system: System) -> Result<Inputs, String> {
    let json = licences::metadata_json(root)?;
    let value: serde_json::Value =
        serde_json::from_str(&json).map_err(|error| format!("cargo metadata output: {error}"))?;
    let items = value
        .get("packages")
        .and_then(|p| p.as_array())
        .ok_or("cargo metadata output has no package list")?;
    let shipped = selection::shipped(root, system)?;

    let mut packages = Vec::new();
    let mut crates = BTreeSet::new();
    for item in items {
        let name = text_of(item, "name").unwrap_or_default();
        let version = text_of(item, "version").unwrap_or_default();
        let key = (name.clone(), version.clone());
        let Some(origin) = text_of(item, "source") else {
            if shipped.contains(&key) {
                crates.insert(name);
            }
            continue;
        };
        let manifest = text_of(item, "manifest_path")
            .ok_or_else(|| format!("{name} {version}: cargo metadata names no manifest"))?;
        let dir = Path::new(&manifest)
            .parent()
            .ok_or_else(|| format!("{name} {version}: the manifest has no folder"))?
            .to_path_buf();
        let is_shipped = shipped.contains(&key);
        let mut files = licence_files(&dir, is_shipped)
            .map_err(|error| format!("the source of {name} {version} cannot be read: {error}"))?;
        let license_file = text_of(item, "license_file");
        if let Some(file) = &license_file {
            let relative = file.replace('\\', "/");
            if !files.iter().any(|f| f.path == relative) {
                let bytes = std::fs::read(dir.join(file)).map_err(|error| {
                    format!("the licence file of {name} {version} cannot be read: {error}")
                })?;
                files.push(LicenceFile {
                    path: relative,
                    bytes,
                });
                files.sort_by(|a, b| a.path.cmp(&b.path));
            }
        }
        let authors = item
            .get("authors")
            .and_then(|a| a.as_array())
            .map(|list| {
                list.iter()
                    .filter_map(|a| a.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        packages.push(Source {
            package: Package {
                name,
                version,
                license: text_of(item, "license"),
                license_file,
                shipped: is_shipped,
            },
            origin,
            repository: text_of(item, "repository"),
            authors,
            files,
        });
    }
    packages.sort_by(|a, b| {
        (a.package.name.to_lowercase(), &a.package.version)
            .cmp(&(b.package.name.to_lowercase(), &b.package.version))
    });
    packages.dedup_by(|a, b| a.package == b.package);

    let notices = std::fs::read_to_string(root.join("THIRD-PARTY-NOTICES.md"))
        .map_err(|error| format!("THIRD-PARTY-NOTICES.md cannot be read: {error}"))?;
    let rows = font_rows(&notices);
    let mut fonts = Vec::new();
    let fonts_dir = root.join("assets").join("fonts");
    let mut folders: Vec<String> = std::fs::read_dir(&fonts_dir)
        .map_err(|error| format!("assets/fonts cannot be read: {error}"))?
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    folders.sort();
    for name in folders {
        let dir = fonts_dir.join(&name);
        let mut font_files: Vec<String> = std::fs::read_dir(&dir)
            .map_err(|error| format!("assets/fonts/{name} cannot be read: {error}"))?
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| extension(n).is_some_and(|e| FONT_EXTENSIONS.contains(&e.as_str())))
            .collect();
        font_files.sort();
        let folder = format!("assets/fonts/{name}");
        fonts.push(FontFolder {
            notice: rows.get(&folder).cloned(),
            files: licence_files(&dir, true)
                .map_err(|error| format!("{folder} cannot be read: {error}"))?,
            fonts: font_files,
            folder,
        });
    }

    let own_licence = std::fs::read_to_string(root.join("LICENSE"))
        .map_err(|error| format!("LICENSE cannot be read: {error}"))?;
    Ok(Inputs {
        system,
        own_licence,
        packages,
        crates,
        fonts,
        taken_over: taken_over_parts(&notices)?,
    })
}

/// Reads the inputs in `root` and makes the bundle for `system`.
pub fn build(root: &Path, system: System) -> Result<Bundle, String> {
    Ok(assemble(&read_inputs(root, system)?))
}
