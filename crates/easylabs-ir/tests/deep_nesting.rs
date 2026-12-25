//! Files of a foreign project folder that are nested as deeply as their readers let them be.
//! Too deep a recursion ends the whole program without a message, so each file is read in a
//! process of its own, on a thread with the stack of the main thread of a Windows program
//! (1 MiB) and on one with the stack every other thread has by default (2 MiB).

use easylabs_ir::{Graph, JsonFile, ProjectFile, Recipe, TomlFile};
use std::{process::Command, time::Instant};

/// Names the case the child process reads.
const CASE: &str = "EASYLABS_TEST_NESTING_CASE";
/// Names the size of its stack in MiB.
const STACK: &str = "EASYLABS_TEST_NESTING_STACK";

/// The largest nesting the TOML reader could let through: it bounds the parts of one key
/// and the inline tables separately, so the two multiply.
fn keys_in_tables(parts: usize, tables: usize) -> String {
    let key = vec!["a"; parts].join(".");
    format!(
        "schema_version = 1\nname = \"x\"\nz = {}1{}\n",
        format!("{{{key} = ").repeat(tables),
        "}".repeat(tables)
    )
}

fn case(name: &str) -> String {
    match name {
        "toml-arrays" => format!("a = {}{}", "[".repeat(200_000), "]".repeat(200_000)),
        "toml-key" => format!("{} = 1", vec!["a"; 200_000].join(".")),
        "toml-header" => format!("[{}]", vec!["a"; 200_000].join(".")),
        "toml-keys-in-tables-20" => keys_in_tables(20, 70),
        "toml-keys-in-tables-40" => keys_in_tables(40, 70),
        "toml-keys-in-tables-79" => keys_in_tables(79, 78),
        "json-arrays" => format!("{}{}", "[".repeat(400_000), "]".repeat(400_000)),
        "json-objects" => format!("{}1{}", "{\"a\":".repeat(150_000), "}".repeat(150_000)),
        other => panic!("no case {other}"),
    }
}

/// Reads the case in this process; run only as the child of the test below.
#[test]
#[ignore = "started by the other test, in a process of its own"]
fn read_the_case() {
    let Ok(name) = std::env::var(CASE) else {
        return;
    };
    let stack: usize = std::env::var(STACK).unwrap().parse().unwrap();
    let text = case(&name);
    std::thread::Builder::new()
        .stack_size(stack << 20)
        .spawn(move || {
            if name.starts_with("toml") {
                ProjectFile::from_toml(&text).unwrap_err();
            } else {
                Recipe::from_json(text.as_bytes()).unwrap_err();
                Graph::from_json(text.as_bytes()).unwrap_err();
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn a_deeply_nested_file_is_refused_and_does_not_end_the_program() {
    let mut ended = Vec::new();
    for name in [
        "toml-arrays",
        "toml-key",
        "toml-header",
        "toml-keys-in-tables-20",
        "toml-keys-in-tables-40",
        "toml-keys-in-tables-79",
        "json-arrays",
        "json-objects",
    ] {
        for stack in ["1", "2"] {
            let started = Instant::now();
            let output = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "read_the_case", "--ignored", "--nocapture"])
                .env(CASE, name)
                .env(STACK, stack)
                .output()
                .unwrap();
            println!("{name}, {stack} MiB: {:?}", started.elapsed());
            if !output.status.success() {
                let said = String::from_utf8_lossy(&output.stderr);
                ended.push(format!(
                    "{name} ({} bytes), {stack} MiB: {}: {}",
                    case(name).len(),
                    output.status,
                    said.lines().find(|line| !line.is_empty()).unwrap_or("")
                ));
            }
        }
    }
    assert!(ended.is_empty(), "{}", ended.join("\n"));
}

/// The message about a project file that is refused is shown to a person. It may quote the
/// file, but not a line of any length.
#[test]
fn the_message_about_a_refused_project_file_stays_short() {
    for line in [
        format!("name = {}", "x".repeat(100_000)),
        format!("name = \"{}\" x", "y".repeat(100_000)),
        format!("{} = 1", vec!["a"; 50_000].join(".")),
    ] {
        let message = ProjectFile::from_toml(&line).unwrap_err().to_string();
        assert!(message.len() < 5_000, "{} bytes of message", message.len());
    }
}

/// How the time to read a project file grows with its size when many keys stand below one
/// long name.
#[test]
#[ignore = "a measurement, not a check"]
fn time_for_many_keys_below_a_long_name() {
    for size in [1_usize << 18, 1 << 19, 1 << 20] {
        let mut text = format!("[{}]\n", "a".repeat(size / 2));
        let mut number = 0;
        while text.len() < size - 16 {
            text.push_str(&format!("k{number}=1\n"));
            number += 1;
        }
        let started = Instant::now();
        let refused = ProjectFile::from_toml(&text).is_err();
        println!(
            "{} bytes, {number} keys: refused {refused} after {:?}",
            text.len(),
            started.elapsed()
        );
    }
}
