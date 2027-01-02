# What CCOmem reads

Exactly what the reader touches on your PC, so that anybody can hold the code to it. The reader is
`ccomem-reader.exe`, the part of CCOmem that looks at the game. What leaves the PC is in
[WHAT-IT-SENDS.md](WHAT-IT-SENDS.md).

**CCOmem reads the memory of another program: the game.** It is not made by, or connected with, the makers
of the game. The game's operators may not allow tools like it. Nothing in it hides from the game or from the
game's own protection, and nothing ever will. You use it at your own risk.

What was tried with the real game so far, and what was not, stands in the [README](../README.md) under "The
state of the project".

## 1. Which programs

Every 2 seconds the reader asks Windows for the list of running programs. That opens none of them. It does
this for as long as it runs, also while nobody asks it for anything.

It opens a program only if all of this holds:

- its program file is named `ImConquer.exe`, the game's client. The name is asked again after opening;
- it runs under the Windows account of a program that is connected to the reader now, and in the same
  sign-in session as that program;
- fewer than 16 clients of that account and session are open already.

Whether the game runs with administrator rights makes no difference: it is read either way. A client that
Windows does not let the reader open is left alone, tried again after 30 seconds, and counted as refused.

## 2. With which rights

The reader asks Windows for two rights over the game's process: to ask about it, and to read its memory
(0x0410). Where Windows refuses that with "access denied", it asks for the smaller form of the first right
with the same second one (0x1010). It never asks for another right.

With these rights a program cannot write to the game's memory, start or stop a thread in it, or end it. The
reader also has no code that would send keys or clicks. It never switches a privilege on. (A privilege is a
special right of a Windows account that a program can switch on for itself.) A test reads the source of the
reader and of the two parts it is built from, and fails when one of the usual Windows calls for any of this
appears in it: `crates/win-read/tests/rights.rs`.

## 3. When, and when not

The reader opens and reads a game client only while a program of the same Windows account holds a connection
to one of its pipes open. (A pipe is a channel between programs on one PC.) After the last one has gone, it
goes on for up to 60 seconds, so that a program that is started again finds everything ready. Then it closes
the client. A reader that is started only when asked ends 30 seconds after the last connection, and reads
nothing after that.

**CCOmem's own app is such a program**, once you have agreed to the notice. While this PC is linked or Home
Assistant is set up, it asks for as long as it runs, also with its window closed. So your game is then read
whenever CCOmem and the game both run. If CCOmem starts with Windows, it runs from your sign-in on. "Quit
CCOmem", in the menu of its icon beside the clock or under Settings, ends it. The commands `ccomem status`,
`ccomem preview` and `ccomem characters` ask for as long as each of them takes.

**Any other program that you run under your Windows account can ask as well.** It can also have Windows start
the reader where that is installed as a service. Your game is then read for that program, also after you quit
CCOmem, and also if you never agreed to CCOmem's notice. What such a program gets is in section 7.

## 4. What it reads in the game's memory

**Which build of the game.** Four numbers from the header of the game's program image: where the header
proper starts, its signature, its time stamp and its size. Then the first eight bytes of your character's
record and of the game's map. Only when all of them fit one line of the table in `crates/core/src/builds.rs`
does the reader go on. That table has complete numbers for one build: 1108. From any other build it reads
none of your data, and says so. (Other programs can read such a build too, if you let them: section 7.)

**Your character's record**, once a second:

- the character's id, name and level, and the silver it carries;
- the addresses that lead to it and that the record holds itself, to check that it is the right record.

**The map** that your character stands on: one number. It says which warehouse a list belongs to.

**The bag**, when it changed and at least every 2 seconds: four numbers that lead to the items, and then
each item, at most 64.

**The worn pieces**, when one changed and at least every 10 seconds: the eight places head, necklace, armor,
right hand, left hand, ring, bottle and boots.

Of each **item** it reads the item's own id, its type, its plus, its durability now and at most, its two
sockets, its enchantment and its legendary number. Of a worn piece it also reads the effect.

Each read asks for one exact range: a number, an address or the name, and no byte around it.

**The game's receive buffer**, ten times a second. This is the part to read carefully. The game keeps what
its server sends in one block of 64 KiB, over and over. **Everything the game receives passes through that
block: chat, other players and movement included.** The reader copies what is new in it and takes it apart
into messages. Each message says its kind and its length. Five kinds are decoded (made readable):

| Kind | What it is | What is taken from it |
|---|---|---|
| 1102 | the warehouse | the whole list with its number of places, an item put in, an item taken out |
| 1009 | a message about items | the gold in your warehouses; the id of an item that left your bag |
| 1017 | a message about characters' values | your own character's silver. Of the other entries only the id and the kind of value are looked at, to notice a message that belongs to another character |
| 2032 | what a game figure says to you | where a dialog begins and ends, and the bank keeper's fixed lines with the counts of Meteors and DragonBalls. Any other line is compared with those and dropped |
| 7015 | the Compose Bank | its 21 counts |

Every other kind is skipped by its length, and its content is not looked at. The reader's copy is
overwritten before its memory is given back.

**The search for that block.** The game does not say where the block is, so the reader looks for it while a
character is in the game world. It goes through the memory in which the game keeps its own data (private
memory that can be read and written), at most 4 GiB, 64 KiB at a time, and looks for a place where many
messages lie one after the other. That memory holds much more than your data. What the reader passes on the
way is compared with the form of a message; it is not decoded, not kept and not logged, and the reader's
copy of it is overwritten too. Your character goes on being read meanwhile. After a search that found
nothing it waits 10, 20, 40 and then 60 seconds before the next.

## 5. What it never opens

- The game's files.
- The game's network connection. Messages are read from the game's memory, after the game has received them.
- The game's login: your account name and password for the game. The reader looks for neither, and has no
  code that would know them. The search in section 4 may pass over them, as over everything in that memory.
- Any program that is not named like the game's client.

## 6. What it keeps

**The book**: what is known of each of your characters, in the form in which it can be sent. There is one
for each Windows account. It is kept in memory and in the folder `%ProgramData%\CCOmem\reader\`, which only
the system and administrators can open. The file is written at most every 10 seconds, and it stays when the
reader ends: a warehouse that you opened yesterday is still known today. It holds at most 64 characters.
When one more comes, the one that was seen longest ago leaves.

When a character is to be skipped, because you deleted it on the site for example, the reader deletes at
once what it keeps of that character. It takes nothing more of it until you say yes to it again. A list of
the skipped ids lies in the same folder. The reader makes each of these files itself. One that is a link, or
that belongs to somebody else, is not read: a book gets `.bad` after its name, a list gets `.broken`, and
the reader starts afresh.
Removing CCOmem removes the folder (`docs/DESIGN.md`, section 9).

What a site holds is another matter. Deleting that is in your own hands, in your account there: My data,
then Options. "Unlink this PC", in the CCOmem window under Settings, stops all sending to the site at once.
Unlinking on the site stops it at the next upload, which the site refuses. See [PRIVACY.md](PRIVACY.md).

**The log.** The reader notes seven kinds of event, such as "a client was opened". A line holds the number
and the word of the event and whole numbers such as a process id. The code that writes it takes no text, so
no name and no chat can get into it. The lines go to the program's error output. A Windows service has none,
so an installed reader leaves no log file. The log that the CCOmem window shows is the app's own:
[PRIVACY.md](PRIVACY.md) says what is in it.

If the reader crashes, Windows may make an error report. The reader asks Windows at its start to leave its
working memory (the heap) out of it, and does not run when Windows refuses that.

## 7. Other programs on this PC

There are two things that other programs can get from the reader. They get them only if they run under your
Windows account, and only about your own game windows.

**Your characters' lists: always.** That is what section 6 calls the book: your characters with their
equipment, bag, silver, warehouses and bank counts, and which of them are in the game now. There is no switch
for it. How it is asked: [LOCAL-API.md](LOCAL-API.md), section 3.

**The game itself: only if you allow it.** This is off. To allow it, open CCOmem and click Settings, then "Let
other programs read it". CCOmem says what that means and asks once more, and then Windows asks for
permission. "Do not allow it any more", in the same place, ends it. (The commands are `ccomem raw on` and
`ccomem raw off`.) While it is on:

- any program that you run under your Windows account can read everything in the memory of your own game
  windows: received chat, other players, and whatever else the game holds there. That is true also for a
  build of the game that the reader does not know;
- it cannot write, and it cannot reach another program or another account's game;
- it counts for everybody who uses this PC, for each person with their own game windows;
- your game is read while such a program asks, also after you quit CCOmem;
- the page Status says "Other programs on this PC can read the game through CCOmem".

Installing CCOmem again leaves this as it is, and removing CCOmem ends it. What such a program keeps or sends
is not CCOmem's doing. Leave it off unless a tool that you trust needs it. How it is asked:
[LOCAL-API.md](LOCAL-API.md), section 4.
