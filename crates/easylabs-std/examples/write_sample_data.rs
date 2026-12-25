//! Writes the sample data of every template into the template folders of this crate.
//!
//! ```text
//! cargo run --example write_sample_data -p easylabs-std
//! ```
//!
//! The data is computed by `tests/common/generators.rs`; the test
//! `sample_data_is_what_its_generator_makes` checks that the files in the crate are exactly
//! what this program writes.

#[path = "../tests/common/generators.rs"]
mod generators;

use std::{error::Error, fs, path::Path};

fn main() -> Result<(), Box<dyn Error>> {
    let templates = Path::new(env!("CARGO_MANIFEST_DIR")).join("templates");
    for generated in generators::all() {
        let folder = templates.join(generated.template);
        fs::create_dir_all(folder.join("data"))?;
        fs::write(folder.join("data/train.jsonl"), &generated.train)?;
        fs::write(folder.join("data/validation.jsonl"), &generated.validation)?;
        fs::write(
            folder.join(generated.manifest_path()),
            generated.manifest()?,
        )?;
        println!(
            "{}: {} train and {} validation examples",
            generated.template,
            generated.train.lines().count(),
            generated.validation.lines().count()
        );
    }
    Ok(())
}
