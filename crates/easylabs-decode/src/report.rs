//! A comparison as a Markdown report.

use crate::{Comparison, GenerateSettings};
use easylabs_ir::ParamValue;
use std::fmt::Write;

/// Text for a cell of a Markdown table: a vertical bar and a backslash are escaped,
/// control characters such as line breaks are written as escapes, so the table stays
/// whole whatever the text holds.
fn cell(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '|' => escaped.push_str("\\|"),
            '\\' => escaped.push_str("\\\\"),
            character if character.is_control() => {
                escaped.extend(character.escape_default());
            }
            character => escaped.push(character),
        }
    }
    escaped
}

/// A number with four decimals, or `n/a`.
fn number(value: Option<f64>) -> String {
    value.map_or_else(|| "n/a".to_owned(), |value| format!("{value:.4}"))
}

/// A parameter value as it would be written in a graph file.
fn value(value: &ParamValue) -> String {
    match value {
        ParamValue::Int(whole) => whole.to_string(),
        ParamValue::Float(fraction) => fraction.to_string(),
        ParamValue::Bool(switch) => switch.to_string(),
        ParamValue::Text(text) => format!("{text:?}"),
    }
}

/// The parameters of the sampler of `settings`, as `name=value` pairs.
fn parameters(settings: &GenerateSettings) -> String {
    if settings.sampler.params.is_empty() {
        return "defaults".to_owned();
    }
    settings
        .sampler
        .params
        .iter()
        .map(|(name, given)| format!("{name}={}", value(given)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Adds one table row of cells.
fn row(report: &mut String, cells: &[String]) {
    let _ = writeln!(report, "| {} |", cells.join(" | "));
}

/// Adds the header of a table.
fn header(report: &mut String, titles: &[&str]) {
    let _ = writeln!(report, "| {} |", titles.join(" | "));
    let _ = writeln!(report, "|{}", "---|".repeat(titles.len()));
}

impl Comparison {
    /// The comparison as a Markdown report: the runs and their measures, the settings that
    /// repeat each run, the texts, the differences between runs, the perplexity on the
    /// reference text, and how the measures are defined.
    pub fn to_markdown(&self) -> String {
        let mut report = String::from("# Generation comparison\n\n");
        let _ = writeln!(report, "Prompt: {}\n", cell(&self.prompt));

        report.push_str("## Runs\n\n");
        let repetition = format!("Repetition rate ({}-grams)", self.ngram);
        header(
            &mut report,
            &[
                "Variant",
                "Tokens",
                "Characters",
                "End",
                &repetition,
                "Mean log-probability",
                "Tokens per second",
            ],
        );
        for run in &self.runs {
            row(
                &mut report,
                &[
                    cell(&run.label),
                    run.length_tokens.to_string(),
                    run.length_characters.to_string(),
                    run.generated.finish.describe().to_owned(),
                    number(run.repetition_rate),
                    number(run.mean_log_probability),
                    number(run.generated.tokens_per_second),
                ],
            );
        }

        report.push_str("\n## Settings\n\n");
        header(
            &mut report,
            &[
                "Variant",
                "Sampler",
                "Parameters",
                "Random seed",
                "Max new tokens",
                "Time limit (s)",
                "Max prompt bytes",
                "Start token",
                "End tokens",
            ],
        );
        for run in &self.runs {
            let settings = &run.generated.settings;
            row(
                &mut report,
                &[
                    cell(&run.label),
                    cell(settings.sampler.id.as_str()),
                    cell(&parameters(settings)),
                    settings.seed.to_string(),
                    settings.limits.max_new_tokens.to_string(),
                    format!("{:.3}", settings.limits.time_limit.as_secs_f64()),
                    settings.limits.max_prompt_bytes.to_string(),
                    cell(settings.start_token.as_deref().unwrap_or("none")),
                    cell(&settings.end_tokens.join(", ")),
                ],
            );
        }

        report.push_str("\n## Texts\n\n");
        header(
            &mut report,
            &["Variant", "Text", "Held back bytes", "Dropped bytes"],
        );
        for run in &self.runs {
            row(
                &mut report,
                &[
                    cell(&run.label),
                    cell(&run.generated.text),
                    run.generated.held_back_bytes.to_string(),
                    run.generated.dropped_invalid_bytes.to_string(),
                ],
            );
        }

        if !self.pairs.is_empty() {
            report.push_str("\n## Differences\n\n");
            header(
                &mut report,
                &[
                    "First",
                    "Second",
                    "Same tokens",
                    "First difference",
                    "Edit distance",
                ],
            );
            let label = |index: usize| {
                self.runs
                    .get(index)
                    .map_or_else(|| index.to_string(), |run| cell(&run.label))
            };
            for pair in &self.pairs {
                row(
                    &mut report,
                    &[
                        label(pair.first),
                        label(pair.second),
                        if pair.same_tokens { "yes" } else { "no" }.to_owned(),
                        pair.first_difference
                            .map_or_else(|| "none".to_owned(), |at| format!("token {at}")),
                        pair.edit_distance.to_string(),
                    ],
                );
            }
        }

        if let Some(score) = &self.reference {
            report.push_str("\n## Perplexity on the reference text\n\n");
            header(
                &mut report,
                &[
                    "Scored tokens",
                    "Next-token hits",
                    "Mean nats",
                    "Perplexity",
                ],
            );
            row(
                &mut report,
                &[
                    score.scored_tokens.to_string(),
                    score.hits.to_string(),
                    number(Some(score.mean_nats)),
                    number(Some(score.perplexity)),
                ],
            );
        }

        report.push_str(METHOD);
        report
    }
}

/// How the measures are defined, at the end of every report.
const METHOD: &str = "
## Method

- Log-probabilities are those of the model: the softmax of its logits before any filter of \
the sampler, in nats.
- The repetition rate is the share of n-grams of the new tokens that repeat an earlier one: \
1 - distinct / all.
- The edit distance counts the tokens to insert, delete or replace to turn one run into the \
other.
- The perplexity is exp of the mean of -ln p(right token) over the reference text, each \
token predicted from the tokens before it; a hit is a right token that was also the most \
likely one. There is no hit rate for freely generated text.
- A run repeats exactly with its sampler, parameters and random seed, on the same model and \
tokenizer.
";
