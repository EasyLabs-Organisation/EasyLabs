EasyLabs {version} for Windows 10 and 11 (64-bit)
Deutsch steht weiter unten.

================================================================================
ENGLISH
================================================================================

EasyLabs builds, trains and studies small AI models on your own computer. This
is an early version: file formats and commands may still change, so keep copies
of projects that matter to you.

START

1. Unpack the whole ZIP file into a folder of its own. Do not start a program
   from inside the ZIP file: it would not find the files that belong to it.
2. Double-click easylabs-gui.exe.
3. Windows may say that it protected your PC, because the programs are not
   signed. If you have this file from the page of the project, choose "More
   info" and then "Run anyway". The checksum on that page (SHA-256) tells you
   whether the file is the original.
4. Choose your language and press "Start EasyLabs". Then press "Train it now":
   after about a minute you see the first thing your own small model writes.

If nothing seems to happen, wait for a message: it says what is wrong and what
you can do.

WHAT IS IN THIS FOLDER

  easylabs-gui.exe            the window
  easylabs.exe                the command line; "easylabs help" lists its commands
  easylabs-worker.exe         computes the runs; the two programs above start it
  assets\fonts                the typefaces of the window
[with-linux]  remote\linux-x86_64         the worker for another machine with Linux
  LICENSE                     the licence of EasyLabs (MIT)
  THIRD-PARTY-LICENSES.txt    the licences of the work of others in the programs
  easylabs-files.json         the list of these files, for updates

Keep these files together.
[with-linux]Another machine that computes for you needs Linux on x86_64 with glibc 2.28 or
[with-linux]newer, such as Ubuntu 20.04, Debian 11 or Red Hat Enterprise Linux 8.
[without-linux]This package has no worker for Linux, so it computes on this computer only and
[without-linux]not on another machine.

EasyLabs opens a network connection only when you click something that needs one,
or at its start if you switched the check for updates on.

UPDATES

"Check for updates" in the menu "View" looks for a newer version, and so does
every start if you allow it. A button at the bottom of the window then shows
what is new. "Update now" downloads it, puts it in the place of this version and
opens EasyLabs again. Your projects and settings stay as they are.
For this EasyLabs keeps the folder easylabs-update here. If you changed a file
of EasyLabs, yours stays here as well, in a folder called "changed-" and the
version.

REMOVE

Delete this folder. Your projects lie elsewhere: in the folder EasyLabs Projects
in your user folder, or where you made them. To see them, type
%USERPROFILE%\EasyLabs Projects into the address bar of Explorer. If you made
one in this folder, move it out first. Your settings are in
%LOCALAPPDATA%\EasyLabs. Projects and settings stay until you delete them.

================================================================================
DEUTSCH
================================================================================

Mit EasyLabs baust, trainierst und erforschst du kleine KI-Modelle auf deinem
eigenen Rechner. Das ist eine frühe Version: Dateiformate und Befehle können
sich noch ändern. Behalte deshalb Kopien von Projekten, die dir wichtig sind.

STARTEN

1. Entpacke die ganze ZIP-Datei in einen eigenen Ordner. Starte kein Programm
   aus der ZIP-Datei heraus: Es fände die Dateien nicht, die dazugehören.
2. Klicke doppelt auf easylabs-gui.exe.
3. Vielleicht meldet Windows, dass der PC geschützt wurde, weil die Programme
   nicht signiert sind. Hast du die Datei von der Seite des Projekts, wähle
   „Weitere Informationen“ und dann „Trotzdem ausführen“. Ob es das Original
   ist, sagt dir die Prüfsumme auf dieser Seite (SHA-256).
4. Wähle deine Sprache und drücke „EasyLabs starten“. Drücke dann auf „Jetzt
   trainieren“: Nach etwa einer Minute siehst du, was dein eigenes kleines
   Modell als Erstes schreibt.

Scheint nichts zu passieren, warte auf eine Meldung: Sie sagt, woran es liegt
und was du tun kannst.

WAS IN DIESEM ORDNER LIEGT

  easylabs-gui.exe            das Fenster
  easylabs.exe                die Kommandozeile; „easylabs help“ zeigt ihre Befehle
  easylabs-worker.exe         rechnet die Läufe; die beiden anderen starten es
  assets\fonts                die Schriften des Fensters
[with-linux]  remote\linux-x86_64         der Arbeiter für eine andere Maschine mit Linux
  LICENSE                     die Lizenz von EasyLabs (MIT)
  THIRD-PARTY-LICENSES.txt    die Lizenzen fremder Arbeit in den Programmen
  easylabs-files.json         die Liste dieser Dateien, für Updates

Lass diese Dateien zusammen.
[with-linux]Eine andere Maschine, die für dich rechnet, braucht Linux auf x86_64 mit glibc
[with-linux]2.28 oder neuer, zum Beispiel Ubuntu 20.04, Debian 11 oder Red Hat Enterprise
[with-linux]Linux 8.
[without-linux]Dieses Paket enthält keinen Arbeiter für Linux. Es rechnet deshalb nur auf
[without-linux]diesem Rechner und nicht auf einer anderen Maschine.

EasyLabs öffnet eine Netzverbindung nur, wenn du etwas anklickst, das eine
braucht, oder beim Start, wenn du die Suche nach Updates eingeschaltet hast.

UPDATES

„Nach Updates suchen“ im Menü „Ansicht“ sieht nach einer neueren Version, und
wenn du es erlaubst, tut das auch jeder Start. Ein Knopf unten im Fenster zeigt
dann, was neu ist. „Jetzt aktualisieren“ lädt sie herunter, setzt sie an die
Stelle dieser Version und öffnet EasyLabs wieder. Deine Projekte und
Einstellungen bleiben, wie sie sind.
EasyLabs hat dafür hier den Ordner easylabs-update. Hast du eine Datei von
EasyLabs geändert, bleibt auch deine hier, in einem Ordner, der „changed-“ und
die Version heißt.

ENTFERNEN

Lösche diesen Ordner. Deine Projekte liegen woanders: in deinem Benutzerordner
im Ordner EasyLabs-Projekte oder dort, wo du sie angelegt hast. Um sie zu sehen,
gib %USERPROFILE%\EasyLabs-Projekte in die Adressleiste des Explorers ein. Hast
du eines in diesem Ordner hier angelegt, verschiebe es vorher. Deine
Einstellungen liegen in %LOCALAPPDATA%\EasyLabs. Projekte und Einstellungen
bleiben, bis du sie löschst.
