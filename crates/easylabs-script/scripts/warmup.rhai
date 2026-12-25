// A learning rate that rises in a straight line for the first steps (the setting
// `warmup_steps`) up to its peak (the setting `peak`), then falls along a cosine curve
// to zero at the last step.

fn learning_rate(step, total_steps) {
    let peak = setting("peak");
    let warmup = setting("warmup_steps");
    if step < warmup {
        return peak * (step + 1).to_float() / warmup.to_float();
    }
    let remaining = total_steps - warmup;
    if remaining < 1 {
        remaining = 1;
    }
    let progress = (step - warmup).to_float() / remaining.to_float();
    peak * 0.5 * (1.0 + cos(PI() * progress))
}
