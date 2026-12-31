# CCOmem: the local API, version 1

How a program on the same PC asks the reader (`ccomem-reader.exe`) for data. The app (`ccomem.exe`) uses
exactly this and nothing more. There is no port and no token: the channel is a Windows named pipe, and Windows
tells the reader who is calling.

## 1. The two pipes

| Pipe | Exists | Gives |
|---|---|---|
| `\\.\pipe\ccomem-data` | while the reader runs | decoded data of the caller's own game clients |
| `\\.\pipe\ccomem-raw` | only after an administrator ran `ccomem raw on` | reads of the caller's own game clients' memory |

Both refuse callers from other machines. Up to 32 connections each.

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
user. A caller sees game clients that run in the same session as the same user, and that user's book. Nothing
a caller sends can change that.

## 2. Framing

Request: a 4-byte length (little-endian, at most 4096), then that many bytes of ASCII text: an operation word
and its arguments, separated by single spaces. No line ending.

Answer: a 4-byte length (little-endian, at most 8 MiB), then one kind byte, then the rest:

- `J` then JSON (UTF-8);
- `B` then bytes (raw pipe only).

One answer per request, in order. A connection may carry any number of requests; one that sends nothing for
5 minutes is closed. A request the reader cannot read closes the connection after one answer.

An error is always `J` with `{"ok": false, "err": "<word>", "msg": "<plain words>"}`:
`bad-request`, `unknown-op`, `not-allowed`, `gone` (the game client is no longer there), `unreadable`
(Windows refused the read), `too-large`, `busy`.

## 3. The data pipe

    info
      -> {"ok": true, "api": 1, "program": "0.1.0", "builds": {"serial": <n>}, "raw": <bool>, "rev": <n>}
         rev rises whenever the caller's book or list of game clients changed. Ask for `book` again only then.
         info also counts: the game clients seen; those read; those of an unknown build (`unknown_build`);
         those "not read: refused" (Windows did not let the reader open them); how many of the read clients
         run with administrator rights; and, for each client that is read, whether a message 1017 with an
         own-only attribute for its own id was seen. `DESIGN.md` section 3 says what each of these is.

    clients
      -> {"ok": true, "clients": [{"pid": <n>, "build": "<name>" | null, "known": <bool>,
                                    "character": <uid> | null}]}
         known false: a game build the program has no numbers for; nothing is read from its records.

    book
      -> {"ok": true, "rev": <n>, "builds": {"serial": <n>}, "online": [<uid>, ...],
          "characters": [ ... ]}
         characters: each exactly as PROTOCOL.md section 5 gives a character (uid, name, level, seen,
         sections). online: the characters whose game client runs now. A skipped character is not in it.

    skip <uid>      -> {"ok": true}     the reader drops that character and keeps nothing of it from now on
    unskip <uid>    -> {"ok": true}     it is kept again from the next look

## 4. The raw pipe

Addresses are hexadecimal without a prefix; lengths and counts are decimal.

    procs
      -> J {"ok": true, "procs": [{"pid": <n>, "build": "<name>" | null}]}

    where <pid>
      -> J {"ok": true, "build": "<name>", "hero": "<addr>" | null, "ring": "<addr>" | null,
            "ring_size": <n> | null}
         what the reader already found in this game client, so a local tool needs no search of its own.
         hero: the address of the own character's record. ring: the address where the receive buffer
         starts, and ring_size its length in bytes. null: not found. An address here is text, hexadecimal
         without a prefix as elsewhere.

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
no operation that takes a file path, runs a program or changes a setting. Switching raw access on is not an
operation: it is a step an administrator takes at the PC.
