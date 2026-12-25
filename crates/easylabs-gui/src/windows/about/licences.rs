//! Reads what is known about the work of others in the programs: the licence file
//! `THIRD-PARTY-LICENSES.txt`, and the list of `THIRD-PARTY-NOTICES.md`.
//!
//! The licence file is written by `easylabs-publish-check bundle`. It is read strictly: a
//! file that is not one of these, or that is cut off or changed in its structure, is refused
//! as a whole, so that no half list is ever shown as if it were complete. The numbers in its
//! table of contents have to match what follows, and every reference to a text has to lead
//! to one.
//!
//! This module uses only the standard library: a test of `easylabs-publish-check` includes
//! it and reads a file generated from the workspace with it, so that the writer and the
//! reader of the format cannot drift apart unnoticed.

/// The name of the licence file, which lies beside the programs.
pub const FILE_NAME: &str = "THIRD-PARTY-LICENSES.txt";

/// The first line of the licence file.
const FIRST_LINE: &str = "EasyLabs - third-party licences";

/// The line above and below the heading of a section.
const DOUBLE_RULE: &str =
    "==========================================================================================";

/// The line above and below a licence text.
const RULE: &str =
    "------------------------------------------------------------------------------------------";

/// The width of the label of a field, such as `Licence:`, after its two spaces.
const LABEL_WIDTH: usize = 13;

/// What a part of the list is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A Rust package.
    Package,
    /// A font.
    Font,
    /// Code or data of others taken over into a crate of EasyLabs.
    TakenOver,
}

/// One thing of others in the programs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Component {
    /// What it is.
    pub kind: Kind,
    /// Its name; for code taken over, the crate that holds it.
    pub name: String,
    /// Its version or release; may be empty.
    pub version: String,
    /// Its licence as it states it; empty if only the text says it.
    pub licence: String,
    /// Where its source code is published.
    pub source: Option<String>,
    /// Its repository.
    pub repository: Option<String>,
    /// Its authors (packages) or copyright notice (fonts).
    pub authors: Option<String>,
    /// Further remarks of the licence file, for example for the Mozilla Public License.
    pub notes: Vec<String>,
    /// Its licence and notice texts.
    pub texts: Vec<Reference>,
}

/// A licence or notice text of a component.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    /// Which text of [`Components::text`].
    pub text: usize,
    /// Where it comes from.
    pub origin: Origin,
}

/// Where a text of a component comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// A file of the component.
    File(String),
    /// The standard text of this licence, because the component has none of its own.
    Standard(String),
    /// A part of the notices of EasyLabs.
    Notices,
}

/// Everything of others, with its texts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Components {
    /// The things, the fonts and code taken over first.
    pub list: Vec<Component>,
    texts: Vec<String>,
}

impl Components {
    /// The text a reference points to.
    pub fn text(&self, index: usize) -> &str {
        self.texts.get(index).map_or("", String::as_str)
    }
}

/// Why a file is not a licence file of EasyLabs: the part that is wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejected(pub String);

fn rejected<T>(part: impl Into<String>) -> Result<T, Rejected> {
    Err(Rejected(part.into()))
}

/// How many parts each section of the file states it has.
struct Stated {
    fonts: usize,
    taken_over: usize,
    packages: usize,
    texts: usize,
}

/// Reads the licence file.
pub fn parse(bytes: &[u8]) -> Result<Components, Rejected> {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return rejected("the file is not UTF-8 text");
    };
    // A file that went through an editor or a checkout on Windows may have CRLF line ends
    // and a byte order mark; neither changes what it says.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let text = text.replace("\r\n", "\n");
    if text.lines().next() != Some(FIRST_LINE) {
        return rejected("the first line");
    }

    let titles = [
        "1. EasyLabs",
        "2. Fonts",
        "3. Code and data taken over into EasyLabs",
        "4. Rust packages built into the programs",
        "5. Licence texts",
    ];
    let mut bounds = Vec::with_capacity(titles.len());
    let mut from = 0;
    for title in titles {
        let heading = format!("{DOUBLE_RULE}\n{title}\n{DOUBLE_RULE}\n\n");
        let Some(at) = text[from..].find(&heading) else {
            return rejected(format!("the heading of section {title}"));
        };
        bounds.push((from + at, from + at + heading.len()));
        from += at + heading.len();
    }
    let section = |index: usize| {
        let start = bounds[index].1;
        let end = bounds.get(index + 1).map_or(text.len(), |next| next.0);
        &text[start..end]
    };
    let stated = stated(&text[..bounds[0].0])?;

    let fonts = blocks(section(1), 2, Kind::Font)?;
    if fonts.len() != stated.fonts {
        return rejected("the number of fonts");
    }
    let packages = blocks(section(3), 4, Kind::Package)?;
    if packages.len() != stated.packages {
        return rejected("the number of packages");
    }
    let mut texts = licence_texts(section(4), stated.texts)?;

    let mut list = fonts;
    if stated.taken_over > 0 {
        texts.push(section(2).to_owned());
        list.push(Component {
            kind: Kind::TakenOver,
            name: String::new(),
            version: String::new(),
            licence: String::new(),
            source: None,
            repository: None,
            authors: None,
            notes: Vec::new(),
            texts: vec![Reference {
                text: texts.len() - 1,
                origin: Origin::Notices,
            }],
        });
    }
    list.extend(packages);
    let beyond = list
        .iter()
        .flat_map(|component| &component.texts)
        .any(|reference| reference.text >= texts.len());
    if beyond {
        return rejected("a reference to a text that is not there");
    }
    Ok(Components { list, texts })
}

/// The numbers of the table of contents, in `head`, the part before section 1.
fn stated(head: &str) -> Result<Stated, Rejected> {
    let number = |start: &str| -> Result<usize, Rejected> {
        head.lines()
            .find_map(|line| line.strip_prefix(start)?.strip_suffix(')')?.parse().ok())
            .map_or_else(|| rejected(format!("the table of contents: {start}")), Ok)
    };
    Ok(Stated {
        fonts: number("  2. Fonts (")?,
        taken_over: number("  3. Code and data taken over into EasyLabs (")?,
        packages: number("  4. Rust packages built into the programs (")?,
        texts: number("  5. Licence texts (")?,
    })
}

/// The entries of section `number`: a line `4.7 name version`, then its fields.
fn blocks(section: &str, number: usize, kind: Kind) -> Result<Vec<Component>, Rejected> {
    let mut found: Vec<Component> = Vec::new();
    // The label of the field above, for the lines that continue it.
    let mut label = String::new();
    for line in section.lines() {
        if line.is_empty() {
            continue;
        }
        // Taken before the list is borrowed to be changed.
        let entry = found.len().max(1);
        let wrong = move || Rejected(format!("section {number}, entry {entry}"));
        if let Some(title) = line.strip_prefix(&format!("{number}.{} ", found.len() + 1)) {
            let (name, version) = title.rsplit_once(' ').unwrap_or((title, ""));
            found.push(Component {
                kind,
                name: name.to_owned(),
                version: version.to_owned(),
                licence: String::new(),
                source: None,
                repository: None,
                authors: None,
                notes: Vec::new(),
                texts: Vec::new(),
            });
            label.clear();
            continue;
        }
        let rest = line.strip_prefix("  ").ok_or_else(wrong)?;
        let (name, value) = match (rest.get(..LABEL_WIDTH), rest.get(LABEL_WIDTH..)) {
            (Some(name), Some(value)) => (name.trim_end(), value),
            _ => return Err(wrong()),
        };
        if !name.is_empty() {
            label = name.strip_suffix(':').ok_or_else(wrong)?.to_owned();
        }
        let reference = match label.as_str() {
            "Texts" => Some(reference(value).ok_or_else(wrong)?),
            _ => None,
        };
        let component = found.last_mut().ok_or_else(wrong)?;
        match label.as_str() {
            "Licence" => component.licence.push_str(value),
            "Source code" | "Source" => component.source = Some(value.to_owned()),
            "Repository" => component.repository = Some(value.to_owned()),
            "Authors" | "Copyright" => component.authors = Some(value.to_owned()),
            "Texts" => component.texts.extend(reference),
            "MPL-2.0" | "Missing" => {
                let remark = format!("{label}: {value}");
                match component.notes.last_mut() {
                    // A continuation line goes on in the same remark.
                    Some(last) if name.is_empty() => {
                        last.push(' ');
                        last.push_str(value);
                    }
                    _ => component.notes.push(remark),
                }
            }
            // The folder and the files of a font say nothing about its licence.
            "Folder" | "Files" => {}
            _ => return Err(wrong()),
        }
    }
    if found
        .iter()
        .any(|component| component.licence.is_empty() || component.texts.is_empty())
    {
        return rejected(format!(
            "section {number}: an entry without licence or text"
        ));
    }
    Ok(found)
}

/// `[T12] LICENSE-MIT` as a reference.
fn reference(value: &str) -> Option<Reference> {
    let (number, what) = value.strip_prefix("[T")?.split_once("] ")?;
    let text = number.parse::<usize>().ok()?.checked_sub(1)?;
    let origin = match what
        .strip_prefix("standard text of ")
        .and_then(|rest| rest.split_once(" (the package"))
    {
        Some((licence, _)) => Origin::Standard(licence.to_owned()),
        None => Origin::File(what.to_owned()),
    };
    Some(Reference { text, origin })
}

/// The `count` texts of section 5, which ends the file.
fn licence_texts(section: &str, count: usize) -> Result<Vec<String>, Rejected> {
    let opening = format!("\n{RULE}\n");
    let closing = format!("{RULE}\n\n");
    let mut rest = section;
    let mut texts = Vec::new();
    for number in 1..=count {
        let wrong = || Rejected(format!("licence text {number}"));
        rest = rest
            .strip_prefix(&format!("[T{number}] "))
            .ok_or_else(wrong)?;
        let head = rest.find(&opening).ok_or_else(wrong)?;
        if !rest[..head].contains("\nUsed by:\n") {
            return Err(wrong());
        }
        rest = &rest[head + opening.len()..];
        let end = if number < count {
            // The next text follows directly; a line of dashes inside a text does not end it.
            rest.find(&format!("{closing}[T{}] ", number + 1))
                .ok_or_else(wrong)?
        } else {
            // The last text ends the file: nothing may be missing and nothing follow.
            rest.strip_suffix(&closing).ok_or_else(wrong)?.len()
        };
        texts.push(rest[..end].to_owned());
        rest = &rest[end + closing.len()..];
    }
    if !rest.is_empty() {
        return rejected("something after the last licence text");
    }
    Ok(texts)
}

/// The short list of `THIRD-PARTY-NOTICES.md`: its fonts and the packages it marks as part
/// of the Windows programs, without licence texts.
pub fn short_list(notices: &str) -> Components {
    let cells = |line: &str| -> Vec<String> {
        line.trim()
            .trim_matches('|')
            .split('|')
            .map(|cell| cell.trim().to_owned())
            .collect()
    };
    let entry = |kind, name: &str, version: &str, licence: &str| Component {
        kind,
        name: name.to_owned(),
        version: version.to_owned(),
        licence: licence.to_owned(),
        source: None,
        repository: None,
        authors: None,
        notes: Vec::new(),
        texts: Vec::new(),
    };
    let mut list = Vec::new();
    let mut in_packages = false;
    for line in notices.lines() {
        if line.starts_with("<!-- publish-check: rust-packages") {
            in_packages = line.contains("begin");
            continue;
        }
        if !line.starts_with('|') {
            continue;
        }
        let row = cells(line);
        match row.as_slice() {
            // The font table of section 1: every font there is under the OFL.
            [name, release, source, copyright, file] if file.contains("assets/fonts/") => {
                let mut font = entry(Kind::Font, name, release, "OFL-1.1");
                font.source = Some(source.clone());
                font.authors = Some(copyright.clone());
                list.push(font);
            }
            [name, version, licence, built] if in_packages && built == "yes" => {
                list.push(entry(Kind::Package, name, version, licence));
            }
            _ => {}
        }
    }
    Components {
        list,
        texts: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small licence file in the layout of the generator: one font, one package with a
    /// remark, two texts.
    fn sample() -> String {
        format!(
            "EasyLabs - third-party licences\n===============================\n\nIntro.\n\n\
             Contents\n\n  1. EasyLabs\n  2. Fonts (1)\n  3. Code and data taken over into \
             EasyLabs (0)\n  4. Rust packages built into the programs (1)\n  5. Licence texts \
             (2)\n\n{DOUBLE_RULE}\n1. EasyLabs\n{DOUBLE_RULE}\n\nMIT License\n\n\
             {DOUBLE_RULE}\n2. Fonts\n{DOUBLE_RULE}\n\n2.1 Plain Sans 4 4.005R\n  \
             Folder:      assets/fonts/plain-sans-4\n  Files:       a.ttf, b.ttf\n  \
             Licence:     OFL-1.1\n  Source:      https://example.org/sans\n  \
             Copyright:   Copyright A. Drawer\n  Texts:       [T1] LICENSE.md\n\n\
             {DOUBLE_RULE}\n3. Code and data taken over into EasyLabs\n{DOUBLE_RULE}\n\n\
             None.\n\n{DOUBLE_RULE}\n4. Rust packages built into the programs\n\
             {DOUBLE_RULE}\n\n4.1 colored 3.1.1\n  Licence:     MPL-2.0\n  \
             Source code: https://crates.io/crates/colored/3.1.1\n  \
             Repository:  https://example.org/colored\n  Authors:     A. Person\n  \
             Texts:       [T2] LICENSE\n               [T1] standard text of MIT (the package \
             contains no text of this licence)\n  MPL-2.0:     Used unmodified.\n               \
             Its source is published.\n\n{DOUBLE_RULE}\n5. Licence texts\n{DOUBLE_RULE}\n\n\
             [T1] OFL-1.1\nUsed by:\n  - Plain Sans 4: LICENSE.md\n{RULE}\nThe font \
             licence.\n{RULE}\n{RULE}\n\n[T2] MPL-2.0\nStandard text, taken from x.\nUsed by:\n  \
             - colored 3.1.1: LICENSE\n{RULE}\nMozilla Public License.\n{RULE}\n\n"
        )
    }

    #[test]
    fn a_file_of_the_generator_is_read_with_every_part() {
        let read = parse(sample().as_bytes()).unwrap();
        assert_eq!(read.list.len(), 2);
        let font = &read.list[0];
        assert_eq!(font.kind, Kind::Font);
        assert_eq!(
            (font.name.as_str(), font.version.as_str()),
            ("Plain Sans 4", "4.005R")
        );
        assert_eq!(font.licence, "OFL-1.1");
        assert_eq!(font.authors.as_deref(), Some("Copyright A. Drawer"));
        let package = &read.list[1];
        assert_eq!(package.name, "colored");
        assert_eq!(package.version, "3.1.1");
        assert_eq!(
            package.source.as_deref(),
            Some("https://crates.io/crates/colored/3.1.1")
        );
        assert_eq!(
            package.repository.as_deref(),
            Some("https://example.org/colored")
        );
        assert_eq!(
            package.notes,
            vec!["MPL-2.0: Used unmodified. Its source is published.".to_owned()]
        );
        assert_eq!(
            package.texts,
            vec![
                Reference {
                    text: 1,
                    origin: Origin::File("LICENSE".to_owned())
                },
                Reference {
                    text: 0,
                    origin: Origin::Standard("MIT".to_owned())
                },
            ]
        );
        // A line of dashes inside a text belongs to it.
        assert_eq!(read.text(0), format!("The font licence.\n{RULE}\n"));
        assert_eq!(read.text(1), "Mozilla Public License.\n");
    }

    #[test]
    fn windows_line_ends_and_a_byte_order_mark_change_nothing() {
        let changed = format!("\u{feff}{}", sample().replace('\n', "\r\n"));
        assert_eq!(parse(changed.as_bytes()), parse(sample().as_bytes()));
    }

    #[test]
    fn code_taken_over_is_part_of_the_list() {
        let with = sample()
            .replace("into EasyLabs (0)", "into EasyLabs (1)")
            .replace("None.\n", "In the crate x:\n\nA notice.\n");
        let read = parse(with.as_bytes()).unwrap();
        let taken = &read.list[1];
        assert_eq!(taken.kind, Kind::TakenOver);
        assert!(read.text(taken.texts[0].text).contains("A notice."));
    }

    #[test]
    fn a_foreign_file_is_refused() {
        for foreign in [
            "",
            "MIT License\n\nCopyright\n",
            "EasyLabs - third-party licences\n",
            "%PDF-1.7\n",
        ] {
            assert!(parse(foreign.as_bytes()).is_err(), "{foreign:?}");
        }
        assert!(parse(&[0xff, 0xfe, 0x00]).is_err(), "not text");
    }

    #[test]
    fn a_file_cut_off_anywhere_is_refused() {
        let whole = sample();
        for end in 0..whole.len() {
            assert!(
                parse(&whole.as_bytes()[..end]).is_err(),
                "a file of the first {end} bytes was accepted"
            );
        }
    }

    #[test]
    fn a_file_that_does_not_keep_what_it_states_is_refused() {
        for (from, to) in [
            ("Fonts (1)", "Fonts (2)"),
            ("programs (1)\n  5", "programs (3)\n  5"),
            ("Licence texts (2)", "Licence texts (1)"),
            ("Licence texts (2)", "Licence texts (3)"),
            ("[T2] LICENSE", "[T9] LICENSE"),
            ("[T2] LICENSE", "[T0] LICENSE"),
            ("[T2] LICENSE", "LICENSE"),
            ("4.1 colored", "4.2 colored"),
            ("  Licence:     MPL-2.0\n", ""),
            ("  Authors:", "  Intruder:"),
            ("\n[T2] MPL", "\n[T3] MPL"),
        ] {
            let changed = sample().replacen(from, to, 1);
            assert_ne!(changed, sample(), "{from:?} is part of the sample");
            assert!(parse(changed.as_bytes()).is_err(), "{from:?} -> {to:?}");
        }
        let followed = format!("{}and more\n", sample());
        assert!(parse(followed.as_bytes()).is_err());
    }

    #[test]
    fn a_field_with_other_characters_does_not_break_the_reader() {
        // The label is read by its width; a character of several bytes across that border
        // must not stop the program.
        let changed = sample().replace("  Authors:     A. Person", "  Authorsäääääää x");
        assert!(parse(changed.as_bytes()).is_err());
    }

    #[test]
    fn the_short_list_names_the_fonts_and_the_packages_of_the_programs() {
        let notices = "\
| Typeface | Release | Upstream | Copyright notice | Licence file |\n\
|---|---|---|---|---|\n\
| Inter | v4.1 | https://example.org/inter | Copyright Inter | `assets/fonts/inter/LICENSE.txt` |\n\
| Font | Licence and notice |\n\
| Hack | MIT |\n\
<!-- publish-check: rust-packages begin -->\n\
| Name | Version | Licence | In the Windows programs |\n\
|---|---|---|---|\n\
| egui | 0.37.0 | MIT OR Apache-2.0 | yes |\n\
| ureq | 3.0.0 | MIT | no |\n\
<!-- publish-check: rust-packages end -->\n";
        let read = short_list(notices);
        let names: Vec<(Kind, &str, &str, &str)> = read
            .list
            .iter()
            .map(|one| {
                (
                    one.kind,
                    one.name.as_str(),
                    one.version.as_str(),
                    one.licence.as_str(),
                )
            })
            .collect();
        assert_eq!(
            names,
            vec![
                (Kind::Font, "Inter", "v4.1", "OFL-1.1"),
                (Kind::Package, "egui", "0.37.0", "MIT OR Apache-2.0"),
            ]
        );
    }

    #[test]
    fn the_notices_built_into_the_program_give_a_short_list() {
        let read = short_list(include_str!("../../../../../THIRD-PARTY-NOTICES.md"));
        let fonts = read
            .list
            .iter()
            .filter(|one| one.kind == Kind::Font)
            .count();
        assert_eq!(fonts, 2);
        assert!(read.list.len() > 100, "{}", read.list.len());
        assert!(read.list.iter().any(|one| one.name == "egui"));
        assert!(read.list.iter().all(|one| {
            !one.name.is_empty() && !one.version.is_empty() && !one.licence.is_empty()
        }));
    }
}
