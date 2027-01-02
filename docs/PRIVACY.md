# Privacy: your data and what happens with it

For the player. What CCOmem reads, what leaves your PC, who can see it then, and how you delete it. Every
detail is in [WHAT-IT-READS.md](WHAT-IT-READS.md) and [WHAT-IT-SENDS.md](WHAT-IT-SENDS.md).

**CCOmem reads the memory of another program: the game.** It is not made by, or connected with, the makers
of the game. The game's operators may not allow tools like it. Nothing in it hides from the game or from the
game's own protection, and nothing ever will. You use it at your own risk.

## Your right to delete, and how

Your data stays yours. You need nobody's help for any of this, and you can do it at any time.

- **On the site:** sign in to your account there, open My data, then Options. ("Open My data" on the page
  Status of the CCOmem window leads there.)
  - *One character:* the site deletes it and stores nothing more of it. When this PC next sends something of
    that character, the site's answer tells CCOmem to leave it out. The reader then deletes what it knows of
    it, so your Home Assistant gets it no more either. From then on it is sent and stored again only after two
    things: you choose "Take again" on the site, and you tick it here, on the page Characters. If you choose
    "Take again" before this PC has had that answer, your yes from before still counts here, and the character
    is sent and stored again without a new one.
  - *Everything:* the site deletes all that it holds about your characters, forgets your choices there, and
    unlinks all PCs of your account. To use the site again, you link the PC anew.
- **Stop the sending at once:** "Unlink this PC", in the CCOmem window under Settings. It also deletes this
  PC's key and its copies of what it sent. What the site already has stays there until you delete it there. If
  you link this PC again, you choose your characters once more.
- **Unlink on the site:** the PC is not told. It learns it from the answer to its next upload, so one more
  upload can leave the PC. The site refuses it without storing anything of it, and CCOmem then sends nothing
  more there. The key, of no use at that site any more, and the copies of what was sent stay on the PC until
  you click "Unlink this PC" there or link it again.
- **Home Assistant** goes on after unlinking. "Turn off", on the page Home Assistant, stops it and removes its
  address and its key from this PC. What your Home Assistant has kept, you delete there.
- **Removing CCOmem:** "Remove CCOmem from this PC", under Settings. It removes the programs, the reader's
  service and the reader's own files, with what it knew of every character on this PC. Tick the box "Also
  unlink this PC and remove my own CCOmem files and key (this Windows account only)" to have those removed as
  well; without the tick they stay. What a site holds stays in any case. So do the CCOmem files of other
  Windows accounts on the PC.

In a console the same is done with `ccomem characters`, `ccomem unlink`, `ccomem ha off` and
`ccomem uninstall`.

These are the promises of a site that keeps to the notice CCOmem shows you. The program cannot check what a
site does with its copies. That is a matter of trust in the people who run it.

## What is read

Your own characters, in the game that runs under your Windows account: id, name, level, equipment, bag,
silver, warehouses and bank counts, and the map a character stands on. To get the warehouses and the banks,
the reader goes through the messages that the game received. Chat and other players are among them. Those
are skipped, not kept and not sent.

The game is read only while a program of yours asks:

- **CCOmem's own app**, once you have agreed to the notice and linked this PC or set up Home Assistant. It
  asks for as long as it runs, also while its window is closed. "Quit CCOmem" ends that.
- **Other programs that you run on this PC**, also while CCOmem's app does not run. They get your characters'
  lists. They can read the game itself, with the chat that it received, only if you allow that: see below.

## What leaves the PC, and when

- **To a site: nothing of your characters** until you agreed to the notice for that site, linked this PC to
  your account there, and said yes for a character. After that, the lists of that character go there at most
  once a minute while something changes. "See first what would be sent of ..." shows what would go, and "See
  it", beside the last upload, what went. "Send new characters without asking me" is off until you tick it. It
  is your yes beforehand, to every character that CCOmem finds after that.
- **To your own Home Assistant: nothing** until you set it up. Then it gets the names, levels and silver of
  all your characters, who is online, and your totals. In your own network this may travel without
  encryption.
- **Nowhere else.** CCOmem has no usage statistics, reports no errors to anybody, and does not look for
  updates by itself. If one of its programs crashes, Windows itself may send a report to Microsoft when the
  PC's settings say so. Each program asks Windows to leave its working memory (the heap) out of such a report.

What other programs on this PC do with what they read, CCOmem does not know.

## A report, if you want to give one

When something does not work, "Copy for a report" makes a text that helps somebody to find out why. It is
copied, as you copy any text, and that is all: CCOmem keeps none of it and sends it to nobody. You paste it
where you want, and can read it before. It holds the version of CCOmem, how its parts stand, numbers of
errors, times such as that of the last upload, how many game windows and characters there are, whether other
programs may read the game, and up to 200 lines of the log. **It never holds** the name or the id of a
character, your account, the name or the address of a site or of your Home Assistant, or a key.

## Who can see what was sent

- **The site**, and so the people who run it. They can read everything that the site gets. When you link,
  you trust them with it. Like any web server, the site also learns the internet address of your PC and the
  times at which it sends.
- **Whoever runs the machines** that the site is on, or a service that stands in front of it. They can see
  what the site sees.
- **Other people on the site**, as far as the site shows them your characters. CCOmem has no say in that:
  look at the site's own pages.

## The choice about other players

The notice has one box, "Contribute to Known Players": to share what your characters see of other players with
the site's Known Players list. It is never ticked for you. **This version sends nothing about other players,
whatever you chose.** Your answer is only kept. You can change it under Settings.

## What stays on the PC, and where

| What | Where |
|---|---|
| the book: what the reader knows of your characters, and the ids of those that it is to leave out | `%ProgramData%\CCOmem\reader\`; only the system and administrators can open it |
| your choices: the site, the name of this PC for the site, how CCOmem starts, whether it tells you of a new character, your answer to the notice, and the address of your Home Assistant, without its key | `%LOCALAPPDATA%\CCOmem\settings.json` |
| the link: site, account name, the characters you allowed or refused and those that were found here. No secret is in it | `link.json` in the same folder |
| what came of the last batch, and the last ten batches | `last.json` and the folder `sent` there |
| the ids of characters that a site said to skip, once that link is gone. They stay so that only your yes brings such a character back | `skipped.json` there |
| Home Assistant's key, protected by Windows for your account, and what came of the last message | `ha.bin` and `ha-last.json` there |
| the log: times, the program's own words, and numbers. No names | `app.log` there |
| this PC's key | Windows' own key store, for your account |
| that CCOmem starts when you sign in, if you chose that | your own list of sign-in programs in Windows |
| whether other programs may read the game, for everybody who uses this PC | Windows' registry, `HKLM\SOFTWARE\CCOmem`; everybody can read it, and only administrators can change it |

**The page Log** in the CCOmem window is made from that log and from what the running program saw itself. So
names of characters can stand there. They are in the memory of the program only, and gone when it ends.

## Other people on the same PC

- **Other Windows accounts** get nothing of yours from the reader. An administrator of the PC can open any
  folder on it, the book's included.
- **Programs that run under your own Windows account** can ask the reader for the same lists that the app
  gets, and can use this PC's key while you are signed in to Windows. With "Let other programs read it", under
  Settings, you allow them to read your game's memory too, with the chat that it received. That is off at
  first. It counts for everybody who uses this PC, for each person with their own game windows.

## A character played on somebody else's PC

If you play on a PC where somebody else has CCOmem, under their Windows account, their program sees your
character and asks *them* whether to send it. If they say yes, it lands in *their* account on the site. If
they ticked "Send new characters without asking me", nobody is asked. Their Home Assistant, if they have set
one up, shows your character's name, level and silver in any case. The same holds the other way round. The
program cannot know whose a character is. Click "Do not send it" for one that is not yours.
