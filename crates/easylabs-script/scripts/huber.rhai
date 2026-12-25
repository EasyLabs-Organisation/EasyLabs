// Huber loss: the squared error for small differences, the absolute error for large ones,
// so that a few far-off values do not dominate.
//
// The setting `delta` is where one turns into the other.

fn loss(prediction, target) {
    let delta = setting("delta");
    let distance = abs(prediction - target);
    let small = square(distance) * 0.5;
    let large = (distance - 0.5 * delta) * delta;
    mean(choose(greater(distance, delta), large, small))
}
