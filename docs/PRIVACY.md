# Privacy: your data and what happens with it

For the player. What CCOmem reads, what leaves your PC, who can see it then, and how you delete it. Every
detail is in [WHAT-IT-READS.md](WHAT-IT-READS.md) and [WHAT-IT-SENDS.md](WHAT-IT-SENDS.md).

**CCOmem reads the memory of another program: the game.** It is not made by, or connected with, the makers
of the game. The game's operators may not allow tools like it. Nothing in it hides from the game or from the
game's own protection, and nothing ever will. You use it at your own risk. Version 0.1 is not released.

## Your right to delete, and how

Your data stays yours. You need nobody's help for any of this, and you can do it at any time.

- **On the site:** sign in to your account there, open My data, then Options.
  - *One character:* the site deletes it and stores nothing more of it. When this PC next sends something of
    that character, the site's answer tells the program to leave it out. From then on
    it is sent and stored again only after two things: you choose "Take again" on the site, and you say yes at
    this PC (`ccomem characters`). If you choose "Take again" before this PC has had that answer, your yes
    from before still counts here, and the character is sent and stored again without a new one.
  - *Everything:* the site deletes all that it holds about your characters, forgets your choices there, and
    unlinks all PCs of your account. To use the site again, you link the PC anew.
- **Stop the sending at once:** `ccomem unlink`, at the PC. It also deletes this PC's key and its copies of
  what it sent. What the site already has stays there until you delete it there.
- **Unlink on the site:** the PC is not told. It learns it from the answer to its next upload, so one more
  upload can leave the PC. The site refuses it without storing anything of it, and the program then sends
  nothing more there. The key, of no use at that site any more, and the copies of what was sent stay on the PC
  until you run `ccomem unlink` there or link it again.
- **Home Assistant** goes on after unlinking. `ccomem ha off` stops it. What your Home Assistant has kept,
  you delete there.
- **Removing CCOmem** (`ccomem uninstall`) removes the programs, the reader's service and the reader's own
  files, with what it knew of every character on this PC. Tick the box "Also unlink this PC and remove my
  own CCOmem files and key" to have those removed as well; without the tick they stay. What a site holds
  stays in any case. So do the CCOmem files of other Windows accounts on the PC.

These are the promises of a site that keeps to the notice CCOmem shows you. The program cannot check what a
site does with its copies. That is a matter of trust in the people who run it.

## What is read

Your own characters, in the game that runs under your Windows account: id, name, level, equipment, bag,
silver, warehouses and bank counts, and the map a character stands on. To get the warehouses and the banks,
the reader goes through the messages that the game received. Chat and other players are among them. Those
are skipped, not kept and not sent.

The game is read only while a program of yours asks. **CCOmem's own app is such a program:** while it runs,
also in the background, your game is read whenever it runs.

## What leaves the PC, and when

- **To a site: nothing** until you agreed to the notice for that site, linked this PC to your account there,
  and said yes for a character. After that, the lists of that character go there at most once a minute while
  something changes. `ccomem preview` shows what would go; `ccomem sent` shows what went.
- **To your own Home Assistant: nothing** until you set it up. Then it gets the names, levels and silver of
  all your characters, who is online, and your totals. In your own network this may travel without
  encryption.
- **Nowhere else.** CCOmem has no usage statistics, reports no errors to anybody, and does not look for
  updates by itself. If one of its programs crashes, Windows itself may send a report to Microsoft when the
  PC's settings say so. Each program asks Windows to leave its working memory (the heap) out of such a report.

## Who can see what was sent

- **The site**, and so the people who run it. They can read everything that the site gets. When you link,
  you trust them with it. Like any web server, the site also learns the internet address of your PC and the
  times at which it sends.
- **Whoever runs the machines** that the site is on, or a service that stands in front of it. They can see
  what the site sees.
- **Other people on the site**, as far as the site shows them your characters. CCOmem has no say in that:
  look at the site's own pages.

## The choice about other players

The notice has one box: to share what your characters see of other players with the site's Known Players
list. It is never ticked for you. **Version 0.1 sends nothing about other players, whatever you chose.**
Your answer is only kept. `ccomem consent` shows it again and lets you change it.

## What stays on the PC, and where

| What | Where |
|---|---|
| the book: what the reader knows of your characters | `%ProgramData%\CCOmem\reader\`; only the system and administrators can open it |
| your choices and the site's address | `%LOCALAPPDATA%\CCOmem\settings.json` |
| the link: site, account name, the characters you allowed or refused. No secret is in it | `link.json` in the same folder |
| what came of the last batch, and the last ten batches | `last.json` and the folder `sent` there |
| the ids of characters that a site said to skip, once that link is gone. They stay so that only your yes brings such a character back | `skipped.json` there |
| Home Assistant's key, protected by Windows for your account, and what came of the last message | `ha.bin` and `ha-last.json` there |
| a log of event words and numbers, without names | `app.log` there |
| this PC's key | Windows' own key store, for your account |

## Other people on the same PC

- **Other Windows accounts** get nothing of yours from the reader. An administrator of the PC can open any
  folder on it, the book's included.
- **Programs that run under your own Windows account** can ask the reader for the same lists that the app
  gets, and can use this PC's key while you are signed in to Windows. If an administrator switched raw
  access on, they can also read your game's memory, with the chat it received.

## A character played on somebody else's PC

If you play on a PC where somebody else has CCOmem, under their Windows account, their program sees your
character and asks *them* whether to send it. If they say yes, it lands in *their* account on the site. The
same holds the other way round. The program cannot know whose a character is. Say never for one that is not
yours.
