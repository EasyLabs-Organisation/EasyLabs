//! Measuring a trained run on data, without training.

use crate::RunId;
use easylabs_ir::LossMeasure;

/// Which checkpoint of a run is evaluated, on which data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvaluationChoice {
    /// The step of the checkpoint; the last checkpoint of the run if none.
    pub step: Option<u64>,
    /// The description of the dataset inside the project
    /// ([`DatasetInfo::file`](crate::DatasetInfo::file)); the dataset the run was trained
    /// with if none.
    pub dataset_file: Option<String>,
    /// The name of the split.
    pub split: String,
}

impl EvaluationChoice {
    /// The split that is measured unless the user says otherwise: data the run has not seen.
    pub const HELD_OUT: &'static str = "validation";
}

impl Default for EvaluationChoice {
    /// The last checkpoint, on the held-out part of the run's own dataset.
    fn default() -> Self {
        Self {
            step: None,
            dataset_file: None,
            split: Self::HELD_OUT.to_owned(),
        }
    }
}

/// The result of an evaluation. Nothing of it is written to the project.
#[derive(Debug, Clone, PartialEq)]
pub struct EvaluationInfo {
    /// The run.
    pub run: RunId,
    /// The step of the evaluated checkpoint.
    pub step: u64,
    /// The name of the dataset.
    pub dataset: String,
    /// The name of the split.
    pub split: String,
    /// The mean loss.
    pub loss: f64,
    /// The positions where the best guess of the model is right, if the model gives a score
    /// per possible answer.
    pub correct: Option<u64>,
    /// The positions evaluated.
    pub positions: u64,
    /// The sequences the split holds, all of them evaluated.
    pub sequences: u64,
    /// Whether the run, or one whose weights it goes on from, was trained on this very data.
    /// Then the loss says how well the model remembers, not how well it does on data it has
    /// not seen.
    pub trained_on: bool,
    /// Whether one of these runs learned from data that is no part of the evaluated dataset.
    /// If this dataset was made from that data, the model knows the split all the same.
    pub other_data: bool,
    /// Whether one of these runs is no longer in the project, or cannot be read. Nobody knows then
    /// what it learned from: it may be this split.
    pub start_unknown: bool,
    /// How the model judges the split, if it holds preference pairs and the run learned from
    /// pairs. A sequence is then a pair, and the loss is that on the preferred answers.
    pub pairs: Option<PairsInfo>,
    /// How the loss was measured: only losses with the same measure can be compared.
    pub measure: LossMeasure,
}

/// How a model judges preference pairs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PairsInfo {
    /// The share of pairs, from 0 to 1, whose preferred answer the model gives a higher
    /// probability than the other one.
    pub chosen_share: f64,
    /// The mean of `log p(chosen) - log p(rejected)`.
    pub mean_margin: f64,
}

impl EvaluationInfo {
    /// The share of positions where the best guess is right, from 0 to 1.
    pub fn accuracy(&self) -> Option<f64> {
        let correct = self.correct?;
        (self.positions > 0).then(|| correct as f64 / self.positions as f64)
    }
}
