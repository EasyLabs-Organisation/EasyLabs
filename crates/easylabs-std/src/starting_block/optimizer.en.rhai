// How one step of the training changes the numbers of the model.
// EasyLabs calls `step` for every tensor that learns. `param` holds its numbers, `grad` points
// to where the loss grows, `lr` is the learning rate. The result replaces `param`.
fn step(param, grad, lr) {
    // What `set_state` keeps under a name, `state` gives back at the next step.
    let velocity = state("velocity");
    if velocity == () {
        velocity = zeros_like(param);
    }
    velocity = velocity * setting("momentum") + grad;
    set_state("velocity", velocity);
    param - velocity * lr
}
