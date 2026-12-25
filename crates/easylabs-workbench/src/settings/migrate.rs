//! Bringing a settings file of an older format to the current one.
//!
//! Every format version after the first comes with exactly one step from the version
//! before. A field that is only added needs no step (it takes its default when the file
//! leaves it out), but it still raises the version: an older program then sees that the
//! file is newer and refuses it instead of failing on the unknown field.

use super::SETTINGS_SCHEMA_VERSION;
use crate::WbError;
use serde_json::Value;

/// One step: takes a document of version `n` and returns it in version `n + 1`.
type Step = fn(Value) -> Result<Value, String>;

/// `STEPS[i]` takes version `i + 1` to `i + 2`. Version 1 is the first.
const STEPS: [Step; 0] = [];

const _: () = assert!(
    STEPS.len() + 1 == SETTINGS_SCHEMA_VERSION as usize,
    "every settings version after the first needs exactly one step"
);

/// `value`, written in version `from`, in the current version.
pub(crate) fn migrate(value: Value, from: u32) -> Result<Value, WbError> {
    run(value, from, &STEPS)
}

/// Runs the steps from version `from` to the version after the last step, and writes each
/// new version into the document.
fn run(mut value: Value, from: u32, steps: &[Step]) -> Result<Value, WbError> {
    let first = usize::try_from(from)
        .ok()
        .and_then(|from| from.checked_sub(1))
        .filter(|first| *first <= steps.len())
        .ok_or_else(|| WbError::SettingsMigration {
            from,
            detail: "no format with this version ever existed".to_owned(),
        })?;
    for (offset, step) in steps[first..].iter().enumerate() {
        let version = from.saturating_add(u32::try_from(offset).unwrap_or(u32::MAX));
        value = step(value).map_err(|detail| WbError::SettingsMigration {
            from: version,
            detail,
        })?;
        if let Value::Object(fields) = &mut value {
            fields.insert("schema_version".to_owned(), Value::from(version + 1));
        }
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rename_theme(mut value: Value) -> Result<Value, String> {
        let theme = value
            .get_mut("colours")
            .and_then(Value::as_object_mut)
            .and_then(|colours| colours.remove("scheme"))
            .ok_or("no colour scheme")?;
        value["theme"] = theme;
        if let Value::Object(fields) = &mut value {
            fields.remove("colours");
        }
        Ok(value)
    }

    fn add_density(mut value: Value) -> Result<Value, String> {
        value["density"] = json!("comfortable");
        Ok(value)
    }

    #[test]
    fn the_steps_run_in_order_and_set_the_version() {
        let old = json!({ "schema_version": 1, "colours": { "scheme": "light" } });
        let steps: [Step; 2] = [rename_theme, add_density];
        let new = run(old, 1, &steps).unwrap();
        assert_eq!(
            new,
            json!({ "schema_version": 3, "theme": "light", "density": "comfortable" })
        );
        let middle = json!({ "schema_version": 2, "theme": "dark" });
        assert_eq!(
            run(middle, 2, &steps).unwrap(),
            json!({ "schema_version": 3, "theme": "dark", "density": "comfortable" })
        );
    }

    #[test]
    fn a_failing_step_names_its_version() {
        let steps: [Step; 2] = [rename_theme, add_density];
        let error = run(json!({ "schema_version": 1 }), 1, &steps).unwrap_err();
        assert_eq!(error.code(), "EL-WB-013");
        assert!(error.to_string().contains("format 1"), "{error}");
    }

    #[test]
    fn a_version_that_never_existed_is_refused() {
        let steps: [Step; 1] = [add_density];
        assert_eq!(run(json!({}), 0, &steps).unwrap_err().code(), "EL-WB-013");
        assert_eq!(run(json!({}), 3, &steps).unwrap_err().code(), "EL-WB-013");
    }

    #[test]
    fn the_current_version_needs_no_step() {
        let value = json!({ "schema_version": SETTINGS_SCHEMA_VERSION });
        assert_eq!(
            migrate(value.clone(), SETTINGS_SCHEMA_VERSION).unwrap(),
            value
        );
    }
}
