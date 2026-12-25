//! The processor is listed as repeating exactly: the same matrix product gives the same
//! bits whichever core the program starts on.
//!
//! The matrix product of the processor splits a long sum into blocks whose length it takes
//! from the size of the first-level cache, read once per program from the core that first
//! multiplies. On a processor with two kinds of cores with different caches, a sum longer
//! than 512 numbers is then split differently, and rounded differently, depending on the
//! core a program happens to start on. The engine therefore splits every sum longer than
//! 512 numbers into parts of its own, in the product and in both products of its
//! derivative. The test runs the same products in one program per core, each held to its
//! core, and compares the bits.
//!
//! macOS holds no program to a core. There the size of the cache comes from the system, which
//! names the one of the fast cores whichever core asks, so the core decides nothing.

#![cfg(any(windows, target_os = "linux"))]

use easylabs_engine::BurnEngine;
use easylabs_ir::DeviceChoice;
use std::{collections::BTreeMap, path::Path, process::Command};

/// Set in the programs held to one core; they print the bits of the product and end.
const WORKER: &str = "EASYLABS_CORE_TEST_WORKER";
/// The line a held program prints before the bits.
const RESULT: &str = "bits of the product: ";
const NAME: &str = "a_matrix_product_gives_the_same_bits_on_every_core";

/// Numbers in [-0.5, 0.5) from a fixed sequence.
fn values(count: usize, seed: u64) -> Vec<f32> {
    let mut state = seed;
    (0..count)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 40) as f32 / (1_u64 << 24) as f32 - 0.5
        })
        .collect()
}

/// `digest` with the bits of `numbers` folded in.
fn folded(digest: u64, numbers: &[f32]) -> u64 {
    numbers.iter().fold(digest, |digest, value| {
        (digest ^ u64::from(value.to_bits())).wrapping_mul(0x0100_0000_01b3)
    })
}

/// A digest of the bits of products whose sums are 576 and 1536 numbers long, the widths
/// of a small published language model, and of the two gradients of a product of 520 rows
/// and 530 columns, whose sums are as long as those.
fn digest_of_products() -> u64 {
    let mut ops = BurnEngine::new().ops(DeviceChoice::Cpu, 0).unwrap();
    let mut digest = 0xcbf2_9ce4_8422_2325_u64;
    for (rows, shared, columns) in [(8, 576, 256), (8, 1536, 256)] {
        let left = ops
            .tensor_f32(&[rows, shared], &values(rows * shared, 1))
            .unwrap();
        let right = ops
            .tensor_f32(&[shared, columns], &values(shared * columns, 2))
            .unwrap();
        let product = ops.matmul(left, right).unwrap();
        digest = folded(digest, &ops.read(product).unwrap());
    }
    let (rows, shared, columns) = (520, 8, 530);
    let left = ops
        .tensor_f32(&[rows, shared], &values(rows * shared, 3))
        .unwrap();
    let right = ops
        .tensor_f32(&[shared, columns], &values(shared * columns, 4))
        .unwrap();
    let weights = ops
        .tensor_f32(&[rows, columns], &values(rows * columns, 5))
        .unwrap();
    let (left, right) = (ops.watch(left).unwrap(), ops.watch(right).unwrap());
    let product = ops.matmul(left, right).unwrap();
    let weighted = ops.mul(product, weights).unwrap();
    let loss = ops.sum(weighted).unwrap();
    for gradient in ops.gradients(loss, &[left, right]).unwrap() {
        digest = folded(digest, &ops.read(gradient).unwrap());
    }
    digest
}

/// The numbers of the cores this program may run on, at most 64 of them.
#[cfg(windows)]
fn cores() -> Vec<usize> {
    let count = std::thread::available_parallelism().unwrap().get();
    (0..count.min(64)).collect()
}

/// The numbers of the cores this program may run on, at most 64 of them. The system lists
/// them as `0-3,8`; in a container they need not begin with 0.
#[cfg(target_os = "linux")]
fn cores() -> Vec<usize> {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let list = status
        .lines()
        .find_map(|line| line.strip_prefix("Cpus_allowed_list:"))
        .unwrap_or_else(|| panic!("no list of the cores: {status}"));
    let number = |text: &str| -> usize { text.trim().parse().unwrap() };
    list.split(',')
        .flat_map(|part| {
            let (first, last) = part.split_once('-').unwrap_or((part, part));
            number(first)..=number(last)
        })
        .take(64)
        .collect()
}

/// The start of `program` that runs the test of this file. `start /affinity` holds it to the
/// one core `core` from its first instruction.
#[cfg(windows)]
fn held_to(core: usize, program: &Path) -> Command {
    use std::os::windows::process::CommandExt;
    let mut command = Command::new("cmd.exe");
    command.raw_arg(format!(
        "/d /c start \"\" /b /wait /affinity {:X} \"{}\" --exact {NAME} --nocapture \
         --test-threads 1",
        1_u64 << core,
        program.display()
    ));
    command
}

/// The start of `program` that runs the test of this file. `taskset` holds it to the one core
/// `core` from its first instruction.
#[cfg(target_os = "linux")]
fn held_to(core: usize, program: &Path) -> Command {
    let mut command = Command::new("taskset");
    command.args(["-c", &core.to_string()]).arg(program).args([
        "--exact",
        NAME,
        "--nocapture",
        "--test-threads",
        "1",
    ]);
    command
}

#[test]
fn a_matrix_product_gives_the_same_bits_on_every_core() {
    if std::env::var_os(WORKER).is_some() {
        println!("{RESULT}{:016x}", digest_of_products());
        return;
    }
    let program = std::env::current_exe().unwrap();
    let mut cores_by_bits: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for core in cores() {
        let output = held_to(core, &program).env(WORKER, "1").output().unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        let bits = text
            .lines()
            .find_map(|line| line.split_once(RESULT).map(|(_, bits)| bits))
            .unwrap_or_else(|| panic!("core {core}: no result; the program printed: {text}"))
            .trim()
            .to_owned();
        cores_by_bits.entry(bits).or_default().push(core);
    }
    println!("cores by bits of the product: {cores_by_bits:?}");
    assert_eq!(
        cores_by_bits.len(),
        1,
        "the same product gives different bits on different cores: {cores_by_bits:?}"
    );
}
