# Security

What CCOmem protects from whom, how that is held, and what it does not protect. How it is built is in
[DESIGN.md](DESIGN.md).

CCOmem reads the memory of another program: the game. It is not made by, or connected with, the makers of
the game. The game's operators may not allow tools like it. Nothing in it hides from the game or from the
game's own protection, and nothing ever will. A person who uses it takes that risk themselves.

Version 0.1 is not released, and nobody outside the project has examined the code.

## 1. Reporting a problem

Use GitHub's private vulnerability reporting on this repository: the tab "Security", then "Report a
vulnerability". Please do not open a public issue for something that could harm people who use the program.
There is no e-mail address for reports. Leave out keys, account names and characters of real people.

## 2. What the design promises, and how it is held

| Promise | How it is held |
|---|---|
| The part with high rights cannot talk to a network. | `ccomem-reader.exe` has no network code. A test builds it as for a release and fails when it names one of Windows' network libraries (`crates/reader/tests/built_file.rs`). |
| It can only read the game. | It opens a game client with two rights, to ask about it and to read its memory. A test reads the source and fails when it names another right, or one of the usual calls that change another process (`crates/win-read/tests/rights.rs`). |
| A caller gets the data of their own Windows account only. | Windows tells the reader which account and session a caller has. Nothing that a caller sends can change that. |
| A caller cannot make the reader do anything else. | Requests are a short list of fixed words with numbers. None takes a file path, runs a program or changes a setting. |
| The app does not take another program for the reader. | It asks Windows whom the pipe belongs to, and goes on only for administrators or the system. An ordinary program cannot make such a pipe. |
| The reader cannot be swapped by an ordinary program. | With high rights it runs only from `%ProgramFiles%\CCOmem\`, which only administrators and the system can change. |
| Only this PC's key can send for this PC. | The key is made by Windows' own key store and marked as not exportable. Every request is signed. |
| Nobody can link a PC from a browser on another device. | See below. |
| A false answer of a site cannot make the program send more. | Answers can only narrow what is sent (`PROTOCOL.md`, rule 4). What is sent for the first time, or again, needs a yes at the PC. |
| A site cannot have the reader delete a character that it was not sent. | "Skip" counts only for characters of the batch that the site is answering. A character that you refused, or were not asked about, is never in a batch. |
| Batches go to one place. | The upload address is on the site's host or a name under it, is shown before linking, and is kept with the link. |
| Setup is not led astray. | The part with administrator rights takes no path and no folder from an environment variable, starts no command shell, follows no link, and does not work in a temporary folder. A setup that was started with those rights writes nothing into a person's own folder, where a link could lead it elsewhere. |
| No ordinary program can use the search path that setup changes. | Setup adds only `%ProgramFiles%\CCOmem\`, at the end of the machine's path. Only administrators and the system can put a file there. The removal takes it out again. |
| Nobody can put files into the reader's data folder beforehand. | Setup makes that folder itself, closed to ordinary accounts from its first moment. It goes on with one that is there only when Windows lists CCOmem as installed or has the reader's service already. Only an administrator can have made either. |
| Nobody reads along in the reader's own files. | Each is made new, for administrators and the system only, whatever its folder allows. The reader never writes into a file that is there, and does not take one for its own that somebody else made, or a link. |

**What linking needs, and what that stops.** The program makes a key, and you approve that key in your
browser. The code that comes back works only with that key, so somebody who reads the code off your screen
can do nothing with it. Then the program sends the browser on this PC to the site once more, with a value
that it shows to nobody. The link stands only when that browser is signed in to the account that approved.
So nobody can talk you into linking your PC to *their* account by sending you a code. What it does not stop:
a person with a changed program who talks a member of a site into choosing Link, telling them the code and
opening an address. That links a stranger's PC to the member's account. It reads nothing there, but it can
put data in, until the member unlinks it.

## 3. Known limits

- **Releases will not be signed.** Version 0.1 carries no publisher's signature. Windows may warn about an
  unsigned program or refuse to start it. When a release exists, its page will name the hash of the file. A
  hash shows that you have the file the page names. It does not show who made it. Building the program
  yourself is the way around trusting a file.
- **Start setup from a new, empty folder.** Started from a download folder, it may load a library that
  somebody planted beside it, before its own first line runs. This is open.
- **Programs under your own Windows account are not kept out.** They can ask the reader for your characters'
  lists, and they can use this PC's key while you are signed in. "Not exportable" means that Windows does
  not hand the key out; it does not mean that only CCOmem can use it.
- **Raw access**, when an administrator switched it on, lets those programs read the game's whole memory,
  with the chat it received. It is off by default.
- **The reader has very high rights.** As a service it runs as LocalSystem, which can do nearly anything on
  the PC. Setup takes none of that account's own rights away from it. What keeps the reader to reading the
  game is its code.
- **The reader takes in what the game received**, and so also bytes that strangers sent. It is written so
  that no such bytes can stop it or lead it astray, and tests try. That is no proof.
  The work that such bytes can cause is limited, also when somebody made them for that: the reader notices
  within about a second that a game client has ended, or that it is to stop itself.
- **The connections are shared.** Each pipe has 32 places for all Windows accounts of the PC together. One
  account can use them all up, and then another gets the answer `busy`.
- **The name of the reader's pipe can be taken.** Any Windows account of the PC can make a pipe of that name
  before the reader starts. Then the reader ends with status 4, and nobody on that PC gets data from it until
  the other program ends. Nobody's data is given away: the app accepts only a pipe that belongs to Windows
  itself or to the administrators. In `ccomem status` a person then usually reads "The reader could not be
  asked: another program answered in the reader's place." An administrator can find the program, with a tool
  that shows which program has a pipe named `ccomem-data` or `ccomem-raw` open, and end it.
- **Nobody asks whether a certificate was revoked.** A site's certificate can be taken back before it runs
  out, for example when its key was stolen. The program does not have Windows ask for that. Somebody on the
  way who holds the key of a revoked certificate would be believed until it runs out.
- **A site's operator** can read everything that the site gets. So can whoever runs the machines that it is
  on or a service in front of it. Deleting is in your own hands, in your account there: My data, then
  Options. `ccomem unlink` stops all sending to the site at once. Unlinking on the site stops
  it at the next upload, which the site refuses. Whether a site really deletes, the program cannot check.
- **An upload proves nothing about the game.** A person can send made-up data into their own account. A site
  must not treat what it gets as proof.
- **Home Assistant over `http`.** In your own network the message and the key of the integration may travel
  without encryption. On a PC that is taken along to another network, they go to whatever answers at that
  address there. For such a PC use an `https` address, or run `ccomem ha off` before you leave.
- **An administrator of the PC** can read all of it, and can change the programs.
- **The numbers per game build are compiled in.** A new build of the game needs a new version of CCOmem.
  Until then it reads none of your data from that build and says so.

**What was never tried:**

- an install on a PC that somebody uses. At every change a machine that is thrown away afterwards installs,
  repairs and removes CCOmem for real (`BUILDING.md`, section 4.2), with a stand-in for the game;
- the reader with the real game;
- the reader started through Windows' question for permission;
- linking with a browser that is not built on Chromium;
- a build with any toolchain but `stable-x86_64-pc-windows-gnu`.

## 4. What the program will not do, whoever asks

- write to the game's memory, or put code into the game;
- send keys, clicks or messages to the game or to its server;
- hide from the game, or get around the game's own protection;
- read the login, or decode the game's traffic on the network;
- download and run code.

A change that adds one of these is not taken into this project.
