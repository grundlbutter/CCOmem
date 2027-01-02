# CCOmem: the local API, version 1

How a program on the same PC asks the reader (`ccomem-reader.exe`) for data. CCOmem's own app uses the data
pipe, exactly as it stands here, and nothing more. There is no port and no token: the channel is a Windows
named pipe, and Windows tells the reader who is calling.

## 1. The two pipes

| Pipe | Exists | Gives |
|---|---|---|
| `\\.\pipe\ccomem-data` | while the reader runs | decoded data of the caller's own game clients |
| `\\.\pipe\ccomem-raw` | while the reader runs, and only if the person lets other programs read the game (section 4) | reads of the caller's own game clients' memory |

Both can be opened by the programs of everybody who is signed in at this PC, at its screen or over a remote
desktop. Callers from other machines are refused, and so are programs that Windows trusts less than usual (an
integrity level below medium). Each pipe has 32 connections, shared by all Windows accounts of the PC. A
caller that finds them all taken gets the answer `busy` and is hung up.

**Every caller counts as a program that asks**, on either pipe and whether it belongs to CCOmem or not. While
its connection is open, and for up to 60 seconds after its last one is closed, the reader keeps the caller's
game clients open and reads them. So for such a program the game is read also when CCOmem's own app was ended,
or when nobody agreed to its notice. Close your connection when you need nothing more.

**If neither pipe is there**, no reader runs. Everybody who is signed in may start its service,
`CCOmemReader`. One that does not start with Windows ends by itself 30 seconds after the last connection was
closed, or 60 seconds after its start when none came. A reader that was installed without a service is started
by CCOmem's app, with an administrator's permission each time, and ends in the same way.

**Opening one (client).** Open with exactly the rights to read data, write data, read attributes and read the
descriptor, plus "synchronize" (0x00100000 | 0x00020000 | 0x0001 | 0x0002 | 0x0080); a request for "generic
write" is refused, because it contains the right to create a pipe instance, which only the reader has. Ask for
identification-level impersonation only (`SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION`), so the other end
can learn who you are and nothing more. Then **check the other end**, on either pipe and before you send
anything. First, that a pipe of this PC was opened: a program can change, for the sign-in session it runs in,
what the start of the path `\\.\pipe\` leads to. `GetNamedPipeServerProcessId` must name a process, and the
opened object's own name in the kernel (`NtQueryObject`, information class 1) must be
`\Device\NamedPipe\ccomem-data` (or `...\ccomem-raw`), whatever the case of its letters. Then ask the open
pipe for its owner (`GetSecurityInfo`, a kernel object, owner information). It must be LocalSystem
(`S-1-5-18`) or the group Administrators (`S-1-5-32-544`). Windows lets no program without administrator
rights make a pipe with such an owner, so a stranger who took the name first is recognised. If the owner is
anybody else, close and say so: another program answered in the reader's place. (Asking for the server's
program file does not work here: Windows does not tell it to an ordinary program when the reader runs as a
service. A reader in its test way belongs to the plain account; there, tests compare the program file.) These
checks keep nobody from the data: any program of the same Windows account can ask the reader itself.

**Who is served (reader).** For each connection the reader asks Windows for the caller's process, session and
user. A caller gets the game clients that run as the same user in the same session, and that user's book. It
gets nothing of anybody else, also when it has administrator rights, and nothing it sends can change that.

## 2. Framing

Request: a 4-byte length (little-endian, at most 4096), then that many bytes of ASCII text: an operation word
and its arguments, separated by single spaces. No line ending.

Answer: a 4-byte length (little-endian, at most 8 MiB), then one kind byte, then the rest:

- `J` then JSON (UTF-8);
- `B` then bytes (raw pipe only).

One answer per request, in order. A connection may carry any number of requests; one that sends nothing for
5 minutes is closed, and so is one that does not take an answer within 10 seconds. A request the reader
cannot read closes the connection after one answer.

An error is always `J` with `{"ok": false, "err": "<word>", "msg": "<plain words>"}`:
`bad-request`, `unknown-op`, `not-allowed`, `gone` (the game client is no longer there), `unreadable`
(Windows refused the read), `too-large`, `busy`.

## 3. The data pipe

    info
      -> {"ok": true, "api": 1, "program": "<version>", "builds": {"serial": <n>}, "raw": <bool>, "rev": <n>,
          "game_clients": {"seen": <n>, "read": <n>, "no_character": <n>, "unknown_build": <n>,
                           "unreadable": <n>, "stopped": <n>, "refused": <n>, "elevated": <n>,
                           "listening": <n>, "own_message": [<pid>, ...]}}
         raw: whether this reader serves the raw pipe (section 4).
         rev rises whenever the caller's book or list of game clients changed. Ask for `book` again only then.
         game_clients: counts of the caller's own game clients, explained below.

    clients
      -> {"ok": true, "clients": [{"pid": <n>, "build": "<name>" | null, "known": <bool>,
                                    "image": [<stamp>, <size>] | null, "character": <uid> | null}]}
         known false: a game build the program has no numbers for; nothing is read from its records. A client
         that was opened and not looked at yet is shown the same way for a moment.
         image: the time stamp and the size in the header of the client's program image, by which a build is
         told. null: not read yet. A reader for tests (section 6) never reads it.

    book
      -> {"ok": true, "rev": <n>, "builds": {"serial": <n>}, "online": [<uid>, ...],
          "characters": [ ... ]}
         characters: each exactly as PROTOCOL.md section 5 gives a character (uid, name, level, seen,
         sections). online: the characters whose game client runs now. A skipped character is not in it.

    skip <uid>      -> {"ok": true}     the reader drops that character and keeps nothing of it from now on
    unskip <uid>    -> {"ok": true}     it is kept again from the next look

For `skip` and `unskip`, `<uid>` is a whole number from 1 to 4294967295. The reader keeps at most 1024 skipped
ids for each Windows account; one more gets `too-large`. If it cannot write the list, the answer is `busy`.

The members of `game_clients`:

| Member | What it counts |
|---|---|
| `seen` | the caller's game clients that run: same Windows account, same session |
| `read` | those whose character is read |
| `no_character` | those of a known build in which no character is in the game world |
| `unknown_build` | those of a build that the program has no numbers for |
| `unreadable` | those whose memory made no sense at the last look |
| `stopped` | those that showed one character and got the messages of another. Nothing more is taken from such a client until its character changes |
| `refused` | those that Windows did not let the reader open |
| `elevated` | those of the opened ones that run with administrator rights. They are counted above as well |
| `listening` | those of the `read` ones whose receive buffer was found, so that their messages are read too |
| `own_message` | not a count: the process ids of the clients that got a message which the game sends only about a client's own character, for the character that the client shows |

## 4. The raw pipe

This pipe is there only while the person lets other programs read the game. That is off until they allow it:
in CCOmem, page Settings, "Let other programs read it", or with `ccomem raw on`. Either way setup asks them
once more, and Windows asks for an administrator's permission. It counts for the whole PC. A caller gets its
own game clients only (section 1), but of them everything in their memory, with received chat and other
players. CCOmem's notice says nothing of what your program keeps or sends: tell the person yourself.

**Whether it is allowed**, a program finds out in two ways:

- `info` on the data pipe says `"raw": true` if the reader that runs now serves this pipe.
- Without a reader: the number `RawApi` (a `REG_DWORD`) in `HKEY_LOCAL_MACHINE\SOFTWARE\CCOmem`. 1 means that
  it is allowed. No such number, or any other, means that it is not. Every account of the PC can read it, and
  only administrators can change it. A 32-bit program has to open the 64-bit registry (`KEY_WOW64_64KEY`).

The reader looks at that number only when it starts. So after a change setup starts a service that runs anew,
which ends every connection to both pipes: connect again. A reader without a service goes on as it began until
it ends. If reading is not allowed, tell the person where they can allow it.

Addresses are hexadecimal without a prefix; lengths and counts are decimal.

    procs
      -> J {"ok": true, "procs": [{"pid": <n>, "build": "<name>" | null}]}

    where <pid>
      -> J {"ok": true, "build": "<name>" | null, "hero": "<addr>" | null, "ring": "<addr>" | null,
            "ring_size": <n> | null}
         what the reader already found in this game client, so a local tool needs no search of its own.
         hero: the address of the own character's record. ring: the address where the receive buffer
         starts, and ring_size its length in bytes. null: not found. An address here is text, hexadecimal
         without a prefix as elsewhere. build null: a build that the program has no numbers for. The other
         requests of this pipe work for such a client too.

    regions <pid>
      -> J {"ok": true, "regions": [[<base>, <size>, <protection>, <type>], ...]}      numbers as Windows gives them

    read <pid> <addr> <len>                         len at most 65536
      -> B <the bytes>                               all of them, or an error: never a part

    read_many <pid> <n> <addr> <len> [<addr> <len> ...]      n at most 64, lengths together at most 1 MiB
      -> B then, for each range in order: a 4-byte length (little-endian; 0xFFFFFFFF: could not be read)
           and that many bytes

`<pid>` must be one of the caller's own game clients as `procs` lists them; any other number is `not-allowed`,
whatever process it names.

## 5. What this API does not do

It does not write to the game, start or stop it, or send input. It does not serve another user's data. It has
no operation that takes a file path, runs a program or changes a setting. All that a request changes is which
of the caller's own characters the reader leaves out (`skip`). No program can let itself read the game through
it: that takes the person, and an administrator's permission.

## 6. A reader for tests

A program that uses this API can be tested without the game, without administrator rights and without the
installed reader. The reader has a way to run for that:

    ccomem-reader.exe console --stand-in <process id> --data <folder> [--raw] [--keep <seconds>]

- It reads the one process with that id. Its program file must be named `ImConquer.exe`: a stand-in for the
  game, such as the one in `tools/fakegame`.
- `--data` names the folder where it keeps its book.
- `--raw` makes the raw pipe as well.
- `--keep` says for how many seconds, 1 to 60, a client is kept open after the last connection. Without it,
  60.
- It refuses to run with administrator rights, and ends when its standard input closes.

It prints the names of its pipes, one on a line: `data pipe: ccomem-data-test-<n>` and, with `--raw`,
`raw pipe: ccomem-raw-test-<n>`, where `<n>` is its own process id. It cannot take the names of section 1. Its
pipes belong to the plain account that started it, not to administrators, so the check of the owner in
section 1 fails there: a test compares the program file of the process that serves the pipe instead.

**How the reader ends**, in each of its ways to run:

| Exit status | What it means |
|---|---|
| 0 | it ended as it should |
| 1 | it failed, or it was started with words that it does not know |
| 2 | it was told to run as a service, and Windows did not start it as one |
| 3 | it refused: its rights, its folder or its data folder are not as they must be |
| 4 | the name of a pipe is taken: by another reader, or by any other program that made a pipe of that name first |

`console --stand-in` ends with 0 or 1 only: every failure is 1, a refusal because of administrator rights too.
