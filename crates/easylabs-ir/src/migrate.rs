//! The chain of upgrade steps between schema versions.

use crate::SCHEMA_VERSION;
use serde_json::Value;

/// Why a file could not be brought to the schema version of this build.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MigrateError {
    /// The file was written by a newer EasyLabs.
    #[error(
        "the file has schema version {found}, this build reads up to version {supported}; \
         a newer file needs a newer EasyLabs"
    )]
    NewerThanProgram {
        /// The version the file states.
        found: u64,
        /// The newest version this build reads.
        supported: u32,
    },
    /// No upgrade step starts at the version the file states.
    #[error("there is no upgrade from schema version {from}")]
    NoPath {
        /// The version the file states.
        from: u32,
    },
    /// The file has no field `schema_version` that holds a whole number of 0 or more.
    #[error("the file does not state its schema version as a whole number")]
    VersionNotStated,
    /// An upgrade step refused the file.
    #[error("the upgrade from schema version {from} failed: {detail}")]
    StepFailed {
        /// The version the failing step starts at.
        from: u32,
        /// What the step found.
        detail: String,
    },
}

impl MigrateError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NewerThanProgram { .. } => "EL-IR-211",
            Self::NoPath { .. } => "EL-IR-212",
            Self::VersionNotStated => "EL-IR-213",
            Self::StepFailed { .. } => "EL-IR-214",
        }
    }
}

/// One upgrade step: takes a file of one version and returns it in the next, with the field
/// `schema_version` raised by one. The error says what the step found.
type Step = fn(Value) -> Result<Value, String>;

/// The first schema version there ever was.
const FIRST_VERSION: u32 = 1;

/// The upgrade steps in order: step `n` takes version `FIRST_VERSION + n` to the next.
/// Version 1 is the first, so there is no step yet.
const STEPS: &[Step] = &[];

const _: () = assert!(
    FIRST_VERSION as usize + STEPS.len() == SCHEMA_VERSION as usize,
    "every schema version after the first needs exactly one upgrade step"
);

/// The schema version a file states in its field `schema_version`.
pub fn stated_version(value: &Value) -> Result<u32, MigrateError> {
    let found = value
        .get("schema_version")
        .and_then(Value::as_u64)
        .ok_or(MigrateError::VersionNotStated)?;
    u32::try_from(found).map_err(|_| MigrateError::NewerThanProgram {
        found,
        supported: SCHEMA_VERSION,
    })
}

/// Brings a file from schema version `from` to [`SCHEMA_VERSION`].
///
/// A file of the current version is returned unchanged. A file of a newer version is
/// refused with [`MigrateError::NewerThanProgram`]: this build cannot know what it means.
pub fn migrate(value: Value, from: u32) -> Result<Value, MigrateError> {
    run_chain(value, from, STEPS)
}

/// Runs the steps of `steps` that a file of version `from` still needs.
fn run_chain(mut value: Value, from: u32, steps: &[Step]) -> Result<Value, MigrateError> {
    let newest = u32::try_from(steps.len())
        .ok()
        .and_then(|count| FIRST_VERSION.checked_add(count))
        .unwrap_or(u32::MAX);
    if from > newest {
        return Err(MigrateError::NewerThanProgram {
            found: u64::from(from),
            supported: newest,
        });
    }
    if from < FIRST_VERSION {
        return Err(MigrateError::NoPath { from });
    }
    for (step, version) in steps
        .iter()
        .zip(FIRST_VERSION..)
        .skip_while(|(_, version)| *version < from)
    {
        let failed = |detail: String| MigrateError::StepFailed {
            from: version,
            detail,
        };
        value = step(value).map_err(failed)?;
        if stated_version(&value).ok() != version.checked_add(1) {
            return Err(failed(
                "the step did not write the next schema version".to_owned(),
            ));
        }
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::{MigrateError, Step, run_chain};
    use serde_json::{Value, json};

    fn rename_title(mut value: Value) -> Result<Value, String> {
        let title = value
            .as_object_mut()
            .and_then(|fields| fields.remove("title"))
            .ok_or("the field \"title\" is missing")?;
        value["name"] = title;
        value["schema_version"] = 2.into();
        Ok(value)
    }

    fn add_language(mut value: Value) -> Result<Value, String> {
        value["language"] = "en".into();
        value["schema_version"] = 3.into();
        Ok(value)
    }

    fn forgets_the_version(value: Value) -> Result<Value, String> {
        Ok(value)
    }

    const CHAIN: &[Step] = &[rename_title, add_language];

    #[test]
    fn an_old_file_runs_through_every_step_it_needs() {
        let old = json!({"schema_version": 1, "title": "demo"});
        let expected = json!({"schema_version": 3, "name": "demo", "language": "en"});
        assert_eq!(run_chain(old, 1, CHAIN).unwrap(), expected);
    }

    #[test]
    fn a_newer_file_skips_the_steps_it_does_not_need() {
        let middle = json!({"schema_version": 2, "name": "demo"});
        let expected = json!({"schema_version": 3, "name": "demo", "language": "en"});
        assert_eq!(run_chain(middle, 2, CHAIN).unwrap(), expected);
        assert_eq!(run_chain(expected.clone(), 3, CHAIN).unwrap(), expected);
    }

    #[test]
    fn a_file_beyond_the_chain_is_newer_than_the_program() {
        let error = run_chain(json!({"schema_version": 4}), 4, CHAIN).unwrap_err();
        assert_eq!(
            error,
            MigrateError::NewerThanProgram {
                found: 4,
                supported: 3
            }
        );
    }

    #[test]
    fn a_step_that_refuses_the_file_is_named_by_its_version() {
        let error = run_chain(json!({"schema_version": 1}), 1, CHAIN).unwrap_err();
        assert_eq!(
            error,
            MigrateError::StepFailed {
                from: 1,
                detail: "the field \"title\" is missing".into()
            }
        );
        assert_eq!(error.code(), "EL-IR-214");
    }

    #[test]
    fn a_step_that_does_not_raise_the_version_is_caught() {
        let chain: &[Step] = &[forgets_the_version];
        let error = run_chain(json!({"schema_version": 1}), 1, chain).unwrap_err();
        assert!(matches!(error, MigrateError::StepFailed { from: 1, .. }));
    }
}
