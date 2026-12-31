# CCOmem and a site: the protocol, version 1

How the program on a person's PC links to their account on a site and sends their own characters' data there.
The same text is kept in the program's repository and in the site's; neither side may differ from it.

The parties: **the program** (CCOmem, on a person's PC), **the site** (the pages a signed-in person uses in a
browser) and **the upload door** (a second address of the same service, which only the program talks to).

## 0. The rules that everything else follows

1. Nothing is sent before the person has linked this PC, and nothing after they unlinked it.
2. The program proves who it is with a key that never leaves the PC. The service keeps only the public half.
3. The account an upload belongs to is the account that approved the key. No field in an upload names an account.
4. **The service can tell the program to send less. Only the person, at the PC, can make it send more.**
   Every instruction in an answer narrows. Anything that widens needs a yes given in the program on that PC:
   a character is sent for the first time, a character the person deleted is sent again, sightings of other
   players are sent.
5. The program never downloads or runs code, and never opens an address that an answer names.
6. Everything is JSON in UTF-8 over HTTPS. Whole numbers only, at most 2^53 - 1. Times are Unix seconds.
   Binary values are base64url without padding.

## 1. Addresses

The program has ONE setting, `site` (an `https://` address; the public release has one built in).
Before linking it reads `GET <site>/.well-known/ccomem.json`:

    {"format": 1, "name": "<what the site calls itself, at most 40 characters>", "upload": "https://<upload door>"}

`upload` must be `https`, must have no path, query or user part, and is shown to the person before they link.
It is kept with the link and not asked again. The program sends uploads nowhere else.

## 2. The key of a PC

ECDSA on the curve P-256, made and kept by Windows' own key store, marked as not exportable.

- **public key**: the 65 bytes `04 || X || Y`.
- **key id**: base64url of SHA-256 of those 65 bytes (43 characters). It is how the service names this PC.
- **signature**: 64 bytes `r || s` over SHA-256 of the signed text.

## 3. Linking

1. The person chooses "Link this PC". A program that is linked refuses: it must be unlinked first.
   The program makes a new key, a `state` (16 random bytes), a
   `path` (16 random bytes) and listens on `127.0.0.1` on a port Windows picks, for 5 minutes at most.
2. It opens the person's browser at

       <site>/link#v=1&key=<key id>&state=<state>&port=<port>&path=<path>&name=<label of the PC>

   Everything after `#` stays in the browser: the site's server never sees `state`, `port` or `path`.
   The program shows a **check code**: the first 6 characters, in Crockford base32, of
   SHA-256 of the text `ccomem-check\n<key id>\n<state>`.
3. The page (the person must be signed in; if not, they sign in first and come back) shows the account's name, the
   PC's label and the same check code, worked out in the page. The person compares the code and chooses Link.
4. The page asks the site, same origin: `POST /api/link/approve` with `{"key": "<key id>", "name": "<label>"}` and
   gets `{"code": "<16 characters, Crockford base32>", "expires_in": 300}`. A code works once, for this key only.
5. The page sends the tab to `http://127.0.0.1:<port>/cb/<path>?code=<code>&state=<state>` and also shows the code
   as text: "If the program does not react, copy this code into it."
6. The listener accepts ONE request: `GET`, that exact path, `Host` exactly `127.0.0.1:<port>`,
   `Sec-Fetch-Mode: navigate`, `Sec-Fetch-Dest: document`, and a `state` equal to its own. It answers with a fixed
   page ("Done, you can close this tab") and closes. Anything else gets 404; after 20 of those the attempt ends.
   A code typed or pasted into the program is treated the same from here on.
7. The program redeems the code at the upload door with a signed request (section 4):
   `POST /v1/link` with `{"format": 1, "code": "...", "public_key": "<65 bytes>", "name": "<label>", "program": "<version>"}`.
   The door checks that the code is waiting, that SHA-256 of `public_key` is the key id the person approved, and
   the signature. Answer: `{"ok": true, "state": "waiting", "account": "<the account's name>"}`.
8. The program asks: "This PC is now linked to the account <name> at <site name>. Is that your account?"
   Yes: `POST /v1/link/confirm` with `{}`; the answer is the first set of standing instructions (section 6).
   No, or no answer within 10 minutes: `POST /v1/link/undo` with `{}`, the key is deleted on both sides.
   **Nothing but these requests is sent before that yes.** Then it asks which of the characters it knows may be
   sent (section 5).
9. Unlinking from the PC: `POST /v1/unlink` with `{}`. The service forgets the key. What was sent stays in the
   account until the person deletes it there; the program says so.

A code is useless without the private key it was approved for, so a code read off a screen links nothing.
A browser on another device may be used: open the address from step 2 there and type the shown code into the
program. The check code and the question in step 8 are what guard that way.

## 4. A signed request

Every request to the upload door carries five headers:

    X-CCOmem-Key:    <key id>
    X-CCOmem-Time:   <Unix seconds>
    X-CCOmem-Number: <a whole number that only rises for this key>
    X-CCOmem-Body:   <base64url of SHA-256 of the body; of nothing, for an empty body>
    X-CCOmem-Sig:    <base64url of the 64-byte signature>

The signed text is these eight lines, each ended by one line feed:

    ccomem-1
    <METHOD>
    <host of the upload door as in the address, lower case, with :port only if not 443>
    <path>
    <key id>
    <time>
    <number>
    <body hash>

- **number**: the program uses the larger of "last number + 1" and "the clock in milliseconds", and saves it before
  it sends. It never takes a number from an answer.
- The door checks, in this order, and reads no body before step 7:
  1 the path and method exist; 2 `Content-Length` is there and within the limit; 3 the five headers have the right
  form; 4 the key is known and may use this path; 5 the time is within 300 s of the door's clock; 6 the signature;
  7 the number is above the last one of this key (taken in one step); 8 the body's hash; 9 the body's form.
- Every refusal closes the connection.

## 5. A batch

`POST /v1/batch`, `Content-Type: application/json`, at most 512 KiB, at most one per 55 s for a key.
Sent only when something changed since the last batch the door accepted, and once when the program starts
reading a game client after its own start (which may hold no section at all).

**Which characters.** A character is in a batch only if the person has allowed it on this PC. The program asks
once for each character it meets ("Send <name> to the account <account>? Yes / Never") and sends nothing of it
before a yes. A character on the skip list (section 6) is never sent, allowed or not.

    {"format": 1,
     "made": <time>,
     "program": "<version>",
     "builds": {"serial": <serial of the build-data file in use>},
     "full": <true when every section the program knows is in it>,
     "characters": [
       {"uid": <the character's id>, "name": "<name>", "level": <level>, "seen": <time last read>,
        "sections": { ... }}
     ]}

A **section** is always whole: sending it twice is sending it once. Sections that did not change are left out.
The service keeps, for each character and section, the one with the newest `ts`; an older one changes nothing.

| section | content |
|---|---|
| `worn` | `{"ts", "pieces": [8 places: null or an item]}` in the order head, necklace, armor, right hand, left hand, ring, bottle, boots |
| `bag` | `{"ts", "items": [item with "slot", ...]}`, at most 64 |
| `silver` | `{"ts", "amount"}` |
| `warehouse:<map id>` | `{"ts", "npc", "capacity", "listed": <time the whole list was last seen, 0 never>, "items": [item with "slot", ...]}`, at most 200 items |
| `warehouse_gold` | `{"ts", "amount"}` |
| `treasure_bank` | `{"ts", "meteors", "meteors_ts", "dragonballs", "dragonballs_ts"}` (a count is null while unknown) |
| `compose_bank` | `{"ts", "amounts": {"<category>": <count>, ...}}`, the 21 categories |

An **item**: `{"uid", "type", "plus", "dura", "max_dura", "socket1", "socket2", "enchant", "legendary"}` and, for a
worn piece, `"effect"`. `legendary` is the legendary id, 0 for none. No names: the site knows item names from its
own table.

Limits: 64 characters, a name of at most 32 characters, no key that is not named here (the door refuses the
batch and names the key, never its content).

## 6. Answers and standing instructions

A good answer to `confirm` and `batch`:

    {"ok": true, "linked": true, "interval": 60, "skip": [<character ids>], "players": false,
     "resend": "<token>", "program": {"min": "<version>", "latest": "<version>"}, "builds": {"serial": <n>}}

| instruction | what the program does |
|---|---|
| `linked: false` | stops sending and says so. It keeps the key until the person links again or removes it. |
| `interval` | waits at least that many seconds between batches (never less than 60, whatever the answer says) |
| `skip` | never sends these characters again. The door names only characters that were in the batch it is answering. The program REMEMBERS every id it was ever told to skip; an id leaves that list only by the person's yes on the PC. |
| `players: false` | sends no sightings of other players (section 8). `true` only allows it: the person must also have said yes on this PC. |
| `resend` | when the token differs from the last one seen: the next batch is `full` |
| `program` | shows a notice when `latest` is newer; stops sending and says why when its own version is below `min` |
| `builds.serial` | when higher than its own: fetches the build-data file (section 7) |

Refusals are `{"ok": false, "error": "<word>"}` with one of:

| status | error | the program |
|---|---|---|
| 400 | `bad-request` (+ `"field"`) | logs the field's name, does not send that batch again |
| 401 | `clock` (+ `"now"`) | corrects its time by the difference and tries once more |
| 401 | `signature`, `unknown-key` | stops sending, says "this PC is no longer linked" |
| 403 | `not-confirmed` | finishes or undoes the link |
| 409 | `number` | tries once with a fresh number; if refused again, says the link is out of step and must be made again |
| 413 | `too-large` | sends the batch in parts |
| 429 | `slow-down` (+ `"retry_after"`) | waits that long |
| 503 | `try-later` | waits 1, 2, 4, 8, then 15 minutes |

Answers are not signed. Rule 4 is why that is enough: a false answer can only make the program send less.

## 7. The build-data file

`GET <upload>/v1/builds.json` and `GET <upload>/v1/builds.json.sig`, no headers needed. The file holds the
places in the game's memory for each game build. The program uses a fetched file only if the signature of the
project's build-data key (public half built into the program) fits the exact bytes, its `purpose` and `format`
are right, its `serial` is higher than the one in use, and every value is within its bounds. A file that fails
any of these changes nothing. On a game build the file does not know, the program reads nothing from memory
and says so. A program built without a build-data key never fetches the file and uses only the one it was
built with.

## 8. Sightings of other players (Known Players)

Only with two yeses: the account's choice on the site (`players: true` in the answers) and the person's yes on
this PC. Then a batch may also hold `"sightings": {"format": 1, "rows": [...]}`. The rows are not part of
version 1 as it stands: a door of this version always answers `players: false`, so no program sends them.
The program leaves its own characters out; the service leaves out every character of the same account as well.

## 9. What the program keeps about a link

`link.json` in the person's own folder: the site, the upload door, the key's name in the key store, the key id,
the account's name as answered, the last number, the last `resend` token, the skip list, the characters the
person allowed or refused, and their yes or no to sightings. No secret is in it.
