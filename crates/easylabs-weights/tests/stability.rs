//! What was checked is what is read: a file changed or swapped after its header was read
//! is never read as if it were the file that was checked.

mod common;

use common::{file_with, roomy_limits, scratch_folder};
use easylabs_weights::{WeightsError, WeightsReader};
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    fs,
    io::{self, Read, Seek, SeekFrom},
    rc::Rc,
};

/// A file with the U8 scalar `name` = `value`.
fn scalar(name: &str, value: u8) -> Vec<u8> {
    file_with(
        &format!(r#"{{"{name}":{{"dtype":"U8","shape":[],"data_offsets":[0,1]}}}}"#),
        &[value],
    )
}

/// A file with the U8 scalars `a` = 1 and `b` = 2.
fn two_scalars() -> Vec<u8> {
    file_with(
        r#"{"a":{"dtype":"U8","shape":[],"data_offsets":[0,1]},"b":{"dtype":"U8","shape":[],"data_offsets":[1,2]}}"#,
        &[1, 2],
    )
}

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Bytes in memory that the test can change while a reader holds them.
#[derive(Clone)]
struct Shared {
    bytes: Rc<RefCell<Vec<u8>>>,
    position: u64,
}

impl Shared {
    fn new(bytes: Vec<u8>) -> Self {
        Self {
            bytes: Rc::new(RefCell::new(bytes)),
            position: 0,
        }
    }

    fn replace(&self, bytes: Vec<u8>) {
        *self.bytes.borrow_mut() = bytes;
    }
}

impl Read for Shared {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let bytes = self.bytes.borrow();
        let start = usize::try_from(self.position).unwrap().min(bytes.len());
        let count = buffer.len().min(bytes.len() - start);
        buffer[..count].copy_from_slice(&bytes[start..start + count]);
        self.position += count as u64;
        Ok(count)
    }
}

impl Seek for Shared {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let length = self.bytes.borrow().len() as i128;
        let position = match to {
            SeekFrom::Start(offset) => i128::from(offset),
            SeekFrom::End(offset) => length + i128::from(offset),
            SeekFrom::Current(offset) => i128::from(self.position) + i128::from(offset),
        };
        self.position = u64::try_from(position).map_err(|_| io::ErrorKind::InvalidInput)?;
        Ok(self.position)
    }
}

fn is_changed(result: Result<impl std::fmt::Debug, WeightsError>) -> bool {
    matches!(result, Err(WeightsError::FileChanged { .. }))
}

#[cfg(windows)]
#[test]
fn an_open_file_cannot_be_changed_or_swapped_under_the_reader() {
    let folder = scratch_folder("stable-file");
    let path = folder.join("model.safetensors");
    fs::write(&path, scalar("a", 1)).unwrap();
    let mut reader = WeightsReader::open(&path, &roomy_limits()).unwrap();

    assert!(fs::write(&path, scalar("b", 2)).is_err(), "rewritten");
    let other = folder.join("other.safetensors");
    fs::write(&other, scalar("b", 2)).unwrap();
    assert!(fs::rename(&other, &path).is_err(), "replaced by a rename");
    assert!(fs::remove_file(&path).is_err(), "deleted");

    assert_eq!(reader.read_bytes("a").unwrap(), [1]);
    let checksums = reader.checksums().unwrap();
    assert_eq!(checksums.tensors.len(), 1);
    assert_eq!(checksums.tensors[0].name, "a");
    assert_eq!(checksums.tensors[0].sha256, sha256(&[1]));
    assert_eq!(checksums.file_sha256, sha256(&scalar("a", 1)));
    drop(reader);

    fs::write(&path, scalar("b", 2)).unwrap();
    fs::remove_dir_all(&folder).unwrap();
}

/// Elsewhere a file that is open can be replaced, deleted and written again. The reader
/// keeps the file that was checked, whatever has its name now, and notices when that very
/// file is written again.
#[cfg(not(windows))]
#[test]
fn an_open_file_stays_the_one_that_was_checked_or_its_change_is_noticed() {
    let folder = scratch_folder("stable-file");
    let path = folder.join("model.safetensors");
    for change in ["replaced by a rename", "deleted"] {
        fs::write(&path, scalar("a", 1)).unwrap();
        let mut reader = WeightsReader::open(&path, &roomy_limits()).unwrap();
        if change == "deleted" {
            fs::remove_file(&path).unwrap();
        } else {
            let other = folder.join("other.safetensors");
            fs::write(&other, scalar("b", 2)).unwrap();
            fs::rename(&other, &path).unwrap();
        }
        assert_eq!(reader.read_bytes("a").unwrap(), [1], "{change}");
        let checksums = reader.checksums().unwrap();
        assert_eq!(checksums.tensors.len(), 1, "{change}");
        assert_eq!(checksums.tensors[0].name, "a", "{change}");
        assert_eq!(checksums.tensors[0].sha256, sha256(&[1]), "{change}");
        assert_eq!(checksums.file_sha256, sha256(&scalar("a", 1)), "{change}");
    }
    fs::write(&path, scalar("a", 1)).unwrap();
    let mut reader = WeightsReader::open(&path, &roomy_limits()).unwrap();
    fs::write(&path, scalar("b", 2)).unwrap();
    assert!(is_changed(reader.checksums()), "written again in place");
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_header_changed_after_opening_is_noticed() {
    let source = Shared::new(scalar("a", 1));
    let mut reader = WeightsReader::new(source.clone(), &roomy_limits()).unwrap();
    source.replace(scalar("b", 2));
    assert!(is_changed(reader.checksums()));
}

#[test]
fn a_source_cut_behind_the_tensor_that_is_read_is_noticed() {
    let source = Shared::new(two_scalars());
    let mut reader = WeightsReader::new(source.clone(), &roomy_limits()).unwrap();
    assert_eq!(reader.read_bytes("a").unwrap(), [1]);
    let mut shorter = two_scalars();
    shorter.pop();
    source.replace(shorter);
    assert!(is_changed(reader.read_bytes("a")));
    assert!(is_changed(reader.read_values("a")));
    assert!(is_changed(reader.tensor_sha256("a")));
    assert!(is_changed(reader.copy_to("a", &mut io::sink())));
    assert!(is_changed(reader.checksums()));
}

#[test]
fn a_source_that_grew_after_opening_is_noticed() {
    let source = Shared::new(two_scalars());
    let mut reader = WeightsReader::new(source.clone(), &roomy_limits()).unwrap();
    let mut longer = two_scalars();
    longer.push(0);
    source.replace(longer);
    assert!(is_changed(reader.read_bytes("a")));
    assert!(is_changed(reader.checksums()));
}
