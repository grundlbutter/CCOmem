# CCOmem (CCO Memory Service)

CCOmem is a small program for Windows. It reads your own characters' data from the game Classic Conquer while
the game runs on your PC: equipment, bag, silver, warehouses and bank counts. It can hand that data to other
programs that you run on the same PC, send a summary to your own Home Assistant, and, after you have linked
the PC, send it to your account on a site, where you see your characters in a browser.

It is not made by, or connected with, the makers of the game. It is not a bot: it does not play, click or
change anything in the game. It never writes to the game, never sends input to it, never puts code into it,
and does not touch the game's files, its network connection or its login. There is no release yet (section
5).

## 1. The risk

**CCOmem reads the memory of another program: the game.** It is not made by, or connected with, the makers of
the game. The game's operators may not allow tools like it: read the game's rules before you use it. Nothing
in CCOmem hides from the game or from the game's own protection, and nothing ever will. You use it at your
own risk.

## 2. What it reads

From the memory of the game that runs under your own Windows account: your characters' id, name and level,
their equipment, bag, silver, warehouses and bank counts, and the map a character stands on. Part of it
comes from messages that the game has already received from its server; chat, other players and movement are
skipped without being decoded (made readable). To find those messages, CCOmem looks through more of the
game's memory than it uses; what it passes is not decoded, kept or logged.

It reads the game only while a program of yours asks, and for up to a minute after that. **CCOmem's own app
is such a program:** while it runs, also in the background, your game is read whenever it runs. Every limit:
[docs/WHAT-IT-READS.md](docs/WHAT-IT-READS.md).

## 3. What it sends

To a site: nothing of your characters until you have linked this PC to your account there. Then, for each
character you said yes for: its id, name, level and the lists above, with the times they were read. It goes to
that one site, about once a minute while something changed, over an encrypted connection, signed by this PC
with a key that never leaves it. No chat; in version 0.1 nothing about other players. Your own Home Assistant,
if you set it up, gets a summary (section 7). Every field: [docs/WHAT-IT-SENDS.md](docs/WHAT-IT-SENDS.md).

## 4. Your data

Nothing of your characters is sent to a site before three things happened on this PC: you agreed to the notice
for that site (a window that says what is read and sent, with your choices), you linked this PC to your
account there, and you said yes for the character in question. `ccomem preview` shows exactly what would be
sent. A site can tell the program to send less. Only you, at this PC, can make it send more.

**Your data stays yours, and deleting it is in your hands.** You can delete one character or everything, at
any time, yourself, in your account on the site: My data, then Options. Deleting everything there also unlinks
your PCs. `ccomem unlink`, at this PC, stops all sending to the site at once (not the summary for your own
Home Assistant: section 7). A PC that is unlinked on the site learns it from the answer to its next upload,
which the site refuses, and then sends no more. What was sent stays in your account until you delete it there,
also after you remove the program. When you link at a site, you trust its operator with what you send. More:
[docs/PRIVACY.md](docs/PRIVACY.md).

## 5. The state of the project

**Nothing is released.** There is no download, no signature and no audit of the code. All parts of version
0.1 are written, and their tests pass against stand-ins for the game, for a site and for Home Assistant.
What nobody has tried yet: installing it on a PC that somebody uses, reading the real game, and linking with a
browser that is not built on Chromium. CCOmem reads one build of the game, 1108. A new build needs a new
version of CCOmem: from a build it does not know, it reads none of your data and says so.

A machine of GitHub's that is thrown away afterwards installs CCOmem for real at every change: the reader as a
Windows service that reads a stand-in for the game, raw access, a repair and the removal.

When the first release exists, it will be one download: the setup program, `ccomem-setup.exe`. A release
page will give its hash: a fingerprint of the file's bytes, which you work out again from the file you got
and compare. Equal hashes show that you have the file which that page names. They do not show who made it:
releases of version 0.1 will carry no publisher's signature. If you do not want to trust a file, build the
program yourself (section 9). Your own build has another hash, and that says nothing about the file on the
page. Start setup from a new, empty folder: started from a download folder, it may load a library (a file of
program code) that somebody planted beside it, and that point is still open.

Setup installs two halves ([docs/DESIGN.md](docs/DESIGN.md) says what each may and may not do). The reader
reads the game: it has an administrator's rights or more, and no code for talking to a network. The app talks
to the internet: it has no more rights than you. Setup shows the notice and your choices first (Cancel changes
nothing on the PC), then asks Windows for administrator rights, once. You choose how the reader starts:

- "Start with Windows": the reader is ready from the start of Windows, and the app starts in the background
  when you sign in. Once you have linked the PC or set up Home Assistant, the app asks the reader all the
  time. So your game is then read whenever it runs, and what you allowed is sent, without you starting
  anything.
- "Start when I ask": nothing of CCOmem keeps running in the background. `ccomem run` or `ccomem start` starts
  the reader, and it ends by itself 30 s after the last program that asked it has gone.

## 6. The commands

Open a new console window, such as Command Prompt or Windows PowerShell, and type them. Setup adds CCOmem's
folder to Windows' search path, so a console window that you open from the Start menu after the install finds
`ccomem`. If one does not, sign out of Windows and in again.

| Command | What it does |
|---|---|
| `ccomem` | says where things stand and what to do next |
| `ccomem consent` | shows the notice and your choices again |
| `ccomem link`, `ccomem unlink` | links this PC to your account, also anew after the site ended the link; ends the link and deletes the PC's key |
| `ccomem characters` | which characters are sent |
| `ccomem run` | reads and sends until it is closed |
| `ccomem start`, `ccomem stop` | does the same in the background; asks the running app to end |
| `ccomem status` | one screen of facts; it waits a few seconds for the reader's first look at the game |
| `ccomem preview` | prints the next batch (one upload), exactly, without sending it |
| `ccomem sent`, `ccomem sent <number>` | lists the last ten batches that were sent; prints one of them (unlinking removes them) |
| `ccomem ha setup`, `ccomem ha test`, `ccomem ha off` | connects your Home Assistant; tests it; switches it off |
| `ccomem install`, `ccomem uninstall`, `ccomem raw on`, `ccomem raw off` | only start the installed setup program, which opens a window of its own, or say where to get it |
| `ccomem help`, `ccomem version` | prints the list of commands; prints the version |

Raw access is off unless an administrator switches it on. It lets other programs that you run on this PC read
the game's memory directly, and that memory includes chat that the game received. How a program on the same PC
asks the reader: [docs/LOCAL-API.md](docs/LOCAL-API.md).

## 7. Home Assistant

CCOmem can send a summary to your own Home Assistant (smart-home software that you run yourself): all your
characters' silver, your warehouses' gold, the Meteors and DragonBalls in the bank, how many characters are
online, and for every character the reader knows (at most 64, allowed for a site or not) its name, level,
silver and whether it is online. While the app runs, it sends after a change, not more often than every 30 s
and at least every 5 minutes. It speaks to the "Classic Conquer" integration of Home Assistant: `ccomem ha
setup` asks for your Home Assistant's address and for the key that this integration shows. This needs no
account on any site and no link. `ccomem ha off` switches it off; unlinking does not.

An address in your own network, such as `http://homeassistant.local:8123`, may be plain `http`. Then the
summary and the key travel over that network without encryption, and somebody who can listen there can read
them. For any other address the program insists on `https`.

## 8. Hosting a site of your own

The program talks to one site: the one in its settings (`https://cco.ccoverwatch.com` is built in). If you
host a site for your group, its people change that setting: `"site"` in `%LOCALAPPDATA%\CCOmem\settings.json`,
or `ccomem link --site <address>`. The program then talks to that site and to no other, and shows the notice
again with its name. [docs/PROTOCOL.md](docs/PROTOCOL.md) is the contract. A site can make the program send
less, never more, and must not treat what a PC sends as proof.

The notice tells each person, in fixed words and with your site's name, that they can delete one character or
everything at your site themselves, under My data, then Options, that deleting everything also unlinks their
PCs, and that your site refuses the uploads of a PC that was unlinked there. The contract has no rule about
deleting, and the program cannot check it. If your site does not offer it, the notice says something untrue
about your site, so please build it.

## 9. Building it yourself

You need Windows 10 or 11 (64-bit) and the Rust toolchain `stable-x86_64-pc-windows-gnu`, which builds without
Visual Studio. Every step, for a first build: [docs/BUILDING.md](docs/BUILDING.md).

## 10. Security

What is protected from whom, what is not, and what is still open: [docs/SECURITY.md](docs/SECURITY.md).

## 11. Licence

MIT: see [LICENSE](LICENSE).
