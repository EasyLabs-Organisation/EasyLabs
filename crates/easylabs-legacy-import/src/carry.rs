//! What one file of an old project folder becomes: the new files and their reports.

use crate::{
    DatasetImport, FileFacts, ImportReport, LegacyError, LegacyLimits, MigrationOptions,
    StageRecipe, SurveyEntry, TOY_RUN_FORMAT, WeightsImport, dataset_from_human_preferences,
    dataset_from_manifest, dataset_from_text_job, facts_of,
    fields::Object,
    import_graph, import_job, import_safetensors, import_settings, import_toy_run, import_weights,
    migrate::{
        FileProblem, IMPORT_FOLDER, SUMMARY_FOLDER, is_graph, is_job, is_weights, recipe_files,
        targets,
    },
    plan::{Need, Planned},
    recipes_from_graph,
    redact::redact,
    source::OldFolder,
    summarize, text_job_recipes, write_safetensors,
};
use easylabs_ir::{JsonFile, order};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

const SGD_RECIPE: &str = "easylabs-graph-sgd-recipe-v1";

/// Why the values of a graph SGD recipe are not carried: nothing ties it to a graph.
const NOT_PAIRED: &str = "not unique: a graph SGD recipe names no graph, and the old program kept no other link between a recipe and the tensor graph it trained; the copied original keeps the value";

/// Why the training of an architecture becomes no recipe.
const SYNTHETIC: &str = "the old program trained on a next-token task it made up while running; that task has no data file, so a recipe would name a dataset that does not exist; the copied original keeps the settings";

/// What the migration knows when it carries one file.
pub(crate) struct Context<'a> {
    pub old: &'a OldFolder,
    pub entry: &'a SurveyEntry,
    /// The base of the names of the new files, handed out to this file only.
    pub stem: &'a str,
    /// The checksum and size of the copy of every old file that was copied, by old path.
    pub copies: &'a BTreeMap<String, FileFacts>,
    pub options: &'a MigrationOptions,
    pub limits: &'a LegacyLimits,
}

impl Context<'_> {
    /// The folder of the file inside the old folder, with `/`; empty at the top.
    fn folder(&self) -> &str {
        self.entry
            .path
            .rsplit_once('/')
            .map_or("", |(folder, _)| folder)
    }

    /// Where the copies of the files beside this one are in the new folder.
    fn copies_folder(&self) -> String {
        match self.folder() {
            "" => format!("{IMPORT_FOLDER}/original"),
            folder => format!("{IMPORT_FOLDER}/original/{folder}"),
        }
    }

    /// The path, inside the old folder, of the file `name` beside this one.
    fn beside(&self, name: &str) -> String {
        match self.folder() {
            "" => name.to_owned(),
            folder => format!("{folder}/{name}"),
        }
    }
}

/// The new files made from one old file, with their reports.
#[derive(Default)]
pub(crate) struct Made {
    pub files: Vec<Planned>,
    pub reports: Vec<ImportReport>,
    pub problems: Vec<FileProblem>,
}

impl Made {
    fn json(&mut self, path: String, value: &impl Serialize) -> Result<(), LegacyError> {
        let mut bytes = serde_json::to_vec_pretty(value).map_err(|error| LegacyError::Write {
            path: crate::error::Place::inside(&path),
            detail: error.to_string().into(),
        })?;
        bytes.push(b'\n');
        self.files.push(Planned::alone(path, bytes));
        Ok(())
    }

    fn file<E: std::fmt::Display>(
        &mut self,
        path: String,
        bytes: Result<Vec<u8>, E>,
    ) -> Result<(), LegacyError> {
        let bytes = bytes.map_err(|error| LegacyError::Write {
            path: crate::error::Place::inside(&path),
            detail: error.to_string().into(),
        })?;
        self.files.push(Planned::alone(path, bytes));
        Ok(())
    }

    /// The checksum and size of the new file `path` made so far, if there is one.
    fn made(&self, path: &str) -> Option<FileFacts> {
        self.files
            .iter()
            .find(|file| file.path == path)
            .map(|file| facts_of(&file.bytes))
    }

    /// The data files and manifests of `import`. Each manifest names its splits with the
    /// checksums it states; `field` gives the field of the old file that names a split
    /// file, by the name of the file.
    fn datasets(
        &mut self,
        import: DatasetImport,
        field: impl Fn(&str) -> Option<String>,
    ) -> Result<(), LegacyError> {
        for file in import.files {
            self.files.push(Planned::alone(file.path, file.bytes));
        }
        for manifest in &import.manifests {
            let path = format!("data/{}.json", manifest.name);
            let bytes = manifest.to_json().map_err(|error| LegacyError::Write {
                path: crate::error::Place::inside(&path),
                detail: error.to_string().into(),
            })?;
            let needs = manifest
                .splits
                .iter()
                .map(|split| Need {
                    path: split.file.clone(),
                    facts: Some(FileFacts {
                        sha256: split.sha256.clone(),
                        bytes: split.bytes,
                    }),
                    field: field(split.file.rsplit('/').next().unwrap_or_default()),
                })
                .collect();
            self.files.push(Planned {
                path,
                bytes,
                needs,
                carries: Vec::new(),
            });
        }
        self.reports.push(import.report);
        Ok(())
    }

    /// The recipes `recipes` of the file `stem`, each naming its graph and its dataset
    /// manifest as they were made from the same old file; `carries` gives the fields of the
    /// old file whose values a recipe holds.
    fn recipes(
        &mut self,
        stem: &str,
        recipes: &[StageRecipe],
        carries: impl Fn(&StageRecipe) -> Vec<(String, Value)>,
    ) -> Result<(), LegacyError> {
        let files = recipe_files(stem, recipes)?;
        for (stage, (path, bytes)) in recipes.iter().zip(files) {
            let needs = [&stage.recipe.graph, &stage.recipe.data]
                .into_iter()
                .map(|named| Need {
                    path: named.clone(),
                    facts: self.made(named),
                    field: None,
                })
                .collect();
            self.files.push(Planned {
                path,
                bytes,
                needs,
                carries: carries(stage),
            });
        }
        Ok(())
    }

    fn weights(
        &mut self,
        stem: &str,
        format: &str,
        import: WeightsImport,
    ) -> Result<(), LegacyError> {
        let metadata = BTreeMap::from([("legacy_format".to_owned(), format.to_owned())]);
        let bytes = write_safetensors(&import.tensors, &metadata)?;
        self.files
            .push(Planned::alone(format!("weights/{stem}.safetensors"), bytes));
        let mut report = import.report;
        report.lose_shown(
            "(engine checkpoint)",
            "no".to_owned(),
            &import.convertibility.reason,
        );
        report.lose_shown(
            "(list)",
            "no".to_owned(),
            "the new file of tensors lies in the folder weights of the new project; EasyLabs shows it in no list",
        );
        self.reports.push(report);
        Ok(())
    }
}

/// The new files of a JSON file of the known `format`.
pub(crate) fn json(cx: &Context<'_>, format: &str, value: &Value) -> Result<Made, LegacyError> {
    let mut made = Made::default();
    let stem = cx.stem;
    if is_graph(format) {
        let graph = import_graph(value, cx.limits)?;
        // A graph EasyLabs refuses would only be noticed when the user opens it.
        order(&graph.graph, &cx.limits.graph_limits())?;
        made.file(format!("graphs/{stem}.json"), graph.graph.to_json())?;
        made.reports.push(graph.report);
        if format == "studio-architecture-a01" {
            let mut report = ImportReport::new(format);
            report.lose(
                "training",
                value.get("training").unwrap_or(&Value::Null),
                SYNTHETIC,
            );
            made.reports.push(report);
        } else if format == "easy-labs-tensor-graph-v1" {
            made.reports
                .push(recipes_from_graph(value, None, &targets(stem))?.report);
        }
    } else if format == SGD_RECIPE {
        made.reports.push(sgd_recipe(value)?);
    } else if format == TOY_RUN_FORMAT {
        toy_run(cx, value, &mut made)?;
    } else if is_job(format) {
        job(cx, format, value, &mut made)?;
    } else if matches!(
        format,
        "easylabs-preference-dataset-v1" | "easylabs-curated-text-dataset-v1"
    ) {
        made.datasets(
            dataset_from_manifest(value, stem, &cx.copies_folder())?,
            |name| Some(format!("files[{name}]")),
        )?;
    } else if format == "kb-human-preferences-v1" {
        made.datasets(
            dataset_from_human_preferences(value, stem, &format!("data/{stem}"))?,
            |_| None,
        )?;
    } else if matches!(format, "kb-native-preferences-v1" | "kb-compute-profile-v1") {
        let mut settings = import_settings(value, cx.options.logical_processors)?;
        let path = format!("{IMPORT_FOLDER}/settings/{stem}.json");
        let shown = redact(&path);
        settings.report.lose_shown(
            "(in effect)",
            "no".to_owned(),
            &format!("the settings are only copied, into the file {shown}, and nothing in EasyLabs reads that file: the window has settings of its own, and the safety profile of the project sets the limits of its runs"),
        );
        made.json(path, &settings.settings)?;
        made.reports.push(settings.report);
    } else if is_weights(format) {
        made.weights(stem, format, import_weights(value, cx.limits)?)?;
    }
    let summary = summarize(format, value, cx.limits.max_summary_bytes);
    let copied = cx.copies.contains_key(&cx.entry.path);
    made.summary(stem, format, summary, |made| {
        if made.reports.is_empty() {
            let mut report = ImportReport::new(format);
            report.lose_shown(
                "(file)",
                "every field".to_owned(),
                if copied {
                    "EasyLabs only shows this format: the summary in legacy-import/summaries shows every value, long ones shortened, and the unchanged copy keeps them whole"
                } else {
                    "EasyLabs only shows this format and the file was not copied: the summary in legacy-import/summaries shows its values, long ones shortened"
                },
            );
            made.reports.push(report);
        }
    })?;
    Ok(made)
}

/// The new file of a safetensors file, and the summary of the texts its header holds.
pub(crate) fn safetensors(cx: &Context<'_>) -> Result<Made, LegacyError> {
    let bytes = cx.old.read(&cx.entry.path, cx.limits.max_weight_bytes)?;
    let mut made = Made::default();
    let import = import_safetensors(&bytes, cx.limits)?;
    let summary = import.summary.clone();
    made.weights(cx.stem, crate::SAFETENSORS_FORMAT, import)?;
    made.summary(cx.stem, crate::SAFETENSORS_FORMAT, summary, |_| {})?;
    Ok(made)
}

impl Made {
    /// Plans `summary` as `legacy-import/summaries/<stem>.json`, after `before` had its say
    /// about the reports, and reports the values a cut summary leaves out.
    fn summary(
        &mut self,
        stem: &str,
        format: &str,
        summary: crate::Summary,
        before: impl FnOnce(&mut Self),
    ) -> Result<(), LegacyError> {
        before(self);
        if summary.cut {
            let mut report = ImportReport::new(format);
            report.lose_shown(
                "(summary)",
                format!("{} values", summary.omitted),
                "the summary reached its bound for bytes and leaves these values out; the unchanged copy keeps them, if there is one",
            );
            self.reports.push(report);
        }
        // A summary is written about an old file: every text of it passes the last pass of
        // the module `redact`, as the report does.
        let path = format!("{SUMMARY_FOLDER}/{stem}.json");
        let mut value = serde_json::to_value(&summary).map_err(|error| LegacyError::Write {
            path: crate::error::Place::inside(&path),
            detail: error.to_string().into(),
        })?;
        crate::redact::scrub(&mut value);
        self.json(path, &value)
    }
}

/// The report of a graph SGD recipe on its own: every value is listed as not unique, as no
/// recipe can be made of it without knowing its graph.
fn sgd_recipe(value: &Value) -> Result<ImportReport, LegacyError> {
    let mut report = ImportReport::new(SGD_RECIPE);
    let mut file = Object::new(SGD_RECIPE, value, "")?;
    file.get("schema");
    for key in ["seed", "pre_updates", "sft_updates", "learning_rate"] {
        if let Some(found) = file.get(key) {
            report.lose(key, found, NOT_PAIRED);
        }
    }
    file.finish(&mut report, "the old graph trainer never read this field");
    Ok(report)
}

/// The loss trace of an old run, as a file beside the unchanged copies: in the folder `runs` it
/// would be a run without a record, which EasyLabs shows as damaged.
fn toy_run(cx: &Context<'_>, value: &Value, made: &mut Made) -> Result<(), LegacyError> {
    let beside = cx.beside("architecture.json");
    let architecture = match cx.copies.contains_key(&beside) {
        true => Some(cx.old.read(&beside, cx.limits.json_bytes())?),
        false => None,
    };
    let mut run = import_toy_run(value, architecture.as_deref(), cx.stem, cx.limits)?;
    if !run.events.is_empty() {
        let path = format!("{IMPORT_FOLDER}/traces/{}.jsonl", cx.stem);
        let mut lines = Vec::new();
        for event in &run.events {
            let line = event.to_line().map_err(|error| LegacyError::Write {
                path: crate::error::Place::inside(&path),
                detail: format!("{error} ({})", error.code()).into(),
            })?;
            lines.extend_from_slice(line.as_bytes());
        }
        let shown = redact(&path);
        run.report.lose_shown(
            "(run)",
            "no".to_owned(),
            &format!("the course of its loss is in the file {shown}; EasyLabs cannot continue, evaluate or compare the run, as the old report holds no recipe, data or checkpoint of it"),
        );
        made.files.push(Planned::alone(path, lines));
    }
    made.reports.push(run.report);
    Ok(())
}

/// The names of the data files of a text job, in the order of its `files`.
const JOB_FILES: [&str; 3] = ["train.txt", "sft.jsonl", "eval.jsonl"];

fn job(cx: &Context<'_>, format: &str, value: &Value, made: &mut Made) -> Result<(), LegacyError> {
    let stem = cx.stem;
    // A midtraining went on with the learning rates of the checkpoint beside it.
    let beside = cx.beside("mid-start.json");
    let named = value.get("checkpoint_sha256").and_then(Value::as_str);
    let is_start = cx.copies.get(&beside).is_some_and(|facts| {
        named == Some(facts.sha256.as_str()) && facts.bytes <= cx.limits.json_bytes()
    });
    let start = match is_start {
        true => Some(cx.old.read(&beside, cx.limits.json_bytes())?),
        false => None,
    };
    let job = import_job(value, start.as_deref(), cx.limits)?;
    made.reports.push(job.report);
    let Some(settings) = job.settings else {
        return Ok(());
    };
    let (graph, recipes) = text_job_recipes(&settings, &targets(stem))?;
    order(&graph.graph, &cx.limits.graph_limits())?;
    made.file(format!("graphs/{stem}.json"), graph.graph.to_json())?;
    made.reports.push(graph.report);
    if matches!(
        format,
        "kb-text-worker-job-v1"
            | "kb-native-text-worker-job-v2"
            | "kb-native-text-mid-worker-job-v1"
    ) {
        let found: BTreeMap<String, FileFacts> = JOB_FILES
            .iter()
            .filter_map(|name| {
                let facts = cx.copies.get(&cx.beside(name))?;
                Some(((*name).to_owned(), facts.clone()))
            })
            .collect();
        match dataset_from_text_job(value, stem, &cx.copies_folder(), &found) {
            Ok(import) => {
                let first = made.files.len();
                made.datasets(import, |name| {
                    JOB_FILES
                        .iter()
                        .position(|file| *file == name)
                        .map(|index| format!("files[{index}]"))
                })?;
                // The manifests hold what `files` states; without them it is lost.
                let files = value.get("files").cloned().unwrap_or(Value::Null);
                for manifest in made.files[first..]
                    .iter_mut()
                    .filter(|file| !file.needs.is_empty())
                {
                    manifest.carries.push(("files".to_owned(), files.clone()));
                }
            }
            Err(error) => {
                // The part that was to carry `files` did not.
                let reason = format!("no dataset could be made of it ({})", error.code());
                for report in &mut made.reports {
                    report.not_carried_elsewhere("files", &reason);
                }
                made.problems.push(error.into());
            }
        }
    }
    made.recipes(stem, &recipes, |stage| {
        crate::jobs::stage_fields(value, &stage.stage)
    })
}
