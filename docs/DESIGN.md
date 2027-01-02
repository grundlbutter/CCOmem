# CCO Memory Service (CCOmem): the design

What the program is made of, what each part may and may not do, and why, as version 0.2 is built. The contract
with a site is `PROTOCOL.md`; the contract between the two halves of the program, and for other local tools,
is `LOCAL-API.md`. Where this file and one of those two differ, they win. What happens with a person's data is
in `PRIVACY.md`, what is protected from whom is in `SECURITY.md`, and what was tried for real, and what was
not, is in the README under "The state of the project".

## 1. What it is for

A person plays on their own PC. CCOmem reads that person's own characters from the running game (equipment,
bag, silver, warehouses, bank counts), and does two things with it:

1. **Local use.** Other programs on the same PC, run by the same person, can ask it for that data over a local
   pipe (`LOCAL-API.md`), and it can send a summary to the person's own Home Assistant (section 7). Neither
   needs an account.
2. **Their account on a site.** After the person links the PC to their account, it sends the lists of the
   characters that they chose to that site, at most once a minute while something changes, so they can see
   their own characters in a browser. Deleting them there is in the person's own hands (`PRIVACY.md`).

It reads. It never writes to the game, never sends input, never injects code, never hides itself, and does not
touch the game's files, its network traffic or its login.

## 2. The parts

Four files are built. `ccomem-setup.exe` is the one that a person starts: it carries the other three inside
it. (No release exists yet: section 10.)

| File | Runs as | Does | Never |
|---|---|---|---|
| `ccomem-setup.exe` | the person, ordinary rights; its elevated part with administrator rights, after the Windows prompt (section 9) | shows the notice and the choices; puts the other three files in place, makes their entry in the Start menu, repairs and removes them; lets other programs on the PC read the game, or ends that | in its elevated part: takes a folder from an environment variable, starts a command shell, follows a link, works in a temporary folder |
| `ccomem-reader.exe` | with high rights, in one of the two ways below | finds game clients, reads them, keeps "the book" (what is known of each character), serves it on local pipes | talks to a network (it has no code for that); opens another program than a game client; changes one |
| `ccomemw.exe` | the person, ordinary rights, with a window and an icon beside the clock | linking, the PC's key, sending, Home Assistant, and the questions to the person that go with them (section 4). It stays until the person ends it, also while its window is closed | asks the reader or a site before the person agreed to the notice; goes on with administrator rights that Windows gave it after a question (it says one sentence and ends) |
| `ccomem.exe` | the same code, in a console | the same, by typed commands (section 4.1) | asks the reader or a site before that; asks for administrator rights for itself |

The last two are "the app" in this file. The person sees the Windows prompt in two cases: for setup's steps
(section 9), and, where there is no service, when they have the reader started (below).

**The reader's two ways to run.** With its high rights the reader only ever runs from
`%ProgramFiles%\CCOmem\`.

- **Service.** The Windows service `CCOmemReader` (a service: a program that Windows itself starts and runs
  in the background, either when Windows starts or only when it is asked to). It runs as LocalSystem: an
  account of Windows itself, with at least the rights of an administrator. It is registered in one of two
  ways, as the person chose:
  - "Start with Windows": start type automatic; the service's command is `ccomem-reader.exe service`. It
    stays up, and reads nothing while no program asks (section 3, point 10). The app starts at the person's
    sign-in as well; the box under Settings changes that later, and not the service.
  - "Start when I ask": start type manual; the command is `ccomem-reader.exe service --on-demand`. That
    reader ends by itself 30 s after its last pipe client left (60 s after its start if none ever came).
    (A pipe client: a program that holds a connection to one of the reader's pipes open.)

  People who are signed in may start the service and ask about it, and nothing more: they cannot stop or
  change it.
- **Prompt.** No service. Windows asks for permission each time the installed reader is started
  (`ccomem-reader.exe prompt`): that is the Windows prompt, the window in which Windows asks whether a
  program may make changes to the PC. That reader too ends by itself 30 s after its last pipe client left.

Setup registers the service unless it is told not to (`--no-service`). The prompt way is the fallback for a PC
where a service cannot read the game.

**Who starts the reader.** Whatever in the app needs an answer starts a service that is stopped: the loop that
reads and sends (section 4.3), what the person asks for in the window, and the commands `run`, `start`,
`status`, `characters`, `preview` and, at its end, `link`. (`ccomem` alone asks only a reader that runs
already.) Where there is no service, Windows asks for permission only after something that the person did by
hand: `ccomem run` typed in a console, `ccomem start`, or "Start it" on the page Status. What the app does by
itself, also after the sign-in, never leads to that question: it waits, and looks again every 15 s. Before
this Windows user has agreed to the notice (section 6), nothing in the app asks the reader or starts it.

There is one reader per PC. A second one cannot create the pipes and ends with a plain sentence. So does the
first one when another program has taken the name of a pipe before it (`SECURITY.md`, section 3).

**For tests and for development** the reader has a third way, `console --stand-in <process id>`, which
`LOCAL-API.md` describes in section 6. It needs no administrator rights and refuses to start with them. It
reads only the one process with that id (a stand-in game that a test started), on pipe names of its own. In
this way the image's time stamp and size are not asked for (section 3, point 2); the first 8 bytes of the
record still are. It can never take the real reader's pipe names.

The app has no such switch in a normal build. A build with the cargo feature `stand-in` (a switch that is
set when the program is built, and never used for a release) adds these options:
`--stand-in <data pipe name> <reader program file>` (which pipe to ask, and which program must be answering
on it), `--home <folder>` (where its own files lie instead of the person's folder), `--no-browser`
(linking shows the address instead of opening a browser) and `--no-window` (`ccomemw` goes on without its
window and its icon). Such a build refuses to run with administrator rights, and says DEVELOPMENT BUILD in its
first line, in `status`, under Settings and in a report.

Why two halves: the part that needs administrator rights is the part that should be small and should not be
able to talk to the internet; the part that talks to the internet should have no more rights than the person.
Setup is neither of the two halves: section 9 says what it does, and which of its steps have administrator
rights.

### 2.1 The code

    crates/core        no dependencies, no unsafe, no Windows calls: protobuf and frame reading, the receive buffer,
                       the numbers per game build, decoding, the guards, the book, JSON writing
    crates/win-read    Windows calls of the reader: process list, opening and reading a game client, the pipe
                       server, the service, the reader's own files. The only crate that may read another
                       process's memory.
    crates/win-user    Windows calls of the app: hashing, the key store, protected storage, random bytes, HTTPS,
                       the pipe client, opening the browser, the entry for the sign-in, whether other programs
                       may read the game, and starting the project's other programs: a closed list of fixed lines
    crates/win-ui      Windows calls of the windows: the notice of section 6, setup's choices and messages,
                       and the main window with its icon beside the clock (section 4.2)
    crates/win-setup   Windows calls of setup: its folders and files, the service, the entries that Windows keeps,
                       and starting itself again with administrator rights
    crates/ports       what the app needs from outside its own rules, each as a small interface: a person at a
                       console, the settings file, the file that keeps one secret, a web request, the time
    crates/notice      the notice of section 6: its words, the notice as a form for a console, the person's
                       answer and how it is kept. It opens no window and makes no Windows calls.
    crates/settings    settings.json: the one place that reads and writes it, for the app and for setup
    crates/ha          Home Assistant (section 7): which addresses are allowed, the key, the message, when it is
                       sent, and setting it up, testing it and turning it off, for the window and the commands
    crates/reader      ccomem-reader.exe
    crates/app         ccomem.exe and ccomemw.exe: the commands; `run`, which reads and sends; `supervisor`, which
                       keeps that going beside the window; `jobs`, the work that the window hands over; `shown`,
                       what the window knows, as plain facts without a key; `window`, its pages
    crates/setup       ccomem-setup.exe
    tools/fakegame     a stand-in game for tests: a program that lays out memory the way a build's numbers say
    tools/pipeclient   the caller's side of a pipe, for tests

Dependencies, all of them: `windows-sys` 0.60 (the four Windows crates, the stand-in and some tests),
`serde_json` (`app`, `setup`, `ha`, `notice`, `ports` and `settings`), `httparse` (the app only),
`embed-manifest` (at build time, for the programs' manifests). The reader has `core`, `win-read` and
`windows-sys` and nothing else. Before a crate is added: `cargo tree` must show no `windows-sys` above 0.60
and no `windows-link` (they do not build with the toolchain the instructions name). The picture of the app's
two files is drawn by its own build script, which also writes their name and version.

Two things are held by tests on built files: the reader and the setup program name no network library
(`ws2_32`, `winhttp`, `wininet`, `urlmon`, `mswsock` and others), and neither holds a path of the PC it was
built on.

## 3. The reader

1. **Which processes.** Every 2 s it lists processes. A process is read as a game client only if all of this
   holds: its image file (the program file it was started from) is named `ImConquer.exe`, which is asked
   again on the opened handle (the reader's hold on the opened process); it runs in the Windows session of a
   program that is connected to one of the reader's pipes (a session: one sign-in to the PC, with its own
   desktop); and it runs under that program's Windows user (point 10). Whether a game client runs with
   administrator rights is not a condition: the game's own file does not ask for them (its launcher does on
   many PCs), so a PC where the game runs without them is read all the same. The status (`info` in
   `LOCAL-API.md`) counts how many of the opened clients run with them. The reader opens a client with the
   rights to ask about it and to read its memory (0x0410; where Windows refuses that, 0x1010). Never another
   right, and the reader never switches a privilege on (a privilege: a special right, such as the one to
   debug other programs, that counts only after a program switched it on). A client that Windows does not
   let it open with these rights is left alone and tried again after 30 s; the status counts it as refused
   (`refused` in `info`, "refused by Windows" in `ccomem status`). At most 16 clients of one Windows user and
   session are open at a time.
2. **Which build.** The numbers per game build are a table compiled into `core`. A build is known only if all
   of these match the table: the time stamp and the size of image in the header of the client's program
   image, and the first 8 bytes of the own character's record. Where the table also names the first 8 bytes
   of the map object or of an item, those must match too. Otherwise the client's state is `unknown_build` and
   nothing more is read from it for the book: no record, no bag, no receive buffer. It does not guess. (What
   other programs may read for themselves, point 8, does not depend on the build.) For build 1108 the
   time stamp is 0x6b28bc6d and the size of image is 0x28cc000. The table names seven older builds too, but
   their time stamps and sizes were never measured, so 1108 is the only build that is read.
3. **What it reads from memory, and how often:** the own character's record (id, name, level, silver) once a
   second, read just before each look, and the id of the map that the character stands on: it says which
   warehouse a list belongs to. The bag when its head changed, or every 2 s. The worn pieces when a
   pointer changed, or every 10 s. After the item reads, the id and the record's self pointer are read again;
   if either changed, the look is dropped. Exact ranges, not blocks around them. (A look: one pass of the
   reader over a client, once a second. The bag's head: the few numbers in the record that describe the bag.
   A pointer: the address of the record of an item that is worn. The self pointer: a place where the record
   holds its own address.)
4. **What it reads from the game's receive buffer, ten times a second:** it finds the buffer by its shape and
   takes whole messages from it. Five kinds are decoded: a warehouse's list (1102), the warehouse's gold and
   an item leaving the bag (1009), the own character's silver (1017), the bank keeper's fixed lines (2032:
   any other line that a game figure says is compared with them and dropped), the Compose Bank's counts
   (7015). Of a 1017 message about somebody else only the id and the kind of value are looked at (point 12).
   Everything else is skipped by its length without being decoded: chat, other players, movement. To find
   the buffer it must look through the memory that the client keeps its own data in; what it passes on the
   way is not decoded, not kept and not logged. The search runs beside the looks, so the character goes on
   being read meanwhile. It reads at most 4 GiB, 64 KiB at a time, and after a search that found nothing it
   waits 10, 20, 40 and then 60 s. The buffer's life:
   - silent for 25 s: the buffer is retired;
   - up to 16 retired buffers are remembered, with their write position;
   - quiet for 15 s: looked at again every 5 s;
   - no search within 5 s of a logout;
   - every buffer of the reader that held bytes of the game's receive buffer is overwritten before it is
     freed.
5. **The guards.** A value is put into the book only when it passes the checks that keep a half-loaded or
   closing game from being believed. An empty bag after a kept bag, or zero silver after a kept amount, is
   believed only on the game server's own word (a message says that the items left, or that the silver is
   0), never because it was seen twice. A level of 0 means that no character is in the world: nothing is put
   into the book and the last real values stay. A character seen for the first time is put in after two
   equal looks. A piece whose record cannot be read keeps its old value. Messages from before the reader
   attached (backlog) do not change the book.
6. **The book.** One per Windows user, keyed by character id: what is known of each character, in the shape
   `PROTOCOL.md` section 5 gives a character. Kept in memory and in `%ProgramData%\CCOmem\reader\` (a folder
   only administrators and the system can open), written at most every 10 s, so warehouses seen yesterday are
   still known today. Its file is replaced in one step (written beside, flushed, renamed). The new file is
   always made afresh, for administrators and the system only: the reader never writes into one that is
   there, and reads none that belongs to anybody else, or a link. At most 64
   characters; when a 65th comes, the one seen longest ago is dropped. `skip <id>` deletes what is kept of
   that character at once and keeps it away until `unskip <id>`; the skipped ids lie in a file beside the
   book. After a power cut the file can be older than
   what was already sent: there is nothing to repair, a site keeps the newer time.
7. **Who is served.** A caller on the pipe gets the book of their own Windows user and nothing of anybody
   else's. The reader finds out who the caller is from Windows, never from what the caller says.
8. **The game itself, for other programs.** A second pipe lets a local program read the memory of the caller's
   own game clients (for an overlay that draws live values). That is off after an install. Once, when it
   starts, the reader looks whether an administrator allowed it (section 9), and only then makes that pipe.
   `LOCAL-API.md` says in section 4 what it answers.
9. One client's failure drops that client only. The reader's log takes an event number and whole numbers; no
   text from the game can be passed to it. It goes to the error output only. A Windows service has none, so
   an installed reader leaves no log. The text of a panic (what a program leaves when it stops on an error
   of its own) is fixed. The reader asks Windows to leave its heap memory out of error reports.
10. **Only while somebody asks.** The reader opens the game clients of a Windows user only while a program of
    that user, in that session, holds a connection to one of its pipes. When the last one closes, the reader
    keeps its handles and goes on reading for 60 s (so that a restarted app costs no new search); then it
    closes them and reads nothing. The app holds such a connection while it reads and sends (section 4.3).
    Every other program counts in the same way, whichever of the two pipes it opened. So the game can be read
    also when the app was ended, or when nobody agreed to its notice. The list of processes is asked for all
    the time, but that opens none of them.
11. **Limits in code that no data can raise:** a record span of at most 0x2000 bytes, an item of at most
    0x100, a bag of at most 64 items, a list of at most 4096 places, a name of at most 31 printable ASCII
    characters, an id of at least 1,000,000, a level below 256, eight worn places.
12. **Who a client is.** The id and the name come from the same read as level and silver. A character counts
    as identified after two equal looks a second apart. A message of kind 1017 that carries an own-only
    attribute (5, 6, 10 or 29: attributes that the game sends only about a client's own character) for
    another id stops that client until its record's id changes. Whether such a message for the same id was
    seen is counted and shown in the status. This version does not require it.

## 4. The app

What stands here holds for both programs of the app. Where a click and a command do the same, both are named.

1. **Nothing is sent to a site before three things happened on this PC:** the person agreed to the notice for
   that site (section 6), linked the PC to it (`PROTOCOL.md` 3), and allowed the character in question (point
   4). Before the yes to the notice the app asks no reader and opens no connection, however it was started.
   The person's own Home Assistant needs that yes too, but no link (point 9).
2. **The key.** Made at linking in Windows' own key store, for this Windows user, not exportable. Its name in
   the key store is `ccomem-device-<8 random hex characters>`. The site only ever gets the public half.
   Unlinking deletes it.
3. **Linking.** "Link this PC" on the page Status, or `ccomem link`, does what `PROTOCOL.md` 3 says. What the
   app adds to that, or decides where it is left open:
   - A PC that is linked must be unlinked first. Only a link that the site itself has ended is cleared away by
     the app when a new one is made: its key, `link.json` and the copies of what was sent. In the window that
     also counts for a link that cannot send any more, because its key is gone from Windows' key store or
     because the site does not take its numbers.
   - A site has a name: an address in square brackets is refused. The PC is called "My PC" there until the
     person types another name in the window, and never by the computer's name.
   - The app shows the check code and the address that uploads will go to. It shows the address of the page
     only where the browser could not be opened. A code can be typed by hand only after a minute in which
     nothing came back from the browser. It works once, and only for the key that this app just made, so a
     code read off a screen links nothing.
   - The last question is `This PC will send your characters to the account <name> at <site name>. Start?` It
     waits for 10 minutes, and no answer is a no. In a closed window nobody sees it, so a message beside the
     clock says that it is there.
   - The app passes the yes on to the site, every 2 s for up to 2 minutes while the site has not seen the
     browser come back. An answer that is lost on the way, or that says that the site cannot take anything
     now, is asked for again within the same 2 minutes, and the site answers a repeated yes as it did the
     first one. Nothing but the requests of linking is sent before the yes.
   - Until the yes the person can give the link up: "Cancel" in the window, or Ctrl+C in a console, which ends
     the command at once. Nothing of it is kept. The new key is deleted also where the site cannot be told;
     the app then says that the site may still list this PC. The name of that key stands in `new-key.json`
     until the link is made, so the next start of the app, once the notice is agreed to, or the next
     `ccomem link`, finishes what Ctrl+C or a power cut broke off.
   - Each new link asks about every character again.
   - Unlinking ("Unlink this PC" under Settings, or `ccomem unlink`) works also when the site cannot be
     reached. What was sent stays in the account until the person deletes it there, and the app says so. The
     person's own Home Assistant goes on getting its messages (point 9).
   - A PC that is unlinked on the site, alone or because the person deleted everything there, is not told. It
     learns it from the answer to its next upload, which the site refuses without storing anything of it. The
     app then sends nothing more there. It keeps the key and the copies of what was sent until this PC is
     unlinked or linked again, for no answer deletes a key (point 6).

   An approval given in a browser somewhere else links nothing, whatever the person at the PC is told to paste
   or to answer. So a PC cannot be linked from a browser on another device.
4. **Characters.** For each character that the reader knows, the person says once whether it is sent: "Send
   it" or "Do not send it" on the page Characters, or `ccomem characters`. Only those with a yes are ever in a
   batch.
   - "Send new characters without asking me" on that page is a yes that is given beforehand. It belongs to the
     link and is off in each new one. It counts only for a character that this link never met. Whoever is
     known at the moment of the tick is met already: so nobody who waits for an answer, was refused, or was
     kept away by a site, also on an earlier link, is sent because of it. The reader's first answers after a
     start may not name everybody. So with a new link the tick answers for nobody until a whole look at the
     game has shown who is there already; until then each one is asked about. A link remembers 1,000
     characters that it met; with more than that, each new one waits for its own answer.
   - A character that the site told the app to skip is never sent again until the person says so here. (If
     they deleted it on the site, the site takes it again only after "Take again" there.)
   - The reader looks at the game only while a program is connected, so its first answer may hold nobody.
     `ccomem characters`, and `ccomem link` at its end, then ask again every half second for at most 8
     seconds. If still no character is there, they say why, as far as the reader knows it. `ccomem status`
     waits in the same way until the reader has looked at every game client that it sees. `preview` and the
     overview do not wait.
5. **Sending.** The app asks the reader every 10 s, and at most once a minute it sends the sections that
   changed since the last batch the site accepted (`PROTOCOL.md` 4 to 6). `ccomem preview` prints the exact
   bytes the next batch would be, and sends nothing: one function builds a batch's bytes for `preview` and for
   sending. "See first what would be sent of ..." on the page Characters shows them for one character, with
   line breaks and blanks added. The last ten sent bodies are kept in `%LOCALAPPDATA%\CCOmem\sent\`: "See it"
   on the page Status shows the newest one, `ccomem sent` lists them all, and unlinking removes them.
6. **The narrowing rule.** An answer of the site can make the app send less (skip a character, wait longer,
   stop). It can have the app skip only characters of the batch that it answers; every other id in it is
   ignored, for the reader deletes what it keeps of a skipped character. Nothing in an answer makes it send
   more, changes its numbers, or deletes its key. Of an answer's text only the account's name and the site's
   name are ever shown, and only cleaned: printable characters, at most 64 of them.
7. **Files.** In `%LOCALAPPDATA%\CCOmem\`:
   - `settings.json`: the site's address, this PC's name for it, the answer to the notice with the choice
     about other players, whether CCOmem starts with Windows, Home Assistant's address, whether the person
     wants to be told of new characters, and that the words about the first X were shown;
   - `link.json`: what `PROTOCOL.md` 9 names, and the site's name, the time of the link, the tick of point 4,
     the characters that the link met, and whether everybody who was there before is among them. Its field for
     the choice about other players is written from `settings.json` and never read;
   - `last.json`: what came of the last batch, hashes of what the site has and of what it refused, when each
     character was sent last, and the site's standing instructions. One that is broken counts as none:
     everything allowed is sent once more, and the site answers what it answered before. With any other file
     that is broken the app sends nothing;
   - `skipped.json`: the ids that a site said to skip on a link that is gone; each leaves the file by the
     person's yes;
   - `ha.bin` (section 7) and `ha-last.json` (when a message last went to Home Assistant, and what came of
     it);
   - `sent\` (point 5), and `app.log`: event words and numbers, never a name or an id; at most 1 MiB, then the
     older half is dropped;
   - for a short time `new-key.json` (point 3), `link.lock`, `run.lock` and `run.stop` (point 8).
8. **One running app per Windows user.** The running app holds `run.lock` from its start to its end. It is
   either `ccomemw` (section 4.3), or `ccomem run` in a console, which reads and sends there until it is
   closed. `ccomem start` makes sure that the reader runs (section 2) and starts `ccomemw.exe run` from its
   own folder. "Quit CCOmem" and `ccomem stop` end the app. The reader then ends by itself ("Start when I
   ask", and the prompt way) or stays ready ("Start with Windows"); while another program holds a connection,
   it goes on reading for that one. `ccomem link` and `ccomem unlink` end a running app first and say so. One
   that ran in the background is started again after them, whatever came of them. After a link, and after
   `ccomem ha setup`, it is also started where none ran and the person chose "Start with Windows". Else the
   command says how to start it. In the window linking and unlinking go on beside the loop that reads and
   sends.
9. **Home Assistant needs no link.** With Home Assistant set up (section 7) and no link, the app reads the
   book and sends to Home Assistant only. With neither, `ccomem run` and `ccomem start` say what to do first
   and end; `ccomemw` stays and asks no reader.

### 4.1 Commands

    ccomem                 where things stand and what to do next
    ccomem consent         the notice and the choices again (section 6)
    ccomem link            link this PC to your account          ccomem unlink     end it, delete the key
    ccomem characters      which characters are sent
    ccomem run             read and send until closed            ccomem status     one screen of facts
    ccomem preview         the next batch, exactly, without sending it
    ccomem sent            the last ten bodies that were sent (unlinking removes them); sent <number> prints one
    ccomem ha setup        connect your Home Assistant           ccomem ha test | ha off
    ccomem start | stop    read and send in the background | ask the running app to end (section 4, point 8)
    ccomem install | uninstall | raw on | raw off      only start the installed setup program, or say where
                                                       to get it (section 9). raw: let other programs on this
                                                       PC read the game, or end that
    ccomem help | version  the list of commands | the version of the program

`ccomem install` and `ccomem uninstall` start setup and end at once, for setup replaces or removes the
program's own file, and the file of a program that runs is in use. `ccomem raw on` and `ccomem raw off` wait
for setup and end with its number. Setup says in its own window how the switch ended.

Setup adds the install folder to the machine's search path (section 9), so a console window that is opened
from the Start menu after the install finds `ccomem` by its name. (A console inside a program that ran before
the install, such as an editor, finds it only after that program was started again.) When Windows opened a
console window for `ccomem` alone, as it does after a double click on its file, the window stays open at the
end until the person presses Enter, for ten minutes at most: so its last words can be read. It does not wait
when setup goes on with a window of its own, when the app was ended by another command, or after Ctrl+C.

### 4.2 The window and its icon

The window has five pages, in a list on the left: Status, Characters, Home Assistant, Log and Settings.
Linking stands in the place of Status until the person is done with it. "Status (1)" in the list says that the
last question waits there, "Characters (2)" that two characters wait for an answer.

Its parts are Windows' own controls, with the letters, colours, contrast themes, scaling and text size that
the person set in Windows. What a page shows is plain data, made of a copy of the facts that holds no key
(`crates/app/src/shown.rs`); where everything stands is worked out by functions that call nothing. The page on
the screen is made anew after each click, when another thread has something new, and once a second.

- **Nothing moves under the hand.** A page that is made anew changes only what differs. The keyboard, the
  caret, what was typed and the place that was scrolled to stay. A new row comes below the others, and in the
  log, where the newest stands first, the lines that a person reads stay where they are. What came of a click
  stands on the page that it belongs to, also when the person looks at another one meanwhile, until they leave
  that page or do something else on it.
- **A yes is never an accident.** "Send it" and the "Yes" of the last question take no click and no key in the
  first second in which they are on the screen and the window is in front, and again after they moved or their
  question changed. "I agree" in the notice waits for that second too, and every other button or box takes no
  click for 0.6 s after it came or moved: so a second click or key never reaches what came up in the place of
  the first. Enter presses them only when the person went to them, and nothing says yes after a time. In the
  list of characters a tick allows nobody in the first second after a question came or went above it; taking a
  tick away always counts.
- **Each click belongs to what was seen.** It carries the number of its button, the character that the button
  is about, and the mark of the page: on Status, Characters and Settings the id of the link's key, at the last
  question the number of the attempt to link. When the page does not have that button or that mark any more,
  the click does nothing. Only "Cancel" and "Quit CCOmem" always count.
- **The X hides the window** and ends nothing. The first time a small window says so and offers "Quit CCOmem".
  As long as nothing can be sent, because the notice is not agreed to or this PC is not linked, it says that
  instead, once in each run. Escape does nothing in the window. In a question and in the notice, the X and
  Escape mean the answer that changes nothing.
- **A key that is typed shows as dots.** It is in no event and no message of an error, and its field is
  emptied when the person leaves the page or closes the window. One that is pasted into the field for the
  address is moved into its own at once.
- **The icon** tells how it stands by its shape and by its words, not only by its colour. Where Windows does
  not take it, the program goes on without it and tries again for some minutes, and it comes back when there
  is a new taskbar.
- **Two messages beside the clock.** One says that the last question waits, when the window is closed; when it
  is open, its button in the taskbar blinks. The other says that a new character was found, once for each,
  unless the person switched that off. A message that Windows holds back, as it does over a game that fills
  the screen, is given once more when Windows shows messages again, unless nobody waits any more. A click on a
  message opens the window and answers nothing. The names of characters are never in a message, in the icon or
  in its menu.

### 4.3 The program that stays

`ccomemw` is the one app of its Windows account from its start to its end, also before the notice is agreed,
and with nobody to send to. With the word `run` it comes up with its icon alone: the entry for the sign-in,
`ccomem start`, and "Close" in setup's last window start it like that. With `show`, or without a word, its
window opens too: the entry in the Start menu and "Open CCOmem" in setup do that.

A second one leaves the work to the first. With `show` it finds the window of the first by the name of its
class, on the same desktop, asks it to come to the front, and ends; with `run` it ends at once. Beside a
`ccomem run` in a console it says that CCOmem runs there. With administrator rights that Windows gave it after
a question, it says one sentence and ends before it opens a file: what it wrote would not be the person's own.
Where there is no desktop, it does its work without a window.

| Thread | What it does |
|---|---|
| the window, on the program's first thread | draws, hears clicks, and hands on what they ask for. It never waits for a file, another program or a network |
| `loop` | reads and sends, while the notice is agreed and there is somebody to send to; else it sleeps and asks nobody. After trouble with a file it begins again after 15 s, with a key that cannot be used after 5 minutes, and sooner when a file of the app changed. Messages to Home Assistant go out beside it, so an address that does not answer holds nothing up |
| `shown` | puts together what the window shows, and looks at the app's own files every 2 s: so what was done in a console is noticed. It wakes the window only when something that is shown is different |
| `end` | looks for the wish to end, and sees to it |
| the jobs | section 4.4 |

**The end.** A command that wants the app to end writes `run.stop`, and the thread `end` looks for that file
four times a second. "Quit CCOmem" goes the same way from there on. The window closes with whatever stands
open in front of it, and nothing of that counts as a yes; a link that is being made is given up; the loop
ends. What has not ended after 6 s is cut off: the program takes its icon away and ends itself, and `app.log`
says `run cut-short`. So `ccomem stop`, which waits for 10 s, succeeds also while the notice or a question
stands open, or while a site does not answer. Windows is never held up when the person signs out.

**The log** has one line for each change, with counts and without names: that the loop works or why it does
not (`loop`), what the reader sees of the game (`game`), how many characters wait for an answer (`waiting`),
how many are sent because of the tick (`new sent`). When something in the program fails, `run failed` names
the line of the source.

### 4.4 The jobs

The window hands over as a job what may take time, and shows the result when it comes. The threads for that
make their own ways to the reader and to the web, and before the notice is agreed there is no such way.

- **One thread makes a link.** A "Yes" and a "Cancel" count at the moment of the click, and the first of them
  stands. A new link waits until the site of the old one was told of its end.
- **One thread writes answers,** and every wish to stop, into the files, in their order. It asks no reader and
  no site, so "Unlink this PC", "Do not send it" and "Turn off" wait for nobody. The last answer about a
  character counts, and an answer that was given to another link changes nothing.
- **One thread tells a site that a link is off.** In the window the link is gone from this PC first, so
  nothing more is sent; then the site is told, and then the key is deleted, whatever the site said. (The
  command `ccomem unlink` tells the site first.) When the program ends before the site was told, the key and
  its name in `new-key.json` stay, and the next start tells the site. As long as a site is being told, the
  window says so.
- **One worker does the rest,** one job at a time, and only after the answers that were given before it are
  written.
- **One thread waits for setup,** which has windows of its own. It opens one setup at a time, and the other
  jobs go on meanwhile.

**What the app opens and starts.** In the browser it opens only pages of the site in use, and in Windows the
page for the time. The programs that it starts are a closed list, each by its full path and with fixed words
(`crates/win-user/src/programs.rs`): the reader with the Windows prompt, `ccomemw.exe run`, and setup with
ordinary rights. "Repair CCOmem", "Remove CCOmem from this PC" and "Let other programs read it" open setup's
window, and the app goes on beside it. Setup itself ends the app when it comes to the step that needs that. So
after a "Cancel" in setup everything is as before.

**What was typed** (an address, a key, a code) prints as `<secret>`, and no job and no result prints a name,
an id, an account or an address. What a report holds stands in `PRIVACY.md`.

## 5. The built-in site

The program is built with one site address, `https://cco.ccoverwatch.com`: the one that `PROTOCOL.md` 1
says is built in. Somebody who hosts their own site changes one setting (`"site"` in `settings.json`, or
`ccomem link --site <address>`); the program then talks to that site and to no other. It asks
`<site>/.well-known/ccomem.json` where uploads go.

## 6. The notice and the choices (shown by setup, and by the app before a link)

Setup shows the notice before anything is installed (section 9). As long as this Windows user has not agreed
to it for the site in use, the window has the button "Read the notice", and linking, the characters and Home
Assistant wait for that. A command that reads the game's data or sends something shows it first. The words are
the same in all places. The notice names one site: where the text below has {site}, it shows that site's name.

A window (in a console session without a desktop: the same text as a form), with exactly this:

> **CCOmem: your data and your choices**
>
> **Before this PC sends anything: what happens with your data**
>
> What this program reads: your own characters in the game on this PC: their equipment, bag, silver,
> warehouses and bank counts. It reads; it never changes the game.
>
> What it sends, and where: nothing, until you link this PC to your account at {site} or set up your own Home
> Assistant. Once this PC is linked, it sends those lists about once a minute while you play, signed, over an
> encrypted connection, to {site} only. You choose which characters are sent, in the CCOmem window (it opens
> from the Start menu) or with "ccomem characters": a new character waits for your yes, unless you yourself
> switch on "Send new characters without asking me". Closing the CCOmem window does not end the sending.
> "Quit CCOmem" in the menu of its icon or "ccomem stop" ends it until CCOmem starts again: when you open it,
> or when you sign in, if it starts with Windows.
>
> Home Assistant is a choice of its own and needs no link. Once you set it up, in the CCOmem window or with
> "ccomem ha setup", this PC sends to the address you give, and nowhere else: the names, levels and silver of
> all your characters (also of those you do not send to the site), who is online, and your totals. "Turn off"
> on the page Home Assistant or "ccomem ha off" stops that.
>
> **Your data stays yours, and deleting it is in your hands.** You can delete one character or everything at
> any time, yourself, in your account: sign in at {site}, open My data, then Options. Deleting everything
> also unlinks your PCs. "Unlink this PC" in the CCOmem window, under Settings, or "ccomem unlink" stops all
> sending to {site} at once. A PC that you unlink in your account stops at its next upload, which the site
> refuses.
>
> You can see exactly what goes to your account: in the CCOmem window with "See first what would be sent"
> beside a new character and "See it" beside the last upload, or with "ccomem preview" and "ccomem sent".
>
> **Contribute to Known Players**
>
> [ ] Also share what my characters see of other players (name, level, guild, legendary gear) with the site's
> Known Players list. Optional. Off unless you tick it. Never about your own characters. This version keeps
> your choice and sends nothing of this yet.
>
> You can change these choices at any time: open CCOmem from the Start menu and choose Settings, or type
> "ccomem consent".
>
> [ I agree ]   [ Cancel ]

In the window "Your data stays yours, and deleting it is in your hands." is the large line at the top, and how
to change the choices later stands at the foot. The title "Contribute to Known Players" stands in bold right
above the box. Where the text is too high for the screen it scrolls, and the two buttons are always seen.
Enter, Escape and the X mean Cancel; the Tab key goes from the box to "I agree" and then to "Cancel". In the
form for a console the title has a line of its own.

The box is never ticked for the person. Somebody who ticked it before, and is shown the notice as new, reads
beside the empty box: "You ticked this before. Tick it again if you still want it." Cancel stores nothing: an
earlier answer stays as it was, and in setup nothing on the PC is changed. The answer is kept in
`settings.json` with the notice's version and the site that the notice named; a later version of the notice is
shown again. (This version keeps the choice about other players and sends no such data: section 10.)

**An answer belongs to one site.** Before a link to another site (section 5) the notice is shown again with
that site's name. An answer given for one site never counts for another.

## 7. Home Assistant

"Connect" on the page Home Assistant, or `ccomem ha setup`, takes the address of the person's Home Assistant
and the key that its "Classic Conquer" integration shows, and sends that integration's test message. Only when
that was taken are they kept: the address in `settings.json`, the key in `ha.bin`, protected by Windows for
this Windows user. From then on, while the app reads and sends, it sends the integration's format 1 message
after a change, not more often than every 30 s and at least every 5 minutes, and a last one with
`"running": false` when it ends. Success is only a 200 whose body says
`{"ok": true, "integration": "cco", "format": 1}`.

This needs no account on any site and no link. It covers all characters that the reader knows, also those that
are not sent to the site; the page and the command say so first. Unlinking does not switch it off: "Turn off"
on the page, or `ccomem ha off`, does. "Send a test message" and `ccomem ha test` try it once more.

    widgets:     silver            "Total Silver"         unit "silver"     all characters' silver
                 warehouse_gold    "Warehouse Gold"       unit "gold"       all warehouses' gold
                 meteors           "Meteors (banked)"                       the bank keeper's count
                 dragonballs       "DragonBalls (banked)"
                 characters_online "Characters online"
    characters:  name, online, level, silver        (all characters the reader knows, at most 64)

The ids never change. A value that is not known is `null`.

An address may start with `http://` only where it lies in the person's own network by its form: a name
without a dot, a name such as `homeassistant.local`, or an address range that is kept for such networks.
Then the message and the key travel over that network without encryption. Every other address needs
`https://`.

## 8. What may see what

`PRIVACY.md` says who gets what of a person's data, and `SECURITY.md` says in section 3 what is not kept out.
What stands behind that is in this file: a site can make the PC send less and never more (section 4, point 6);
the reader gives each Windows user their own book and nothing of anybody else's (section 3, point 7); and
before other programs can read the game itself, an administrator has to allow it (section 9). Two things no
design changes: what a PC sends is no proof of anything in the game, and the program cannot know whose a
character is.

## 9. Installing (what setup does, and the steps that need administrator rights)

`ccomem-setup.exe` does all of it: installing, repairing, removing, and letting other programs read the game
or ending that. The buttons of the window, and `ccomem install`, `ccomem uninstall`, `ccomem raw on` and
`ccomem raw off`, only start the installed setup program, or say where to get it.

The steps with administrator rights are tested against a stand-in for Windows, and at every change for real,
on a machine that is thrown away afterwards (`BUILDING.md`, section 4.2). There a script also goes through the
windows of setup and of CCOmem. Version 0.1 was installed on one PC that somebody uses; there it reads the
real game and sends to a real site.

**Looking first.** Some words only print, and change nothing on the PC. `ccomem-setup.exe plan start=windows`,
`plan start=ask` and `plan --no-service` print every step of an install with that choice, with the folders.
`ccomem-setup.exe payload` prints the files it carries with their SHA-256. `ccomem-setup.exe version` and
`ccomem-reader.exe version` print the version.

**Installing.** What the person sees, in order:

1. They start `ccomem-setup.exe`, from a new, empty folder (the end of this section says why). It starts
   without administrator rights, and shows two windows. Cancel in either changes nothing on the PC; one more
   window then says so, and how to install all the same.
   - The notice of section 6, with the box about other players.
   - "How should CCOmem start?": "Start with Windows" or "Start when I ask". The way that the person chose
     before is chosen at first. Below the choices stands what each of them means, and that the rules of the
     game may not allow tools like this one.
2. After "Install" a window without a button says that setup is at work, until the work is done. Setup ends
   the running app of this Windows account, if there is one, and waits 30 seconds at most for that. Then it
   asks Windows for administrator rights, once: the person sees the Windows prompt. For that, setup starts
   itself again and hands over the choices as a few fixed words; no path is ever passed. The elevated part
   takes no folder from an environment variable, starts no command shell, follows no link and never works in a
   temporary folder. (An environment variable: a named setting that a program is handed when it starts. A
   command shell: a program that runs typed commands. A link: a folder entry that points to another place.)
   What it does:
   - it looks first whether it can go on, and changes nothing when it cannot: the program folder cannot be
     trusted (see the next point), or another program of CCOmem still runs. Then it stops the service if that
     runs. If the programs cannot be replaced after that, it starts the service again;
   - it makes `%ProgramFiles%\CCOmem\` (administrators and the system may change it; everybody may read and
     run), and refuses to go on if the folder exists and is a link, or is not owned by administrators, the
     system or Windows' own installer;
   - it writes the three files it carries, and a copy of itself for repair and removal, beside the places
     where they belong. It reads each one back and checks its SHA-256 (a fingerprint worked out from the
     file's bytes) against the list inside itself. Only when all are right does it put them in place. If
     something fails, it removes the new ones and puts the old ones back;
   - it makes `%ProgramData%\CCOmem\reader\` for administrators and the system only. Folders that are there
     already are used only when they belong to administrators or the system, and Windows lists CCOmem as
     installed or has the reader's service already. Without both, an empty folder is removed and made new, and
     setup refuses to go on with one that holds anything: any account can move a folder to that place before
     the first install, and what lies in it, or still holds it open, would come with it;
   - it registers the service as chosen (section 2), and lets people who are signed in start it and ask about
     it, and nothing more. With `--no-service` it removes one that is there;
   - it writes the entry that Windows shows under installed programs, also when the service could not be
     registered, so that the next install knows its data folder. If the entry cannot be written, setup says
     so, and the next install knows the folder by the service;
   - for "Start with Windows" it starts the service and waits, 35 seconds at most, until Windows says that it
     runs. If it does not, the rest stands, and the last window says so first;
   - it adds the install folder at the end of the machine's search path, unless it is in it already. (The
     search path: the folders in which Windows looks for a program that is named without its folder.) All else
     in the path stays as it was. Only administrators and the system can put a file into that folder, so no
     ordinary program can put one there to be found. If the path cannot be changed, the rest stands, and the
     last window says so. Setup leaves it as it is, and says so without a number of Windows, where it would
     become longer than 4,096 characters (Windows' command shell takes 8,191, and the person's own part comes
     on top), and where something in the setting stands behind its end, which would be lost;
   - it makes one entry in the Start menu for all accounts of the PC, which ordinary accounts cannot change:
     `%ProgramData%\Microsoft\Windows\Start Menu\Programs\CCOmem.lnk`. It holds the full path of `ccomemw.exe`
     and the word `show`, and nothing else that such a file can hold: no environment variable, no folder to
     start in, and nothing by which Windows would look for a file that is not there any more. Setup makes its
     bytes itself and asks no part of Windows to do it.

   When more than one of the last four fails (the start of the service, the entry under installed programs,
   the search path, the entry in the Start menu), the last window tells only of the first in this order.
3. Back without administrator rights, as the person, it keeps the answer to the notice and the way to start in
   the person's `settings.json`. For "Start with Windows" it adds `ccomemw.exe run` to this person's sign-in
   programs, for "Start when I ask" it takes that entry away. Then the last window says that CCOmem is
   installed, and what is missing, if something is. "Open CCOmem" in it starts `ccomemw.exe show`; "Close"
   starts `ccomemw.exe run` where CCOmem starts with Windows or ran before, and else nothing. After a no to
   the Windows prompt, or a failure, the app is started again if it ran before, and the window says so when
   that did not work. Where a program of CCOmem still runs, it says how to end that one.

A setup program that was itself started with administrator rights installs in one go. It ends no running app
before, so it ends with 12 while one runs, and it starts none after: the last window says that the person
opens CCOmem from the Start menu. It also writes nothing into the person's own folder: any program of theirs
can put a link there that leads somewhere else, and what is written through it would be written with these
rights. So the answers of step 3 are not kept. The last window says that, and the app shows the notice again,
with the question about other players, before it does anything for the first time. An answer from an earlier
install still counts. The entry among the person's sign-in programs is set all the same: it is in the
registry, and holds a fixed command.

**Removing.** "Remove CCOmem from this PC" under Settings, `ccomem uninstall`, and Windows' own list of
installed programs start `ccomem-setup.exe uninstall` from the install folder. It asks one question, with
Cancel as the button that Enter presses, and a box that is not ticked: "Also unlink this PC and remove my own
CCOmem files and key (this Windows account only)". Cancel changes nothing. Else, in this order:

1. as the person: it ends the running app, and unlinks if the box was ticked;
2. after the Windows prompt: it stops and removes the service, the switch for other programs, its folder in
   the machine's search path, the entries under installed programs and in the Start menu,
   `%ProgramData%\CCOmem\` with the books of all Windows users, and the install folder. Its own file, and any
   program that still runs, is marked to be removed at the next restart. If something could not be removed,
   the last window says what. Of `%ProgramData%\CCOmem\` it says that the characters of every Windows account
   may still be in it, and that only administrators and the system can open the reader's files there. The
   entry and the service are gone then, so a later install refuses to go on until an administrator has removed
   that folder;
3. as the person again: it takes the app out of this person's sign-in programs, and removes their folder
   `%LOCALAPPDATA%\CCOmem\`, only if the box was ticked and the unlinking worked.

After a no to the Windows prompt nothing of 2 and 3 is done, and the app is started again if it ran. Setup
that was started with administrator rights shows no box, and leaves the running app, the link and the person's
own files alone.

What stays: without the tick, the person's own files and key; always, the files, keys and sign-in entries of
other Windows users, whose folders it never opens; and everything that was sent. That stays in the person's
account on the site until they delete it there.

**What setup ends with**, for a program that starts it. 0: all was done. 1: cancelled. 2: words that it does
not know. 3: a step that only setup itself starts. 4: no desktop to show a window on. 5: the programs and the
service are installed, but the service did not start. 6: the step with administrator rights began and did not
come to its end. 7: all is installed, but the install folder is not in the search path. 8: all is installed,
but the Start menu has no entry. 10: no program files in this build. 11: the program folder cannot be trusted.
12: a CCOmem program still runs. 13: a file was not written as it should be. 14: the data folder cannot be
trusted. 15: the service could not be registered. 16: it could not be stopped. 17: no entry under installed
programs. 18: not everything could be removed. 19: whether other programs may read the game could not be
changed. 20: Windows could not start the step with administrator rights. 21 to 51: only from the removal step
with those rights, which says so what is left: 20, and 1 for a program that goes at the next restart, 2 for
the data folder, 4 for the service, 8 for an entry, the switch for other programs or the folder in the search
path, 16 for the program folder. A removal that a person goes through ends with 18 then. 52: the switch for
other programs holds from the next start of the reader on, for there is no service that could be started
again.

When a call of Windows failed while setup installed, or changed what other programs may do, with administrator
rights, that step ends with a longer number, and the window of setup shows Windows' number after its sentence.
In hexadecimal the longer number is `2A`, four digits with Windows' number, and two digits with a number from
the list above. When the reader itself ended instead of running as a service, the four digits are `F000` and
the reader's own number (`LOCAL-API.md`, section 6): 1 is `F001`. The window then names that one: "The reader
itself gave the number 4." A removal goes on after a failure and gives no number of Windows: it says only what
is left.

**Other programs on this PC.** Whether they may read the game through the reader's second pipe
(`LOCAL-API.md`, section 4) is one number, `RawApi` under `HKLM\SOFTWARE\CCOmem` in the registry (where
Windows and programs keep their settings). Every program on the PC can read it, and only administrators can
change it. It is off after the first install, a later install leaves it as it is, and a removal takes it away.
It counts for the whole PC: for every person who uses it, each with the windows of their own game.

"Let other programs read it" under Settings, or `ccomem raw on`, has setup ask in front of all other windows:
"Let other programs read the game through CCOmem?", with Cancel as the button that Enter presses. After "Allow
it" comes the Windows prompt. "Do not allow it any more", or `ccomem raw off`, leads to the Windows prompt
alone. The reader looks at the number when it starts, so a service that runs is started again, and that ends
every connection to it. When this fails, the number is set to off, and the service is started once more. A
reader that runs without a service goes on as it began until it ends. Setup says so then, and ends with 52.

Either way (service or prompt, section 2) the reader only ever runs with its high rights from
`%ProgramFiles%\CCOmem\`, where an ordinary program cannot change it: there is no "run the reader from a
download folder" mode, because every program of the person could then swap the file before they approve the
prompt.

Every program first limits where Windows may load libraries from to the system folder. Then it asks Windows to
leave its heap memory out of error reports; when Windows refuses that, the reader does not start, and the
other programs go on. One point is open: started from a download folder, setup may load a library that
somebody planted beside it, before its own first line runs. Until that is closed, the instructions say to
start setup from a new, empty folder.

## 10. Not in this version

- Sightings of other players (the Known Players list): the choice is kept, nothing is sent.
- A build-data file fetched from the site (`PROTOCOL.md` 7): the numbers per game build are compiled in, so a
  new game build needs a new version of the program. The program says so plainly when it meets an unknown
  build.
- A release, signed files, and a program that updates itself.
