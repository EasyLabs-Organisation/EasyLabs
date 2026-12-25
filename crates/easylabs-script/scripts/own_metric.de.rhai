// Eine eigene Metrik: der Anteil der Vorhersagen, die nah genug am Ziel liegen. Die
// Einstellung `tolerance` sagt, wie nah das ist.

// EasyLabs ruft `measure` auf, wenn es ein Modell auswertet. Das Ergebnis ist eine einzelne
// Zahl.
fn measure(prediction, target) {
    let distance = abs(prediction - target);
    // `greater` antwortet für jeden Wert mit wahr oder falsch; als Zahlen sind das 1 und 0,
    // und ihr Mittelwert ist der Anteil.
    let close = greater(setting("tolerance"), distance);
    mean(cast(close, "f32"))
}

// `reference` darfst du weglassen. Die Funktion sagt noch einmal, was die Metrik sein soll,
// hier durch Abzählen. EasyLabs ruft sie nur bei der Prüfung des Bausteins auf und
// vergleicht beide Ergebnisse.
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
