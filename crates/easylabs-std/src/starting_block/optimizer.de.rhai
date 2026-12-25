// Wie ein Schritt des Trainings die Zahlen des Modells ändert.
// EasyLabs ruft `step` für jeden Tensor auf, der lernt. `param` enthält seine Zahlen, `grad`
// zeigt dorthin, wo der Verlust wächst, `lr` ist die Lernrate. Das Ergebnis ersetzt `param`.
fn step(param, grad, lr) {
    // Was `set_state` unter einem Namen aufhebt, gibt `state` beim nächsten Schritt zurück.
    let velocity = state("velocity");
    if velocity == () {
        velocity = zeros_like(param);
    }
    velocity = velocity * setting("momentum") + grad;
    set_state("velocity", velocity);
    param - velocity * lr
}
