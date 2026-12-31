# CCO Memory Service (CCOmem): the design of version 0.1

What the program is made of, what each part may and may not do, and why. The contract with a site is
`PROTOCOL.md`; the contract between the two halves of the program, and for other local tools, is `LOCAL-API.md`.
Where this file and one of those two differ, they win.

## 1. What it is for

A person plays on their own PC. CCOmem reads that person's own characters from the running game (equipment, bag,
silver, warehouses, bank counts), and does two things with it:

1. **Local use.** Other programs on the same PC, run by the same person, can ask it for that data over a local
   pipe (`LOCAL-API.md`), and it can send a summary to the person's own Home Assistant.
2. **Their account on a site.** After the person links the PC to their account, it sends the lists to that site
   about once a minute while something changed, so they can see their own characters in a browser.

It reads. It never writes to the game, never sends input, never injects code, never hides itself, and does not
touch the game's files, its network traffic or its login.

## 2. The parts

| File | Runs as | Does | Never |
|---|---|---|---|
| `ccomem-reader.exe` | a Windows service (`CCOmemReader`, LocalSystem) | finds game clients, reads them, keeps "the book" (what is known of each character), serves it on local pipes | has no network code; opens nothing but game clients |
| `ccomem.exe` | the person, ordinary rights, in a console | linking, the PC's key, sending, Home Assistant, every question to the person | is never elevated except for the three steps of section 9 |
| `ccomemw.exe` | the same program without a console window | the same `run` loop, started at sign-in | |

Why two halves: the part that needs administrator rights is the part that should be small and should not be
able to talk to the internet; the part that talks to the internet should have no more rights than the person.

### 2.1 The code

    crates/core        no dependencies, no unsafe, no Windows calls: protobuf and frame reading, the receive buffer,
                       the numbers per game build, decoding, the guards, the book, JSON writing
    crates/win-read    Windows calls of the reader: process list, opening and reading a game client, the pipe
                       server, the service. The only crate that may read another process's memory.
    crates/win-user    Windows calls of the app: hashing, the key store, protected storage, random bytes, HTTPS,
                       the pipe client, opening the browser, the consent window
    crates/reader      ccomem-reader.exe
    crates/app         ccomem.exe and ccomemw.exe
    tools/fakegame     a stand-in game for tests: a program that lays out memory the way a build's numbers say

Dependencies, all of them: `windows-sys` 0.60 (the three Windows crates and the stand-in), `serde_json` and
`httparse` (the app only), `embed-manifest` (at build time, for the two programs' manifests). The reader has
`windows-sys` and `core` and nothing else. Before a crate is added: `cargo tree` must show no `windows-sys`
above 0.60 and no `windows-link` (they do not build with the toolchain the instructions name).

Two things are held by tests on the built files: the reader imports no network library (`ws2_32`, `winhttp`,
`wininet`, `urlmon`, `mswsock`), and no built file holds a path of the PC it was built on.

## 3. The reader

1. **Which processes.** Every 2 s it lists processes; one whose image file is named `ImConquer.exe` is a game
   client. It opens it with the rights to ask about it and to read its memory (0x0410; where Windows refuses
   that, 0x1010) and no other right, ever. It notes the client's Windows session and user.
2. **Which build.** It tells the game build from the client's program image and looks its numbers up in
   `core`. On a build it has no numbers for it reads no record from memory and says "unknown build"; it does
   not guess.
3. **What it reads from memory, every 2 s:** the own character's record (id, name, level, silver), the bag,
   the worn pieces. Exact ranges, not blocks around them.
4. **What it reads from the game's receive buffer, ten times a second:** it finds the buffer by its shape and
   takes whole messages from it. Five kinds are decoded: a warehouse's list (1102), the warehouse's gold and an
   item leaving the bag (1009), the own character's silver (1017), four fixed sentences of the bank keeper
   (2032), the Compose Bank's counts (7015). Everything else is skipped by its length without being decoded:
   chat, other players, movement. To find the buffer it must look through the client's private memory; what it
   passes on the way is not decoded, not kept and not logged.
5. **The guards.** A value is put into the book only when it passes the checks that keep a half-loaded or
   closing game from being believed: a level of 0 means nothing is believed; a bag that is suddenly empty or
   silver that is suddenly 0 is not believed until seen twice; a character seen for the first time is put in
   after two equal looks; a piece whose record cannot be read keeps its old value; messages from before the
   reader started (backlog) do not change the book.
6. **The book.** Per Windows user, what is known of each character, in the shape `PROTOCOL.md` section 5 gives
   a character. Kept in memory and in `%ProgramData%\CCOmem\reader\` (a folder only administrators and the
   system can open), written at most every 10 s, so warehouses seen yesterday are still known today.
7. **Who is served.** A caller on the pipe gets the book of their own Windows user and nothing of anybody
   else's. The reader finds out who the caller is from Windows, never from what the caller says.
8. **Raw access is off.** A second pipe that lets a local program read the game client's memory directly
   (for an overlay that draws live values) exists only after an administrator switched it on (section 9).
9. It logs event words and whole numbers, never text from the game. It asks Windows not to keep a copy of its
   memory when it fails.

## 4. The app

1. **Nothing is sent to the site before three things happened on this PC:** the person agreed to the notice
   (section 6), linked the PC (`PROTOCOL.md` 3), and said yes for the character in question.
2. **The key.** Made at linking in Windows' own key store, for this Windows user, not exportable. The site
   only ever gets the public half. `ccomem unlink` deletes it.
3. **Linking.** `ccomem link` opens the person's browser at the site and waits on a loopback address for the
   one hand-over (`PROTOCOL.md` 3). The start address is not printed unless the browser could not be opened.
   When the site has answered with the account's name, the app does not show it and ask "yes?": it asks the
   person to **type the name of their account on the site** and goes on only if it is the same. Otherwise it
   undoes the link. (Somebody guiding a person through a screen share cannot get a yes this way; they would
   have to make the person type the stranger's own account name.) Pasting a code by hand is offered only
   after a minute in which nothing reached the loopback address.
4. **Characters.** For each character the reader knows, the person says once: send, or never. Only "send"
   ones are ever in a batch. A character the site told the app to skip is never sent again until the person
   says so here.
5. **Sending.** `ccomem run` (or `ccomemw`, at sign-in) asks the reader for the book, and at most once a
   minute sends the sections that changed since the last batch the site accepted (`PROTOCOL.md` 4 to 6).
   `ccomem preview` prints the exact bytes the next batch would be, and sends nothing. The last ten sent
   bodies are kept in `%LOCALAPPDATA%\CCOmem\sent\`.
6. **The narrowing rule.** An answer of the site can make the app send less (skip a character, wait longer,
   stop). Nothing in an answer makes it send more, changes its numbers, or deletes its key.
7. **Files.** `%LOCALAPPDATA%\CCOmem\`: `settings.json` (the site's address, the person's choices),
   `link.json` (`PROTOCOL.md` 9), `ha.bin` (section 7), `sent\`, `app.log` (event words and numbers).

### 4.1 Commands

    ccomem                 where things stand and what to do next
    ccomem consent         the notice and the choices again (section 6)
    ccomem link            link this PC to your account          ccomem unlink     end it, delete the key
    ccomem characters      which characters are sent
    ccomem run             read and send until closed            ccomem status     one screen of facts
    ccomem preview         the next batch, exactly, without sending it
    ccomem ha setup        connect your Home Assistant           ccomem ha test | ha off
    ccomem start | stop    start or stop the reader (when it is installed "on demand")
    ccomem install | uninstall | raw on | raw off      the elevated steps (section 9)

## 5. The built-in site

The program is built with one site address, `https://cco.ccoverwatch.com`. Somebody who hosts their own site
changes one setting (`"site"` in `settings.json`, or `ccomem link --site <address>`); the program then talks
to that site and to no other. It asks `<site>/.well-known/ccomem.json` where uploads go.

## 6. The notice and the choices (shown at install, and before the first link if it was not shown)

A window (in a console session without a desktop: the same text as a form), with exactly this:

> **CCOmem: your data and your choices**
>
> **Before this PC sends anything: what happens with your data**
>
> What this program reads: your own characters in the game on this PC: their equipment, bag, silver,
> warehouses and bank counts. It reads; it never changes the game.
>
> What it sends, and where: nothing, until you link this PC to your account at {site} or set up your own
> Home Assistant. Once this PC is linked, it sends those lists about once a minute while you play, signed,
> over an encrypted connection, to {site} only. You choose which characters are sent.
>
> Home Assistant is a choice of its own and needs no link. Once you set it up with "ccomem ha setup", this PC
> sends the names, levels and silver of all your characters, who is online, and your totals to the address
> you give, and nowhere else. "ccomem ha off" stops that.
>
> **Your data stays yours, and deleting it is in your hands.** You can delete one character or everything at
> any time, yourself, in your account: sign in at {site}, open My data, then Options. Unlinking this PC there,
> or with "ccomem unlink", stops all sending to {site}.
>
> You can see exactly what would be sent to your account with "ccomem preview".
>
> [ ] Also share what my characters see of other players (name, level, guild, legendary gear) with the
> site's Known Players list. Optional. Off unless you tick it. Never about your own characters.
>
> You can change these choices at any time with "ccomem consent".
>
> [ I agree ]   [ Cancel ]

The box is never ticked for the person. Cancel: nothing is linked and nothing is sent to the site. The answer is kept in
`settings.json` with the notice's version; a later version of the notice is shown again.
(Version 0.1 keeps the choice about other players and sends no such data yet: see section 10.)

## 7. Home Assistant

`ccomem ha setup` asks for the address of the person's Home Assistant and the key its "Classic Conquer"
integration shows, sends that integration's test message, and keeps the address in `settings.json` and the key
in `ha.bin`, protected by Windows for this Windows user. From then on, while `run` is going, the app sends the
integration's format 1 message after a change, not more often than every 30 s and at least every 5 minutes, and
a last one with `"running": false` when it closes. Success is only a 200 whose body says
`{"ok": true, "integration": "cco", "format": 1}`. This needs no account on any site and no link, and
`ccomem unlink` does not stop it: `ccomem ha off` does. So `ccomem ha setup` says first what will be sent.

    widgets:     silver            "Total Silver"         unit "silver"     all characters' silver
                 warehouse_gold    "Warehouse Gold"       unit "gold"       all warehouses' gold
                 meteors           "Meteors (banked)"                       the bank keeper's count
                 dragonballs       "DragonBalls (banked)"
                 characters_online "Characters online"
    characters:  name, online, level, silver        (all characters the reader knows, at most 64)

The ids never change. A value that is not known is `null`.

## 8. What may see what

- **The site** gets what the person lets this PC send, and nothing else. It cannot make the PC send more.
- **Whoever runs the server a site is hosted on, or a proxy in front of it,** can see what the site sees.
- **Other programs run by the same Windows user** can ask the reader for the same decoded data the app gets.
  That is what a local API is. They can also use the PC's key while the person is signed in to Windows. With
  raw access switched on they can read the game client's memory, which includes received chat.
- **Other Windows users on the same PC** get nothing of this person's.
- **A person can send made-up data into their own account.** A site must not treat what a PC says as proof.
- **A character played on somebody else's linked PC** is asked about on that PC ("send, or never"), and if
  that person says "send" it lands in their account. The program cannot know whose a character is.

## 9. Installing (three elevated steps, each asked once, each saying what it does in its own window)

`ccomem install`, started from the unpacked folder, shows the notice of section 6, then asks Windows for
administrator rights once and: copies the program to `%ProgramFiles%\CCOmem\`; makes
`%ProgramData%\CCOmem\reader\` for administrators and the system only; registers the service `CCOmemReader`
(LocalSystem), either **starting with Windows** or **on demand**, as the person chose; lets signed-in users
start and stop it; and, for "starting with Windows", adds `ccomemw.exe run` to the person's sign-in programs.
On demand, `ccomem start` and `ccomem stop` start and stop the reader without a prompt. Either way the part
with high rights only ever runs from `%ProgramFiles%`, where an ordinary program cannot change it: there is
no "run the reader from a download folder" mode, because every program of the person could then swap the file
before they approve the prompt.

`ccomem uninstall` removes all of that and, asked separately, the person's own files and key.
`ccomem raw on` asks in its own elevated window, in plain words, before it switches raw access on.

Every program first limits where Windows may load libraries from to the system folder. No elevated step
works in a temporary folder or follows a link when it creates or deletes a folder.

## 10. Not in version 0.1

- Sightings of other players (the Known Players list): the choice is kept, nothing is sent.
- A build-data file fetched from the site: the numbers per game build are compiled in, so a new game build
  needs a new version of the program. The program says so plainly when it meets an unknown build.
- A tray icon, updating itself, signed releases (a release page with hashes, and building it yourself, are
  what there is; see `VERIFY-A-RELEASE.md` when the first release exists).
