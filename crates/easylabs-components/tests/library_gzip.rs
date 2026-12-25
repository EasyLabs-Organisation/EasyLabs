//! Reading gzip-packed files of the library with a bound on what they unpack to.

use easylabs_components::library::GzipReader;
use flate2::{Compression, write::GzEncoder};
use std::io::{ErrorKind, Read, Write};

fn pack(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

fn unpack(packed: &[u8], bound: u64) -> std::io::Result<Vec<u8>> {
    let mut unpacked = Vec::new();
    GzipReader::new(packed, bound).read_to_end(&mut unpacked)?;
    Ok(unpacked)
}

fn lines(count: usize) -> Vec<u8> {
    (0..count)
        .map(|index| format!("{{\"message_id\":{index},\"text\":\"Hello number {index}\"}}\n"))
        .collect::<String>()
        .into_bytes()
}

#[test]
fn a_packed_file_unpacks_to_what_was_packed() {
    let text = lines(2_000);
    assert_eq!(unpack(&pack(&text), 10 * 1024 * 1024).unwrap(), text);
}

#[test]
fn a_file_exactly_at_the_bound_unpacks_and_one_byte_more_does_not() {
    let text = lines(500);
    let size = text.len() as u64;
    assert_eq!(unpack(&pack(&text), size).unwrap(), text);
    let error = unpack(&pack(&text), size - 1).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::FileTooLarge, "{error}");
}

#[test]
fn a_bomb_stops_at_the_bound_without_unpacking_the_rest() {
    // 256 MiB of zeros pack to a few hundred kilobytes.
    let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
    let zeros = vec![0_u8; 1024 * 1024];
    for _ in 0..256 {
        encoder.write_all(&zeros).unwrap();
    }
    let packed = encoder.finish().unwrap();
    assert!(
        packed.len() < 2 * 1024 * 1024,
        "{} bytes packed",
        packed.len()
    );

    let bound = 4 * 1024 * 1024;
    let mut reader = GzipReader::new(packed.as_slice(), bound);
    let mut sink = Vec::new();
    let error = reader.read_to_end(&mut sink).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::FileTooLarge);
    assert_eq!(
        sink.len() as u64,
        bound,
        "no byte beyond the bound came out"
    );
    assert_eq!(reader.unpacked_bytes(), bound);
    // After the error nothing more is read.
    assert!(reader.read(&mut [0_u8; 16]).is_err());
}

#[test]
fn several_members_one_after_the_other_unpack_as_one_file() {
    let first = lines(10);
    let second = lines(20);
    let mut packed = pack(&first);
    packed.extend(pack(&second));
    let mut both = first.clone();
    both.extend(&second);
    assert_eq!(unpack(&packed, 1024 * 1024).unwrap(), both);
}

#[test]
fn a_damaged_or_cut_file_is_an_error() {
    let packed = pack(&lines(300));
    // A wrong checksum at the end of the member.
    let mut wrong_checksum = packed.clone();
    let at = wrong_checksum.len() - 6;
    wrong_checksum[at] ^= 0xFF;
    assert!(unpack(&wrong_checksum, 1024 * 1024).is_err());
    // Cut in the middle.
    assert!(unpack(&packed[..packed.len() / 2], 1024 * 1024).is_err());
    // Not gzip at all.
    assert!(unpack(b"this is plain text, not gzip", 1024 * 1024).is_err());
}
