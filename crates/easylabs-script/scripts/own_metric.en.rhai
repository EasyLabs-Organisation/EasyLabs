// A metric of your own: the share of predictions that are close enough to the target.
// The setting `tolerance` says how close that is.

// EasyLabs calls `measure` when it evaluates a model. The result is a single number.
fn measure(prediction, target) {
    let distance = abs(prediction - target);
    // `greater` answers with true or false for every value; as numbers these are 1 and 0,
    // and their mean is the share.
    let close = greater(setting("tolerance"), distance);
    mean(cast(close, "f32"))
}

// You may leave `reference` out. It says once more what the metric should be, by counting.
// EasyLabs calls it only when it checks the block and compares both results.
fn reference(prediction, target) {
    let close = 0;
    let count = 0;
    for row in 0..prediction.len() {
        for column in 0..prediction[row].len() {
            let distance = abs(prediction[row][column] - target[row][column]);
            if distance < setting("tolerance") {
                close += 1;
            }
            count += 1;
        }
    }
    close.to_float() / count
}
