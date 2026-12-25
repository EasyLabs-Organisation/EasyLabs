//! Places and names of this machine that stay in the files carried from the old ones.
//!
//! A carried file keeps the texts of the old file as they were: a replaced value would be a
//! loss, and a wrong one. But a text such as `C:\Users\Someone\Letters` in the setting of a
//! node then travels with the new project. So every new file is searched for what the
//! module `redact` replaces in reports, and the report names the file and the field.

use crate::{
    ImportReport, field_names::is_field, migrate::SUMMARY_FOLDER, path, redact::redact,
    report::shorten,
};
use serde_json::Value;
use std::borrow::Cow;

/// Why a field is listed.
const KEPT: &str = "the new file keeps this text of the old file as it was, and it names a folder of this computer, the computer or its user; change it before you pass the project on if nobody else should read it";

/// Lists in `report` every text of the new file `path` with the content `bytes` that holds a
/// place or a name of this machine, each with its field (`graphs/a.json: nodes[0].params.b`)
/// and with the place replaced in the value; the name of the file, made from the path of the old
/// one, is the field `(file name)`. An entry for the file as a whole comes first
/// and says how many there are, also where the bound of the report leaves some out.
pub(crate) fn report_places(path: &str, bytes: &[u8], report: &mut ImportReport) {
    let first = report.places.len();
    let shown = redact(path);
    let mut search = Search {
        path: &shown,
        found: 0,
        report,
    };
    search.text("(file name)", path);
    // A summary is written about the old file: its texts are cleaned as those of the report.
    if !path.starts_with(SUMMARY_FOLDER) {
        search.content(path, bytes);
    }
    let found = search.found;
    if found > 0 {
        report.keep_place(format!("({shown})"), format!("{found} texts"), KEPT);
        report.places[first..].rotate_right(1);
    }
}

/// The JSON header of a safetensors file.
fn safetensors_header(bytes: &[u8]) -> Option<&[u8]> {
    let (length, rest) = bytes.split_first_chunk::<8>()?;
    rest.get(..usize::try_from(u64::from_le_bytes(*length)).ok()?)
}

/// The search through one new file.
struct Search<'a> {
    /// The name of the file as the report shows it.
    path: &'a str,
    found: u64,
    report: &'a mut ImportReport,
}

impl Search<'_> {
    /// Searches the content `bytes` of the new file `path`.
    fn content(&mut self, path: &str, bytes: &[u8]) {
        if path.ends_with(".json") {
            if let Ok(value) = serde_json::from_slice(bytes) {
                self.value("", &value);
            }
        } else if path.ends_with(".safetensors") {
            if let Some(Ok(value)) = safetensors_header(bytes).map(serde_json::from_slice) {
                self.value("header", &value);
            }
        } else {
            for (index, line) in bytes.split(|byte| *byte == b'\n').enumerate() {
                let place = format!("line {}", index + 1);
                match serde_json::from_slice(line) {
                    Ok(value) if path.ends_with(".jsonl") => self.value(&place, &value),
                    _ => self.text(&place, &String::from_utf8_lossy(line)),
                }
            }
        }
    }

    fn text(&mut self, field: &str, text: &str) {
        if matches!(redact(text), Cow::Owned(_)) {
            self.found += 1;
            let field = format!("{}: {field}", self.path);
            self.report.keep_place(field, shorten(text), KEPT);
        }
    }

    fn value(&mut self, place: &str, value: &Value) {
        match value {
            Value::String(text) => self.text(place, text),
            Value::Array(items) => {
                for (index, item) in items.iter().enumerate() {
                    self.value(&path::index(place, index), item);
                }
            }
            Value::Object(map) => {
                for (position, (key, inner)) in map.iter().enumerate() {
                    let field = path::key(place, key, position);
                    // The fixed name of a field names nobody, also where a user has the same.
                    if !is_field(key) {
                        self.text(&field, key);
                    }
                    self.value(&field, inner);
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redact::Redaction;
    use std::path::Path;

    fn fields(path: &str, bytes: &[u8]) -> Vec<String> {
        let home = Path::new(r"C:\Users\Someone");
        let names = [("Someone".to_owned(), "<user>")];
        let _redaction = Redaction::install_with(&[(home, "<home>")], &names);
        let mut report = ImportReport::new("test");
        report_places(path, bytes, &mut report);
        let shown = format!("{:?}", report.places);
        assert!(!shown.contains("Someone"), "{shown}");
        report.places.into_iter().map(|item| item.field).collect()
    }

    #[test]
    fn a_place_in_a_value_or_a_key_is_named_with_its_file_and_field() {
        let graph = br#"{"nodes": [{"params": {"source": "C:\\Users\\Someone\\Letters", "n": 1}}],
            "c:/users/someone/x": "said\nSomeone", "name": "Demo"}"#;
        assert_eq!(
            fields("graphs/a.json", graph),
            [
                "(graphs/a.json)",
                "graphs/a.json: [\"<home>/x\"]",
                "graphs/a.json: [\"<home>/x\"]",
                "graphs/a.json: nodes[0].params.source",
            ]
        );
        assert!(fields("graphs/b.json", br#"{"name": "Demo"}"#).is_empty());
    }

    /// The new name is made from the path of the old file, and it travels as its content does.
    #[test]
    fn a_file_whose_own_name_holds_a_name_is_listed_too() {
        assert_eq!(
            fields("graphs/Someone_a.json", br#"{"name": "Demo"}"#),
            [
                "(graphs/<user>_a.json)",
                "graphs/<user>_a.json: (file name)",
            ]
        );
    }

    #[test]
    fn a_field_is_not_listed_because_the_user_has_its_name() {
        let names = [("graph".to_owned(), "<user>")];
        let _redaction = Redaction::install_with(&[], &names);
        let mut report = ImportReport::new("test");
        let recipe = br#"{"graph": "graphs/a.json", "metadata": {"graph": "made by graph"}}"#;
        report_places("recipes/a.json", recipe, &mut report);
        // The texts of a summary are cleaned already, and it names every field.
        let summary = br#"{"entries": [{"field": "graph", "value": "made by <user>"}]}"#;
        report_places("legacy-import/summaries/a.json", summary, &mut report);
        let listed: Vec<(&str, &str)> = report
            .places
            .iter()
            .map(|item| (item.field.as_str(), item.value.as_str()))
            .collect();
        assert_eq!(
            listed,
            [
                ("(recipes/a.json)", "1 texts"),
                ("recipes/a.json: metadata.graph", "made by <user>"),
            ]
        );
    }

    #[test]
    fn lines_and_the_header_of_weights_are_searched_too() {
        assert_eq!(
            fields("data/a.jsonl", b"{\"t\":\"x\"}\n{\"t\":\"by Someone\"}\n"),
            ["(data/a.jsonl)", "data/a.jsonl: line 2.t"]
        );
        assert_eq!(
            fields("data/a.txt", b"one\n\nC:/Users/Someone\n"),
            ["(data/a.txt)", "data/a.txt: line 3"]
        );
        let header = br#"{"__metadata__":{"by":"Someone"}}"#;
        let mut weights = (header.len() as u64).to_le_bytes().to_vec();
        weights.extend_from_slice(header);
        weights.extend_from_slice(b"Someone");
        assert_eq!(
            fields("weights/a.safetensors", &weights),
            [
                "(weights/a.safetensors)",
                "weights/a.safetensors: header.__metadata__.by",
            ]
        );
    }
}
