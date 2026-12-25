//! Writing: the same input gives the same bytes, files are written in one step and never
//! replaced without permission, and what is written reads back bit for bit.

mod common;

use common::{f32_bytes, header_of, reader_of, roomy_limits, scratch_folder};
use easylabs_ir::WriteOptions;
use easylabs_weights::{Dtype, Values, WeightLimits, WeightsBuilder, WeightsReader};
use std::fs;

const KEEP: WriteOptions = WriteOptions { overwrite: false };
const REPLACE: WriteOptions = WriteOptions { overwrite: true };

/// The bytes the upstream tests of huggingface/safetensors expect from its writer
/// (`test_serialization`, `test_serialization_forced_alignement`, `test_empty`).
mod upstream {
    pub const ONE_TENSOR: [u8; 96] = [
        64, 0, 0, 0, 0, 0, 0, 0, 123, 34, 97, 116, 116, 110, 46, 48, 34, 58, 123, 34, 100, 116,
        121, 112, 101, 34, 58, 34, 70, 51, 50, 34, 44, 34, 115, 104, 97, 112, 101, 34, 58, 91, 49,
        44, 50, 44, 51, 93, 44, 34, 100, 97, 116, 97, 95, 111, 102, 102, 115, 101, 116, 115, 34,
        58, 91, 48, 44, 50, 52, 93, 125, 125, 0, 0, 0, 0, 0, 0, 128, 63, 0, 0, 0, 64, 0, 0, 64, 64,
        0, 0, 128, 64, 0, 0, 160, 64,
    ];
    pub const PADDED: [u8; 104] = [
        72, 0, 0, 0, 0, 0, 0, 0, 123, 34, 97, 116, 116, 110, 48, 34, 58, 123, 34, 100, 116, 121,
        112, 101, 34, 58, 34, 70, 51, 50, 34, 44, 34, 115, 104, 97, 112, 101, 34, 58, 91, 49, 44,
        49, 44, 50, 44, 51, 93, 44, 34, 100, 97, 116, 97, 95, 111, 102, 102, 115, 101, 116, 115,
        34, 58, 91, 48, 44, 50, 52, 93, 125, 125, 32, 32, 32, 32, 32, 32, 32, 0, 0, 0, 0, 0, 0,
        128, 63, 0, 0, 0, 64, 0, 0, 64, 64, 0, 0, 128, 64, 0, 0, 160, 64,
    ];
    pub const EMPTY: [u8; 16] = [8, 0, 0, 0, 0, 0, 0, 0, 123, 125, 32, 32, 32, 32, 32, 32];
    pub const ONLY_METADATA: [u8; 48] = [
        40, 0, 0, 0, 0, 0, 0, 0, 123, 34, 95, 95, 109, 101, 116, 97, 100, 97, 116, 97, 95, 95, 34,
        58, 123, 34, 102, 114, 97, 109, 101, 119, 111, 114, 107, 34, 58, 34, 112, 116, 34, 125,
        125, 32, 32, 32, 32, 32,
    ];
}

fn zero_to_five() -> Vec<f32> {
    vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0]
}

#[test]
fn the_bytes_are_those_the_upstream_writer_produces() {
    let mut builder = WeightsBuilder::new();
    builder
        .add_f32("attn.0", vec![1, 2, 3], &zero_to_five())
        .unwrap();
    assert_eq!(
        builder.to_bytes(&roomy_limits()).unwrap(),
        upstream::ONE_TENSOR
    );

    let mut builder = WeightsBuilder::new();
    builder
        .add_f32("attn0", vec![1, 1, 2, 3], &zero_to_five())
        .unwrap();
    assert_eq!(builder.to_bytes(&roomy_limits()).unwrap(), upstream::PADDED);

    assert_eq!(
        WeightsBuilder::new().to_bytes(&roomy_limits()).unwrap(),
        upstream::EMPTY
    );
    let mut builder = WeightsBuilder::new();
    builder.insert_metadata("framework", "pt").unwrap();
    assert_eq!(
        builder.to_bytes(&roomy_limits()).unwrap(),
        upstream::ONLY_METADATA
    );
}

fn mixed(order: &[usize]) -> WeightsBuilder {
    let mut builder = WeightsBuilder::new();
    for &index in order {
        match index {
            0 => builder.add_u8("b.mask", vec![3], &[1, 2, 3]).unwrap(),
            1 => builder
                .add_f32("a.weight", vec![2, 2], &[1.0, -1.0, 0.5, 2.0])
                .unwrap(),
            2 => builder.add_i64("ids", vec![2], &[-1, 9]).unwrap(),
            3 => builder
                .add_raw("half", Dtype::F16, vec![2], vec![0x00, 0x3c, 0x00, 0xc0])
                .unwrap(),
            4 => builder.add_bool("flags", vec![2], &[true, false]).unwrap(),
            5 => builder.add_f64("scale", vec![], &[0.125]).unwrap(),
            _ => builder.add_i32("counts", vec![1, 1], &[42]).unwrap(),
        }
    }
    builder.insert_metadata("z", "last").unwrap();
    builder.insert_metadata("a", "first").unwrap();
    builder
}

#[test]
fn the_same_tensors_give_the_same_bytes_in_any_order() {
    let forward = mixed(&[0, 1, 2, 3, 4, 5, 6])
        .to_bytes(&roomy_limits())
        .unwrap();
    let backward = mixed(&[6, 5, 4, 3, 2, 1, 0])
        .to_bytes(&roomy_limits())
        .unwrap();
    let shuffled = mixed(&[3, 0, 6, 1, 5, 2, 4])
        .to_bytes(&roomy_limits())
        .unwrap();
    assert_eq!(forward, backward);
    assert_eq!(forward, shuffled);
}

#[test]
fn the_header_is_padded_to_eight_bytes_and_data_is_aligned() {
    let bytes = mixed(&[0, 1, 2, 3, 4, 5, 6])
        .to_bytes(&roomy_limits())
        .unwrap();
    let header = header_of(&bytes, &roomy_limits()).unwrap();
    assert_eq!(header.header_bytes() % 8, 0);
    for tensor in header.tensors() {
        let element = u64::from(tensor.dtype().bits() / 8).max(1);
        let start = header.data_start() + tensor.data_offsets().0;
        assert_eq!(start % element, 0, "{}", tensor.name());
    }
    // The 8-byte types come first, so every later tensor starts aligned as well.
    let names: Vec<&str> = header.tensors().iter().map(|t| t.name()).collect();
    assert_eq!(
        names,
        [
            "ids", "scale", "a.weight", "counts", "half", "b.mask", "flags"
        ]
    );
}

#[test]
fn what_is_written_reads_back_bit_for_bit() {
    let odd = [
        f32::NAN,
        f32::from_bits(0x7fc0_1234),
        f32::from_bits(0xffa0_0001),
        -0.0,
        f32::MIN_POSITIVE / 4.0,
        f32::INFINITY,
    ];
    let mut builder = mixed(&[0, 1, 2, 3, 4, 5, 6]);
    builder.add_f32("odd", vec![6], &odd).unwrap();
    let bytes = builder.to_bytes(&roomy_limits()).unwrap();
    let mut reader = reader_of(bytes.clone());

    let Values::F32(back) = reader.read_values("odd").unwrap() else {
        panic!("not f32");
    };
    let bits = |values: &[f32]| values.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
    assert_eq!(bits(&back), bits(&odd));
    assert_eq!(reader.read_bytes("half").unwrap(), [0x00, 0x3c, 0x00, 0xc0]);
    assert_eq!(reader.read_values("ids").unwrap(), Values::I64(vec![-1, 9]));
    assert_eq!(
        reader.read_values("scale").unwrap(),
        Values::F64(vec![0.125])
    );
    assert_eq!(
        reader.read_values("flags").unwrap(),
        Values::Bool(vec![true, false])
    );
    assert_eq!(reader.read_values("counts").unwrap(), Values::I32(vec![42]));
    let metadata: Vec<(&String, &String)> = reader.header().metadata().iter().collect();
    assert_eq!(metadata.len(), 2);

    // Reading every tensor and writing it again gives the same file.
    let mut again = WeightsBuilder::new();
    let tensors = reader.header().tensors().to_vec();
    for tensor in tensors {
        let raw = reader.read_bytes(tensor.name()).unwrap();
        again
            .add_raw(tensor.name(), tensor.dtype(), tensor.shape().to_vec(), raw)
            .unwrap();
    }
    for (key, value) in reader.header().metadata() {
        again.insert_metadata(key, value).unwrap();
    }
    assert_eq!(again.to_bytes(&roomy_limits()).unwrap(), bytes);
}

#[test]
fn a_file_is_written_once_and_replaced_only_when_allowed() {
    let folder = scratch_folder("write-file");
    let path = folder.join("model.safetensors");
    let first = mixed(&[0, 1, 2]);
    first.write_file(&path, KEEP, &roomy_limits()).unwrap();
    let written = fs::read(&path).unwrap();
    assert_eq!(written, first.to_bytes(&roomy_limits()).unwrap());

    let mut second = WeightsBuilder::new();
    second.add_f32("other", vec![1], &[9.0]).unwrap();
    let error = second.write_file(&path, KEEP, &roomy_limits()).unwrap_err();
    assert_eq!(error.code(), "EL-IR-221");
    assert_eq!(fs::read(&path).unwrap(), written);

    second.write_file(&path, REPLACE, &roomy_limits()).unwrap();
    let mut reader = WeightsReader::open(&path, &roomy_limits()).unwrap();
    assert_eq!(reader.read_f32("other").unwrap(), [9.0]);
    drop(reader);

    // Nothing but the file itself is left in the folder: the temporary file was renamed.
    let names: Vec<String> = fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["model.safetensors"]);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn tensors_that_do_not_fit_their_shape_or_name_are_refused() {
    let mut builder = WeightsBuilder::new();
    assert_eq!(
        builder.add_f32("a", vec![2, 2], &[1.0]).unwrap_err().code(),
        "EL-WEIGHTS-020"
    );
    assert_eq!(
        builder
            .add_raw("a", Dtype::F16, vec![3], vec![0; 4])
            .unwrap_err()
            .code(),
        "EL-WEIGHTS-020"
    );
    assert_eq!(
        builder
            .add_u8("a", vec![u64::MAX, 2], &[])
            .unwrap_err()
            .code(),
        "EL-WEIGHTS-017"
    );
    assert_eq!(
        builder.add_u8("", vec![1], &[0]).unwrap_err().code(),
        "EL-WEIGHTS-013"
    );
    assert_eq!(
        builder
            .add_u8("__metadata__", vec![1], &[0])
            .unwrap_err()
            .code(),
        "EL-WEIGHTS-013"
    );
    assert_eq!(
        builder
            .add_u8("tab\there", vec![1], &[0])
            .unwrap_err()
            .code(),
        "EL-WEIGHTS-013"
    );
    builder.add_u8("a", vec![1], &[0]).unwrap();
    assert_eq!(
        builder.add_u8("a", vec![1], &[0]).unwrap_err().code(),
        "EL-WEIGHTS-009"
    );
    builder.insert_metadata("k", "v").unwrap();
    assert_eq!(
        builder.insert_metadata("k", "w").unwrap_err().code(),
        "EL-WEIGHTS-009"
    );
}

#[test]
fn the_writer_keeps_the_limits_the_reader_applies() {
    let builder = mixed(&[0, 1, 2, 3, 4, 5, 6]);
    let bytes = builder.to_bytes(&roomy_limits()).unwrap();
    let header = header_of(&bytes, &roomy_limits()).unwrap();
    let exact = WeightLimits {
        max_header_bytes: header.header_bytes(),
        max_tensors: 7,
        max_data_bytes: header.data_bytes(),
        max_name_bytes: "a.weight".len(),
        max_rank: 2,
        max_metadata_entries: 2,
    };
    assert_eq!(builder.to_bytes(&exact).unwrap(), bytes);
    let refused = [
        (
            WeightLimits {
                max_header_bytes: exact.max_header_bytes - 1,
                ..exact
            },
            "EL-WEIGHTS-003",
        ),
        (
            WeightLimits {
                max_tensors: 6,
                ..exact
            },
            "EL-WEIGHTS-010",
        ),
        (
            WeightLimits {
                max_data_bytes: exact.max_data_bytes - 1,
                ..exact
            },
            "EL-WEIGHTS-005",
        ),
        (
            WeightLimits {
                max_name_bytes: 7,
                ..exact
            },
            "EL-WEIGHTS-012",
        ),
        (
            WeightLimits {
                max_rank: 1,
                ..exact
            },
            "EL-WEIGHTS-014",
        ),
        (
            WeightLimits {
                max_metadata_entries: 1,
                ..exact
            },
            "EL-WEIGHTS-011",
        ),
    ];
    for (limits, code) in refused {
        assert_eq!(
            builder.to_bytes(&limits).unwrap_err().code(),
            code,
            "{limits:?}"
        );
    }
}

#[test]
fn names_and_metadata_with_quotes_and_unicode_survive() {
    let mut builder = WeightsBuilder::new();
    builder.add_f32("ä \"q\" \\ ü", vec![1], &[1.0]).unwrap();
    builder
        .insert_metadata("note", "line\u{2028}sep \"x\"")
        .unwrap();
    let mut reader = reader_of(builder.to_bytes(&roomy_limits()).unwrap());
    assert_eq!(
        reader.read_bytes("ä \"q\" \\ ü").unwrap(),
        f32_bytes(&[1.0])
    );
    assert_eq!(
        reader.header().metadata().get("note").map(String::as_str),
        Some("line\u{2028}sep \"x\"")
    );
}

/// A new file never replaces what has its name, also on a file system without hard links
/// and against another writer, and a temporary file that cannot be removed is named. These
/// were the tests of the own way of the crate to name a new file, which now is the one of
/// `easylabs-ir`; the file system is played with its `faults` feature.
mod new_file {
    use super::{KEEP, roomy_limits, scratch_folder};
    use easylabs_ir::faults::{FileSystem, on_this_thread};
    use easylabs_weights::WeightsBuilder;
    use std::{
        fs::{self, OpenOptions},
        io::{self, Write},
        path::Path,
        sync::{Arc, Barrier},
    };

    fn builder(value: f32) -> WeightsBuilder {
        let mut builder = WeightsBuilder::new();
        builder.add_f32("t", vec![1], &[value]).unwrap();
        builder
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn with_hard_links_a_new_name_is_given_and_the_temporary_one_goes() {
        let folder = scratch_folder("new-file-link");
        let target = folder.join("t.safetensors");
        let ours = builder(1.0);
        let written = ours.write_file(&target, KEEP, &roomy_limits()).unwrap();
        assert_eq!(written.left_over, None);
        let bytes = ours.to_bytes(&roomy_limits()).unwrap();
        assert_eq!(fs::read(&target).unwrap(), bytes);
        assert_eq!(names(&folder), ["t.safetensors"]);
        let error = builder(2.0)
            .write_file(&target, KEEP, &roomy_limits())
            .unwrap_err();
        assert_eq!(error.code(), "EL-IR-221");
        assert_eq!(fs::read(&target).unwrap(), bytes);
        assert_eq!(names(&folder), ["t.safetensors"]);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn without_hard_links_a_new_name_is_given() {
        let folder = scratch_folder("new-file-no-links");
        let target = folder.join("t.safetensors");
        let ours = builder(1.0);
        on_this_thread(FileSystem::without_hard_links(), || {
            ours.write_file(&target, KEEP, &roomy_limits())
        })
        .unwrap();
        assert_eq!(
            fs::read(&target).unwrap(),
            ours.to_bytes(&roomy_limits()).unwrap()
        );
        assert_eq!(names(&folder), ["t.safetensors"]);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn without_hard_links_a_taken_name_is_refused_and_kept() {
        let folder = scratch_folder("new-file-no-links-taken");
        let target = folder.join("t.safetensors");
        // Another writer takes the name just when the hard link is tried.
        let other_writer = FileSystem {
            link: Box::new(|_, to| {
                fs::write(to, b"theirs")?;
                Err(io::ErrorKind::Unsupported.into())
            }),
            ..FileSystem::without_hard_links()
        };
        let error = on_this_thread(other_writer, || {
            builder(1.0).write_file(&target, KEEP, &roomy_limits())
        })
        .unwrap_err();
        assert_eq!(error.code(), "EL-IR-221");
        assert_eq!(fs::read(&target).unwrap(), b"theirs");
        assert_eq!(names(&folder), ["t.safetensors"]);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn without_hard_links_a_writer_that_comes_first_is_never_replaced() {
        let folder = scratch_folder("new-file-no-links-race");
        let target = folder.join("t.safetensors");
        let ours = builder(1.0);
        let mut replaced = 0;
        for round in 0..2_000_u32 {
            let barrier = Arc::new(Barrier::new(2));
            let racer = {
                let (barrier, target) = (Arc::clone(&barrier), target.clone());
                std::thread::spawn(move || {
                    barrier.wait();
                    for _ in 0..(round % 100) * 20 {
                        std::hint::spin_loop();
                    }
                    let created = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&target);
                    created
                        .and_then(|mut file| file.write_all(b"theirs"))
                        .is_ok()
                })
            };
            barrier.wait();
            let written = on_this_thread(FileSystem::without_hard_links(), || {
                ours.write_file(&target, KEEP, &roomy_limits())
            });
            let theirs = racer.join().unwrap();
            let content = fs::read(&target).unwrap();
            if theirs && content != b"theirs" {
                replaced += 1;
            }
            assert!(written.is_ok() || theirs, "round {round}: {written:?}");
            fs::remove_file(&target).unwrap();
        }
        assert_eq!(replaced, 0, "the file of another writer was replaced");
        assert_eq!(names(&folder), Vec::<String>::new());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_temporary_name_that_cannot_be_removed_is_never_passed_over() {
        let folder = scratch_folder("new-file-left-over");
        let target = folder.join("t.safetensors");
        let result = on_this_thread(FileSystem::keeping_temporary_files("held open"), || {
            builder(1.0).write_file(&target, KEEP, &roomy_limits())
        });
        let left: Vec<String> = names(&folder)
            .into_iter()
            .filter(|name| name.ends_with(".tmp"))
            .collect();
        let reported = format!("{result:?}");
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(left.len(), 1, "{left:?}");
        assert!(
            left.iter().all(|name| reported.contains(name.as_str())),
            "the temporary name stays and the result {reported} does not name it"
        );
        let named = result.unwrap().left_over.expect("named");
        assert!(named.reason.contains("held open"), "{}", named.reason);
    }
}
