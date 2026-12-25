// A schedule of your own: the learning rate starts at the setting `peak` and is halved
// after every quarter of the run.

// EasyLabs asks `learning_rate` before every step. `step` counts from 0, `total_steps` is
// the length of the whole run; both are whole numbers. The result is a number, not a tensor.
fn learning_rate(step, total_steps) {
    // `to_float` makes a number with a point out of a whole number, so that the division
    // keeps its fraction.
    let progress = step.to_float() / total_steps;
    let halvings = floor(progress * 4.0);
    setting("peak") * 0.5 ** halvings
}

// You may leave `reference` out. It says once more what the rate should be, here with a
// loop. EasyLabs calls it only when it checks the block, for many steps of runs of many
// lengths, and compares both results.
fn reference(step, total_steps) {
    let rate = setting("peak");
    // With whole numbers a comparison is exact: 4 * step has reached another total_steps.
    let reached = 4 * step;
    while reached >= total_steps {
        rate = rate / 2.0;
        reached -= total_steps;
    }
    rate
}
