# CCOmem (CCO Memory Service)

CCOmem is a small program for Windows. While you play Classic Conquer, it reads your own characters' data from
the game on your PC: equipment, bag, silver, warehouses and bank counts. After you have linked the PC, it
sends that data to your account on a site, where you see your characters in a browser. It can also send a
summary to your own Home Assistant (a program for a smart home), and hand the data to other programs that you
run on the same PC.

It is not made by, or connected with, the makers of the game. It is not a bot: it does not play, click or
change anything in the game. It never writes to the game, never sends input to it, never puts code into it,
and does not touch the game's files, its network connection or its login. There is no release yet (section
10).

## 1. The risk

**CCOmem reads the memory of another program: the game.** It is not made by, or connected with, the makers of
the game. The game's operators may not allow tools like it: read the game's rules before you use it. Nothing
in CCOmem hides from the game or from the game's own protection, and nothing ever will. You use it at your
own risk.

## 2. What it reads, and what it sends

**It reads** the memory of the game that runs under your own Windows account: your characters' id, name and
level, their equipment, bag, silver, warehouses and bank counts, and the map a character stands on. Part of it
comes from messages that the game has already received from its server; chat, other players and movement are
skipped without being decoded (made readable). To find those messages, CCOmem looks through more of the
game's memory than it uses; what it passes is not decoded, kept or logged. Other programs on this PC can read
more than that, but only if you allow it (section 8).

It reads only while a program of yours asks, and for up to a minute after that. CCOmem's own app is such a
program. Once you have agreed to its notice and linked this PC or set up Home Assistant, it asks for as long
as it runs, also with its window closed. Every limit: [docs/WHAT-IT-READS.md](docs/WHAT-IT-READS.md).

**It sends** nothing of your characters to a site until you have linked this PC to your account there. Then,
for each character you said yes for: its id, name, level and the lists above, with the times they were read.
It goes to that one site, about once a minute while something changed, over an encrypted connection, signed by
this PC with a key that never leaves it. No chat, and in this version nothing about other players. Your own
Home Assistant, if you set it up, gets a summary (section 6). Every field:
[docs/WHAT-IT-SENDS.md](docs/WHAT-IT-SENDS.md).

## 3. Your data

Nothing of your characters is sent to a site before three things happened on this PC: you agreed to the notice
for that site (a window that says what is read and sent), you linked this PC to your account there, and you
said yes for the character in question. You can see exactly what would be sent before you say yes. You can
also say yes beforehand, to every new character: "Send new characters without asking me" is off until you
tick it. A site can tell the program to send less. Only you, at this PC, can make it send more.

**Your data stays yours, and deleting it is in your hands.** You can delete one character or everything, at
any time, yourself, in your account on the site: My data, then Options. Deleting everything there also unlinks
your PCs. What was sent stays in your account until you delete it there, also after you unlink this PC or
remove the program. When you link at a site, you trust its operator with what you send. More:
[docs/PRIVACY.md](docs/PRIVACY.md).

## 4. Your characters on the site, step by step

You need a PC with Windows 10 or 11 (64-bit) on which you play, and an account on the site. That is
`cco.ccoverwatch.com`, unless you name another one (section 12). If you have no account there, ask the person
who gave you CCOmem.

1. **Get the setup program**, `ccomem-setup.exe`. There is no page to download it from. Take the file only
   from somebody you trust, or build it yourself (section 13). Put it into a new, empty folder, alone: started
   from a download folder, it may load a library (a file of program code) that somebody planted beside it.
   That point is still open.
2. **Double-click it.** Do not choose "Run as administrator". Windows may show a blue window, "Windows
   protected your PC". It does that for a file that it does not know, and CCOmem has no signature that would
   say who made it. Only if you know where the file comes from, click "More info" and then "Run anyway". Where
   Windows 11 has its "Smart App Control" switched on, it may not let CCOmem start at all.
3. **Read the notice.** It says what CCOmem reads, what it sends and where, and how you delete it. Then click
   "I agree". With "Cancel" nothing is installed. You do not need the box "Contribute to Known Players" for
   anything here, and this version sends nothing of it.
4. **Choose how CCOmem starts.** With "Start with Windows" it is there whenever you play. With "Start when I
   ask" it does not start by itself: you open it from the Start menu. Click "Install".
5. **Windows asks for permission.** It speaks of an unknown publisher: that is the missing signature again.
   CCOmem needs the permission for the part that reads the game. Click "Yes". If your Windows account is not
   an administrator, Windows asks for the password of one. Installing takes up to a minute.
6. **Click "Open CCOmem".** Later you find CCOmem in the Start menu, and its icon beside the clock, perhaps
   behind the small arrow there.
7. **Click "Link this PC"**, give the PC a name, and click "Link this PC" once more. Your browser opens a page
   of the site. Sign in there if it asks you to. Compare the code on that page with the one in the CCOmem
   window, and click "Link" only if they are the same. Then go back to the CCOmem window. It asks one last
   question and names an account: if it is yours, click "Yes". If the window does not ask, wait a minute. Then
   it has a field for the long code that the page shows.
8. **Start the game and enter the world** with a character. Then go back to the CCOmem window. Within about 15
   seconds it asks on the page "Characters" whether this character may be sent. "See first what would be sent
   of ..." shows you all of it. "Send it" sends the character from now on, and "Do not send it" keeps it from
   the site. You are asked once for each character.
9. **Open each warehouse and each bank once** in the game, when the page "Status" asks you to. CCOmem sees
   what is in them only then. After the start of the game it may need a minute or two to get ready for that.
10. **Look at the page "Status".** "All good: 1 character is being sent" means that the site has it. "Open My
    data" shows it to you there. Now you can close the window with its X: CCOmem goes on without it.

## 5. What the page Status says, and what you do

The large line at the top of the page "Status" says that all is well, or names the one thing that is in the
way. Where a click helps, the button stands beside it. The smaller lines below say how each part stands. "See
it", beside the last upload, shows exactly what was sent.

| The large line | What you do |
|---|---|
| "All good: ..." | Nothing. The site, or your Home Assistant, took the last message. |
| "Ready. Now start the game", "Ready: CCOmem waits for the game", "The game is open, but nobody is in the world yet", "Ready: CCOmem waits for a character that you allowed" | Nothing is wrong. Enter the world with a character that may be sent. |
| "One moment: CCOmem is looking", "Almost there: ...", "The site asked CCOmem to wait", "The clock is right again: ..." | Wait. CCOmem goes on by itself, and nothing is lost. |
| "First read what happens with your data" | "Read the notice", then "I agree". |
| "This PC is not linked to your account yet" | "Link this PC": step 7 above. |
| "The link of this PC was ended on the site", "This PC has to be linked again" | "Link this PC again". Then choose your characters once more. |
| "Nothing goes to the site yet: choose your characters", "A new character waits for your answer", "2 new characters wait for your answer", "None of your characters goes to the site" | "Choose characters": step 8 above. |
| "The game reader is not running" | "Start it". The game reader is the part of CCOmem that looks at the game. |
| "The game reader does not start", "The game reader gives no answer that CCOmem can use" | Restart the PC. If that does not help: "Repair CCOmem". Your link stays. |
| "A part of CCOmem is missing: the game reader" | "Repair CCOmem". A virus scanner may have removed that part. |
| "Another program answers for the game reader" | Restart the PC. If it stays so, an administrator has to find that program ([docs/SECURITY.md](docs/SECURITY.md), section 3). |
| "CCOmem cannot read the game yet" | Enter the world with a character and wait a minute. If it stays so, start the game again. |
| "Windows does not let CCOmem look at the game", "CCOmem stopped reading this game window" | Close the game and start it again. If that does not help, restart the PC. |
| "CCOmem does not know this version of the game yet" | The game was updated. You need a CCOmem that knows it. |
| "This CCOmem is too old for the site" | "Where to get it". Install the new one over the old one. Your link stays. |
| "The site did not answer" | Look whether the PC is online and its clock is right. CCOmem tries again by itself, and nothing is lost. |
| "The time on this PC is wrong" | "Open the time settings". Set the clock and the time zone. |
| "Home Assistant does not get your characters" | "Look at Home Assistant": section 6. |
| "CCOmem cannot read its own files", "CCOmem cannot write its own files" | Look whether the disk is full, and restart the PC. |
| "CCOmem already runs in a console window" | Close that window, then open CCOmem again. |
| "The site could not use the last upload", "The site gave an answer that CCOmem does not know", "CCOmem cannot send what it has read", "Nothing is sent at the moment" | "Copy for a report": see below. |

**When you do not get on:** "Copy for a report", also on the page "Log", copies a text that says how things
stand. It holds no name, no account, no address and no key. Paste it into a message to the person who gave
you CCOmem.

## 6. Home Assistant

This is only for people who have Home Assistant, a program for a smart home that they run themselves. CCOmem
can send it a summary: all your characters' silver, your warehouses' gold, the Meteors and DragonBalls in the
bank, how many characters are online, and for every character the reader knows (at most 64, allowed for a site
or not) its name, level, silver and whether it is online. While CCOmem runs, it sends after a change, not more
often than every 30 seconds, and at least every 5 minutes. This needs no account on any site and no link.

1. Your Home Assistant needs the "Classic Conquer" integration. Ask the person who gave you CCOmem how to add
   it.
2. In Home Assistant, open Settings, Devices & services, Classic Conquer, the three dots, Reconfigure. Copy
   the key that is shown there.
3. In CCOmem, open the page "Home Assistant". Put in the address you use at home, usually
   `http://homeassistant.local:8123`, and the key.
4. Click "Connect". CCOmem sends a test message. It keeps the address and the key only if that arrives.

"Send a test message" tries it once more. "Change" takes another address or key. "Turn off" ends it and
removes both from this PC. Unlinking does not end it.

An address in your own network may be plain `http`. Then the summary and the key travel over that network
without encryption, and somebody who can listen there can read them: on a laptop, click "Turn off" before you
take it along. For any other address the program insists on `https`.

## 7. Unlinking and deleting

- **Stop sending one character:** take its tick away on the page "Characters".
- **Stop sending to the site:** page "Settings", "Unlink this PC". It stops at once. What the site has stays
  there. If you link this PC again, you choose your characters once more.
- **Unlink from another device:** in your account on the site, under My data, then Options. This PC learns it
  from the answer to its next upload, which the site refuses, and then sends no more.
- **Delete what the site has:** in the same place, one character or everything. A character that you deleted
  there comes back only after you clicked "Take again" on the site. As a rule you then also have to tick it
  again in CCOmem, on the page "Characters".

## 8. Other programs on this PC

Another program that you run on this PC, such as an overlay, can ask CCOmem's reader for the same lists of
your characters. There is no switch for that.

The game itself it can read only if you allow it. Then it sees everything that the game knows, with the
players around you and the chat you receive. Through CCOmem it can only read, and change nothing. **This is
off.** To allow it, open the page "Settings" and click "Let other programs read it", then "Allow it", and
"Yes" when Windows asks. "Do not allow it any more", in the same place, takes it back. While it is on:

- it counts for every program that you run on this PC, and also for other people who use this PC, each with
  their own game windows;
- your game is read while such a program asks, also after you quit CCOmem;
- CCOmem does not control what such a program keeps or sends. Allow it only for a tool that you trust.

How a program asks the reader: [docs/LOCAL-API.md](docs/LOCAL-API.md).

## 9. Quitting, updating, removing

- **The X** closes only the window. CCOmem goes on, and its icon stays beside the clock.
- **"Quit CCOmem"** ends it. You find it on the page "Settings" and in the menu of the icon (right-click). It
  starts again when you open it, or when you sign in to Windows, if "Start CCOmem when I sign in to Windows"
  is ticked under "Settings".
- **A newer version:** CCOmem does not update itself. The page "Status" says so when the site names a newer
  one. Install it over the old one: your link and the characters you chose stay.
- **Removing it:** page "Settings", "Remove CCOmem from this PC", or Windows' Settings, Apps, Installed apps.
  If nothing of yours shall stay on this PC, tick the box "Also unlink this PC and remove my own CCOmem files
  and key". What a site holds stays there until you delete it (section 7).

## 10. The state of the project

**Nothing is released.** There is no download page, no signature and no audit of the code.

Version 0.1, which had no window, was installed on one PC that somebody uses. There it reads the real game and
sends to a real site. This is version 0.2. Its tests run against stand-ins for the game, for a site and for
Home Assistant. A machine of GitHub's that is thrown away afterwards installs it for real at every change: the
reader as a Windows service that reads a stand-in for the game, the access for other programs, the pages of
the window, a repair and the removal. On such a machine it also went over version 0.1, which ran and was
linked: the link and what the person had chosen stayed. What nobody has tried yet with version 0.2:

- installing it over version 0.1 on a PC that somebody uses;
- its window, its icon and its messages beside the clock, with the real game, a real site and a real Home
  Assistant;
- linking with a browser that is not built on Chromium;
- the window with a screen reader, in Windows' contrast themes, or on a screen with another scaling;
- an install without the service, where Windows asks each time the reader starts.

CCOmem reads one build of the game, 1108. A new build needs a new version of CCOmem: from a build it does not
know, it reads none of your data and says so. (Programs that you allowed to read the game itself can go on.)

## 11. The commands

You do not need them: all of the above is done with clicks. If you like a console better, open a new console
window, such as Command Prompt or Windows PowerShell, and type them. Setup adds CCOmem's folder to Windows'
search path, so a console window that you open from the Start menu after the install finds `ccomem`. If one
does not, sign out of Windows and in again.

| Command | What it does |
|---|---|
| `ccomem` | says where things stand and what to do next |
| `ccomem consent` | shows the notice and your choices again |
| `ccomem link`, `ccomem unlink` | links this PC to your account, also anew after the site ended the link; ends the link and deletes the PC's key |
| `ccomem characters` | which characters are sent |
| `ccomem run` | reads and sends until it is closed, in the console window |
| `ccomem start`, `ccomem stop` | does the same in the background, with the icon beside the clock; asks the running app to end |
| `ccomem status` | one screen of facts; it waits a few seconds for the reader's first look at the game |
| `ccomem preview` | prints the next batch (one upload), exactly, without sending it |
| `ccomem sent`, `ccomem sent <number>` | lists the last ten batches that were sent; prints one of them (unlinking removes them) |
| `ccomem ha setup`, `ccomem ha test`, `ccomem ha off` | connects your Home Assistant; tests it; switches it off |
| `ccomem raw on`, `ccomem raw off` | has setup ask whether other programs on this PC may read the game itself (section 8); takes that back |
| `ccomem install`, `ccomem uninstall` | starts the installed setup program, to repair CCOmem; to remove it |
| `ccomem help`, `ccomem version` | prints the list of commands; prints the version |

## 12. Hosting a site of your own

The program talks to one site: the one in its settings (`https://cco.ccoverwatch.com` is built in). If you
host a site for your group, its people change that setting: `"site"` in `%LOCALAPPDATA%\CCOmem\settings.json`,
or `ccomem link --site <address>`. A PC that is linked to another site has to be unlinked first: as long as
there is a link, its site counts. The program then talks to your site and to no other, and shows the notice
again with its name. [docs/PROTOCOL.md](docs/PROTOCOL.md) is the contract. A site can make the program send
less, never more, and must not treat what a PC sends as proof.

The notice tells each person, in fixed words and with your site's name, that they can delete one character or
everything at your site themselves, under My data, then Options, that deleting everything also unlinks their
PCs, and that your site refuses the uploads of a PC that was unlinked there. The contract has no rule about
deleting, and the program cannot check it. If your site does not offer it, the notice says something untrue
about your site, so please build it.

## 13. Building it yourself

You need Windows 10 or 11 (64-bit) and the Rust toolchain `stable-x86_64-pc-windows-gnu`, which builds without
Visual Studio. Every step, for a first build: [docs/BUILDING.md](docs/BUILDING.md).

Your own `ccomem-setup.exe` has another hash (a fingerprint of the file's bytes) than one that somebody else
built, and that says nothing about the other file. Two equal hashes show that two files are the same. They do
not show who made them.

## 14. Security

CCOmem has two halves. The reader reads the game: it has an administrator's rights or more, and no code for
talking to a network. The app, with the window, talks to the internet: it has no more rights than you. What is
protected from whom, what is not, and what is still open: [docs/SECURITY.md](docs/SECURITY.md). How it is
built: [docs/DESIGN.md](docs/DESIGN.md).

## 15. Licence

MIT: see [LICENSE](LICENSE).
