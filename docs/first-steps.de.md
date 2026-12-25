<p align="right"><a href="first-steps.md">English</a> · <b>Deutsch</b></p>

# Erste Schritte

Dein erstes Modell trainierst du mit einem Klick, und es dauert etwa eine Minute. Danach trainierst du
mit einem eigenen Text, vergleichst zwei Versuche und nimmst dein Modell mit. Du brauchst keine
Grafikkarte und musst nicht programmieren können. Namen von Knöpfen und Feldern sind **fett**.

1. [EasyLabs holen und starten](#1-easylabs-holen-und-starten)
2. [Dein erstes Modell trainieren](#2-dein-erstes-modell-trainieren)
3. [Dein Modell ausprobieren](#3-dein-modell-ausprobieren)
4. [Einen eigenen Text nehmen](#4-einen-eigenen-text-nehmen)
5. [Zwei Läufe vergleichen](#5-zwei-läufe-vergleichen)
6. [Das Modell mitnehmen](#6-das-modell-mitnehmen)
7. [Wie es weitergeht](#7-wie-es-weitergeht)

Für alle, die mehr wissen wollen:

8. [Genauer hingesehen](#8-genauer-hingesehen)
9. [Dasselbe auf der Kommandozeile](#9-dasselbe-auf-der-kommandozeile)

## 1. EasyLabs holen und starten

Lade auf der [Release-Seite](https://github.com/EasyLabs-Organisation/EasyLabs/releases) die Datei für dein System
herunter. Willst du EasyLabs lieber selbst bauen, stehen die Befehle im
[README](../README.de.md#loslegen) und die Einzelheiten in [Building EasyLabs](building.md)
(englisch).

**Unter Windows** endet der Name der Datei auf `windows-x86_64.zip`.

1. Klicke mit der rechten Maustaste auf die Datei und wähle **Alle extrahieren …**. Öffne den neuen
   Ordner und darin den Ordner `EasyLabs`. Lass seine Dateien zusammen, sie brauchen einander.
2. Klicke doppelt auf `easylabs-gui.exe`. Vielleicht warnt Windows, weil die Programme nicht
   signiert sind. Hast du die Datei von der Release-Seite, wähle **Weitere Informationen** und dann
   **Trotzdem ausführen**.

**Unter Linux** endet der Name der Datei auf `linux-x86_64.tar.gz`.

1. Klicke doppelt auf die Datei. Deine Dateiverwaltung entpackt sie, oder sie zeigt, was darin ist,
   und du wählst **Entpacken**. Verschiebe den Ordner `EasyLabs` dorthin, wo er bleiben soll, zum
   Beispiel in deinen persönlichen Ordner, und öffne ihn. Lass seine Dateien zusammen, sie brauchen
   einander.
2. Klicke doppelt auf `easylabs-gui`. Fragt deine Dateiverwaltung nach, lass es ausführen. Passiert
   nichts, klicke mit der rechten Maustaste darauf und lass es als Programm ausführen. Kann kein
   Fenster aufgehen, sagt eine Meldung, was fehlt.

**Auf einem Mac** mit Apple-Chip (M1 oder neuer) und macOS 13 oder neuer endet der Name der Datei auf
`macos-arm64.dmg`.

1. Klicke doppelt auf die Datei und zieh EasyLabs auf den Ordner **Applications** daneben. Das ist
   dein Ordner „Programme“. Öffne ihn und klicke darin doppelt auf EasyLabs.
2. Beim ersten Mal öffnet macOS es nicht, weil Apple das Programm nicht kennt. Hast du die
   Datei von der Release-Seite, erlaube es einmal: Drücke **Fertig**, öffne oben links das
   Apple-Menü, wähle **Systemeinstellungen** und darin **Datenschutz & Sicherheit**. Geh nach unten
   bis **Sicherheit**, drücke **Dennoch öffnen** und gib dein Kennwort ein. Der Knopf ist etwa eine
   Stunde lang da, nachdem du EasyLabs öffnen wolltest.

Unter macOS 13 und 14 geht es kürzer: Klicke mit der rechten Maustaste auf EasyLabs, wähle **Öffnen**
und dann noch einmal **Öffnen**.

**Beim ersten Start** fragt eine Seite alles auf einmal: deine Sprache, hell oder dunkel, die
Aufteilung des Fensters und den Ordner für deine Projekte. Jede Zeile hat schon eine Antwort, du
kannst also einfach **EasyLabs starten** drücken. Nach Updates sucht EasyLabs von selbst nur, wenn du
den Haken bei **Beim Start nach Updates suchen** setzt. Unter Linux bietet es dir auch an, sich ins
Menü einzutragen, wo deine anderen Programme sind, damit du es beim nächsten Mal dort findest. Alles
lässt sich später in den **Einstellungen** ändern.

Links stehen jetzt die sechs Bereiche des Fensters: **Start**, **Entwerfen**, **Daten**,
**Trainieren**, **Vergleichen** und **Bibliothek**. Ist dir alles zu klein oder zu groß, halte Strg
(auf einem Mac ⌘) gedrückt und drücke die Taste mit dem Plus oder dem Minus.

## 2. Dein erstes Modell trainieren

Drücke im Bereich **Start** unter **Dein erstes Modell** auf **Jetzt trainieren**. Mehr musst du
nicht tun.

<p align="center">
  <img src="images/first-steps-start-light.de.png" width="100%" alt="Der Bereich Start: unter „Dein erstes Modell“ der Knopf „Jetzt trainieren“">
</p>

EasyLabs legt das Projekt „Mein erstes Modell“ an, wechselt zu **Trainieren** und fängt an. Das
Modell liest kurze, einfache Sätze und lernt, welcher Buchstabe als Nächstes kommt.

Die Kurve zeigt den Verlust. Er sagt, wie weit das Modell noch danebenliegt: je tiefer, desto besser.
Nach etwa einer Minute steht über der Kurve, ob dein Modell gelernt hat. Unter der Kurve, unter
**Das schreibt dein Modell jetzt:**, liest du, was es schreibt.

<p align="center">
  <img src="images/train-light.de.png" width="100%" alt="Der Bereich Trainieren nach dem Training: links das Rezept, rechts das Ergebnis in einem Satz, die fallende Kurve und darunter die ersten Sätze des Modells">
</p>

Ein solches Training heißt Lauf. Einen langen Lauf hältst du mit **Anhalten** an, und mit
**Fortsetzen** geht er an derselben Stelle weiter.

## 3. Dein Modell ausprobieren

Drücke über der Kurve auf **Ausprobieren**. Das Fenster schlägt dir einen Satzanfang vor, und dein
Modell schreibt gleich weiter.

<p align="center">
  <img src="images/try-light.de.png" width="100%" alt="Das Fenster „Ausprobieren“: unter „Eingabe“ der vorgeschlagene Anfang, darunter, wie das Modell ihn weiterschreibt">
</p>

Jetzt fängst du selbst einen Satz an: Lösche den Vorschlag unter **Eingabe**, schreibe zum Beispiel
`Das Kind` und drücke **Modell antworten lassen**. In unserem Versuch wurde daraus:

> Das Kind malt einen runden Stein. Der Vogel mag einen alten Hut.

Bei dir können es andere Sätze sein.

Dein Modell ist winzig und kennt nur die etwa 60 Wörter seiner Beispielsätze. Schreibst du etwas
anderes, antwortet es mit Unsinn. Das ist normal.

## 4. Einen eigenen Text nehmen

Nimm eine Textdatei (`.txt`), zum Beispiel eine Geschichte oder eigene Notizen. Je mehr Text, desto
besser.

1. Drücke in **Trainieren** unter **Womit das Modell lernt** auf **Textdatei hinzufügen …** und
   wähle die Datei. Du kannst sie auch in das Fenster ziehen.
2. Drücke **Training starten**.
3. Ist der Lauf fertig, drücke wieder auf **Ausprobieren**.

Deine Datei bleibt, wie sie ist; das Projekt bekommt eine Kopie. Etwa ein Zehntel des Textes legt
EasyLabs beiseite. Aus diesem Teil lernt das Modell nie, und deshalb zeigt er, was es wirklich kann.
Ist der Text zum Teilen zu kurz, sagt es dir das Fenster; trainieren kannst du trotzdem.

Ein echter Text ist viel schwerer als die Beispielsätze, und die Antworten sind am Anfang wirr. Mehr
Text hilft, und mehr Übung auch: Stelle unter **Wie das Modell lernt** die **Schritte** von 300 auf
1000. Der Lauf dauert dann gut dreimal so lange.

War es die falsche Datei? Wähle in **Daten** ihren Datensatz und drücke **Datensatz entfernen …**.

## 5. Zwei Läufe vergleichen

Die **Lernrate** sagt, wie stark sich das Modell bei jedem Schritt ändert. Ist ein kleinerer Wert
besser? Finde es heraus:

1. Klappe in **Trainieren** die Zeile **Mehr Einstellungen** auf und darin **Erweitert: Lernrate,
   Verlust und mehr**. Stelle die **Lernrate** von 0,01 auf 0,001 und lass alles andere, wie es ist.
   Drücke **Training starten** und warte, bis der Lauf fertig ist.
2. Drücke links auf **Vergleichen**. Deine neuesten Läufe sind schon angehakt. Du siehst ihre Kurven,
   und unter **Ergebnis** steht in einem Satz, was herauskam.
3. Drücke dort **Auf ungesehenen Daten prüfen**. EasyLabs misst jetzt jedes Modell an dem Teil des
   Textes, aus dem es nie gelernt hat.

Nach nur zwei Läufen steht unter **Ergebnis**: **Noch nicht entschieden**. Bei jedem Training spielt
der Zufall mit, und der Unterschied kann daran liegen. Willst du es genau wissen, drücke dort
**Fehlende Läufe starten**. EasyLabs trainiert dann eine der beiden Lernraten noch zweimal, jedes Mal
mit anderen Zufallszahlen. Drücke danach wieder auf **Vergleichen** und noch einmal auf denselben
Knopf, für die andere Lernrate. Dann sieht EasyLabs, wie viel allein der Zufall ausmacht.

## 6. Das Modell mitnehmen

1. Wähle in **Trainieren** unter **Läufe** den Lauf, dessen Modell du behalten willst.
2. Drücke **Gewählten Lauf exportieren …** und wähle einen Ordner. Liegt dort schon etwas, bekommt
   das Modell darin einen eigenen Ordner. Ersetzt wird nie etwas.
3. Drücke **Ordner öffnen**.

Die gelernten Zahlen liegen in der Datei `model.safetensors`; dieses Format lesen viele Programme.
Daneben liegen der Graph des Modells und eine Datei `README.md`, die jede Datei erklärt (englisch).

## 7. Wie es weitergeht

- **Die Lektionen** im Bereich **Start** führen Schritt für Schritt weiter: die Verlustkurve lesen,
  zwei Läufe vergleichen, einen Baustein einfügen, einen eigenen Verlust als Formel schreiben, eine
  Variante eines Bausteins anlegen. Ist die erste Lektion geschafft, öffnen sich alle anderen.
- **Ein eigener Baustein**: Drücke in **Bibliothek** unter **Bausteine** auf **Neuer Baustein …**. Ein
  Name und ein Klick, und du hast einen Verlust, eine Schicht, einen Lernratenplan oder einen
  Optimierer, der schon rechnet. Mit **Im Training benutzen** kommt er in den nächsten Lauf, eine
  Schicht mit **In den Graphen einsetzen** ins Modell, und mit **Im Editor öffnen** änderst du ihn.
- **Weitere Vorlagen**, auch in **Start**: Modelle, die ein Muster fortsetzen oder ein Signal
  bemerken, ein Sprachmodell mit zwei Transformer-Blöcken und vier Experten mit einem Router.
- **[Was heute geht](status.md)** (englisch) nennt, was EasyLabs kann und was noch nicht.
- **[Wo Daten und Einstellungen liegen](storage.md)** (englisch) sagt, was du kopierst, wenn du ein
  Projekt sichern willst.

Geht etwas schief, sagt eine Meldung, was passiert ist und was du tun kannst. Hilft das nicht, öffne
in der Meldung **Technische Einzelheiten**, drücke **Für eine Meldung kopieren** und füge es in ein
[neues Issue](https://github.com/EasyLabs-Organisation/EasyLabs/issues/new/choose) ein. Darin steht ein Code wie
`EL-CORE-001`, der uns zur Ursache führt.

## 8. Genauer hingesehen

### Wo deine Projekte liegen

Ein Projekt ist ein gewöhnlicher Ordner. Das Modell, die Einstellungen, die Daten und jeder Lauf
liegen darin als Dateien. Neue Projekte kommen in den Ordner, den du beim ersten Start gesehen hast:
`EasyLabs-Projekte` in deinem Benutzerordner, wenn du keinen anderen gewählt hast. Unter Windows
gibst du `%USERPROFILE%\EasyLabs-Projekte` in die Adressleiste des Explorers ein, um ihn zu sehen;
unter Linux und auf einem Mac liegt er in deinem persönlichen Ordner. Willst du einen anderen, drücke
rechts oben auf **Einstellungen** und dann auf **Anderen Ordner wählen …**.

Wählst du in **Start** eine Vorlage aus, fragt EasyLabs nach einem Namen und legt das Projekt mit
**Anlegen** an. Mit **Anderer Ordner …** kommt dieses eine Projekt woandershin.

### Woraus dein Modell besteht

Der Bereich **Entwerfen** zeigt dein Modell als Zeichnung aus Bausteinen. Die Daten fließen von einem
zum nächsten. Klicke auf einen Baustein, um ihn einzustellen.

| Baustein | Was er tut |
|---|---|
| Token-Eingang | Nimmt bis zu 32 Bytes des Textes auf. Ein Byte ist meist ein Buchstabe. |
| Einbettung | Macht aus jedem Byte 64 Zahlen, mit denen das Modell rechnen kann. |
| Position | Fügt hinzu, an welcher Stelle im Text jedes Byte steht. |
| Attention | Lässt jede Stelle auf die Stellen vor ihr zurückschauen und übernehmen, was dort nützt. |
| Feed-Forward | Rechnet an jeder Stelle für sich weiter. |
| Layer-Norm und Addieren | Halten das Training ruhig. |
| Ausgabekopf | Gibt jedem der 256 Werte, die das nächste Byte haben kann, eine Punktzahl. |

In den Bausteinen stecken zusammen Zehntausende Zahlen, die Parameter. Klickst du einen Baustein an,
siehst du, wie viele er hat. Das Training ändert sie bei jedem Schritt ein wenig, damit der nächste
Tipp besser wird.

### Was die Zahlen bedeuten

Die ersten drei stellst du in **Trainieren** ein, Lernrate und Startwert unter **Mehr
Einstellungen**.

- **Schritte**: wie oft das Modell aus ein paar Beispielen lernt.
- **Lernrate**: wie stark es sich bei jedem Schritt ändert.
- **Startwert (Seed)**: die Zahl, mit der alles Zufällige beginnt.
- Verlust: wie weit die Antworten von den richtigen entfernt sind. Blindes Raten unter den 256 Werten
  eines Bytes ergibt etwa 5,55. Liegt der Verlust darunter, hat das Modell etwas gelernt.

Willst du sehen, wie sicher sich das Modell bei jedem Byte war, öffne in **Ausprobieren** unter der
Antwort **Genauer hinsehen: Wahrscheinlichkeiten und Befehl**.

### Gelernt oder auswendig?

Ein Modell kann seinen Text auswendig können, ohne etwas gelernt zu haben, das bei einem neuen Text
hilft. Drücke nach einem Lauf über der Kurve auf **Auf ungesehenen Daten prüfen …**. EasyLabs misst
den Verlust auf Text, den das Modell nie gelesen hat, und wie oft es richtig geraten hat.

Wähle zum Vergleich den anderen **Teil**, **Zum Lernen**, und drücke **Jetzt prüfen (1)**. Aus
diesem Teil hat das Modell gelernt. Ist der Verlust dort viel kleiner, kann das Modell seinen Text
vor allem auswendig.

### Lange Läufe

Solange ein Lauf rechnet, schläft Windows nicht von selbst ein; du kannst ihn also allein lassen.
Dasselbe gilt, während EasyLabs ein Modell prüft, ausprobiert oder exportiert. Der Bildschirm darf
ausgehen. Einen Laptop lass offen und am Strom. Unter Linux und auf einem Mac entscheiden die
Einstellungen des Rechners: Schalte dort vor einem langen Lauf den Ruhezustand aus.

### Eine neue Version

Gibt es eine neuere Version, erscheint unten im Fenster der Knopf **Update auf …**. Er zeigt, was neu
ist, und **Jetzt aktualisieren** lädt diese Version herunter und öffnet EasyLabs wieder. Deine
Projekte und Einstellungen bleiben, wie sie sind. Geht unterwegs etwas schief, behältst du die
Version, die du hast.

Dafür muss EasyLabs in einem Ordner liegen, in dem du schreiben darfst, zum Beispiel in deinem
Benutzerordner, und auf einem Mac in **Programme**. Kann es sich dort nicht ersetzen, sagt dir das
Fenster, was du tun kannst, und **Download-Seite öffnen** führt dich zur neuen Datei.

EasyLabs sucht nach einer neuen Version, wenn du im Menü **Ansicht** auf **Nach Updates suchen**
klickst, und bei jedem Start, wenn du das eingeschaltet hast, beim ersten Start oder in den
**Einstellungen**.

## 9. Dasselbe auf der Kommandozeile

Das Programm `easylabs` (unter Windows `easylabs.exe`) macht dasselbe ohne Fenster. Öffne ein
Terminal in dem Ordner, in dem es liegt; in der PowerShell schreibst du `.\easylabs` statt
`easylabs`, unter Linux `./easylabs`. Auf einem Mac liegt es unter
`/Applications/EasyLabs.app/Contents/MacOS/easylabs`. Die Kommandozeile antwortet auf Englisch, und
ihre Projekte beginnen mit englischen Sätzen. Nur manche Erklärung zu einem Fehler steht in der
Sprache, die du im Fenster gewählt hast. Die Pfade unten sind Windows-Pfade; unter Linux und auf
einem Mac nimmst du zum Beispiel `"$HOME/Mein zweites Modell"`.

```
easylabs new --folder "C:\Projekte\Mein zweites Modell" --template simple-sentences
easylabs check --project "C:\Projekte\Mein zweites Modell"
easylabs run --project "C:\Projekte\Mein zweites Modell"
```

`new` legt ein Projekt aus derselben Vorlage an, `check` sieht nach, ob alles zusammenpasst, und `run`
trainiert und zeigt jeden Schritt. Jeder Lauf heißt nach Datum und Uhrzeit in Weltzeit (UTC), etwa
`run-20260131-154500`; `runs` zählt sie auf. Setze den Namen in die folgenden Befehle ein:

```
easylabs runs --project "C:\Projekte\Mein zweites Modell"
easylabs try --project "C:\Projekte\Mein zweites Modell" --run run-20260131-154500 "The cat"
easylabs evaluate --project "C:\Projekte\Mein zweites Modell" --run run-20260131-154500
```

`evaluate` misst den Verlust an dem Teil, aus dem das Modell nicht gelernt hat. Einen eigenen Text
holst du so in das Projekt:

```
easylabs data-import --project "C:\Projekte\Mein zweites Modell" --file C:\Texte\notizen.txt --name notizen
```

Öffne danach die Datei `recipes/default.json` des Projekts in einem Editor, ersetze
`data/sentences.json` durch `data/notizen.json`, und starte `run` noch einmal.

Das Fenster und die Kommandozeile arbeiten mit denselben Ordnern: Öffne das Projekt im Fenster mit
**Projekt öffnen …** im Bereich **Start**, und die Läufe der Kommandozeile sind da. Was die
Kommandozeile rechnet, während das Projekt offen ist, erscheint in **Trainieren**, sobald du dorthin
gehst oder ins Fenster zurückkommst. `easylabs help` nennt alle Befehle, `easylabs help run` erklärt
einen davon.
