EasyLabs {version} for macOS 13 and newer on a Mac with an Apple chip
Deutsch steht weiter unten.

================================================================================
ENGLISH
================================================================================

EasyLabs builds, trains and studies small AI models on your own computer. This
is an early version: file formats and commands may still change, so keep copies
of projects that matter to you.

It is made for Macs with an Apple chip (M1 or newer) and macOS 13 or newer.
"About This Mac" in the Apple menu tells you what yours has. On a Mac with an
Intel processor it does not start.

START

1. Drag EasyLabs onto the folder Applications beside it.
2. Open your folder Applications and double-click EasyLabs.
3. The first time, macOS says that it did not open EasyLabs, or that it cannot
   check it: Apple has not seen this program. Allow it once, as described below.
4. Choose your language and press "Start EasyLabs". Then press "Train it now":
   after about a minute you see the first thing your own small model writes.

ALLOW IT ONCE

If you do not have this file from the page of the project, first look at the
checksum there (SHA-256): it tells you whether the file is the original.

  a. Double-click EasyLabs and press "Done" in the message. Do not choose "Move
     to Trash".
  b. Open the Apple menu at the top left, then System Settings, and there
     "Privacy & Security".
  c. Scroll down to "Security". It says that EasyLabs was blocked. Press "Open
     Anyway".
  d. Enter your password or use Touch ID, and open EasyLabs.

The button is there for about an hour after you tried to open EasyLabs. If it is
missing, start again at a. From then on, a double click is enough, also after an
update. Only a file you download yourself has to be allowed again.

On macOS 13 and 14 there is a shorter way: right-click EasyLabs, choose "Open"
and then "Open" once more.

WHAT IS IN IT

EasyLabs is one program. It holds the window, the command line, the worker that
computes the runs, the typefaces, the licence of EasyLabs (MIT) and the licences
of the work of others. To see its files, right-click it and choose "Show Package
Contents". Do not change anything there: macOS might then no longer open it.

If you like to work in the Terminal, the command line is

  /Applications/EasyLabs.app/Contents/MacOS/easylabs

With "help" behind it, it lists its commands.

macOS may ask whether EasyLabs may use the files in a folder, or find devices in
your network. It asks when you first open a project there, or first let another
machine compute. That machine needs Linux on x86_64 with glibc 2.28 or newer,
such as Ubuntu 20.04, Debian 11 or Red Hat Enterprise Linux 8.

EasyLabs opens a network connection only when you click something that needs
one, or at its start if you switched the check for updates on.

UPDATES

"Check for updates" in the menu "View" looks for a newer version, and so does
every start if you allow it. A button at the bottom of the window then shows
what is new. "Update now" downloads it, puts it in the place of this version and
opens EasyLabs again. Your projects and settings stay as they are.
For this, EasyLabs has to lie in the folder Applications and not in the file you
downloaded. If macOS does not let it replace itself, the window says what you can
do. After an update macOS may ask again whether EasyLabs may use a folder.

REMOVE

Quit EasyLabs and drag it from Applications to the Trash. Your projects lie
elsewhere: in the folder EasyLabs Projects in your home folder, or where you made
them. Your settings are in the folder Library/Application Support/EasyLabs of
your home folder. Projects and settings stay until you delete them. To open the
settings, choose "Go to Folder" in the menu "Go" of the Finder and enter
~/Library/Application Support/EasyLabs

================================================================================
DEUTSCH
================================================================================

Mit EasyLabs baust, trainierst und erforschst du kleine KI-Modelle auf deinem
eigenen Rechner. Das ist eine frühe Version: Dateiformate und Befehle können
sich noch ändern. Behalte deshalb Kopien von Projekten, die dir wichtig sind.

Es ist für Macs mit Apple-Chip (M1 oder neuer) und macOS 13 oder neuer gemacht.
Was deiner hat, sagt dir „Über diesen Mac“ im Apple-Menü. Auf einem Mac mit
Prozessor von Intel startet es nicht.

STARTEN

1. Zieh EasyLabs auf den Ordner „Applications“ daneben. Das ist dein Ordner
   „Programme“.
2. Öffne deinen Ordner „Programme“ und klicke doppelt auf EasyLabs.
3. Beim ersten Mal sagt macOS, dass es EasyLabs nicht geöffnet hat oder nicht
   überprüfen kann: Apple hat dieses Programm nicht gesehen. Erlaube es einmal,
   so wie unten beschrieben.
4. Wähle deine Sprache und drücke „EasyLabs starten“. Drücke dann auf „Jetzt
   trainieren“: Nach etwa einer Minute siehst du, was dein eigenes kleines
   Modell als Erstes schreibt.

EINMAL ERLAUBEN

Hast du diese Datei nicht von der Seite des Projekts, sieh dir zuerst dort die
Prüfsumme an (SHA-256): Sie sagt dir, ob die Datei das Original ist.

  a. Klicke doppelt auf EasyLabs und drücke in der Meldung „Fertig“. Wähle nicht
     „In den Papierkorb legen“.
  b. Öffne oben links das Apple-Menü, dann die Systemeinstellungen und darin
     „Datenschutz & Sicherheit“.
  c. Geh nach unten bis „Sicherheit“. Dort steht, dass EasyLabs blockiert wurde.
     Drücke „Dennoch öffnen“.
  d. Gib dein Kennwort ein oder nimm Touch ID, und öffne EasyLabs.

Der Knopf ist etwa eine Stunde lang da, nachdem du EasyLabs öffnen wolltest.
Fehlt er, fang noch einmal bei a an. Danach genügt ein Doppelklick, auch nach
einem Update. Nur eine Datei, die du selbst herunterlädst, musst du wieder einmal
erlauben.

Unter macOS 13 und 14 geht es kürzer: Klicke mit der rechten Maustaste auf
EasyLabs, wähle „Öffnen“ und dann noch einmal „Öffnen“.

WAS DARIN IST

EasyLabs ist ein einziges Programm. Darin stecken das Fenster, die
Kommandozeile, der Arbeiter, der die Läufe rechnet, die Schriften, die Lizenz
von EasyLabs (MIT) und die Lizenzen fremder Arbeit. Seine Dateien siehst du,
wenn du mit der rechten Maustaste darauf klickst und „Paketinhalt zeigen“
wählst. Ändere dort nichts: macOS öffnet es dann vielleicht nicht mehr.

Arbeitest du gern im Terminal, heißt die Kommandozeile

  /Applications/EasyLabs.app/Contents/MacOS/easylabs

Mit „help“ dahinter zeigt sie ihre Befehle.

Vielleicht fragt macOS, ob EasyLabs die Dateien in einem Ordner benutzen oder
Geräte in deinem Netz finden darf. Es fragt, wenn du dort zum ersten Mal ein
Projekt öffnest oder zum ersten Mal eine andere Maschine rechnen lässt. Diese
Maschine braucht Linux auf x86_64 mit glibc 2.28 oder neuer, zum Beispiel Ubuntu
20.04, Debian 11 oder Red Hat Enterprise Linux 8.

EasyLabs öffnet eine Netzverbindung nur, wenn du etwas anklickst, das eine
braucht, oder beim Start, wenn du die Suche nach Updates eingeschaltet hast.

UPDATES

„Nach Updates suchen“ im Menü „Ansicht“ sieht nach einer neueren Version, und
wenn du es erlaubst, tut das auch jeder Start. Ein Knopf unten im Fenster zeigt
dann, was neu ist. „Jetzt aktualisieren“ lädt sie herunter, setzt sie an die
Stelle dieser Version und öffnet EasyLabs wieder. Deine Projekte und
Einstellungen bleiben, wie sie sind.
Dafür muss EasyLabs in deinem Ordner „Programme“ liegen und nicht in der Datei,
die du heruntergeladen hast. Lässt macOS nicht zu, dass es sich ersetzt, sagt dir
das Fenster, was du tun kannst. Nach einem Update fragt macOS vielleicht noch
einmal, ob EasyLabs einen Ordner benutzen darf.

ENTFERNEN

Beende EasyLabs und zieh es aus „Programme“ in den Papierkorb. Deine Projekte
liegen woanders: in deinem persönlichen Ordner im Ordner EasyLabs-Projekte oder
dort, wo du sie angelegt hast. Deine Einstellungen liegen im Ordner
Library/Application Support/EasyLabs deines persönlichen Ordners. Projekte und
Einstellungen bleiben, bis du sie löschst. Zu den Einstellungen kommst du im
Finder mit „Gehe zum Ordner“ im Menü „Gehe zu“. Gib dort ein:
~/Library/Application Support/EasyLabs
