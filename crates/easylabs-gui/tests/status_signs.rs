//! A state is never shown by colour alone: wherever the window writes in the colour of
//! success, warning or danger, it does so through the signs of the kit, which put a form
//! before the text (`easylabs_egui_kit::status_line`).

use std::fs;
use std::path::{Path, PathBuf};

fn rust_files(folder: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).unwrap_or_else(|error| panic!("{error}")) {
        let path = entry.unwrap_or_else(|error| panic!("{error}")).path();
        if path.is_dir() {
            files.extend(rust_files(&path));
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
    files.sort();
    files
}

#[test]
fn colours_of_a_state_come_with_a_sign() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = Vec::new();
    for file in rust_files(&source) {
        let text = fs::read_to_string(&file).unwrap_or_else(|error| panic!("{error}"));
        for (index, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or_default();
            if ["Role::Success", "Role::Warning", "Role::Danger"]
                .iter()
                .any(|role| code.contains(role))
            {
                let name = file.strip_prefix(&source).unwrap_or(&file);
                found.push(format!("{}:{}: {}", name.display(), index + 1, code.trim()));
            }
        }
    }
    assert!(
        found.is_empty(),
        "a state colour without the sign of the kit:\n{}",
        found.join("\n")
    );
}
