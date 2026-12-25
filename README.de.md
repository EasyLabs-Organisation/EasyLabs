<p align="right"><a href="README.md">English</a> · <b>Deutsch</b></p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/banner-dark.de.svg">
    <img src="docs/images/banner-light.de.svg" width="100%" alt="EasyLabs: ein offenes Labor zum Bauen, Trainieren und Erforschen kleiner KI-Modelle auf deinem Rechner">
  </picture>
</p>

Setze ein Modell aus Bausteinen zusammen, trainiere es auf deinem eigenen Rechner und finde heraus,
was es gelernt hat. Dein erstes trainierst du mit einem Klick, in etwa einer Minute. EasyLabs ist für
alle, die gerade anfangen, und für alle, die forschen: Alles, von der einzelnen Einstellung bis zum
Quelltext, lässt sich lesen und ändern.

**[Loslegen](#loslegen)** · [Erste Schritte](docs/first-steps.de.md) ·
[Was heute geht](docs/status.md) (englisch) · [Dokumentation](docs/README.md) (englisch) ·
[Releases](https://github.com/EasyLabs-Organisation/EasyLabs/releases)

https://github.com/user-attachments/assets/8f1c4e43-427e-49ab-bee8-53bc71b9c01a

> **Frühe Entwicklung, Version 0.1.0-alpha.1.** Dateiformate und Befehle können sich noch ändern.
> Es läuft unter Windows, Linux und macOS. Ausprobiert haben es Menschen bisher nur unter Windows.

## Ein Modell zusammensetzen

Ein Modell ist ein Graph aus Bausteinen. Fügst du einen hinzu, verbindet EasyLabs ihn und gibt ihm
passende Werte; ändern kannst du alles. Bevor etwas trainiert wird, sagt EasyLabs, was nicht passt und
was du tun kannst. Sieben Vorlagen sind bereit zum Trainieren, von einfachen Sätzen bis zu vier
Experten mit einem Router; jede bringt eigene Beispieldaten mit.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/window-dark.de.png">
    <img src="docs/images/window-light.de.png" width="100%" alt="Das Fenster von EasyLabs, Bereich Entwerfen: ein Modell aus vier Experten als Graph aus Bausteinen, daneben die Einstellungen seines Routers">
  </picture>
</p>

Einen eigenen Baustein legst du mit einem Namen und einem Klick an: einen Verlust, eine Schicht, einen
Optimierer oder einen Lernratenplan. Er beginnt als kurzes Beispiel, das schon rechnet, eine Formel
oder ein Skript, und mit einem weiteren Klick steht er im nächsten Lauf oder im Modell. Du änderst ihn
in deinem Texteditor, und EasyLabs prüft ihn jedes Mal, bevor ein Lauf ihn benutzen darf. Bei einem
Verlust oder einer Schicht vergleicht es auch den Gradienten, der dem Training sagt, wie es die Zahlen
des Modells ändern soll, mit einer gemessenen Steigung.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/block-dark.de.png">
    <img src="docs/images/block-light.de.png" width="100%" alt="Der Bereich Bibliothek mit einem eigenen Verlust: eine Formel in einer Zeile, geprüft und einsatzbereit">
  </picture>
</p>

## Trainieren und zusehen

Nimm die mitgelieferten Beispiele oder zieh einen eigenen Text ins Fenster. Die Kurve zeigt, wie das
Modell besser wird, und am Ende steht darunter, was es jetzt schreibt. Du kannst einen Lauf anhalten
und später an derselben Stelle fortsetzen. Ein getrenntes Programm rechnet ihn, auf dem Prozessor oder
auf einer Grafikkarte, mit einer Grenze für seinen Speicher und seinen Anteil am Prozessor.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/train-dark.de.png">
    <img src="docs/images/train-light.de.png" width="100%" alt="Der Bereich Trainieren nach dem ersten Training: links das Rezept, rechts die fallende Kurve des Verlusts und darunter die ersten Sätze des Modells">
  </picture>
</p>

## Sorgfältig vergleichen

Ein einzelner Lauf beweist wenig: Schon der Startwert, aus dem ein Lauf alle seine Zufallszahlen
zieht, kann das Ergebnis ändern. Trainiere jede Variante mit mehreren Startwerten: EasyLabs nennt eine
nur dann besser, wenn der Unterschied größer ist als die Streuung zwischen den Startwerten, und sagt
sonst, warum nicht. Wie gut ein Modell mit ungesehenen Daten zurechtkommt, misst du an einem Teil, aus
dem es nie gelernt hat.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/compare-dark.de.png">
    <img src="docs/images/compare-light.de.png" width="100%" alt="Der Bereich Vergleichen: zwei Lernraten mit je drei Startwerten, die Kurven der sechs Läufe und das Urteil, dass eine besser ist, und zwar um mehr als die Streuung zwischen den Startwerten">
  </picture>
</p>

## Ausprobieren

Gib einem trainierten Modell eine Eingabe und sieh zu, wie seine Antwort entsteht. Willst du es genauer
wissen, siehst du bei jedem Token, dem kleinsten Stück der Antwort, für wie wahrscheinlich das Modell
es hielt. Zwei Modelle können dieselbe Eingabe nebeneinander beantworten.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/try-dark.de.png">
    <img src="docs/images/try-light.de.png" width="100%" alt="Das Fenster „Ausprobieren“: Ein kleines Modell schreibt einen vorgeschlagenen Anfang in ganzen Sätzen weiter">
  </picture>
</p>

## Nebenbei lernen

Sechs Lektionen führen vom ersten Training bis zu einem eigenen Baustein, und ein Glossar erklärt die
Wörter. Geht etwas schief, sagt eine Meldung, was passiert ist und was du tun kannst. Das Fenster
spricht Deutsch und Englisch.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/learn-dark.de.png">
    <img src="docs/images/learn-light.de.png" width="100%" alt="Eine beantwortete Frage der ersten Lektion: Unter der Antwort steht, warum sie stimmt">
  </picture>
</p>

## Die Maschinen nutzen, die du hast

EasyLabs kann auf der Grafikkarte deines eigenen Rechners rechnen; ausprobiert ist das bisher nur mit
der Grafik, die in einem Prozessor von Intel steckt. Auch andere Maschinen mit Linux, die du über SSH
erreichst, können Läufe für dich rechnen, auch mehrere zugleich; jeder Lauf rechnet auf einer davon.
Ein Lauf geht dort weiter, während EasyLabs geschlossen ist, und EasyLabs schickt deine Daten
nirgendwo anders hin.

## Einen Assistenten damit arbeiten lassen

Das meiste, was das Fenster kann, geht auch auf der Kommandozeile. Ein KI-Assistent, der auf deinem
Rechner Befehle ausführen kann, kann dir darum Arbeit abnehmen: ein Projekt anlegen, Läufe auf deinen
Maschinen starten, sie beobachten und auswerten. Über das Model Context Protocol (MCP) liest ein
Assistent ein Projekt, das du ihm geöffnet hast, und schlägt Änderungen vor; nichts ändert sich, bevor
du es im Fenster annimmst.

## Für die Forschung

- **Größe:** EasyLabs ist für kleine Modelle gemacht. Ein Lauf rechnet auf dem Prozessor oder auf
  einer Grafikkarte, und jedes Projekt hat Grenzen für Schritte, Batch und Modellgröße, die du anheben
  kannst. Reinen Text liest EasyLabs Byte für Byte; einen Tokenizer kannst du noch nicht wählen.
- **Modelle anpassen:** mit einer kleinen Ergänzung (LoRA) oder mit Paaren aus einer bevorzugten und
  einer abgelehnten Antwort (DPO).
- **Wiederholen:** Gruppen von Läufen, die sich nur im Startwert unterscheiden. Auf dem Prozessor
  eines Rechners ergeben dasselbe Rezept und derselbe Startwert wieder dieselben Zahlen, Bit für Bit.
- **Vergleichen:** Bei genügend Läufen bekommt der Unterschied zwischen zwei Varianten ein Intervall,
  aus Paaren mit gleichem Startwert oder nach Welch. Fehlt etwas für ein Urteil, sagt EasyLabs, was.
- **Exportieren:** Ein trainiertes Modell wird im Format safetensors geschrieben, das auch andere
  Programme lesen können.
- **Eigene Bausteine:** eine Formel in einer Zeile oder ein Skript in [Rhai](https://rhai.rs), einer
  kleinen Sprache, die EasyLabs mitbringt. Python steckt nicht darin.
- **Offene Dateien:** Jeder Graph, jedes Rezept und jeder Baustein eines Projekts ist eine Datei, die
  du lesen kannst.
- **Ohne Fenster:** Die Kommandozeile `easylabs` legt Projekte an, trainiert, wiederholt, misst und
  exportiert, zum Beispiel aus einem Skript; `easylabs help` nennt die Befehle.
- **Ohne Netz:** EasyLabs öffnet eine Netzverbindung nur nach einem Klick, oder beim Start, wenn du
  die Suche nach Updates eingeschaltet hast. Die Kommandozeile verbindet sich nur mit einer Maschine,
  die du nennst.
- **Noch nicht:** eine Kurve auf ungesehenen Daten, während ein Lauf rechnet, und ein Start von
  Modellen anderer. Die [vollständige Liste](docs/status.md#what-does-not-work-yet) nennt jede Grenze.

## Loslegen

Du brauchst einen PC mit Windows 10 oder 11 oder mit einem Linux-Desktop ab Ubuntu 22.04, Debian 12,
Fedora 40 oder Linux Mint 21 (64 Bit, mit einem Prozessor von Intel oder AMD), oder einen Mac mit
Apple-Chip und macOS 13 oder neuer. Eine Grafikkarte brauchst du nicht. EasyLabs kann auf einer
rechnen, die Vulkan unterstützt, und auf einem Mac auf der Grafik seines Chips. Was bisher getestet
ist, steht [weiter unten](#was-noch-nicht-geht).

**Mit dem fertigen Programm.** Gibt es auf der
[Release-Seite](https://github.com/EasyLabs-Organisation/EasyLabs/releases) eine Datei für dein System, ist das der
kurze Weg:

- **Windows:** Lade die Datei herunter, die auf `windows-x86_64.zip` endet, und entpacke alles in
  einen eigenen Ordner. Öffne darin den Ordner `EasyLabs` und klicke doppelt auf `easylabs-gui.exe`.
  Vielleicht warnt Windows, weil die Programme nicht signiert sind. Hast du die Datei von dieser
  Seite, wähle **Weitere Informationen** und dann **Trotzdem ausführen**.
- **Linux:** Lade die Datei herunter, die auf `linux-x86_64.tar.gz` endet, und entpacke sie, zum
  Beispiel mit einem Doppelklick. Verschiebe den Ordner `EasyLabs` dorthin, wo er bleiben soll, öffne
  ihn und klicke doppelt auf `easylabs-gui`.
- **macOS:** Lade die Datei herunter, die auf `macos-arm64.dmg` endet, und öffne sie. Zieh EasyLabs auf
  den Ordner **Applications** daneben und starte es von dort. Beim ersten Mal musst du es erlauben, weil
  Apple dieses Programm nicht gesehen hat;
  [Erste Schritte](docs/first-steps.de.md#1-easylabs-holen-und-starten) zeigt, wie das geht.

Das machst du nur einmal: Spätere Versionen kommen mit einem Klick. Gibt es eine, zeigt dir ein Knopf
unten im Fenster, was neu ist, und **Jetzt aktualisieren** lädt sie herunter und öffnet EasyLabs
wieder.

**Aus dem Quelltext.** Das ist der Weg, wenn es noch keine Datei für dich gibt oder wenn du EasyLabs
ändern willst. Er braucht mehrere GB Arbeitsspeicher und freien Platz auf der Festplatte. Die
Schritte gelten für Windows; unter [Linux](docs/building.md#on-linux) und auf einem
[Mac](docs/building.md#on-macos) brauchst du weniger (beides englisch).

1. Installiere Rust mit [rustup](https://rustup.rs). Bietet dir das Installationsprogramm Visual
   Studio an, lehne ab: EasyLabs braucht es nicht. Lege dann eine `dlltool.exe` in den `PATH`;
   [Building EasyLabs](docs/building.md#what-to-install) (englisch) sagt, woher du sie bekommst.
2. Wähle auf dieser Seite **Code**, dann **Download ZIP**, und entpacke die Datei. Oder rufe
   `git clone` mit der Adresse auf, die dort steht.
3. Öffne ein Terminal in dem Ordner, in dem dieses README liegt, und gib ein:

   ```
   rustup toolchain install 1.99.1-x86_64-pc-windows-gnu --profile minimal
   rustup override set 1.99.1-x86_64-pc-windows-gnu
   cargo build --locked --release -p easylabs-gui -p easylabs-worker -p easylabs-cli
   target\release\easylabs-gui.exe
   ```

   Beim ersten Mal lädt der Bau die Pakete herunter, die EasyLabs braucht, und dauert eine Weile.

**Dein erstes Modell.** Im Fenster:

1. Sieh dir die wenigen Fragen an, etwa nach deiner Sprache und dem Ordner für deine Projekte, und
   drücke **EasyLabs starten**.
2. Drücke unter **Dein erstes Modell** auf **Jetzt trainieren**. EasyLabs legt ein Projekt an und
   trainiert darin ein kleines Modell. Das dauert etwa eine Minute, auf einem älteren Rechner länger.
3. Unter der Kurve steht jetzt, was dein Modell schreibt. Mit **Ausprobieren** gibst du ihm selbst
   einen Anfang.

[Erste Schritte](docs/first-steps.de.md) führt von hier weiter: zu einem eigenen Text, zum Vergleich
zweier Läufe und zu demselben auf der Kommandozeile. Deine Projekte liegen im Ordner
`EasyLabs-Projekte` in deinem Benutzerordner, wenn du keinen anderen gewählt hast. Nach einer neueren
Version sucht EasyLabs nur, wenn du das willst: nach einem Klick auf **Nach Updates suchen** im Menü
**Ansicht** oder bei jedem Start, wenn du das einschaltest.

## Was noch nicht geht

- Es gibt kein Installationsprogramm und kein Programm für Macs mit Intel-Prozessor oder PCs mit
  ARM-Prozessor. Die Programme für Linux und macOS probieren Rechner von GitHub aus, aber benutzt hat
  sie auf dem eigenen Rechner noch niemand: Sag uns, wie es bei dir läuft.
- Bilder, Töne und Videos lassen sich in ein Projekt aufnehmen und prüfen, aber noch nicht zum
  Trainieren benutzen.
- Die Bibliothek hat drei fremde Datensätze zum Herunterladen, und mit einem davon kannst du
  trainieren. Modelle hat sie noch keine.
- Das Rechnen auf einer Grafikkarte ist nur mit der Grafik getestet, die in einem Intel-Prozessor
  steckt. Mit einer Karte von NVIDIA oder AMD und mit der Grafik eines Apple-Chips hat es noch niemand
  ausprobiert.
- Eine andere Maschine kann einen Lauf über SSH rechnen. Das ist mit einem echten SSH-Server unter
  Linux getestet, aber noch nicht mit der Grafikkarte einer anderen Maschine.

Die [ganze Liste](docs/status.md#what-does-not-work-yet) (englisch) nennt den Rest.

## Was als Nächstes kommt

- Assistenten, die über MCP selbst handeln dürfen: in jedem Projekt, in dem du es erlaubst, und in
  Grenzen, die du setzt.
- Läufe, die sich von selbst auf alle deine Maschinen und Grafikkarten verteilen.
- Stundenweise gemietete Maschinen, die EasyLabs startet, benutzt und wieder ausschaltet.
- Offene Modelle zum Weitermachen.

Das sind Pläne, keine Versprechen. Fehlt dir etwas, sag es uns in einem
[Issue](https://github.com/EasyLabs-Organisation/EasyLabs/issues/new/choose).

## Mitmachen

Fragen, Wünsche und Fehlermeldungen sind willkommen, als
[Issue](https://github.com/EasyLabs-Organisation/EasyLabs/issues/new/choose), auf Deutsch oder Englisch.
[CONTRIBUTING.md](CONTRIBUTING.md) (englisch) sagt, wie du EasyLabs baust, prüfst und eine Änderung
vorschlägst. Melde eine Sicherheitslücke bitte so, wie [SECURITY.md](SECURITY.md) (englisch) es
beschreibt, nicht als Issue. Der [Verhaltenskodex](CODE_OF_CONDUCT.md) (englisch) gilt für alle.

## Lizenz

EasyLabs steht unter der [MIT-Lizenz](LICENSE). Die Schriften und Pakete anderer behalten ihre eigenen
Lizenzen; sie stehen in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md). Benutzt du EasyLabs in der
Forschung, sagt [CITATION.cff](CITATION.cff), wie du es zitierst.
