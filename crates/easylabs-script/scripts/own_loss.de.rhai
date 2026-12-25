// Ein eigener Verlust: der mittlere quadratische Fehler, bei dem eine zu niedrige
// Vorhersage doppelt zählt.

// EasyLabs ruft `loss` in jedem Trainingsschritt auf. `prediction` (die Vorhersage) und
// `target` (das Ziel) sind Tensoren derselben Form. Ein Verlust ist eine einzelne Zahl,
// deshalb steht am Ende `mean`, der Mittelwert.
fn loss(prediction, target) {
    let difference = prediction - target;
    // `choose` nimmt 2, wo das Ziel größer als die Vorhersage ist, und sonst 1.
    let weight = choose(greater(target, prediction), 2.0, 1.0);
    mean(weight * square(difference))
}

// `reference` darfst du weglassen. Die Funktion sagt noch einmal, was der Verlust sein
// soll: so einfach wie möglich geschrieben, am besten ohne auf `loss` zu schauen. EasyLabs
// ruft sie nur bei der Prüfung des Bausteins auf und vergleicht beide Ergebnisse. So
// fallen ein falsches Vorzeichen, eine vergessene Maske oder eine Summe statt des
// Mittelwerts auf, solange nicht in beiden Funktionen derselbe Fehler steckt.
//
// Hier sind die Eingaben Listen einfacher Zahlen, eine Ebene je Achse:
// `prediction[0][2]` ist die Zahl in Zeile 0 und Spalte 2, gezählt ab 0. Funktionen für
// Tensoren wie `mean` gibt es hier nicht.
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
