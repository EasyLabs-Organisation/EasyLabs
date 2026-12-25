//! Media files whose private details stand where the check for them does not look, and media
//! files damaged at random.

mod common;

use common::{Scratch, go, limits};
use easylabs_data::{MediaImportRequest, MediaLabels, PhotoDetails, check_media, import_media};
use std::fs;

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

fn png(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1A\n".to_vec();
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        bytes.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = bytes.len();
        bytes.extend_from_slice(kind);
        bytes.extend_from_slice(data);
        let crc = crc32(&bytes[start..]);
        bytes.extend_from_slice(&crc.to_be_bytes());
    };
    chunk(b"IHDR", &[0, 0, 0, 4, 0, 0, 0, 4, 8, 2, 0, 0, 0]);
    for (kind, data) in chunks {
        chunk(kind, data);
    }
    chunk(b"IEND", &[]);
    bytes
}

/// A JPEG of the segments `segments` (marker and payload) and the start of picture data.
fn jpeg(segments: &[(u8, &[u8])]) -> Vec<u8> {
    let mut bytes = b"\xFF\xD8".to_vec();
    for (marker, payload) in segments {
        bytes.extend_from_slice(&[0xFF, *marker]);
        bytes.extend_from_slice(&(payload.len() as u16 + 2).to_be_bytes());
        bytes.extend_from_slice(payload);
    }
    bytes.extend_from_slice(b"\xFF\xDA\x00\x02\x55\x55\xFF\xD9");
    bytes
}

/// Imports `bytes` as the one file `name` and returns what the manifest says about details.
fn details_of(name: &str, bytes: &[u8]) -> Option<PhotoDetails> {
    let scratch = Scratch::new("elsewhere-media-details");
    let folder = scratch.outside.join("photos");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(name), bytes).unwrap();
    let report = import_media(
        &MediaImportRequest {
            source: &folder,
            project: &scratch.project,
            name: "photos",
            labels: MediaLabels::None,
        },
        &limits(),
        &mut go,
    )
    .unwrap();
    let details = report.manifest.files[0].photo_details;
    scratch.remove();
    details
}

/// ImageMagick and older ExifTool versions keep the EXIF block of a PNG as hexadecimal text
/// in a text chunk; the place of the photo is in it all the same.
#[test]
fn a_png_with_its_exif_block_in_a_text_chunk_is_not_called_free_of_details() {
    let raw = b"Raw profile type exif\0\nexif\n      26\n4578696600004d4d002a0000000800000000\n";
    let app1 = b"Raw profile type APP1\0\0\x78\x9c\x03\x00\x00\x00\x00\x01";
    for (kind, data) in [(b"tEXt", &raw[..]), (b"zTXt", &app1[..])] {
        let found = details_of("a.png", &png(&[(kind, data)]));
        assert_ne!(found, Some(PhotoDetails::NoneFound), "{kind:?}");
    }
}

/// The caption block of press photos (IPTC, in the segment APP13) names the city, the
/// country and the author of a photo.
#[test]
fn a_jpeg_with_a_caption_block_is_not_called_free_of_details() {
    // Photoshop 3.0, resource 0x0404, record 2 dataset 90 (city): "Graz".
    let iptc = b"Photoshop 3.0\x008BIM\x04\x04\0\0\0\0\0\x09\x1C\x02\x5A\0\x04Graz\0";
    let found = details_of("a.jpg", &jpeg(&[(0xE0, b"JFIF\0"), (0xED, iptc)]));
    assert_ne!(found, Some(PhotoDetails::NoneFound));
}

/// The flags of a WebP only announce an EXIF chunk; the chunk is there without them too.
#[test]
fn a_webp_whose_flags_deny_its_exif_chunk_is_not_called_free_of_details() {
    let mut body = b"WEBPVP8X\x0A\0\0\0\0\0\0\0\x03\0\0\x03\0\0".to_vec();
    body.extend_from_slice(b"VP8 \x04\0\0\0\0\0\0\0EXIF\x08\0\0\0MM\0*\0\0\0\x08");
    let mut bytes = b"RIFF".to_vec();
    bytes.extend_from_slice(&(body.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&body);
    let found = details_of("a.webp", &bytes);
    assert_ne!(found, Some(PhotoDetails::NoneFound));
}

/// SplitMix64: small, and the same numbers on every machine.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, bound: usize) -> usize {
        usize::try_from(self.next() % bound.max(1) as u64).unwrap()
    }
}

/// Damaged heads of every kind in one folder: the import takes or skips each of them, says
/// so, copies what it takes byte for byte, and the dataset it made checks out.
#[test]
fn damaged_media_files_are_taken_or_skipped_and_nothing_else() {
    let valid: Vec<Vec<u8>> = vec![
        png(&[(b"tEXt", b"Comment\0hi"), (b"eXIf", b"MM\0*")]),
        jpeg(&[(0xE0, b"JFIF\0"), (0xE1, b"Exif\0\0MM\0*\0\0\0\x08")]),
        b"GIF89a\x04\0\x04\0\0\0\0;".to_vec(),
        b"RIFF\x16\0\0\0WEBPVP8X\x0A\0\0\0\x08\0\0\0\x03\0\0\x03\0\0".to_vec(),
        b"RIFF\x24\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1F\0\0\x80\x3E\0\0\x02\0\x10\0data\0\0\0\0".to_vec(),
        b"fLaC\0\0\0\x22\0\0\0\0\0\0\0\0".to_vec(),
        b"ID3\x04\0\0\0\0\x01\x7F\xFF\xFB\0\0".to_vec(),
        b"OggS\0\x02\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x01\x13OpusHead\x01\x02".to_vec(),
        b"\0\0\0\x18ftypheic\0\0\0\0mif1heic\0\0\0\x08mdat".to_vec(),
        b"\0\0\0\x18ftypisom\0\0\x02\0isommp42\0\0\0\x08mdat".to_vec(),
    ];
    let scratch = Scratch::new("elsewhere-media-damaged");
    let folder = scratch.outside.join("media");
    fs::create_dir_all(&folder).unwrap();
    let mut rng = Rng(7);
    let count = 600;
    for number in 0..count {
        let mut bytes = valid[number % valid.len()].clone();
        for _ in 0..rng.below(4) {
            let at = rng.below(bytes.len());
            match rng.below(4) {
                0 => bytes[at] ^= 1 << rng.below(8),
                1 => bytes[at] = 0xFF,
                2 => bytes.truncate(at.max(1)),
                _ => bytes.insert(at, rng.next() as u8),
            }
        }
        fs::write(folder.join(format!("{number:04}.bin")), &bytes).unwrap();
    }
    let report = import_media(
        &MediaImportRequest {
            source: &folder,
            project: &scratch.project,
            name: "media",
            labels: MediaLabels::None,
        },
        &limits(),
        &mut go,
    )
    .unwrap();
    assert_eq!(report.files + report.skipped_count, count as u64);
    assert!(report.files > 100, "{}", report.files);
    assert!(report.skipped_count > 100, "{}", report.skipped_count);
    for file in &report.manifest.files {
        assert_eq!(
            fs::read(folder.join(&file.name)).unwrap(),
            fs::read(scratch.project.join(&file.file)).unwrap(),
            "{}",
            file.name
        );
    }
    check_media(&scratch.dataset("media"), &limits(), &mut go).unwrap();
    scratch.remove();
}
