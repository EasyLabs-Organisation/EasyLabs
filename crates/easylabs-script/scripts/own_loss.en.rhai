// A loss of your own: the mean squared error, but a prediction that is too low counts
// twice.

// EasyLabs calls `loss` in every training step. `prediction` and `target` are tensors of
// the same shape. A loss is a single number, so `mean` stands at the end.
fn loss(prediction, target) {
    let difference = prediction - target;
    // `choose` takes 2 where the target is greater than the prediction, and 1 elsewhere.
    let weight = choose(greater(target, prediction), 2.0, 1.0);
    mean(weight * square(difference))
}

// You may leave `reference` out. It says once more what the loss should be: written as
// simply as possible, best without looking at `loss`. EasyLabs calls it only when it checks
// the block and compares both results. So it finds a wrong sign, a forgotten mask or a sum
// where the mean belongs, as long as the same mistake is not in both functions.
//
// Here the inputs are lists of plain numbers, one level for every axis:
// `prediction[0][2]` is the number in row 0 and column 2, counted from 0. Tensor functions
// such as `mean` do not work here.
fn reference(prediction, target) {
    let total = 0.0;
    let count = 0;
    for row in 0..prediction.len() {
        for column in 0..prediction[row].len() {
            let p = prediction[row][column];
            let t = target[row][column];
            let squared = (p - t) * (p - t);
            if p < t {
                squared = 2.0 * squared;
            }
            total += squared;
            count += 1;
        }
    }
    total / count
}
