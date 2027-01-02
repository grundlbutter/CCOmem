# What CCOmem sends

Every byte that leaves your PC because of CCOmem: when, where to, and what is in it. What is read is in
[WHAT-IT-READS.md](WHAT-IT-READS.md). The exact contract with a site is [PROTOCOL.md](PROTOCOL.md).

**CCOmem reads the memory of another program: the game.** It is not made by, or connected with, the makers
of the game. The game's operators may not allow tools like it. Nothing in it hides from the game or from the
game's own protection, and nothing ever will. You use it at your own risk.

What was tried so far, and what was not, stands in the [README](../README.md) under "The state of the
project".

## 1. Nothing before three things happened

No data of your characters goes to a site before all three of these happened on this PC:

1. you agreed to the notice, for that site;
2. you linked this PC to your account there, and clicked "Yes" at the last question;
3. you said yes for the character in question. One that waits for your answer is not sent.

**How you say yes for a character.** When CCOmem finds a new one, the page Characters in its window asks:
"Send it" or "Do not send it". "See first what would be sent of ..." shows all of it before you answer. Later
you change your answer with the tick "Send this character" in the list on that page. In a console,
`ccomem characters` asks the same.

**"Send new characters without asking me"** is a box on that page. It is off until you tick it, and off again
after each new link. The tick is your yes to every character that CCOmem finds for the first time after it.
That can also be a friend's character that is played here under your Windows account. It is no yes to one that
waited already, that you refused, or that a site told this PC to leave out. After a new link, CCOmem first has
to know everybody who was there before. Until then it asks for each all the same.

**Linking itself** sends a few things to the site, and none of them is about your characters: the one-time
code, the public half of a new key, a name for the PC ("My PC" unless you change it, never the computer's own
name), the program's version, and a check value for the way back. Your own Home Assistant is separate:
section 7.

**You can stop it, and delete what was sent, yourself.** "Unlink this PC", in the CCOmem window under
Settings, or `ccomem unlink` in a console does this, in this order:

1. It takes the link away on this PC. From then on nothing more is sent to the site. An upload that left a
   moment before can still arrive.
2. It tells the site, unless the site ended the link itself. That can take up to a minute. If the site cannot
   be told, the window says so: then unlink the PC there as well, under My data, then Options.
3. It deletes this PC's key, whatever the site said, and the copies of what was sent. If CCOmem ends before
   the site could be told, the key stays until the next start, which tells the site and then deletes it.

Unlinking in your account on the site works from the next upload on: that one still leaves the PC, the site
refuses it without storing anything of it, and the program then stops. What the site already has stays there
until you delete it, which is in your own hands, in your account there: My data, then Options. More in
[PRIVACY.md](PRIVACY.md).

## 2. Where to, and how often

**To one site.** The program has one site in its settings. Before linking, it asks that site for the address
that uploads go to, its upload door. That address must be on the site's own host or on a name under it, and
it is shown to you before you link. It is kept with the link and not asked again. Batches go there and
nowhere else, over HTTPS, and only when Windows accepts the server's certificate. The program follows no
redirect. (One exception for people who build a site: a site on this PC itself may use plain `http`.)

**At most once a minute**, and only when something changed since the last batch that the site took. One more
batch goes after each start of the program, once a character that you allowed is in the game, even if it has
nothing new to say. If the site does not answer, the program waits 1, 2, 4, 8 and then 15 minutes between its
tries.

## 3. A whole batch

A batch is one upload. This is a complete one with made-up values: one character with one worn piece, one
item in the bag, silver, one warehouse with one item, and the two banks. The program sends it without the
line breaks and with the keys of each object in the order of the alphabet.

```json
{
  "format": 1,
  "made": 1900000060,
  "program": "0.2.0",
  "builds": {"serial": 2},
  "full": true,
  "characters": [
    {
      "uid": 1000001,
      "name": "Alpha",
      "level": 70,
      "seen": 1900000058,
      "sections": {
        "worn": {
          "ts": 1900000010,
          "pieces": [
            {"uid": 500001, "type": 111003, "plus": 3, "dura": 4100, "max_dura": 5200, "socket1": 255,
             "socket2": 0, "enchant": 12, "legendary": 0, "effect": 0},
            null, null, null, null, null, null, null
          ]
        },
        "bag": {
          "ts": 1900000020,
          "items": [
            {"uid": 500002, "type": 1088001, "plus": 0, "dura": 1, "max_dura": 1, "socket1": 0,
             "socket2": 0, "enchant": 0, "legendary": 0, "slot": 0}
          ]
        },
        "silver": {"ts": 1900000030, "amount": 250},
        "warehouse:1002": {
          "ts": 1900000040,
          "npc": 0,
          "capacity": 60,
          "listed": 1900000040,
          "items": [
            {"uid": 500003, "type": 1088000, "plus": 0, "dura": 1, "max_dura": 1, "socket1": 0,
             "socket2": 0, "enchant": 0, "legendary": 0, "slot": 0}
          ]
        },
        "warehouse_gold": {"ts": 1900000040, "amount": 3900},
        "treasure_bank": {
          "ts": 1900000050,
          "meteors": 12, "meteors_ts": 1900000050,
          "dragonballs": 3, "dragonballs_ts": 1900000050
        },
        "compose_bank": {
          "ts": 1900000055,
          "amounts": {
            "111": 4, "113": 0, "114": 0, "117": 0, "118": 0, "120": 0, "121": 0,
            "130": 0, "131": 0, "132": 0, "133": 0, "134": 0, "150": 0, "151": 0,
            "152": 0, "160": 0, "421": 0, "444": 0, "500": 0, "555": 0, "900": 1
          }
        }
      }
    }
  ]
}
```

All times are whole seconds since the start of 1970, in UTC.

| Field | What it is |
|---|---|
| `format` | the version of this form: 1 |
| `made` | when the batch was made, by this PC's clock |
| `program` | the version of CCOmem |
| `builds`, `serial` | the number of the table of game builds that the program was built with |
| `full` | whether the batch holds everything that the program knows of the characters you send |
| `characters` | the characters in this batch: only those that you allowed (section 1), and at most 64 |
| `uid` (of a character) | the character's id in the game |
| `name` | the character's name |
| `level` | its level |
| `seen` | when it was last read |
| `sections` | the lists that changed since the last batch the site took. One that did not change is left out |
| `worn`, `pieces` | the eight places: head, necklace, armor, right hand, left hand, ring, bottle, boots. `null`: nothing is worn there |
| `bag`, `items` | the items in the bag, at most 64 |
| `silver`, `amount` | the silver that the character carries |
| `warehouse:<map id>` | the warehouse on the map with that number. One for each warehouse you opened, with at most 200 `items` |
| `npc` | the id of the warehouse keeper. This version does not know it and always sends 0 |
| `capacity` | how many places the warehouse has, or `null` when the game did not say |
| `listed` | when the whole list of this warehouse was last seen |
| `warehouse_gold` | the gold in all of the character's warehouses together, as `amount` |
| `treasure_bank` | the bank keeper's counts |
| `meteors`, `meteors_ts` | how many Meteors, and when the bank said so. Both are `null` while that is not known |
| `dragonballs`, `dragonballs_ts` | the same for DragonBalls |
| `compose_bank`, `amounts` | the Compose Bank: a count for each of its 21 categories, by the game's number of the category |
| `ts` | the time of the section. For `worn`, `bag` and `silver`: when it last changed. For the others: when the game last said it |

An item has these fields. There are no item names: a site knows them from a table of its own.

| Field | What it is |
|---|---|
| `uid` (of an item) | the id of this one item |
| `type` | the number of the kind of item |
| `plus` | its plus |
| `dura`, `max_dura` | its durability now, and at most |
| `socket1`, `socket2` | its sockets: 0 for none, 255 for an empty one, else the number of the gem |
| `enchant` | its enchantment |
| `legendary` | the number of the legendary, 0 for none |
| `slot` | its place in the bag or in the warehouse, counted from 0 |
| `effect` | only for a worn piece: the number of its effect, 0 for none |

## 4. The five headers, and the signature

Each request to the upload door carries five lines beside the batch:

| Header | What it is | What it is for |
|---|---|---|
| `X-CCOmem-Key` | the id of this PC's key: a hash of its public half | says which linked PC sends |
| `X-CCOmem-Time` | the time of the request | an old request cannot be used again later |
| `X-CCOmem-Number` | a number that only rises | the same request cannot be used twice |
| `X-CCOmem-Body` | the hash of the batch | the batch was not changed on the way |
| `X-CCOmem-Sig` | the signature over all of these, and over the address | only this PC's key can have made it |

The key is made at linking, by Windows' own key store, for your Windows account. It is marked so that
Windows does not hand out its private half, and CCOmem never asks for that. The site gets the public half
only.

The signature proves that the request comes from a PC that you linked. It does not prove that the data is
true: whoever controls a PC can send made-up data into their own account.

Beside these, a request says what any web request says: the host, the length and the kind of the content,
and the name of the program (`CCOmem/0.2.0`). It carries no cookie.

## 5. What is never in a batch

- The name or the password of your game account.
- Chat, or anything else that somebody wrote.
- Other players. This version sends nothing about them, whatever you chose. "Contribute to Known Players" is a
  box in the notice and under Settings, never ticked for you: to share what your characters see of other
  players with the site's Known Players list. Your answer is only kept.
- The name of your computer or of your Windows account.
- A character that you did not allow (section 1), or that the site said to skip.

**What a site learns anyway**, as every web server does: the internet address that your PC sends from, and
the time of each request. From those times it can tell roughly when you play.

## 6. What a site can tell the program

An answer of the site can make the program send **less**: skip a character, wait longer, stop. It can also
ask for a full batch, which holds only what you allowed anyway, and say that a newer version exists. The page
Status then says so, and nothing is downloaded.

The reader on your PC deletes what it keeps of a skipped character (`WHAT-IT-READS.md`). So a site can have
the program skip only characters that were in the batch it is answering. Other ids in an answer are ignored.

No answer can make the program send a character that you did not allow, or anything about other players.
None can change the address it sends to, make it open an address, run something, or delete its key. The
rules are in [PROTOCOL.md](PROTOCOL.md), section 6.

**See for yourself**, in the CCOmem window:

- Page Characters, "See first what would be sent of ..." below a new character: everything that would be sent
  of it after your yes. Nothing of it is sent then.
- Page Status, "See it" beside the last upload: what was sent last. Only line breaks and blanks are added.

Or in a console: `ccomem preview` prints the next batch, exactly as it would be sent, and sends nothing. The
time in `made` is that of the preview. `ccomem sent` lists the last ten batches that were sent, and
`ccomem sent <number>` prints one. They lie in `%LOCALAPPDATA%\CCOmem\sent\` until you unlink.

## 7. Home Assistant

This is a choice of its own and needs no link to a site. You set it up in the CCOmem window, on the page Home
Assistant, with the address that you use at home and the key of Home Assistant's "Classic Conquer"
integration. "Connect" sends a test message without any of your data, and CCOmem keeps the address and the key
only when that one was taken. From then on, while CCOmem runs, also without its window, it sends one kind of
message to that address, and to no other:

- five totals: the silver of all your characters, the gold of all your warehouses, the Meteors and the
  DragonBalls in the bank, and how many of your characters are online;
- for each character that the reader knows, at most 64: its name, its level, its silver, and whether it is
  online. **This includes characters that you never allowed for a site.** One that a site told this PC to
  leave out is not among them, for the reader keeps nothing of it;
- the name and the version of the program, the time, and whether the app is running.

This is a complete message, about the character of section 3 while it is in the game. It is sent without the
line breaks too.

```json
{
  "format": 1,
  "app": {"name": "CCOmem", "version": "0.2.0"},
  "sent": 1900000060,
  "running": true,
  "widgets": [
    {"id": "silver", "name": "Total Silver", "value": 250, "unit": "silver"},
    {"id": "warehouse_gold", "name": "Warehouse Gold", "value": 3900, "unit": "gold"},
    {"id": "meteors", "name": "Meteors (banked)", "value": 12},
    {"id": "dragonballs", "name": "DragonBalls (banked)", "value": 3},
    {"id": "characters_online", "name": "Characters online", "value": 1}
  ],
  "characters": [
    {"name": "Alpha", "online": true, "level": 70, "silver": 250}
  ]
}
```

| Field | What it is |
|---|---|
| `format` | the version of this form: 1 |
| `app`, `version` | the program: its `name` and its version |
| `sent` | when the message was made, by this PC's clock |
| `running` | whether the app is running. `false` only in the last message |
| `widgets` | the five totals |
| `id`, `value`, `unit` | of a total: which one it is, the number (`null` while it is not known), and for two of them what is counted |
| `silver` | as a total: the silver of all characters. Of a character: what it carries |
| `warehouse_gold` | the gold in the warehouses of all characters |
| `meteors`, `dragonballs` | how many of each all characters have in the bank |
| `characters_online` | how many characters are in the game now |
| `characters` | each character that the reader knows, at most 64 |
| `name` | the name of the character. Of a total: the words that Home Assistant shows |
| `online` | whether it is in the game now |
| `level` | its level |

It goes out after a change, not more often than every 30 seconds, and at least every 5 minutes. When the app
ends, it sends one last message that says so. "Send a test message" sends one without any of your data.

An address inside your own network may start with `http://`. **Then the message and the integration's key
travel over that network without encryption.** For any other address the program insists on `https://`. The
program does not know which network the PC is in. On a PC that you take along to another network, the message
and the key go to whatever answers at that address there. For such a PC use an `https://` address, or click
"Turn off" before you leave. The page says so too while the address is not encrypted. The key is kept on this
PC in `ha.bin`, protected by Windows for your Windows account.

"Turn off" ends all of this, and removes the address and the key from the PC. Unlinking from a site does not.
In a console the same is done with `ccomem ha setup`, `ccomem ha test` and `ccomem ha off`.
