//! The comparison as JSON and as a Markdown report.
//!
//! Both are deterministic: the same comparison gives the same bytes. Every text that came
//! from a file (labels, run ids, names, messages) is cleaned of control characters, cut to
//! [`ReportOptions::max_text_chars`] and escaped, so a name cannot break a table or add
//! markup to the report.

use super::{
    report_text::{blocker_text, caveat_text, verdict_text},
    results::Results,
    types::{Comparison, ScoreKind, VariantDifference},
};
use crate::{
    CompareError, NoInterval, ReportOptions, RunState, Smoothing,
    text::{clean, markdown, number},
};
use std::{collections::BTreeSet, fmt::Write};

impl Comparison {
    /// The comparison as the bytes of a JSON file: indented, with a final line break. The
    /// same comparison always gives the same bytes.
    pub fn to_json(&self) -> Result<Vec<u8>, CompareError> {
        let mut bytes =
            serde_json::to_vec_pretty(self).map_err(|error| CompareError::Serialize {
                detail: error.to_string(),
            })?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    /// The comparison as a Markdown report in English. The same comparison and options
    /// always give the same text.
    pub fn to_markdown(&self, options: &ReportOptions) -> String {
        let shown = Shown { options };
        let mut out = String::from("# Run comparison\n\n");
        let runs: usize = self.variants.iter().map(|variant| variant.runs.len()).sum();
        line(
            &mut out,
            &format!("{} variants, {runs} runs.", self.variants.len()),
        );
        self.runs_section(&mut out, &shown);
        self.differences_section(&mut out, &shown);
        if self.blockers.is_empty() {
            if let Some(results) = &self.results {
                results_section(self, results, &mut out, &shown);
            }
        } else {
            out.push_str("## Not comparable\n\n");
            for blocker in &self.blockers {
                line(&mut out, &format!("- {}", blocker_text(blocker, &shown)));
            }
            line(
                &mut out,
                "\nNo numbers are compared: they would suggest a result the runs cannot support.",
            );
        }
        if !self.caveats.is_empty() {
            out.push_str("\n## Keep in mind\n\n");
            for caveat in &self.caveats {
                line(&mut out, &format!("- {}", caveat_text(caveat, &shown)));
            }
        }
        out
    }

    fn runs_section(&self, out: &mut String, shown: &Shown<'_>) {
        out.push_str("\n## Runs\n\n");
        out.push_str("| Variant | Run | Seed | State | Steps | First loss | Best loss | Last loss | Last learning rate |\n");
        out.push_str("|---|---|---|---|---|---|---|---|---|\n");
        for variant in &self.variants {
            for (run, seed) in variant.runs.iter().zip(&variant.seeds) {
                let point = |point: &Option<crate::CurvePoint>| match point {
                    Some(point) => format!("{} (step {})", number(point.value), point.step),
                    None => "-".to_owned(),
                };
                let state = match run.state {
                    RunState::Finished => "finished",
                    RunState::Failed => "failed",
                    RunState::Cancelled => "paused",
                    RunState::Incomplete if run.torn_tail => "incomplete, last line torn",
                    RunState::Incomplete => "incomplete",
                };
                let steps = match run.planned_steps {
                    Some(planned) => format!("{} of {planned}", run.steps_done),
                    None => run.steps_done.to_string(),
                };
                let resumed = if run.resumes > 0 {
                    format!(", resumed {} times", run.resumes)
                } else {
                    String::new()
                };
                let rate = run.last_learning_rate.map_or("-".to_owned(), number);
                let _ = writeln!(
                    out,
                    "| {} | {} | {seed} | {state}{resumed} | {steps} | {} | {} | {} | {rate} |",
                    shown.text(&variant.label),
                    shown.text(&run.run_id),
                    point(&run.first_loss),
                    point(&run.best_loss),
                    point(&run.last_loss),
                );
            }
        }
        for variant in &self.variants {
            for run in &variant.runs {
                if let Some(failure) = &run.failure {
                    let _ = writeln!(
                        out,
                        "\nThe run {} failed at step {}: {} {}",
                        shown.text(&run.run_id),
                        failure.step,
                        shown.text(&failure.code),
                        shown.text(&failure.message)
                    );
                }
                if run.redone_steps > 0 {
                    let _ = writeln!(
                        out,
                        "\nThe run {} went back {} steps when it was resumed and did them again; \
                         only the last pass counts.",
                        shown.text(&run.run_id),
                        run.redone_steps
                    );
                }
            }
        }
    }
    fn differences_section(&self, out: &mut String, shown: &Shown<'_>) {
        out.push_str("\n## What differs between the variants\n\n");
        for pair in &self.differences {
            let sentence = self.difference_text(pair, shown.options);
            let _ = writeln!(
                out,
                "- **{}** and **{}**: {}",
                shown.text(&pair.a),
                shown.text(&pair.b),
                markdown(&sentence)
            );
        }
    }
}

impl Comparison {
    /// What differs between two variants, in one sentence. A variant of several runs is no
    /// single run, and the seeds its difference leaves out are named.
    fn difference_text(&self, pair: &VariantDifference, options: &ReportOptions) -> String {
        let seeds = |label: &str| -> BTreeSet<u64> {
            self.variants
                .iter()
                .filter(|variant| variant.label == label)
                .flat_map(|variant| variant.seeds.iter().copied())
                .collect()
        };
        let (a, b) = (seeds(&pair.a), seeds(&pair.b));
        let runs = |label: &str| {
            self.variants
                .iter()
                .find(|variant| variant.label == label)
                .map_or(0, |variant| variant.runs.len())
        };
        if runs(&pair.a) < 2 && runs(&pair.b) < 2 {
            return pair.diff.describe(options);
        }
        if a == b {
            let sentence = pair.diff.describe_as("These two variants", options);
            format!("{sentence} Both ran with the same seeds.")
        } else {
            pair.diff.describe_as(
                "Apart from the seeds of their runs, these two variants",
                options,
            )
        }
    }
}

pub(super) struct Shown<'a> {
    pub(super) options: &'a ReportOptions,
}

impl Shown<'_> {
    /// A text from a file, ready for a table cell or a sentence.
    pub(super) fn text(&self, text: &str) -> String {
        markdown(&clean(text, self.options.max_text_chars))
    }
}

fn line(out: &mut String, text: &str) {
    out.push_str(text);
    out.push('\n');
}

/// What the losses of a report are, and what they do not tell: the worker logs for each step
/// the loss of the batch it trains on, taken before the step changes the model.
const TRAINING_LOSS: &str = "Every loss in this report is a training loss: the loss of a step on \
    its one training batch, taken before the step changed the model. It says nothing about \
    unseen data: a lower one can also mean that a variant learned its training data by heart. \
    The loss on unseen data is not in this report.";

fn score_name(results: &Results, smoothing: &Smoothing) -> String {
    let (first, last) = (results.first_common_step, results.last_common_step);
    match (results.score, smoothing) {
        (ScoreKind::FinalLoss, Smoothing::None) => {
            format!("the training loss of a single batch, at step {last}")
        }
        (ScoreKind::FinalLoss, _) => format!("the smoothed training loss at step {last}"),
        (ScoreKind::MeanLoss, Smoothing::None) => {
            format!("the mean training loss over steps {first} to {last}")
        }
        (ScoreKind::MeanLoss, _) => {
            format!("the mean of the smoothed training loss over steps {first} to {last}")
        }
    }
}

/// How the losses were smoothed before any number of the section was read, as a paragraph;
/// empty for losses as they are.
fn smoothing_text(smoothing: &Smoothing) -> String {
    let how = match smoothing {
        Smoothing::None => return String::new(),
        Smoothing::MovingAverage { window } => {
            format!("moving average over at most {window} logged losses")
        }
        Smoothing::Exponential { span } => {
            format!("exponential average with a span of {span} logged losses")
        }
    };
    format!(
        "\nThe losses were smoothed first ({how}): every number from here on is read from the \
         smoothed curves, while the table of runs above shows the losses as logged.\n"
    )
}

fn results_section(
    comparison: &Comparison,
    results: &Results,
    out: &mut String,
    shown: &Shown<'_>,
) {
    let smoothing = &comparison.options.smoothing;
    let _ = write!(
        out,
        "\n## Numbers\n\nCompared over steps {} to {}, the steps every run has a loss for. \
         The verdicts rest on {}.\n\n{TRAINING_LOSS}\n{}",
        results.first_common_step,
        results.last_common_step,
        score_name(results, smoothing),
        smoothing_text(smoothing)
    );
    out.push_str("\n### Loss at the same step\n\n| Step |");
    for variant in &comparison.variants {
        let _ = write!(out, " {} |", shown.text(&variant.label));
    }
    out.push_str("\n|---|");
    out.push_str(&"---|".repeat(comparison.variants.len()));
    out.push('\n');
    for row in &results.at_steps {
        let _ = write!(out, "| {} |", row.step);
        for value in &row.values {
            let cell = match value.mean {
                Some(mean) if value.interpolated => {
                    format!("{} (read between points)", number(mean))
                }
                Some(mean) => number(mean),
                None => "-".to_owned(),
            };
            let _ = write!(out, " {cell} |");
        }
        out.push('\n');
    }
    out.push_str("\n### Score of each run\n\n| Variant | Run | Seed | Final loss | Area under the curve | Mean loss |\n|---|---|---|---|---|---|\n");
    for score in &results.run_scores {
        let final_loss = if score.final_interpolated {
            format!("{} (read between points)", number(score.final_loss))
        } else {
            number(score.final_loss)
        };
        let _ = writeln!(
            out,
            "| {} | {} | {} | {final_loss} | {} | {} |",
            shown.text(&score.variant),
            shown.text(&score.run_id),
            score.seed,
            score.area.map_or("-".to_owned(), number),
            score.mean_loss.map_or("-".to_owned(), number),
        );
    }
    let confidence = number(comparison.options.confidence * 100.0);
    let _ = writeln!(
        out,
        "\n### Variants\n\n| Variant | Runs | Mean | Spread (standard deviation) | \
         Interval of the mean at {confidence}% |\n|---|---|---|---|---|"
    );
    for variant in &comparison.variants {
        if let Some(stats) = &variant.score {
            let interval = match (stats.interval, stats.no_interval) {
                (Some(interval), _) => {
                    format!("{} to {}", number(interval.low), number(interval.high))
                }
                (None, Some(NoInterval::NoSpread)) => "none: no spread".to_owned(),
                (None, _) => "-".to_owned(),
            };
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {interval} |",
                shown.text(&variant.label),
                stats.n,
                number(stats.mean),
                stats.std_dev.map_or("-".to_owned(), number),
            );
        }
    }
    let _ = writeln!(
        out,
        "\nEach interval of the mean is about one variant alone, at {confidence}%, and is not \
         adjusted for several comparisons. The verdicts below rest on intervals of the \
         differences instead, each at the level it states."
    );
    out.push_str("\n### Who leads\n\n");
    if results.leaders.is_empty() {
        out.push_str("No step has a point in every run, so no lead can be told.\n");
    }
    for span in &results.leaders {
        let who = match &span.leader {
            Some(label) => format!("**{}** has the lowest loss", shown.text(label)),
            None => "equal".to_owned(),
        };
        let steps = if span.from_step == span.to_step {
            format!("step {}", span.from_step)
        } else {
            format!("steps {} to {}", span.from_step, span.to_step)
        };
        let _ = writeln!(out, "- {steps}: {who}");
    }
    let changes = match results.lead_changes {
        0 => "The lead did not change hands".to_owned(),
        1 => "The lead changed hands once".to_owned(),
        times => format!("The lead changed hands {times} times"),
    };
    let _ = writeln!(
        out,
        "\n{changes}. With single runs, who is ahead at a step can be luck."
    );
    out.push_str(
        "\n## Verdict\n\nThe verdicts are about the training loss, not about which model is \
         better on unseen data.\n\n",
    );
    for verdict in &results.verdicts {
        let _ = writeln!(out, "- {}", verdict_text(verdict, comparison, shown));
    }
    let _ = writeln!(
        out,
        "\nMethod: the score of each run is {}. The spread of a variant is the sample standard \
         deviation (divisor n - 1), and its interval is Student's t interval of the mean, \
         two-sided, at {confidence}% and not adjusted for several comparisons. Differences are \
         judged with Welch's t interval for the difference of the mean scores, or with the \
         paired t interval when runs with the same seed are declared pairs, two-sided, at the \
         level stated per pair; with several pairs the risk is shared among the pairs of this \
         comparison (Bonferroni), which does not cover a choice made afterwards among several \
         comparisons, scores or smoothings. A variant is named better only if that interval \
         lies on one side of 0 and the difference is larger than the spread of either variant. \
         No verdict is given for a variant whose runs all give the same score (it has no \
         spread), for runs that did not reach their planned end, or for variants that share \
         seeds without a stated design. The method assumes that the mean score is roughly \
         normal over seeds; with a handful of runs that cannot be checked. An interval is not \
         proof, and a difference that is statistically clear can still be too small to matter.",
        score_name(results, smoothing)
    );
}
