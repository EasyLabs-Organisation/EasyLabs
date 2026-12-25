// Gradient descent with momentum.
//
// Every trainable tensor keeps a velocity: the gradients of earlier steps, each step a
// little less (the setting `momentum`, such as 0.9). The tensor moves against the velocity.

fn step(param, grad, lr) {
    let velocity = state("velocity");
    if velocity == () {
        // The first step: nothing was kept yet.
        velocity = zeros_like(param);
    }
    velocity = velocity * setting("momentum") + grad;
    set_state("velocity", velocity);
    param - velocity * lr
}
