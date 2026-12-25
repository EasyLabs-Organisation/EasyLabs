EasyLabs {version} for Linux (64-bit)
Deutsch steht weiter unten.

================================================================================
ENGLISH
================================================================================

EasyLabs builds, trains and studies small AI models on your own computer. This
is an early version: file formats and commands may still change, so keep copies
of projects that matter to you.

It is made for a desktop with Wayland or X11 on Ubuntu 22.04, Debian 12, Fedora
40, Linux Mint 21 or anything newer. You need no graphics card.

START

1. Unpack the file, for example with a double click on it. Move the folder
   EasyLabs to where it is to stay, for example into your home folder.
2. Open the folder and double-click easylabs-gui. Should your file manager ask,
   choose to run it. Should nothing happen, right-click it and choose to run it
   as a program.
3. Choose your language and press "Start EasyLabs". Then press "Train it now":
   after about a minute you see the first thing your own small model writes.

If you do not have this file from the page of the project, look at the checksum
there (SHA-256): it tells you whether the file is the original.

At the first start EasyLabs offers to go into the menu where your other programs
are. You can add and remove that entry later in the settings, too.

If no window can open, a message says why and what you can do. If not even that
comes, open a terminal in the folder and enter ./easylabs-gui: it writes it there.

WHAT IS IN THIS FOLDER

  easylabs-gui                the window
  easylabs                    the command line; "easylabs help" lists its commands
  easylabs-worker             computes the runs; the two programs above start it
  assets/fonts                the typefaces of the window
  remote/linux-x86_64         the worker for another machine with Linux
  easylabs-files.json         the list of these files, for updates
  LICENSE                     the licence of EasyLabs (MIT)
  THIRD-PARTY-LICENSES.txt    the licences of the work of others in the programs

Keep these files together.
Another machine that computes for you needs Linux on x86_64 with glibc 2.28 or
newer, such as Ubuntu 20.04, Debian 11 or Red Hat Enterprise Linux 8.

EasyLabs opens a network connection only when you click something that needs one,
or at its start if you switched the check for updates on.

UPDATES

"Check for updates" in the menu "View" looks for a newer version, and so does
every start if you allow it. A button at the bottom of the window then shows
what is new. "Update now" downloads it, puts it in the place of this version and
opens EasyLabs again. Your projects and settings stay as they are.
This folder has to lie where you may write, such as in your home folder. If it
does not, the window says so and leads you to the download page.
EasyLabs keeps the folder easylabs-update here for its updates. If you changed a
file of EasyLabs, yours stays here as well, in a folder called "changed-" and the
version.

REMOVE

Delete this folder. Your projects lie elsewhere: in the folder EasyLabs Projects
in your home folder, or where you made them. If you made one in this folder, move
it out first. Your settings are in ~/.local/share/EasyLabs. Projects and settings
stay until you delete them.

The entry in the menu is no longer shown once this folder is gone. Its two files
are easylabs-gui.desktop and easylabs-gui.png in ~/.local/share/applications.

================================================================================
DEUTSCH
================================================================================

Mit EasyLabs baust, trainierst und erforschst du kleine KI-Modelle auf deinem
eigenen Rechner. Das ist eine frühe Version: Dateiformate und Befehle können
sich noch ändern. Behalte deshalb Kopien von Projekten, die dir wichtig sind.

Gedacht ist es für einen Desktop mit Wayland oder X11 unter Ubuntu 22.04,
Debian 12, Fedora 40, Linux Mint 21 oder etwas Neuerem. Eine Grafikkarte
brauchst du nicht.

STARTEN

1. Entpacke die Datei, zum Beispiel mit einem Doppelklick darauf. Verschiebe den
   Ordner EasyLabs dorthin, wo er bleiben soll, zum Beispiel in deinen
   persönlichen Ordner.
2. Öffne den Ordner und klicke doppelt auf easylabs-gui. Fragt deine
   Dateiverwaltung nach, lass es ausführen. Passiert nichts, klicke mit der
   rechten Maustaste darauf und lass es als Programm ausführen.
3. Wähle deine Sprache und drücke „EasyLabs starten“. Drücke dann auf „Jetzt
   trainieren“: Nach etwa einer Minute siehst du, was dein eigenes kleines
   Modell als Erstes schreibt.

Hast du diese Datei nicht von der Seite des Projekts, sieh dir dort die
Prüfsumme an (SHA-256): Sie sagt dir, ob die Datei das Original ist.

Beim ersten Start bietet EasyLabs an, sich ins Menü einzutragen, wo deine anderen
Programme sind. Diesen Eintrag kannst du auch später in den Einstellungen anlegen
und entfernen.

Kann kein Fenster aufgehen, sagt eine Meldung, woran es liegt und was du tun
kannst. Kommt nicht einmal die, öffne im Ordner ein Terminal und gib
./easylabs-gui ein: Dann steht es dort.

WAS IN DIESEM ORDNER LIEGT

  easylabs-gui                das Fenster
  easylabs                    die Kommandozeile; „easylabs help“ zeigt ihre Befehle
  easylabs-worker             rechnet die Läufe; die beiden anderen starten es
  assets/fonts                die Schriften des Fensters
  remote/linux-x86_64         der Arbeiter für eine andere Maschine mit Linux
  easylabs-files.json         die Liste dieser Dateien, für Updates
  LICENSE                     die Lizenz von EasyLabs (MIT)
  THIRD-PARTY-LICENSES.txt    die Lizenzen fremder Arbeit in den Programmen

Lass diese Dateien zusammen.
Eine andere Maschine, die für dich rechnet, braucht Linux auf x86_64 mit glibc
2.28 oder neuer, zum Beispiel Ubuntu 20.04, Debian 11 oder Red Hat Enterprise
Linux 8.

EasyLabs öffnet eine Netzverbindung nur, wenn du etwas anklickst, das eine
braucht, oder beim Start, wenn du die Suche nach Updates eingeschaltet hast.

UPDATES

„Nach Updates suchen“ im Menü „Ansicht“ sieht nach einer neueren Version, und
wenn du es erlaubst, tut das auch jeder Start. Ein Knopf unten im Fenster zeigt
dann, was neu ist. „Jetzt aktualisieren“ lädt sie herunter, setzt sie an die
Stelle dieser Version und öffnet EasyLabs wieder. Deine Projekte und
Einstellungen bleiben, wie sie sind.
Dieser Ordner muss dort liegen, wo du schreiben darfst, zum Beispiel in deinem
persönlichen Ordner. Tut er das nicht, sagt es dir das Fenster und führt dich zur
Download-Seite.
EasyLabs hat für seine Updates hier den Ordner easylabs-update. Hast du eine
Datei von EasyLabs geändert, bleibt auch deine hier, in einem Ordner, der
„changed-“ und die Version heißt.

ENTFERNEN

Lösche diesen Ordner. Deine Projekte liegen woanders: in deinem persönlichen
Ordner im Ordner EasyLabs-Projekte oder dort, wo du sie angelegt hast. Hast du
eines in diesem Ordner hier angelegt, verschiebe es vorher. Deine Einstellungen
liegen in ~/.local/share/EasyLabs. Projekte und Einstellungen bleiben, bis du sie
löschst.

Den Eintrag im Menü zeigt dein System nicht mehr, sobald dieser Ordner weg ist.
Seine zwei Dateien heißen easylabs-gui.desktop und easylabs-gui.png und liegen in
~/.local/share/applications.
