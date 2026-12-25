//! Media datasets: a folder of pictures, sounds and videos taken into the project, checked,
//! described and removed. Every file is made by the test from bytes it puts together.

mod common;

use common::{Scratch, go, limits, sha256};
use easylabs_data::{
    AnyManifest, Content, DataError, DataLimits, ImportRequest, MediaDescription, MediaFolderCount,
    MediaFormat, MediaImportReport, MediaImportRequest, MediaKind, MediaLabels, MediaLimits,
    MediaSkip, MediaTraining, PhotoDetails, Progress, Stage, UnfinishedStep, check_dataset,
    check_media, count_media_folder, describe_media, import_dataset, import_media, list_datasets,
    load_media_manifest, remove_media, remove_unfinished, unfinished_step,
};
use easylabs_ir::DatasetFormat;
use std::{
    fs,
    ops::ControlFlow,
    path::{Path, PathBuf},
};

/// The CRC-32 of PNG chunks.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// A small valid PNG head of `width` × `height` pixels with `chunks` before `IEND`, made
/// here from bytes. It is no picture anyone can view (it has no image data); nothing in
/// EasyLabs decodes pictures.
fn png(width: u32, height: u32, chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1A\n".to_vec();
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        bytes.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = bytes.len();
        bytes.extend_from_slice(kind);
        bytes.extend_from_slice(data);
        let crc = crc32(&bytes[start..]);
        bytes.extend_from_slice(&crc.to_be_bytes());
    };
    let mut ihdr = width.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    for (kind, data) in chunks {
        chunk(kind, data);
    }
    chunk(b"IEND", &[]);
    bytes
}

/// The start of a JPEG with an EXIF segment, as a camera writes it, and some bytes after.
fn jpeg_with_exif() -> Vec<u8> {
    let mut bytes = b"\xFF\xD8\xFF\xE1\x00\x10Exif\0\0MM\0*\0\0\0\x08".to_vec();
    bytes.extend_from_slice(b"\xFF\xDA\x00\x02");
    bytes.extend_from_slice(&[0x55; 40]);
    bytes.extend_from_slice(b"\xFF\xD9");
    bytes
}

/// A WAV file of a few silent samples.
fn wav() -> Vec<u8> {
    let mut bytes = b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1F\0\0\x80\x3E\0\0\x02\0\x10\0data\x04\0\0\0".to_vec();
    bytes.extend_from_slice(&[0; 4]);
    bytes
}

/// Writes `files` below a new folder `photos` outside the project and returns it.
fn source(scratch: &Scratch, files: &[(&str, &[u8])]) -> PathBuf {
    let folder = scratch.outside.join("photos");
    for (name, bytes) in files {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    fs::create_dir_all(&folder).unwrap();
    folder
}

fn import(
    scratch: &Scratch,
    folder: &Path,
    labels: MediaLabels,
    limits: &DataLimits,
) -> Result<MediaImportReport, DataError> {
    import_media(
        &MediaImportRequest {
            source: folder,
            project: &scratch.project,
            name: "pets",
            labels,
        },
        limits,
        &mut go,
    )
}

fn skipped_reasons(report: &MediaImportReport) -> Vec<(String, &'static str)> {
    report
        .skipped
        .iter()
        .map(|skipped| (skipped.name.clone(), skipped.reason.code()))
        .collect()
}

fn pets() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("cats/a.png", png(32, 16, &[])),
        ("cats/b.jpg", jpeg_with_exif()),
        ("dogs/c.png", png(8, 64, &[])),
        ("top.wav", wav()),
        ("notes.txt", b"just some text\n".to_vec()),
        ("run.exe", b"MZ\x90\0\x03\0\0\0\x04\0".to_vec()),
    ]
}

fn pets_folder(scratch: &Scratch) -> PathBuf {
    let files = pets();
    let borrowed: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(name, bytes)| (*name, &bytes[..]))
        .collect();
    source(scratch, &borrowed)
}

#[test]
fn a_folder_is_taken_in_with_kinds_sizes_checksums_and_labels() {
    let scratch = Scratch::new("media-pets");
    let folder = pets_folder(&scratch);
    let report = import(&scratch, &folder, MediaLabels::FirstFolder, &limits()).unwrap();
    let manifest = &report.manifest;
    assert_eq!(manifest.name, "pets");
    assert_eq!(manifest.schema_version, 1);
    assert_eq!(manifest.training, MediaTraining::NotPossibleYet);
    let rows: Vec<_> = manifest
        .files
        .iter()
        .map(|file| {
            (
                file.name.as_str(),
                file.file.as_str(),
                file.kind,
                file.format,
                file.label.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            (
                "cats/a.png",
                "data/pets/000001.png",
                MediaKind::Image,
                MediaFormat::Png,
                Some("cats")
            ),
            (
                "cats/b.jpg",
                "data/pets/000002.jpg",
                MediaKind::Image,
                MediaFormat::Jpeg,
                Some("cats")
            ),
            (
                "dogs/c.png",
                "data/pets/000003.png",
                MediaKind::Image,
                MediaFormat::Png,
                Some("dogs")
            ),
            (
                "top.wav",
                "data/pets/000004.wav",
                MediaKind::Audio,
                MediaFormat::Wav,
                None
            ),
        ]
    );
    for (file, (_, bytes)) in manifest.files.iter().zip(
        pets()
            .into_iter()
            .filter(|(name, _)| !name.ends_with(".txt") && !name.ends_with(".exe")),
    ) {
        assert_eq!(file.sha256, sha256(&bytes), "{}", file.name);
        assert_eq!(file.bytes, bytes.len() as u64);
        // The copy is the file as it was, byte for byte: nothing removed or changed.
        assert_eq!(fs::read(scratch.project.join(&file.file)).unwrap(), bytes);
    }
    assert_eq!(
        (manifest.files[0].width, manifest.files[0].height),
        (Some(32), Some(16))
    );
    assert_eq!(
        (manifest.files[1].width, manifest.files[1].height),
        (None, None)
    );
    assert_eq!(manifest.files[1].photo_details, Some(PhotoDetails::Found));
    assert_eq!(
        manifest.files[0].photo_details,
        Some(PhotoDetails::NoneFound)
    );
    assert_eq!(manifest.files[3].photo_details, None);
    assert_eq!(
        skipped_reasons(&report),
        [
            ("notes.txt".to_owned(), "EL-DATA-211"),
            ("run.exe".to_owned(), "EL-DATA-210"),
        ]
    );
    assert_eq!(report.skipped_count, 2);
    assert_eq!(report.files, 4);
    assert_eq!(report.photo_details.found, 1);
    assert_eq!(report.photo_details.none_found, 2);
    assert_eq!(report.unlabeled, 1);
    assert!(report.left_over.is_empty());
    assert_eq!(report.manifest_file, "data/pets.json");
    // The source is unchanged.
    for (name, bytes) in pets() {
        assert_eq!(fs::read(folder.join(name)).unwrap(), bytes);
    }
    assert_eq!(
        scratch.project_tree(),
        [
            "data/",
            "data/pets.json",
            "data/pets/",
            "data/pets/000001.png",
            "data/pets/000002.jpg",
            "data/pets/000003.png",
            "data/pets/000004.wav",
        ]
    );

    let checked = check_media(&scratch.dataset("pets"), &limits(), &mut go).unwrap();
    assert_eq!((checked.files, checked.bytes), (4, report.bytes));
    let described = describe_media(&scratch.dataset("pets"), &limits(), &mut go).unwrap();
    assert_eq!(
        described,
        MediaDescription {
            files: 4,
            bytes: report.bytes,
            kinds: vec![(MediaKind::Image, 3), (MediaKind::Audio, 1)],
            formats: vec![
                (MediaFormat::Png, 2),
                (MediaFormat::Jpeg, 1),
                (MediaFormat::Wav, 1)
            ],
            labels: vec![("cats".to_owned(), 2), ("dogs".to_owned(), 1)],
            label_count: 2,
            unlabeled: 1,
            duplicates: 0,
            mismatched: 0,
            photo_details: report.photo_details,
            widths: Some((8, 32)),
            heights: Some((16, 64)),
            training: MediaTraining::NotPossibleYet,
        }
    );
    let list = list_datasets(&scratch.project, &limits()).unwrap();
    assert_eq!(list.datasets.len(), 1);
    assert!(
        matches!(&list.datasets[0].manifest, Ok(AnyManifest::Media(found)) if found == manifest)
    );
    assert_eq!(
        load_media_manifest(&scratch.dataset("pets"), &limits()).unwrap(),
        *manifest
    );
    scratch.remove();
}

#[test]
fn the_manifest_holds_no_details_of_the_machine() {
    let scratch = Scratch::new("media-private");
    let folder = pets_folder(&scratch);
    import(&scratch, &folder, MediaLabels::FirstFolder, &limits()).unwrap();
    let text = fs::read_to_string(scratch.project.join("data/pets.json")).unwrap();
    let root = scratch.root.to_string_lossy().into_owned();
    let mut forbidden = vec![
        root.clone(),
        root.replace('\\', "/"),
        root.replace('\\', "\\\\"),
        "photos".to_owned(),
        "outside".to_owned(),
    ];
    for variable in ["USERNAME", "USER", "USERPROFILE", "HOME", "COMPUTERNAME"] {
        if let Ok(value) = std::env::var(variable)
            && value.len() >= 3
        {
            forbidden.push(value);
        }
    }
    for word in &forbidden {
        assert!(
            !text.contains(word.as_str()),
            "the manifest names {word:?}:\n{text}"
        );
    }
    // Only the documented fields, and none of them a time.
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    let keys = |object: &serde_json::Value| -> Vec<String> {
        let mut keys: Vec<String> = object.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    };
    assert_eq!(
        keys(&value),
        ["files", "kind", "name", "schema_version", "training"]
    );
    for file in value["files"].as_array().unwrap() {
        for key in keys(file) {
            assert!(
                [
                    "name",
                    "file",
                    "kind",
                    "format",
                    "bytes",
                    "sha256",
                    "label",
                    "width",
                    "height",
                    "photo_details"
                ]
                .contains(&key.as_str()),
                "{key}"
            );
        }
    }
    assert!(!text.contains("time") && !text.contains("modified") && !text.contains("created"));
    scratch.remove();
}

#[test]
fn the_content_decides_the_kind_and_a_wrong_extension_is_reported() {
    let scratch = Scratch::new("media-content");
    let picture = png(4, 4, &[]);
    let mut cut = png(4, 4, &[]);
    cut.truncate(20);
    let folder = source(
        &scratch,
        &[
            ("picture.jpg", &picture),
            ("song.png", &wav()),
            ("virus.png", b"MZ\x90\0\x03\0\0\0"),
            ("script.jpg", b"#!/bin/sh\nrm -rf /\n"),
            ("fake.png", b"this is not a picture"),
            ("broken.png", &cut),
            ("empty.png", b""),
        ],
    );
    let report = import(&scratch, &folder, MediaLabels::None, &limits()).unwrap();
    let rows: Vec<_> = report
        .manifest
        .files
        .iter()
        .map(|file| (file.name.as_str(), file.format, file.file.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            ("picture.jpg", MediaFormat::Png, "data/pets/000001.png"),
            ("song.png", MediaFormat::Wav, "data/pets/000002.wav"),
        ]
    );
    let mismatched: Vec<_> = report
        .mismatched
        .iter()
        .map(|found| (found.name.as_str(), found.format))
        .collect();
    assert_eq!(
        mismatched,
        [
            ("picture.jpg", MediaFormat::Png),
            ("song.png", MediaFormat::Wav)
        ]
    );
    assert_eq!(report.mismatched_count, 2);
    assert_eq!(
        skipped_reasons(&report),
        [
            ("broken.png".to_owned(), "EL-DATA-212"),
            ("empty.png".to_owned(), "EL-DATA-209"),
            ("fake.png".to_owned(), "EL-DATA-211"),
            ("script.jpg".to_owned(), "EL-DATA-210"),
            ("virus.png".to_owned(), "EL-DATA-210"),
        ]
    );
    assert!(matches!(
        &report.skipped[0].reason,
        MediaSkip::Damaged { format } if format == "PNG"
    ));
    let described = describe_media(&scratch.dataset("pets"), &limits(), &mut go).unwrap();
    assert_eq!(described.mismatched, 2);
    scratch.remove();
}

#[test]
fn a_folder_with_nothing_to_take_leaves_nothing() {
    let scratch = Scratch::new("media-nothing");
    let folder = source(&scratch, &[("a.txt", b"text"), ("b.exe", b"MZ")]);
    let error = import(&scratch, &folder, MediaLabels::None, &limits()).unwrap_err();
    assert!(
        matches!(&error, DataError::NoMedia { folder, skipped: 2 } if folder == "photos"),
        "{error:?}"
    );
    assert_eq!(error.code(), "EL-DATA-036");
    assert!(
        scratch.project_tree().is_empty(),
        "{:?}",
        scratch.project_tree()
    );
    // A file is no folder.
    let file = scratch.outside.join("photos").join("a.txt");
    let error = import(&scratch, &file, MediaLabels::None, &limits()).unwrap_err();
    assert_eq!(error.code(), "EL-DATA-018");
    scratch.remove();
}

#[test]
fn names_that_could_deceive_are_skipped_and_shown_as_they_are() {
    let scratch = Scratch::new("media-deceive");
    let picture = png(2, 2, &[]);
    let folder = source(
        &scratch,
        &[
            ("photo\u{202E}gnp.exe", &picture),
            ("zero\u{200B}width.png", &picture),
            ("cafe\u{0301}.png", &picture),
            (" leading.png", &picture),
            ("plain.png", &picture),
        ],
    );
    let report = import(&scratch, &folder, MediaLabels::None, &limits()).unwrap();
    let names: Vec<&str> = report
        .manifest
        .files
        .iter()
        .map(|file| file.name.as_str())
        .collect();
    assert_eq!(names, ["plain.png"]);
    let mut skipped = skipped_reasons(&report);
    skipped.sort();
    assert_eq!(
        skipped,
        [
            (" leading.png".to_owned(), "EL-DATA-203"),
            ("cafe<U+0301>.png".to_owned(), "EL-DATA-204"),
            ("photo<U+202E>gnp.exe".to_owned(), "EL-DATA-204"),
            ("zero<U+200B>width.png".to_owned(), "EL-DATA-204"),
        ]
    );
    scratch.remove();
}

/// Makes `link` a link to the folder `target`: a junction on Windows, which needs no
/// administrator rights, a symbolic link elsewhere. Judged by its result.
fn folder_link(link: &Path, target: &Path) {
    easylabs_ir::test_links::link_folder(link, target);
}

#[test]
fn links_and_junctions_in_the_source_are_never_followed() {
    let scratch = Scratch::new("media-link");
    let secret = scratch.outside.join("secret");
    fs::create_dir_all(&secret).unwrap();
    fs::write(secret.join("private.png"), png(9, 9, &[])).unwrap();
    let folder = source(&scratch, &[("plain.png", &png(2, 2, &[]))]);
    folder_link(&folder.join("elsewhere"), &secret);
    let report = import(&scratch, &folder, MediaLabels::FirstFolder, &limits()).unwrap();
    let names: Vec<&str> = report
        .manifest
        .files
        .iter()
        .map(|file| file.name.as_str())
        .collect();
    assert_eq!(names, ["plain.png"]);
    assert_eq!(
        skipped_reasons(&report),
        [("elsewhere".to_owned(), "EL-DATA-201")]
    );
    let text = fs::read_to_string(scratch.project.join("data/pets.json")).unwrap();
    assert!(!text.contains("private") && !text.contains("secret"));
    easylabs_ir::test_links::remove_link(&folder.join("elsewhere"));
    // The folder chosen is itself a link: refused, not followed.
    let linked = scratch.outside.join("linked");
    folder_link(&linked, &secret);
    let request = MediaImportRequest {
        source: &linked,
        project: &scratch.project,
        name: "other",
        labels: MediaLabels::None,
    };
    let error = import_media(&request, &limits(), &mut go).unwrap_err();
    assert!(
        matches!(&error, DataError::LinkedFolder { folder } if folder == "linked"),
        "{error:?}"
    );
    assert_eq!(error.code(), "EL-DATA-037");
    easylabs_ir::test_links::remove_link(&linked);
    assert!(secret.join("private.png").exists());
    scratch.remove();
}

/// Elsewhere there are no data streams, and a file can really have such a name. It is not
/// taken and named, since on Windows it could not be a file of its own.
#[cfg(not(windows))]
#[test]
fn a_file_named_like_a_data_stream_is_skipped_and_named() {
    let scratch = Scratch::new("media-stream");
    let picture = png(3, 3, &[]);
    let folder = source(
        &scratch,
        &[("a.png", &picture), ("a.png:hidden", &png(7, 7, &[]))],
    );
    let report = import(&scratch, &folder, MediaLabels::None, &limits()).unwrap();
    assert_eq!(report.manifest.files.len(), 1);
    assert_eq!(report.manifest.files[0].name, "a.png");
    assert_eq!(report.manifest.files[0].sha256, sha256(&picture));
    assert_eq!(
        skipped_reasons(&report),
        [("a.png:hidden".to_owned(), "EL-DATA-203")]
    );
    scratch.remove();
}

#[cfg(windows)]
#[test]
fn an_alternate_data_stream_is_neither_listed_nor_copied() {
    let scratch = Scratch::new("media-stream");
    let main = png(3, 3, &[]);
    let folder = source(&scratch, &[("a.png", &main)]);
    // A second stream of the same file, holding another picture.
    fs::write(folder.join("a.png:hidden"), png(7, 7, &[])).unwrap();
    assert_eq!(
        fs::read(folder.join("a.png:hidden")).unwrap(),
        png(7, 7, &[])
    );
    let report = import(&scratch, &folder, MediaLabels::None, &limits()).unwrap();
    assert_eq!(report.manifest.files.len(), 1);
    assert_eq!(report.manifest.files[0].name, "a.png");
    assert_eq!(report.manifest.files[0].sha256, sha256(&main));
    assert_eq!(report.skipped_count, 0);
    scratch.remove();
}

fn media(change: impl FnOnce(&mut MediaLimits)) -> DataLimits {
    let mut limits = limits();
    change(&mut limits.media);
    limits
}

#[test]
fn a_source_beyond_the_limits_is_refused_as_a_whole_and_leaves_nothing() {
    let scratch = Scratch::new("media-limits");
    let picture = png(2, 2, &[]);
    let folder = source(
        &scratch,
        &[
            ("a.png", &picture),
            ("b.png", &picture),
            ("c.png", &picture),
            ("d.txt", b"x"),
        ],
    );
    let cases = [
        (media(|media| media.max_files = 2), "EL-DATA-034"),
        (
            media(|media| media.max_total_bytes = 2 * picture.len() as u64),
            "EL-DATA-035",
        ),
        (media(|media| media.max_source_entries = 3), "EL-DATA-038"),
    ];
    for (limits, code) in cases {
        let error = import(&scratch, &folder, MediaLabels::None, &limits).unwrap_err();
        assert_eq!(error.code(), code, "{error:?}");
        assert!(
            scratch.project_tree().is_empty(),
            "{code}: {:?}",
            scratch.project_tree()
        );
    }
    // Exactly at the limits, it is taken.
    let exact = media(|media| {
        media.max_files = 3;
        media.max_total_bytes = 3 * picture.len() as u64;
        media.max_source_entries = 4;
    });
    import(&scratch, &folder, MediaLabels::None, &exact).unwrap();
    scratch.remove();
}

/// What is counted before an import is what the import looks at: with a bound of as many
/// entries as were counted it goes through, with one less it is refused.
#[test]
fn a_folder_is_counted_as_the_import_looks_at_it() {
    let scratch = Scratch::new("media-count");
    let folder = pets_folder(&scratch);
    fs::create_dir_all(folder.join("deep/er")).unwrap();
    fs::write(folder.join("deep/er/note.txt"), b"x").unwrap();
    let count = |depth: usize, most: u64| {
        let limits = media(|media| media.max_depth = depth);
        count_media_folder(&folder, &limits, most, &mut go).unwrap()
    };
    let all = count(4, 1_000);
    assert!(all.complete);
    assert!(all.files > 0 && all.files < all.entries, "{all:?}");
    let entries = usize::try_from(all.entries).unwrap();
    for (most, taken) in [(entries - 1, false), (entries, true)] {
        let limits = media(|media| media.max_source_entries = most);
        let done = import(&scratch, &folder, MediaLabels::None, &limits);
        assert_eq!(done.is_ok(), taken, "{most}: {done:?}");
    }
    // Only what is directly in the folder; and no more than asked for.
    let flat = count(0, 1_000);
    assert_eq!(
        flat.entries,
        fs::read_dir(&folder).unwrap().count() as u64,
        "{flat:?}"
    );
    assert_eq!(count(4, 2).entries, 2);
    assert!(!count(4, 2).complete);
    assert!(count(4, all.entries).complete);
    // An empty folder is counted, a file and a cancelled count are not.
    let empty = scratch.outside.join("empty");
    fs::create_dir(&empty).unwrap();
    assert_eq!(
        count_media_folder(&empty, &limits(), 10, &mut go),
        Ok(MediaFolderCount {
            files: 0,
            entries: 0,
            complete: true
        })
    );
    let file = folder.join("deep/er/note.txt");
    let error = count_media_folder(&file, &limits(), 10, &mut go).unwrap_err();
    assert!(matches!(error, DataError::NotAFolder { .. }), "{error:?}");
    let stopped = count_media_folder(&folder, &limits(), 10, &mut |_| ControlFlow::Break(()));
    assert_eq!(stopped, Err(DataError::Cancelled));
    scratch.remove();
}

/// An import that runs is known as running, one that was stopped by what it took in.
#[test]
fn an_unfinished_step_is_running_or_a_stopped_import_of_media_or_something_else() {
    let scratch = Scratch::new("media-step");
    let folder = pets_folder(&scratch);
    let (mut steps, mut removals) = (Vec::new(), Vec::new());
    let request = MediaImportRequest {
        source: &folder,
        project: &scratch.project,
        name: "pets",
        labels: MediaLabels::None,
    };
    import_media(&request, &limits(), &mut |progress| {
        if progress.stage == Stage::Copying {
            let dataset = scratch.dataset("pets");
            steps.push(unfinished_step(&dataset, &limits()));
            removals.push(remove_unfinished(&dataset, &limits()));
        }
        ControlFlow::Continue(())
    })
    .unwrap();
    assert!(!steps.is_empty());
    for step in steps {
        assert_eq!(step, Ok(UnfinishedStep::Running));
    }
    for removal in removals {
        assert!(matches!(removal, Err(DataError::Io { .. })), "{removal:?}");
    }
    check_media(&scratch.dataset("pets"), &limits(), &mut go).unwrap();

    let head = |name: &str| format!("{{\"journal\":{{\"version\":1,\"dataset\":\"{name}\"}}}}\n");
    let media = format!("{}{{\"media\":{{}}}}\n", head("media"));
    let text = format!(
        "{}{{\"folder\":{{\"path\":\"data/text\"}}}}\n",
        head("text")
    );
    for (name, journal, step) in [
        ("media", media, UnfinishedStep::Media),
        ("text", text, UnfinishedStep::Other),
        ("first", head("first"), UnfinishedStep::Other),
        ("empty", String::new(), UnfinishedStep::Other),
    ] {
        let file = scratch.project.join(format!("data/.{name}.journal"));
        fs::write(file, journal).unwrap();
        let dataset = scratch.dataset(name);
        assert_eq!(unfinished_step(&dataset, &limits()), Ok(step), "{name}");
        assert_eq!(remove_unfinished(&dataset, &limits()), Ok(1), "{name}");
    }
    fs::write(scratch.project.join("data/.broken.journal"), b"x\n").unwrap();
    let error = unfinished_step(&scratch.dataset("broken"), &limits()).unwrap_err();
    assert!(matches!(error, DataError::Journal { .. }), "{error:?}");
    scratch.remove();
}

#[test]
fn files_beyond_the_limits_for_one_file_are_skipped_and_named() {
    let scratch = Scratch::new("media-skip-limits");
    let small = png(2, 2, &[]);
    let large = png(2, 2, &[(b"tEXt", &[b'x'; 200])]);
    let folder = source(
        &scratch,
        &[
            ("a.png", &small),
            ("large.png", &large),
            ("a-name-that-is-rather-long.png", &small),
            ("one/two/deep.png", &small),
            ("a-long-label-folder/x.png", &small),
        ],
    );
    let limits = media(|media| {
        media.max_file_bytes = small.len() as u64;
        media.max_name_bytes = 26;
        media.max_depth = 1;
        media.max_label_bytes = 6;
    });
    let report = import(&scratch, &folder, MediaLabels::FirstFolder, &limits).unwrap();
    let names: Vec<&str> = report
        .manifest
        .files
        .iter()
        .map(|file| file.name.as_str())
        .collect();
    assert_eq!(names, ["a.png"]);
    let mut skipped = skipped_reasons(&report);
    skipped.sort();
    assert_eq!(
        skipped,
        [
            ("a-long-label-folder/x.png".to_owned(), "EL-DATA-213"),
            ("a-name-that-is-rather-long.png".to_owned(), "EL-DATA-207"),
            ("large.png".to_owned(), "EL-DATA-208"),
            ("one/two".to_owned(), "EL-DATA-206"),
        ]
    );
    scratch.remove();
}

#[test]
fn the_report_lists_a_bounded_number_of_skipped_files_and_counts_all() {
    let scratch = Scratch::new("media-listed");
    let mut files: Vec<(String, Vec<u8>)> = (0..40)
        .map(|index| (format!("note{index:02}.txt"), b"text".to_vec()))
        .collect();
    files.push(("z.png".to_owned(), png(1, 1, &[])));
    let borrowed: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(name, bytes)| (name.as_str(), &bytes[..]))
        .collect();
    let folder = source(&scratch, &borrowed);
    let report = import(&scratch, &folder, MediaLabels::None, &limits()).unwrap();
    assert_eq!(report.skipped.len(), limits().max_listed);
    assert_eq!(report.skipped_count, 40);
    scratch.remove();
}

#[test]
fn limits_of_zero_are_refused() {
    for field in [
        "media.max_files",
        "media.max_file_bytes",
        "media.max_total_bytes",
        "media.max_name_bytes",
        "media.max_label_bytes",
        "media.max_source_entries",
    ] {
        let limits = media(|media| match field {
            "media.max_files" => media.max_files = 0,
            "media.max_file_bytes" => media.max_file_bytes = 0,
            "media.max_total_bytes" => media.max_total_bytes = 0,
            "media.max_name_bytes" => media.max_name_bytes = 0,
            "media.max_label_bytes" => media.max_label_bytes = 0,
            _ => media.max_source_entries = 0,
        });
        let error = limits.check().unwrap_err();
        assert!(
            matches!(&error, DataError::InvalidLimits { field: found, .. } if *found == field),
            "{error:?}"
        );
    }
    // A depth of 0 is a bound: only the files directly in the folder.
    media(|media| media.max_depth = 0).check().unwrap();
}

/// What to do to a media dataset after it was taken in.
enum Change {
    SameSize,
    Shorter,
    Removed,
    ExtraFile,
    ExtraFolder,
    ManifestWidth,
}

#[test]
fn a_file_changed_after_the_import_is_noticed_by_every_step() {
    let changes = [
        (Change::SameSize, "EL-DATA-024"),
        (Change::Shorter, "EL-DATA-023"),
        (Change::Removed, "EL-DATA-032"),
        (Change::ExtraFile, "EL-DATA-033"),
        (Change::ExtraFolder, "EL-DATA-033"),
        (Change::ManifestWidth, "EL-DATA-031"),
    ];
    for (change, code) in changes {
        let scratch = Scratch::new("media-changed");
        let folder = pets_folder(&scratch);
        import(&scratch, &folder, MediaLabels::FirstFolder, &limits()).unwrap();
        let first = scratch.project.join("data/pets/000001.png");
        match change {
            Change::SameSize => {
                let mut bytes = fs::read(&first).unwrap();
                let last = bytes.len() - 1;
                bytes[last] ^= 0xFF;
                fs::write(&first, bytes).unwrap();
            }
            Change::Shorter => {
                let bytes = fs::read(&first).unwrap();
                fs::write(&first, &bytes[..bytes.len() - 1]).unwrap();
            }
            Change::Removed => fs::remove_file(&first).unwrap(),
            Change::ExtraFile => {
                fs::write(scratch.project.join("data/pets/000009.png"), png(1, 1, &[])).unwrap();
            }
            Change::ExtraFolder => fs::create_dir(scratch.project.join("data/pets/more")).unwrap(),
            Change::ManifestWidth => {
                let path = scratch.project.join("data/pets.json");
                let text = fs::read_to_string(&path).unwrap();
                fs::write(&path, text.replacen("\"width\": 32", "\"width\": 33", 1)).unwrap();
            }
        }
        let before = scratch.project_tree();
        let pets = scratch.dataset("pets");
        let checked = check_media(&pets, &limits(), &mut go).unwrap_err();
        assert_eq!(checked.code(), code, "check: {checked:?}");
        let described = describe_media(&pets, &limits(), &mut go).unwrap_err();
        assert_eq!(described.code(), code, "describe: {described:?}");
        // Removing removes nothing that changed or that it did not make, and then nothing
        // at all.
        let removed = remove_media(&pets, &limits());
        match change {
            Change::Removed => {
                // The copies that are left are unchanged: they are removed, the missing
                // one is not missed.
                assert_eq!(removed, Ok(4));
                assert_eq!(scratch.project_tree(), ["data/"]);
            }
            Change::ManifestWidth => {
                // The manifest is what was changed; its copies are unchanged.
                assert_eq!(removed, Ok(5));
                assert_eq!(scratch.project_tree(), ["data/"]);
            }
            _ => {
                let error = removed.unwrap_err();
                assert_eq!(error.code(), "EL-DATA-025", "remove: {error:?}");
                assert_eq!(scratch.project_tree(), before);
            }
        }
        scratch.remove();
    }
}

#[test]
fn removing_a_media_dataset_removes_what_the_import_made_and_nothing_else() {
    let scratch = Scratch::new("media-remove");
    fs::create_dir_all(scratch.project.join("data")).unwrap();
    fs::write(scratch.project.join("data/readme.txt"), b"mine").unwrap();
    let before = scratch.project_tree();
    let folder = pets_folder(&scratch);
    let report = import(&scratch, &folder, MediaLabels::None, &limits()).unwrap();
    assert_eq!(
        remove_media(&scratch.dataset("pets"), &limits()),
        Ok(report.files + 1)
    );
    assert_eq!(scratch.project_tree(), before);
    // Nothing left: nothing to remove.
    assert_eq!(remove_media(&scratch.dataset("pets"), &limits()), Ok(0));
    // The source is untouched.
    for (name, bytes) in pets() {
        assert_eq!(fs::read(folder.join(name)).unwrap(), bytes);
    }
    scratch.remove();
}

#[test]
fn text_and_media_datasets_stay_apart() {
    let scratch = Scratch::new("media-text");
    scratch.import("notes", DatasetFormat::Text, b"one\ntwo\n");
    let folder = pets_folder(&scratch);
    import(&scratch, &folder, MediaLabels::None, &limits()).unwrap();
    let pets = scratch.dataset("pets");
    let notes = scratch.dataset("notes");
    let error = check_dataset(&pets, &Content::Any, &limits(), &mut go).unwrap_err();
    assert!(
        matches!(&error, DataError::NotText { dataset } if dataset == "pets"),
        "{error:?}"
    );
    assert_eq!(error.code(), "EL-DATA-029");
    for error in [
        check_media(&notes, &limits(), &mut go).unwrap_err(),
        describe_media(&notes, &limits(), &mut go).unwrap_err(),
        remove_media(&notes, &limits()).unwrap_err(),
        load_media_manifest(&notes, &limits()).unwrap_err(),
    ] {
        assert_eq!(error.code(), "EL-DATA-030", "{error:?}");
    }
    // A name is one dataset, whatever its kind.
    let source = scratch.source("more.txt", b"three\n");
    let error = import_dataset(
        &ImportRequest {
            source: &source,
            project: &scratch.project,
            name: "pets",
            split: "train",
            format: DatasetFormat::Text,
            content: &Content::Any,
        },
        &limits(),
        &mut go,
    )
    .unwrap_err();
    assert_eq!(error.code(), "EL-DATA-013");
    let request = MediaImportRequest {
        source: &folder,
        project: &scratch.project,
        name: "notes",
        labels: MediaLabels::None,
    };
    assert_eq!(
        import_media(&request, &limits(), &mut go)
            .unwrap_err()
            .code(),
        "EL-DATA-013"
    );
    let request = MediaImportRequest {
        name: "PETS",
        ..request
    };
    assert_eq!(
        import_media(&request, &limits(), &mut go)
            .unwrap_err()
            .code(),
        "EL-DATA-027"
    );
    let list = list_datasets(&scratch.project, &limits()).unwrap();
    let kinds: Vec<(&str, bool)> = list
        .datasets
        .iter()
        .map(|listed| {
            (
                listed.name.as_str(),
                matches!(listed.manifest, Ok(AnyManifest::Media(_))),
            )
        })
        .collect();
    assert_eq!(kinds, [("notes", false), ("pets", true)]);
    // The text dataset reads as before.
    check_dataset(&notes, &Content::Any, &limits(), &mut go).unwrap();
    scratch.remove();
}

#[test]
fn a_dataset_beyond_the_limits_is_named_as_such_and_not_as_damaged() {
    let scratch = Scratch::new("media-beyond");
    let folder = pets_folder(&scratch);
    let report = import(&scratch, &folder, MediaLabels::None, &limits()).unwrap();
    let files = report.manifest.files.len() as u64;
    let bytes: u64 = report.manifest.files.iter().map(|file| file.bytes).sum();
    let dataset = scratch.dataset("pets");
    for narrow in [
        media(|media| media.max_files = 3),
        media(|media| media.max_total_bytes = bytes - 1),
    ] {
        let expected = DataError::MediaBeyondLimits {
            dataset: "pets".to_owned(),
            files,
            bytes,
            max_files: narrow.media.max_files as u64,
            max_bytes: narrow.media.max_total_bytes,
        };
        assert_eq!(expected.code(), "EL-DATA-042");
        assert_eq!(
            load_media_manifest(&dataset, &narrow).unwrap_err(),
            expected
        );
        let listed = list_datasets(&scratch.project, &narrow).unwrap().datasets;
        assert_eq!(listed[0].manifest.as_ref().unwrap_err(), &expected);
        assert_eq!(remove_media(&dataset, &narrow).unwrap_err(), expected);
    }
    // Exactly as large as the limits is not beyond them.
    let fitting = media(|media| {
        media.max_files = report.manifest.files.len();
        media.max_total_bytes = bytes;
    });
    assert!(load_media_manifest(&dataset, &fitting).is_ok());

    // A manifest too long to be read is still known as one of media, never as damaged text.
    let path = scratch.project.join("data/pets.json");
    let mut text = fs::read_to_string(&path).unwrap();
    let tight = media(|media| {
        media.max_files = 1;
        media.max_name_bytes = 1;
        media.max_label_bytes = 1;
    });
    let most = tight.media.max_manifest_bytes(&tight.project);
    text.push_str(&" ".repeat(usize::try_from(most).unwrap()));
    fs::write(&path, &text).unwrap();
    let as_text = easylabs_data::load_manifest(&dataset, &tight).unwrap_err();
    assert_eq!(as_text.code(), "EL-DATA-029", "{as_text}");
    let as_media = load_media_manifest(&dataset, &tight).unwrap_err();
    assert_eq!(as_media.code(), "EL-DATA-031", "{as_media}");
    // Text that is as long is not taken for media.
    let words = text.replacen("\"kind\": \"media\"", "\"kind\": \"words\"", 1);
    assert_ne!(words, text);
    fs::write(&path, words).unwrap();
    let as_text = easylabs_data::load_manifest(&dataset, &tight).unwrap_err();
    assert_ne!(as_text.code(), "EL-DATA-029", "{as_text}");
    scratch.remove();
}

#[test]
fn a_manifest_of_another_version_or_with_forged_paths_is_refused() {
    let scratch = Scratch::new("media-forged");
    let folder = pets_folder(&scratch);
    import(&scratch, &folder, MediaLabels::None, &limits()).unwrap();
    let path = scratch.project.join("data/pets.json");
    let original = fs::read_to_string(&path).unwrap();
    let forged = [
        original.replacen("\"schema_version\": 1", "\"schema_version\": 2", 1),
        original.replacen("\"schema_version\": 1", "\"schema_version\": 0", 1),
        original.replacen(
            "data/pets/000001.png",
            "data/pets/../../outside/photos/cats/a.png",
            1,
        ),
        original.replacen("data/pets/000001.png", "data/other/000001.png", 1),
        original.replacen("\"cats/a.png\"", "\"../a.png\"", 1),
        original.replacen("\"cats/a.png\"", "\"CON.png\"", 1),
        original
            .replacen("\"cats/a.png\"", "\"Cats/B.jpg\"", 1)
            .replacen("\"cats/b.jpg\"", "\"cats/b.JPG\"", 1),
        original.replacen("\"cats/a.png\"", "\"a\\u202Eb.png\"", 1),
        original.replacen("\"not_possible_yet\"", "\"possible\"", 1),
        original.replacen("\"kind\": \"image\"", "\"kind\": \"audio\"", 1),
        original.replacen(
            "{\n      \"name\": \"cats/a.png\"",
            "{\n      \"when\": 1,\n      \"name\": \"cats/a.png\"",
            1,
        ),
    ];
    for text in forged {
        assert_ne!(text, original);
        fs::write(&path, &text).unwrap();
        let error = check_media(&scratch.dataset("pets"), &limits(), &mut go).unwrap_err();
        assert_eq!(error.code(), "EL-DATA-031", "{text}\n{error:?}");
    }
    fs::write(
        &path,
        original.replacen("\"schema_version\": 1", "\"schema_version\": 2", 1),
    )
    .unwrap();
    let error = load_media_manifest(&scratch.dataset("pets"), &limits()).unwrap_err();
    assert!(error.to_string().contains("version 2"), "{error}");
    scratch.remove();
}

#[test]
fn a_cancelled_media_import_leaves_nothing() {
    for stage in [Stage::Collecting, Stage::Copying] {
        let scratch = Scratch::new("media-cancel");
        let folder = pets_folder(&scratch);
        let mut seen = 0;
        let mut cancel = |progress: Progress| {
            if progress.stage == stage {
                seen += 1;
                if seen == 2 {
                    return ControlFlow::Break(());
                }
            }
            ControlFlow::Continue(())
        };
        let request = MediaImportRequest {
            source: &folder,
            project: &scratch.project,
            name: "pets",
            labels: MediaLabels::None,
        };
        let error = import_media(&request, &limits(), &mut cancel).unwrap_err();
        assert_eq!(error, DataError::Cancelled, "{stage:?}");
        assert!(
            scratch.project_tree().is_empty() || scratch.project_tree() == ["data/"],
            "{stage:?}: {:?}",
            scratch.project_tree()
        );
        scratch.remove();
    }
}

/// A media import that fails after the temporary file of a copied file could not be
/// removed names that file with its error, as an import of text does, and keeps the journal
/// as its proof. Here a virus scanner holds each copy open without letting anyone remove it,
/// and the person cancels once the first copy has its name; the import notices that at its
/// next report of progress.
#[cfg(windows)]
#[test]
fn a_failed_media_import_names_the_temporary_files_that_stay() {
    use easylabs_ir::faults::{FileSystem, on_this_thread};
    use std::{cell::RefCell, fs::File, os::windows::fs::OpenOptionsExt, rc::Rc};
    let scratch = Scratch::new("media-left");
    let folder = pets_folder(&scratch);
    let held: Rc<RefCell<Vec<File>>> = Rc::default();
    let scanner = {
        let held = Rc::clone(&held);
        FileSystem {
            link: Box::new(move |from, to| {
                let file = fs::OpenOptions::new()
                    .read(true)
                    // Reading and writing are shared, removing is not.
                    .share_mode(0x1 | 0x2)
                    .open(from)?;
                held.borrow_mut().push(file);
                fs::hard_link(from, to)
            }),
            ..FileSystem::default()
        }
    };
    let named = Rc::clone(&held);
    let mut cancel = |_: Progress| {
        if named.borrow().is_empty() {
            ControlFlow::Continue(())
        } else {
            ControlFlow::Break(())
        }
    };
    let request = MediaImportRequest {
        source: &folder,
        project: &scratch.project,
        name: "pets",
        labels: MediaLabels::None,
    };
    let error =
        on_this_thread(scanner, || import_media(&request, &limits(), &mut cancel)).unwrap_err();
    let tree = scratch.project_tree();
    held.borrow_mut().clear();
    assert_eq!(error.code(), "EL-DATA-003", "{error}");
    // Every temporary file that stays is named, by its path inside the project.
    let mut named: Vec<String> = error
        .left_over()
        .iter()
        .map(|left| left.shown.clone())
        .collect();
    named.sort();
    let staying: Vec<String> = tree
        .iter()
        .filter(|path| path.ends_with(".tmp"))
        .cloned()
        .collect();
    assert!(!staying.is_empty(), "{tree:?}");
    assert_eq!(named, staying, "{error}");
    assert!(tree.contains(&"data/.pets.journal".to_owned()), "{tree:?}");
    for path in &staying {
        assert!(error.to_string().contains(path.as_str()), "{error}");
    }
    scratch.remove();
}

/// Two names that differ only in case can only lie in one folder where the folder is case
/// sensitive. Windows makes a folder so with `fsutil`; where that is not possible, the test
/// says so and checks nothing. The first name in the order of their bytes is taken
/// ("A.png" before "a.png"), whatever order the two files were made in and the file system
/// lists them in.
#[test]
fn of_names_that_differ_only_in_case_the_first_is_taken_and_the_second_named() {
    for (test, order) in [
        ("media-case", ["A.png", "a.png"]),
        ("media-case-reversed", ["a.png", "A.png"]),
    ] {
        let scratch = Scratch::new(test);
        let Some(folder) = case_sensitive_folder(&scratch, order) else {
            scratch.remove();
            return;
        };
        let report = import(&scratch, &folder, MediaLabels::None, &limits()).unwrap();
        let names: Vec<&str> = report
            .manifest
            .files
            .iter()
            .map(|file| file.name.as_str())
            .collect();
        assert_eq!(names, ["A.png"], "{order:?}");
        assert_eq!(
            skipped_reasons(&report),
            [("a.png".to_owned(), "EL-DATA-205")],
            "{order:?}"
        );
        assert!(
            matches!(&report.skipped[0].reason, MediaSkip::NameCase { other } if other == "A.png"),
            "{order:?}"
        );
        scratch.remove();
    }
}

/// A case sensitive folder outside the project of `scratch` with a picture under each of
/// `names`, written in this order, or `None` (said on the error output) where the folder
/// cannot be made case sensitive. Linux tells the case apart in every folder.
fn case_sensitive_folder(scratch: &Scratch, names: [&str; 2]) -> Option<PathBuf> {
    let folder = scratch.outside.join("photos");
    fs::create_dir_all(&folder).unwrap();
    if cfg!(windows) {
        let made = std::process::Command::new("fsutil.exe")
            .args(["file", "setCaseSensitiveInfo"])
            .arg(&folder)
            .arg("enable")
            .output();
        if !made.is_ok_and(|made| made.status.success()) {
            eprintln!("this file system cannot make a folder case sensitive; nothing was checked");
            return None;
        }
    }
    fs::write(folder.join(names[0]), png(1, 1, &[])).unwrap();
    // `fsutil` can report success while the folder still treats both names as one, as on a
    // computer without the support for case sensitive folders: the second name then names
    // the first file, and writing it would replace that file.
    if fs::symlink_metadata(folder.join(names[1])).is_ok() {
        eprintln!("the folder did not become case sensitive; nothing was checked");
        return None;
    }
    fs::write(folder.join(names[1]), png(2, 2, &[])).unwrap();
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
    Some(folder)
}

/// Runs `icacls` on `path` with `arguments`.
#[cfg(windows)]
fn icacls(path: &Path, arguments: &[&str]) -> bool {
    std::process::Command::new("icacls")
        .arg(path)
        .args(arguments)
        .output()
        .is_ok_and(|done| done.status.success())
}

/// Lets nobody list the folder `path`, or everybody again. Says whether that worked.
#[cfg(windows)]
fn listing_allowed(path: &Path, allowed: bool) -> bool {
    // Everyone is S-1-1-0.
    if allowed {
        icacls(path, &["/remove:d", "*S-1-1-0"])
    } else {
        icacls(path, &["/deny", "*S-1-1-0:(RD)"])
    }
}

/// Lets nobody list the folder `path`, or everybody again. Says whether that worked.
#[cfg(not(windows))]
fn listing_allowed(path: &Path, allowed: bool) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let mode = if allowed { 0o755 } else { 0o311 };
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).is_ok()
}

#[test]
fn a_subfolder_that_cannot_be_listed_is_skipped_and_named() {
    let scratch = Scratch::new("media-locked");
    let folder = source(
        &scratch,
        &[
            ("a.png", &png(1, 1, &[])),
            ("locked/b.png", &png(2, 2, &[])),
        ],
    );
    let locked = folder.join("locked");
    if !easylabs_ir::test_links::rights_bind(&locked) {
        scratch.remove();
        return;
    }
    assert!(listing_allowed(&locked, false));
    let report = import(&scratch, &folder, MediaLabels::None, &limits());
    assert!(listing_allowed(&locked, true));
    let report = report.unwrap();
    let names: Vec<&str> = report
        .manifest
        .files
        .iter()
        .map(|file| file.name.as_str())
        .collect();
    assert_eq!(names, ["a.png"]);
    assert_eq!(
        skipped_reasons(&report),
        [("locked".to_owned(), "EL-DATA-214")]
    );
    // The chosen folder itself has to be readable.
    assert!(listing_allowed(&folder, false));
    let request = MediaImportRequest {
        source: &folder,
        project: &scratch.project,
        name: "other",
        labels: MediaLabels::None,
    };
    let error = import_media(&request, &limits(), &mut go);
    assert!(listing_allowed(&folder, true));
    assert_eq!(error.unwrap_err().code(), "EL-DATA-010");
    scratch.remove();
}
