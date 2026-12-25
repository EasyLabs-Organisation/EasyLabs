//! Random numbers, drawn in main memory so that they are the same on every device.

use easylabs_api::{Distribution, Generator, OpsError};

/// Checks that `distribution` is one numbers can be drawn from.
pub(super) fn check(distribution: Distribution) -> Result<(), OpsError> {
    let refused = |reason: String| OpsError::Argument {
        operation: "random",
        reason,
    };
    match distribution {
        Distribution::Uniform { low, high } => {
            if !(low.is_finite() && high.is_finite() && low < high) {
                return Err(refused(format!(
                    "the range from {low} to {high} holds no number"
                )));
            }
        }
        Distribution::Normal { mean, deviation } => {
            if !(mean.is_finite() && deviation.is_finite() && deviation >= 0.0) {
                return Err(refused(format!(
                    "a mean of {mean} with a deviation of {deviation} is no normal distribution"
                )));
            }
        }
    }
    Ok(())
}

/// The next `count` numbers of `generator` under a distribution that passed [`check`].
/// The memory for them is reserved first; if there is none, that is an error.
///
/// Every number has to be finite. A normal distribution with a finite mean and deviation
/// can still draw numbers past the largest `f32`; such a draw is refused, and `generator`
/// is left as it was.
pub(super) fn draw(
    generator: &mut Generator,
    distribution: Distribution,
    count: usize,
) -> Result<Vec<f32>, OpsError> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(count)
        .map_err(|error| OpsError::Shape {
            operation: "random",
            reason: format!("{count} random numbers do not fit in memory: {error}"),
        })?;
    let mut drawing = generator.clone();
    match distribution {
        Distribution::Uniform { low, high } => {
            values.extend((0..count).map(|_| drawing.uniform(low, high)));
        }
        Distribution::Normal { mean, deviation } => {
            values.extend((0..count).map(|_| drawing.normal(mean, deviation)));
        }
    }
    if let Some(position) = values.iter().position(|value| !value.is_finite()) {
        return Err(OpsError::Argument {
            operation: "random",
            reason: format!(
                "draw {position} from {distribution:?} is {}, not a finite 32-bit number",
                values[position]
            ),
        });
    }
    *generator = drawing;
    Ok(values)
}
