use super::*;

fn example() -> Checkpoint {
    Checkpoint {
        fingerprint: "abc".to_owned(),
        total_steps: 30,
        steps_done: 7,
        parameters: BTreeMap::from([(
            "l1/weight".to_owned(),
            SavedTensor {
                shape: vec![2, 2],
                values: SavedValues::F32(vec![1.0, -2.5, f32::MIN_POSITIVE, 0.0]),
            },
        )]),
        states: BTreeMap::from([
            (
                ("optimizer".to_owned(), "mean/l1/weight".to_owned()),
                SavedTensor {
                    shape: vec![2],
                    values: SavedValues::I64(vec![i64::MIN, 3]),
                },
            ),
            (
                ("node.drop".to_owned(), "seen:once".to_owned()),
                SavedTensor {
                    shape: Vec::new(),
                    values: SavedValues::Bool(vec![true]),
                },
            ),
        ]),
        generators: BTreeMap::from([("node.drop".to_owned(), u64::MAX)]),
    }
}

#[test]
fn a_checkpoint_survives_the_file_unchanged() {
    let checkpoint = example();
    let bytes = encode(&checkpoint).unwrap();
    assert_eq!(decode(&bytes).unwrap(), checkpoint);
    assert_eq!(encode(&checkpoint).unwrap(), bytes);
}

/// A tensor with exactly the type, shape and bytes given, to write files this program
/// would not write itself.
struct Raw {
    dtype: Dtype,
    shape: Vec<usize>,
    data: Vec<u8>,
}

impl View for &Raw {
    fn dtype(&self) -> Dtype {
        self.dtype
    }

    fn shape(&self) -> &[usize] {
        &self.shape
    }

    fn data(&self) -> Cow<'_, [u8]> {
        Cow::Borrowed(&self.data)
    }

    fn data_len(&self) -> usize {
        self.data.len()
    }
}

/// A file with the header entry `header` and the tensors `tensors`.
fn file_with(header: &str, tensors: &BTreeMap<String, Raw>) -> Vec<u8> {
    let entries = HashMap::from([(HEADER_KEY.to_owned(), header.to_owned())]);
    safetensors::serialize(tensors.iter(), Some(entries)).unwrap()
}

const HEADER: &str = r#"{"format":"easylabs-checkpoint","schema_version":1,"fingerprint":"","total_steps":10,"steps_done":0,"generators":{}}"#;

#[test]
fn a_number_that_is_not_finite_in_weights_or_optimizer_state_is_found() {
    assert_eq!(example().check_finite("optimizer"), Ok(()));
    for broken in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut weights = example();
        if let Some(tensor) = weights.parameters.get_mut("l1/weight") {
            tensor.values = SavedValues::F32(vec![1.0, broken, 0.0, 0.0]);
        }
        assert_eq!(
            weights.check_finite("optimizer"),
            Err(CheckpointError::NotFinite {
                tensor: "l1/weight".to_owned()
            })
        );

        let mut state = example();
        let place = ("optimizer".to_owned(), "moment".to_owned());
        state.states.insert(
            place,
            SavedTensor {
                shape: vec![1],
                values: SavedValues::F32(vec![broken]),
            },
        );
        assert_eq!(
            state.check_finite("optimizer"),
            Err(CheckpointError::NotFinite {
                tensor: "state:optimizer:moment".to_owned()
            })
        );
        // What another block keeps is its own business.
        assert_eq!(state.check_finite("schedule"), Ok(()));
    }
}

#[test]
fn a_cut_or_foreign_file_is_refused() {
    let bytes = encode(&example()).unwrap();
    for length in [0, 4, 8, bytes.len() / 2, bytes.len() - 1] {
        let error = decode(&bytes[..length]).unwrap_err();
        assert!(
            matches!(error, CheckpointError::Malformed { .. }),
            "{error:?}"
        );
        assert!(
            error
                .to_string()
                .starts_with("is not a readable checkpoint"),
            "{error}"
        );
    }
    let plain = safetensors::serialize(BTreeMap::<String, &Raw>::new(), None).unwrap();
    let error = decode(&plain).unwrap_err();
    assert_eq!(error, CheckpointError::NoHeader { key: "easylabs" });
    assert!(error.to_string().contains("no entry \"easylabs\""));

    let broken = file_with("{\"format\":", &BTreeMap::new());
    assert!(matches!(
        decode(&broken).unwrap_err(),
        CheckpointError::Malformed { .. }
    ));
    let other = HEADER.replace("easylabs-checkpoint", "weights");
    assert_eq!(
        decode(&file_with(&other, &BTreeMap::new())).unwrap_err(),
        CheckpointError::WrongFormat {
            format: "weights".to_owned()
        }
    );
}

#[test]
fn a_newer_format_version_is_refused() {
    let header = HEADER.replace("\"schema_version\":1", "\"schema_version\":2");
    let error = decode(&file_with(&header, &BTreeMap::new())).unwrap_err();
    assert_eq!(
        error,
        CheckpointError::UnsupportedVersion {
            found: 2,
            supported: 1
        }
    );
    assert_eq!(
        error.to_string(),
        "has the format version 2, this program reads version 1"
    );
}

#[test]
fn a_tensor_of_a_foreign_element_type_or_without_block_is_refused() {
    let half = Raw {
        dtype: Dtype::F16,
        shape: vec![1],
        data: vec![0, 0],
    };
    let error = decode(&file_with(
        HEADER,
        &BTreeMap::from([("l1/weight".to_owned(), half)]),
    ))
    .unwrap_err();
    assert_eq!(
        error,
        CheckpointError::ElementType {
            tensor: "l1/weight".to_owned(),
            dtype: Dtype::F16.to_string()
        }
    );

    let nameless = Raw {
        dtype: Dtype::F32,
        shape: vec![1],
        data: vec![0; 4],
    };
    let error = decode(&file_with(
        HEADER,
        &BTreeMap::from([("state:optimizer".to_owned(), nameless)]),
    ))
    .unwrap_err();
    assert_eq!(
        error,
        CheckpointError::StateName {
            tensor: "state:optimizer".to_owned()
        }
    );
}

#[test]
fn a_block_name_with_a_colon_cannot_be_written() {
    let mut checkpoint = example();
    checkpoint.states.insert(
        ("a:b".to_owned(), "key".to_owned()),
        SavedTensor {
            shape: Vec::new(),
            values: SavedValues::F32(vec![0.0]),
        },
    );
    let error = encode(&checkpoint).unwrap_err();
    assert_eq!(
        error,
        CheckpointError::BlockName {
            block: "a:b".to_owned()
        }
    );
    assert!(error.to_string().contains("colon"));
}

/// The bytes of a safetensors file with the header text `header` and the data `data`,
/// exactly as given.
fn raw_file(header: &str, data: &[u8]) -> Vec<u8> {
    let mut text = header.as_bytes().to_vec();
    while !text.len().is_multiple_of(8) {
        text.push(b' ');
    }
    let length = u64::try_from(text.len()).unwrap().to_le_bytes();
    [length.as_slice(), &text, data].concat()
}

#[test]
fn a_name_that_appears_twice_in_the_header_is_refused() {
    let entry = serde_json::to_string(HEADER).unwrap();
    let weight = r#"{"dtype":"F32","shape":[1],"data_offsets":[0,4]}"#;
    let file =
        |metadata: &str, tensors: &str| raw_file(&format!("{{{metadata},{tensors}}}"), &[0; 4]);
    let metadata = format!(r#""__metadata__":{{"easylabs":{entry}}}"#);
    let tensor = format!(r#""l1/weight":{weight}"#);
    assert_eq!(
        decode(&file(&metadata, &tensor)).unwrap().parameters.len(),
        1
    );

    let generators = HEADER.replace(
        r#""generators":{}"#,
        r#""generators":{"node.a":1,"node.a":2}"#,
    );
    let field = HEADER.replace(r#""steps_done":0"#, r#""steps_done":0,"steps_done":5"#);
    let inner = |header: &str| {
        let header = serde_json::to_string(header).unwrap();
        format!(r#""__metadata__":{{"easylabs":{header}}}"#)
    };
    let cases = [
        ("l1/weight", file(&metadata, &format!("{tensor},{tensor}"))),
        (
            "easylabs",
            file(
                &format!(r#""__metadata__":{{"easylabs":{entry},"easylabs":{entry}}}"#),
                &tensor,
            ),
        ),
        (
            "__metadata__",
            file(&format!("{metadata},{metadata}"), &tensor),
        ),
        ("node.a", file(&inner(&generators), &tensor)),
        ("steps_done", file(&inner(&field), &tensor)),
    ];
    for (name, bytes) in cases {
        let error = decode(&bytes).unwrap_err();
        assert!(
            matches!(error, CheckpointError::Malformed { .. }),
            "{name}: {error:?}"
        );
        assert!(error.to_string().contains(name), "{name}: {error}");
    }
}

#[test]
fn a_truth_value_other_than_0_or_1_is_refused() {
    let flags = |data: Vec<u8>| Raw {
        dtype: Dtype::BOOL,
        shape: vec![2],
        data,
    };
    let name = "state:node.drop:seen";
    let good = file_with(
        HEADER,
        &BTreeMap::from([(name.to_owned(), flags(vec![1, 0]))]),
    );
    let decoded = decode(&good).unwrap();
    assert_eq!(
        decoded.states.values().next().unwrap().values,
        SavedValues::Bool(vec![true, false])
    );
    for byte in [2, 255] {
        let bytes = file_with(
            HEADER,
            &BTreeMap::from([(name.to_owned(), flags(vec![1, byte]))]),
        );
        let error = decode(&bytes).unwrap_err();
        assert!(
            matches!(error, CheckpointError::Malformed { .. }),
            "{error:?}"
        );
        let message = error.to_string();
        assert!(message.contains("neither 0 nor 1"), "{message}");
        assert!(message.contains(name), "{message}");
    }
}

#[test]
fn bytes_are_held_to_the_checksum_they_were_checked_with() {
    let bytes = encode(&example()).unwrap();
    let recorded = easylabs_ir::fingerprint(&bytes);
    assert_eq!(same_checksum(&bytes, &recorded), Ok(()));
    let mut changed = bytes.clone();
    let last = changed.len() - 1;
    changed[last] ^= 1;
    assert_eq!(
        same_checksum(&changed, &recorded),
        Err(CheckpointError::Changed)
    );
    assert_eq!(
        same_checksum(&bytes, &recorded.to_uppercase()),
        Err(CheckpointError::Changed)
    );
}

/// The names, element types and shapes of the tensors of `checkpoint`.
fn outline(checkpoint: &Checkpoint) -> Vec<(String, DType, Vec<usize>)> {
    let dtype = |tensor: &SavedTensor| match tensor.values {
        SavedValues::F32(_) => DType::F32,
        SavedValues::I64(_) => DType::I64,
        SavedValues::Bool(_) => DType::Bool,
    };
    let parameters = checkpoint
        .parameters
        .iter()
        .map(|(name, tensor)| (name.clone(), dtype(tensor), tensor.shape.clone()));
    let states = checkpoint.states.iter().map(|((block, key), tensor)| {
        (state_name(block, key), dtype(tensor), tensor.shape.clone())
    });
    parameters.chain(states).collect()
}

#[test]
fn the_size_of_a_checkpoint_is_known_without_its_values() {
    let mut checkpoint = example();
    let size = |checkpoint: &Checkpoint| {
        encoded_size(checkpoint, outline(checkpoint), &HeaderLimits::NONE).unwrap()
    };
    let written =
        |checkpoint: &Checkpoint| u64::try_from(encode(checkpoint).unwrap().len()).unwrap();
    assert_eq!(size(&checkpoint), written(&checkpoint));
    // Names JSON has to escape, tensors of every type in every order, larger numbers.
    for index in 0..40_usize {
        let rows = index % 3 + 1;
        checkpoint.parameters.insert(
            format!("n\"{index}\\\u{e9}\u{1}/w"),
            SavedTensor {
                shape: vec![rows, 2],
                values: SavedValues::F32(vec![0.5; rows * 2]),
            },
        );
        let values = if index % 2 == 0 {
            SavedValues::I64(vec![7; index + 1])
        } else {
            SavedValues::Bool(vec![true; index + 1])
        };
        checkpoint.states.insert(
            ("optimizer".to_owned(), format!("k{index}")),
            SavedTensor {
                shape: vec![index + 1],
                values,
            },
        );
        let place = u64::try_from(index).unwrap();
        checkpoint
            .generators
            .insert(format!("node.r{index}"), u64::MAX - place);
        checkpoint.steps_done = 1_000_000_007 * place;
        assert_eq!(size(&checkpoint), written(&checkpoint), "{index}");
    }
}

/// A file of tensors without data, which costs a few bytes for each: the header is refused
/// at the tensor over the limit, and one that is too long before it is read at all.
#[test]
fn a_header_beyond_the_limits_is_refused() {
    let tensors: Vec<String> = (0..100)
        .map(|index| format!(r#""t{index}":{{"dtype":"F32","shape":[0],"data_offsets":[0,0]}}"#))
        .collect();
    let header = format!("{{{}}}", tensors.join(","));
    let mut bytes = u64::try_from(header.len()).unwrap().to_le_bytes().to_vec();
    bytes.extend_from_slice(header.as_bytes());

    let limits = |max_bytes: usize, max_tensors| HeaderLimits {
        max_bytes: u64::try_from(max_bytes).unwrap(),
        max_tensors,
    };
    let read = |limits: HeaderLimits| header::read(&bytes, &limits).map(|file| file.tensors.len());
    assert_eq!(read(limits(header.len(), 100)), Ok(100));
    let many = read(limits(header.len(), 99)).unwrap_err();
    assert!(many.contains("more than 99 tensors"), "{many}");
    let long = read(limits(header.len() - 1, 100)).unwrap_err();
    assert!(long.contains("bytes a session reads"), "{long}");
}

/// What a session could not read back is not written: the size is refused at the start.
#[test]
fn the_size_of_a_checkpoint_beyond_the_header_limits_is_refused() {
    let checkpoint = example();
    let tensors = outline(&checkpoint);
    let limits = HeaderLimits {
        max_tensors: tensors.len(),
        ..HeaderLimits::NONE
    };
    assert!(encoded_size(&checkpoint, tensors.clone(), &limits).is_ok());
    let fewer = HeaderLimits {
        max_tensors: tensors.len() - 1,
        ..limits
    };
    let error = encoded_size(&checkpoint, tensors, &fewer).unwrap_err();
    assert!(matches!(error, CheckpointError::Encode { .. }), "{error}");
}

#[test]
fn the_header_limits_leave_room_for_what_a_model_keeps() {
    // A small project with a model of many tensors: a tensor and fifteen states for each.
    let small = HeaderLimits::for_model(4, 300);
    assert_eq!(small.max_tensors, 4_800);
    assert_eq!(HeaderLimits::for_model(4_096, 300).max_tensors, 65_536);
    assert_eq!(HeaderLimits::for_model(usize::MAX, 1), HeaderLimits::NONE);
}
