//! Example scripts, one per common task. Each is tested against a Rust version of the same
//! rule.

use easylabs_api::BlockKind;

/// An optimizer: gradient descent with momentum. It keeps a velocity per trainable tensor
/// with `state` and `set_state` and reads the setting `momentum` (a number).
pub const MOMENTUM: &str = include_str!("../scripts/momentum.rhai");

/// A loss: the Huber loss. It reads the setting `delta` (a number).
pub const HUBER: &str = include_str!("../scripts/huber.rhai");

/// A schedule: a linear warmup to a peak, then a cosine decay to zero. It reads the
/// settings `peak` (a number) and `warmup_steps` (a whole number).
pub const WARMUP: &str = include_str!("../scripts/warmup.rhai");

/// A commented script for someone who writes this kind of block for the first time. The
/// code is the same in both languages; the comments are for the reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommentedExample {
    /// The kind of block.
    pub kind: BlockKind,
    /// With comments in English.
    pub en: &'static str,
    /// With comments in German.
    pub de: &'static str,
}

/// One commented script for every kind whose number the acceptance check compares: a loss,
/// a metric with the setting `tolerance` (a number) and a schedule with the setting `peak`
/// (a number). Each defines the optional function `reference` and explains it.
pub const COMMENTED: [CommentedExample; 3] = [
    CommentedExample {
        kind: BlockKind::Loss,
        en: include_str!("../scripts/own_loss.en.rhai"),
        de: include_str!("../scripts/own_loss.de.rhai"),
    },
    CommentedExample {
        kind: BlockKind::Metric,
        en: include_str!("../scripts/own_metric.en.rhai"),
        de: include_str!("../scripts/own_metric.de.rhai"),
    },
    CommentedExample {
        kind: BlockKind::Schedule,
        en: include_str!("../scripts/own_schedule.en.rhai"),
        de: include_str!("../scripts/own_schedule.de.rhai"),
    },
];
