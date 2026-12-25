// Ein eigener Zeitplan: Die Lernrate beginnt bei der Einstellung `peak` und halbiert sich
// nach jedem Viertel des Laufs.

// EasyLabs fragt `learning_rate` vor jedem Schritt. `step` zählt ab 0, `total_steps` ist die
// Länge des ganzen Laufs; beide sind ganze Zahlen. Das Ergebnis ist eine Zahl, kein Tensor.
fn learning_rate(step, total_steps) {
    // `to_float` macht aus einer ganzen Zahl eine Kommazahl, damit bei der Division der
    // Bruchteil erhalten bleibt.
    let progress = step.to_float() / total_steps;
    let halvings = floor(progress * 4.0);
    setting("peak") * 0.5 ** halvings
}

// `reference` darfst du weglassen. Die Funktion sagt noch einmal, wie groß die Rate sein
// soll, hier mit einer Schleife. EasyLabs ruft sie nur bei der Prüfung des Bausteins auf,
// für viele Schritte von Läufen vieler Längen, und vergleicht beide Ergebnisse.
fn reference(step, total_steps) {
    let rate = setting("peak");
    // Mit ganzen Zahlen ist ein Vergleich genau: 4 * step hat noch einmal total_steps
    // erreicht.
    let reached = 4 * step;
    while reached >= total_steps {
        rate = rate / 2.0;
        reached -= total_steps;
    }
    rate
}
