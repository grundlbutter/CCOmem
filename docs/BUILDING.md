# Building CCOmem yourself

How to build CCOmem from the source in this repository, and how to run its checks. Written for somebody who
has never built a Rust program. (Rust is the programming language that CCOmem is written in.)

No release exists yet. The commands below build and test what is in the repository today: all the parts that
[DESIGN.md](DESIGN.md) names. They were run with the one toolchain that this page names, and with no other.

## 1. What you need

- **Windows 10 or 11, 64-bit.**
- **A copy of this repository** on your PC, fetched with `git clone`. One that was unpacked from a zip file
  does for everything on this page but the script of section 4.1, which asks Git for the commit it builds.
- **A terminal** opened in the repository's folder, the one that holds `Cargo.toml`. PowerShell and the
  Command Prompt both do, and `cd` with the folder's path takes either of them there. Do not start the
  terminal "as administrator" (section 3 says why).
- **rustup**, the Rust project's own installer. It fetches toolchains and keeps them up to date. A toolchain
  is what turns Rust source into programs: the compiler, the build tool `cargo`, and the libraries that every
  Rust program is built with.
- **The toolchain `stable-x86_64-pc-windows-gnu`.** `stable` is the Rust project's current stable release.
  `x86_64-pc-windows` means 64-bit Windows on an Intel or AMD processor. The last word is the kind, and Rust
  for Windows comes in two kinds. The `msvc` kind needs the linker and the libraries of Microsoft's Visual
  Studio, which you would have to install as well. (A linker puts the compiled pieces together into one
  program file.) The `gnu` kind brings a linker of its own. This project names the `gnu` kind because it
  builds without Visual Studio: rustup is all that you install. If your PC has another MinGW, a set of build
  tools with a linker of the same name, it is not used: `.cargo/config.toml` sees to that.
- **A connection to the internet for the first build.** Cargo fetches the dependencies (section 5) once and
  keeps them on your PC.

Two commands install it all, in two terminals. The first installs rustup:

    winget install --id Rustlang.Rustup --exact

`winget` is Windows' own package manager, a tool that fetches programs and installs them: it is part of
Windows 11 and of current versions of Windows 10. Here it fetches the Rust project's installer and runs it,
without asking you anything. The installer also fetches a toolchain of the `msvc` kind and makes it the
default one. This project does not use it: every command on this page names its own toolchain. If your PC
does not have `winget`, or you would rather not use it, the Rust project's website offers the same installer
as a file, `rustup-init.exe`. That one asks questions. If it says that Visual Studio's build tools are
missing, go on without them.

**Now close the terminal and open a new one** in the repository's folder. The old one does not find the new
programs. The second command fetches the toolchain that this project names, with the two tools that the
checks of section 2 use, `rustfmt` and `clippy`:

    rustup toolchain install stable-x86_64-pc-windows-gnu --component rustfmt,clippy

To see that it worked:

    cargo +stable-x86_64-pc-windows-gnu --version

It prints one line: the word `cargo` and a version number.

## 2. The three checks

Run them in the repository's folder. Each one ends without an error when all is well. The word
`+stable-x86_64-pc-windows-gnu` after `cargo` picks the toolchain for that one command, whatever else is
installed.

    cargo +stable-x86_64-pc-windows-gnu fmt --all -- --check

**The layout.** The source is laid out exactly the way `rustfmt`, the Rust project's formatter, lays it out.
The check changes no file, and prints nothing when all is well. It proves nothing about what the code does:
only that the code is laid out the same everywhere, so that a change shows up as a change.

    cargo +stable-x86_64-pc-windows-gnu clippy --workspace --all-targets -- -D warnings

**No warnings.** Every crate of the workspace compiles, together with its tests and examples, and neither the
compiler nor Clippy has a warning: `-D warnings` turns every warning into an error. (A crate is one library or
program of the repository, and the workspace is all of them together. Clippy is the Rust project's linter: a
tool that looks for common mistakes.) A crate can ask for more in its first lines, and this check holds that
too. `core`, for example, allows no `unsafe` code at all: code for which the compiler does not check that
memory is used correctly. When all is well, the last line starts with `Finished`. The check does not prove
that the code does the right thing.

    cargo +stable-x86_64-pc-windows-gnu test --workspace --locked

**The tests.** Every test of every crate passes on your PC: each group of tests ends with a line that starts
with `test result: ok`. `--locked` makes Cargo use exactly the versions of the dependencies that `Cargo.lock`
names, and stop if that file would have to change. The tests prove what they test, and they test against
stand-ins, not against the game (section 3). Some look at the built files themselves: that the reader and
the setup program import no network library, and hold no path of the PC they were built on, and that all the
programs ask Windows to leave their memory out of its error reports. For that, the tests build the programs
once more the way a release is built, so the first run takes some minutes longer.
What no test can prove: that the places in the game's memory, which are compiled in for each game build, are
right. No test starts the game.

The repository's CI file, `.github/workflows/ci.yml`, runs the same three checks with the same toolchain. A
second job beside them builds what a release holds and installs it on a machine that is thrown away afterwards
(section 4.2). (CI: checks that the service which hosts a repository runs by itself when the code changes.)

## 3. What the tests do not need

- **No game.** The tests do not read the real game. They start a stand-in game of their own: a small program
  of this repository (`tools/fakegame`) that holds in its memory what a test tells it to hold. A test copies
  it into a new folder under your temporary folder, starts it there under the game's file name
  (`ImConquer.exe`), reads it, and removes it again. So while the tests run, Windows lists processes with the
  game's name: they are the stand-in.
- **No administrator rights.** Run the tests as your ordinary Windows user, in a terminal that was not started
  "as administrator". The way the reader runs for tests needs no administrator rights and refuses to start
  with them ([DESIGN.md](DESIGN.md), section 2).
- **No network**, once Cargo has fetched the dependencies. Where a test needs a web server, it starts one of
  its own on a loopback address of the PC (`127.0.0.1`): an address that only programs on the same PC can
  reach. No test talks to a site, to a Home Assistant or to another machine.
- **No place on your screen.** The tests of the windows open real ones and press their buttons, on a desktop
  of their own that Windows shows on no screen (`crates/win-ui/src/desk.rs`). You see nothing of them, and the
  window you work in keeps the keyboard. Nothing goes beside the clock, and what you have copied stays: the
  test of copying has a clipboard of its own.

**Run the tests while your PC is not locked.** While it is, Windows gives the clipboard to nobody. The test of
copying then tries nothing, and passes all the same.

The repository also holds small programs for tests, and for trying a part by hand. **None of them reads a
running game**, and none is part of what gets installed:

| Program | What it does |
|---|---|
| `crates/app/examples/pages.rs` | draws every page of the window as a picture (see below) |
| `crates/core/examples/bookdump.rs` | makes a book from lines of text and prints it |
| `crates/core/examples/buildsdump.rs` | prints the table of numbers per game build |
| `crates/core/examples/clientdump.rs` | makes one look at a game client whose memory is typed in or piped in |
| `crates/core/examples/framedump.rs` | shows the runs of messages that the search finds in bytes given as text |
| `crates/core/examples/kindsdump.rs` | shows what the reader makes of messages given as text |
| `crates/core/examples/pbdump.rs` | shows how one message given as text is taken apart |
| `crates/reader/examples/standin.rs` | starts a stand-in game with made-up data, to try the reader with |
| `crates/win-ui/examples/notice.rs` | shows the notice in a window on your screen; it keeps nothing and sends nothing |
| `crates/win-ui/examples/pictures.rs` | draws the notice and a few made-up pages as pictures |
| `tools/fakegame` | the stand-in game, and the part of a test that steers it |
| `tools/pipeclient` | the part of a test that asks a pipe |

**To see a page of the window** that you changed, you need not install anything. Name a folder that is there:

    cargo +stable-x86_64-pc-windows-gnu run -p ccomem-app --example pages -- <folder>

It writes pictures of every page, in one state after the other, with names and numbers that are made up. They
are files that end with `.bmp`: the usual window, a small one (`-small`) and one with large letters
(`-large-letters`). `run -p ccomem-win-ui --example pictures -- <folder>` does the same for the notice.
Nothing of it comes onto the screen.

Two things that the tests do, and that you may want to know before you run them:

- **If the real game is running at the same time.** Tests ask Windows for the list of processes with the
  game's file name, and the real game is in that list too. They open only the stand-ins that they started
  themselves.
- **Test keys and folders.** Tests of the app's Windows code make keys in the key store of your Windows user,
  under names that start with `ccomem-test-`, and delete them again. The folders that tests make under your
  temporary folder have names that start with `ccomem-` or `CCOmem-test-`, and are removed again too. A run
  that is cut off can leave one of these behind.

## 4. Building the programs

    cargo +stable-x86_64-pc-windows-gnu build --release --workspace

The files land in `target\release`, inside the repository's folder. Three programs of CCOmem come out of
this step: `ccomem-reader.exe`, `ccomem.exe` and `ccomemw.exe` ([DESIGN.md](DESIGN.md), section 2). Other
files in that folder belong to the build or to the tests, the stand-in game among them. They are no part of
what gets installed.

The fourth file, the setup program `ccomem-setup.exe`, carries those three inside itself. The command above
builds one that carries nothing, and such a setup program cannot install. To build one with the three
programs in it, use the script.

Started without a word, `ccomem-setup.exe` opens its window and installs, after your yes and Windows'
question for permission. What it does with administrator rights is tried at every change on a machine that is
thrown away afterwards (section 4.2). What has been tried on a PC that somebody uses, and what has not, stands
in the [README](../README.md) under "The state of the project".

### 4.1 Everything that a release holds, with one command

    powershell -NoProfile -ExecutionPolicy Bypass -File tools\build-release.ps1

The script needs Git, a folder that `git clone` made (a copy unpacked from a zip file will not do), the
toolchain of section 1 and the Windows PowerShell that is part of Windows 10 and 11.
`-ExecutionPolicy Bypass` lets this one PowerShell run a script, and changes no setting of the PC. The script
installs nothing and publishes nothing. Of the programs that it builds it starts only the finished setup
program, with the word `payload`. What it does:

1. It stops if the work folder has changes that no commit holds. With `-AllowDirty` it goes on, and the setup
   program is then named `ccomem-setup-dirty.exe`. It also stops if a settings file of cargo outside the
   repository has a part that can change what is built, and it takes such variables away for its own time.
2. It runs the three checks of section 2. `-SkipChecks` leaves them out.
3. It builds the three programs in `target\release-build`, which it empties first, and puts them alone into
   `target\release-carried`.
4. It builds the setup program from that folder. (The variable `CCOMEM_PAYLOAD` names the folder while setup
   is built. The setup program itself reads no such variable.)
5. It writes `ccomem-setup.exe` and `SHA256SUMS.txt` into `target\release-out`. The second file holds the
   SHA-256 of the setup program and of each program that it carries.
6. It asks the finished setup program what it carries, and stops if that is not what it has just built.
7. It prints those sums, and the commit that the files were built from.

If a step fails, the script says so and ends with the status 1. `ccomem-setup.exe payload` prints what a setup
program carries, with the sums, and changes nothing.

The files are not signed. A sum shows that a file is the one that the list was made for. It does not show who
made the file, or that the file does no harm.

### 4.2 A draft of a release

No release exists yet. `.github/workflows/release.yml` is there for the first one. It runs only when a person
with write access to the repository starts it and types the version, which must be the one in `Cargo.toml`. It
has two jobs. The first runs the script and may write nothing to the repository, because a build also runs
the build scripts of the dependencies. The second takes the two files, compares the setup program with
`SHA256SUMS.txt`, and makes a draft with them. It has no copy of the repository and builds nothing. A draft
is not public. A person looks at it, and publishes it by hand or deletes it. The two files also stay with the
run for one day, and there anybody who is signed in to GitHub may be able to fetch them.

**Nobody has run the workflow for a release yet.** The other one, `.github/workflows/ci.yml`, runs the checks
of section 2 for every change. GitHub's machines run them with administrator rights, and some tests check less
there: what they want to see happens only without such rights. So a good run on GitHub does not replace one on
your own PC.

Its second job builds what a release holds and installs it for real, with `tools\try-setup\try-setup.ps1`. An
ordinary Windows account of that machine then plays the stand-in game, and the installed reader reads it as a
Windows service. The job also lets other programs read the game and takes that back, installs again in the
other ways, also while CCOmem runs, and removes everything. Then it does as a person does: it installs through
setup's windows, opens CCOmem from the last of them and from the Start menu, reads each page of its window,
closes that with the X, ends CCOmem with `ccomem stop` and with "Quit CCOmem", and removes it with the button
under "Settings". What it saw stands in the notes of the run. The script makes Windows accounts and leaves
them there, so it refuses to start anywhere but on a machine of GitHub's that is thrown away afterwards. What
it cannot try: Windows' question for permission, which those machines do not ask; the icon beside the clock;
a link to a site; and the real game.

### 4.3 Development builds, and what a hash says

The app can also be built with the cargo feature `stand-in` (a switch that is set when a program is built).
That is for tests and development, and never used for a release. Such a build says DEVELOPMENT BUILD in its
first line, in `status` and under "Settings", and refuses to run with administrator rights
([DESIGN.md](DESIGN.md), section 2). It has tests of its own. GitHub's checks do not run them, for the
programs have administrator rights there. Run them yourself after a change to the app:

    cargo +stable-x86_64-pc-windows-gnu test -p ccomem-app --all-targets --features stand-in --locked

**Do not expect two builds to give the same bytes.** The hash of a file that you built says nothing about a
file that somebody else built, and a difference between the two proves nothing either way.

## 5. The dependencies

A dependency is a crate from outside this repository. Cargo fetches it from the Rust project's public
registry. This project names four:

| Crate | What it is for | Who uses it |
|---|---|---|
| `windows-sys` 0.60 | the declarations of Windows' own functions, so that Rust code can call them | the four crates that hold the Windows calls (`win-read`, `win-user`, `win-ui`, `win-setup`), the stand-in game, and some tests |
| `serde_json` | reads and writes JSON, the text form of the settings and of everything the protocol sends | the app and the setup program, and the libraries `ha`, `notice`, `ports` and `settings`; not the reader |
| `httparse` | takes an HTTP message apart | the app only |
| `embed-manifest` | puts a manifest into a program file (a manifest: a short text inside a program file that tells Windows how to start it) | used while the programs are built |

The reader is built from the project's own `core` and `win-read` and from `windows-sys`, and nothing else.
`core` has no dependencies.

A dependency can ask for crates of its own: `windows-sys` and `serde_json` do. `Cargo.lock` names every crate
with its exact version and a checksum of its source, and Cargo refuses a download that does not match. It also
names crates that are not built on your PC: they are for other kinds of PC, or for an option that this project
does not switch on. To see what the repository asks for today, and who asks for whom:

    cargo +stable-x86_64-pc-windows-gnu tree --workspace

**The rule about `windows-sys` 0.60.** Before a crate is added, `cargo tree` must show no `windows-sys` above
0.60 and no crate named `windows-link`: they do not build with the toolchain of section 1. That is why
`Cargo.lock` keeps `windows-targets`, a crate that `windows-sys` asks for, at version 0.53.2: its later
versions ask for `windows-link`. Tests in the Windows crates read `Cargo.lock` and fail when it lists
`windows-link`, a `windows-sys` above 0.60, or crates from more than one registry.
