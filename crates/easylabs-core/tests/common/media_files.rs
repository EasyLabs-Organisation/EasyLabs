//! Pictures and sounds put together from bytes, for the tests of media datasets. The tests of
//! the core, of the window gateway and of the command line include this file; it needs only
//! the standard library.
#![allow(dead_code)]

use std::{fs, path::Path};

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

/// The head and the end of a PNG of `width` × `height` pixels. It has no image data; nothing
/// in EasyLabs decodes pictures.
pub fn png(width: u32, height: u32) -> Vec<u8> {
    let mut header = b"IHDR".to_vec();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut bytes = b"\x89PNG\r\n\x1A\n".to_vec();
    for (length, chunk) in [(13_u32, header), (0, b"IEND".to_vec())] {
        bytes.extend_from_slice(&length.to_be_bytes());
        bytes.extend_from_slice(&chunk);
        bytes.extend_from_slice(&crc32(&chunk).to_be_bytes());
    }
    bytes
}

/// A WAV file of `samples` silent samples of 16 bits, 8000 of them in a second.
pub fn wav(samples: u32) -> Vec<u8> {
    let data = samples * 2;
    let mut bytes = b"RIFF".to_vec();
    bytes.extend_from_slice(&(data + 36).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    bytes.extend_from_slice(b"\x40\x1F\0\0\x80\x3E\0\0\x02\0\x10\0data");
    bytes.extend_from_slice(&data.to_le_bytes());
    bytes.resize(bytes.len() + data as usize, 0);
    bytes
}

/// Makes the folder `folder` with two pictures in `cats`, a sound in `dogs`, a sound that has
/// no folder of its own, and a text, which is no media.
pub fn write_pets(folder: &Path) {
    fs::create_dir_all(folder.join("cats")).unwrap();
    fs::create_dir_all(folder.join("dogs")).unwrap();
    fs::write(folder.join("cats/a.png"), png(32, 16)).unwrap();
    fs::write(folder.join("cats/b.png"), png(8, 64)).unwrap();
    fs::write(folder.join("dogs/bark.wav"), wav(4)).unwrap();
    fs::write(folder.join("notes.txt"), "no picture\n").unwrap();
    fs::write(folder.join("top.wav"), wav(8)).unwrap();
}

/// The number of files [`write_pets`] makes that are media.
pub const PETS: u64 = 4;

/// Writes to the project `project` the manifest of a media dataset `name` of `files` small
/// pictures, without the pictures.
pub fn write_large_manifest(project: &Path, name: &str, files: usize) {
    let entries: Vec<String> = (1..=files)
        .map(|number| {
            format!(
                "{{\"name\":\"{number}.png\",\"file\":\"data/{name}/{number:06}.png\",\
                 \"kind\":\"image\",\"format\":\"png\",\"bytes\":45,\"sha256\":\"{}\",\
                 \"width\":1,\"height\":1,\"photo_details\":\"none_found\"}}",
                "0".repeat(64)
            )
        })
        .collect();
    let manifest = format!(
        "{{\"schema_version\":1,\"kind\":\"media\",\"name\":\"{name}\",\
         \"training\":\"not_possible_yet\",\"files\":[{}]}}\n",
        entries.join(",")
    );
    fs::write(project.join(format!("data/{name}.json")), manifest).unwrap();
}

/// Writes to the project `project` what an import of media called `name` leaves that was
/// stopped after its first step: a journal, one file.
pub fn stop_import(project: &Path, name: &str) {
    let journal =
        format!("{{\"journal\":{{\"version\":1,\"dataset\":\"{name}\"}}}}\n{{\"media\":{{}}}}\n");
    fs::write(project.join(format!("data/.{name}.journal")), journal).unwrap();
}
