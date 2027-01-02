//! A stand-in for the game, for tests.
//!
//! The reader's tests must not need the real game and must never read it. They start this
//! small program instead, under the game's file name, and read its memory.
//!
//! It does what a test tells it on its standard input. One line is one command, and it
//! answers each command with one line:
//!
//! ```text
//! alloc <bytes>                 makes a block that can be read and written; answers its address
//! place <offset> <bytes>        makes such a block that far from its own program image
//! write <address> <bytes>       puts bytes into blocks it made
//! protect <address> none|read   makes the block at that address unreadable, or read-only
//! refuse <rights>               makes Windows refuse these rights to whoever opens it from now on
//! image                         answers the address of its own program image
//! header <stamp> <size>         makes that image's header say this time stamp and size of image
//! quit                          ends it
//! ```
//!
//! `place` is for what a game keeps inside its program image: a test finds it by its distance
//! from the image's start. The offset is a multiple of 10000. `header` is for the reader that is
//! installed: it knows a build of the game by these two numbers. Only the copy in memory changes.
//!
//! An address, an offset, the rights, the bytes to write and the numbers of the header are
//! hexadecimal without a prefix. A count of bytes is decimal. An answer is the address asked for,
//! or `ok`, or `err` and one word.
//!
//! It does nothing else. It opens no file and has no network code. It ends when its
//! standard input closes, so it cannot outlive the test that started it.
//!
//! This folder is not a crate. Cargo tells a crate's tests where that crate's own programs
//! are, and nothing about the programs of other crates. So a crate whose tests need the
//! stand-in builds this file as one of its own programs, with a `[[bin]]` entry in its
//! manifest. It gives the program a name of its own, because two programs of one workspace
//! cannot have the same name, and it needs `windows-sys` with the features this file uses.
//! `driver.rs`, next to this file, is the test's side of the conversation.

#![deny(unsafe_op_in_unsafe_fn, clippy::undocumented_unsafe_blocks)]

use std::io::{self, BufRead, Write};

/// A block is made of whole pages of this size.
const PAGE: usize = 4096;

/// A block starts at a multiple of this.
const START: usize = 0x1_0000;

/// No test needs a block larger than this.
const MAX_BLOCK: usize = 64 << 20;

fn main() {
    let mut blocks = Blocks::default();
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let command = Command::parse(&line);
        let answer = match &command {
            Some(command) => blocks.run(command),
            None => Err("bad-command"),
        };
        let written = match answer {
            Ok(Answer::Done) => writeln!(out, "ok"),
            Ok(Answer::Address(address)) => writeln!(out, "{address:x}"),
            Err(word) => writeln!(out, "err {word}"),
        };
        if written.is_err() || out.flush().is_err() || command == Some(Command::Quit) {
            break;
        }
    }
}

/// One line of the standard input, understood.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    Alloc(usize),
    Place(usize, usize),
    Write(usize, Vec<u8>),
    Protect(usize, Protect),
    Refuse(u32),
    Image,
    Header(u32, u32),
    Quit,
}

/// What may be done with the bytes of a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Protect {
    None,
    Read,
    ReadWrite,
}

/// What a command answers when it worked.
#[derive(Debug, PartialEq, Eq)]
enum Answer {
    Done,
    Address(usize),
}

impl Command {
    /// Words are separated by single spaces. Anything that is not exactly a command is `None`.
    fn parse(line: &str) -> Option<Command> {
        let mut words = line.split(' ');
        let command = match (words.next()?, words.next(), words.next()) {
            ("alloc", Some(bytes), None) => Command::Alloc(bytes.parse().ok()?),
            ("place", Some(offset), Some(bytes)) => {
                Command::Place(hex(offset)?, bytes.parse().ok()?)
            }
            ("write", Some(address), Some(bytes)) => Command::Write(hex(address)?, unhex(bytes)?),
            ("protect", Some(address), Some("none")) => {
                Command::Protect(hex(address)?, Protect::None)
            }
            ("protect", Some(address), Some("read")) => {
                Command::Protect(hex(address)?, Protect::Read)
            }
            ("refuse", Some(rights), None) => Command::Refuse(hex32(rights)?),
            ("image", None, None) => Command::Image,
            ("header", Some(stamp), Some(size)) => Command::Header(hex32(stamp)?, hex32(size)?),
            ("quit", None, None) => Command::Quit,
            _ => return None,
        };
        words.next().is_none().then_some(command)
    }
}

/// A hexadecimal number without a prefix.
fn hex(word: &str) -> Option<usize> {
    usize::from_str_radix(word, 16).ok()
}

/// The same, for a number of 32 bits.
fn hex32(word: &str) -> Option<u32> {
    u32::from_str_radix(word, 16).ok()
}

/// Bytes written as two hexadecimal digits each.
fn unhex(word: &str) -> Option<Vec<u8>> {
    if word.is_empty() {
        return None;
    }
    let digit = |character: u8| char::from(character).to_digit(16).map(|value| value as u8);
    word.as_bytes()
        .chunks(2)
        .map(|pair| match pair {
            [high, low] => Some(digit(*high)? << 4 | digit(*low)?),
            _ => None,
        })
        .collect()
}

/// A block this program allocated. Blocks are never freed.
#[derive(Debug)]
struct Block {
    base: usize,
    size: usize,
    protect: Protect,
}

/// Every block this program allocated, in the order they were made. Only `alloc` adds one.
#[derive(Debug, Default)]
struct Blocks(Vec<Block>);

impl Blocks {
    fn run(&mut self, command: &Command) -> Result<Answer, &'static str> {
        match command {
            Command::Alloc(bytes) => self.alloc(*bytes),
            Command::Place(offset, bytes) => self.place(*offset, *bytes),
            Command::Write(address, bytes) => self.write(*address, bytes),
            Command::Protect(address, protect) => self.protect(*address, *protect),
            Command::Refuse(rights) => os::refuse(*rights).map(|()| Answer::Done),
            Command::Image => Ok(Answer::Address(os::image())),
            Command::Header(stamp, size) => os::header(*stamp, *size).map(|()| Answer::Done),
            Command::Quit => Ok(Answer::Done),
        }
    }

    fn alloc(&mut self, bytes: usize) -> Result<Answer, &'static str> {
        let size = block_size(bytes)?;
        // Right after the block before it when Windows allows, so that a test can ask for
        // two blocks that touch. Windows allows it when that address is free and a place
        // where a block may start (a multiple of 64 KiB).
        let after_last = self.0.last().map_or(0, |last| last.base + last.size);
        let base = os::alloc(after_last, size)
            .or_else(|| os::alloc(0, size))
            .ok_or("windows")?;
        Ok(self.keep(base, size))
    }

    /// A block at exactly this distance from the program image. Windows refuses it when
    /// something lies there already.
    fn place(&mut self, offset: usize, bytes: usize) -> Result<Answer, &'static str> {
        let size = block_size(bytes)?;
        let at = os::image().checked_add(offset).ok_or("bad-address")?;
        if !offset.is_multiple_of(START) {
            return Err("bad-address");
        }
        let base = os::alloc(at, size).ok_or("windows")?;
        Ok(self.keep(base, size))
    }

    fn keep(&mut self, base: usize, size: usize) -> Answer {
        self.0.push(Block {
            base,
            size,
            protect: Protect::ReadWrite,
        });
        Answer::Address(base)
    }

    fn write(&self, address: usize, bytes: &[u8]) -> Result<Answer, &'static str> {
        if !self.can_write(address, bytes.len()) {
            return Err("bad-address");
        }
        // SAFETY: every byte of the range lies in blocks that this program allocated, that
        // can still be written and that are never freed, and no Rust value refers to them.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), address as *mut u8, bytes.len()) };
        Ok(Answer::Done)
    }

    fn protect(&mut self, address: usize, protect: Protect) -> Result<Answer, &'static str> {
        let block = self
            .0
            .iter_mut()
            .find(|block| block.base == address)
            .ok_or("bad-address")?;
        if !os::protect(block, protect) {
            return Err("windows");
        }
        block.protect = protect;
        Ok(Answer::Done)
    }

    /// Whether the range starts in a block and every byte of it lies in blocks that can
    /// still be written. It may run from one block into the next when the two touch.
    fn can_write(&self, address: usize, len: usize) -> bool {
        let Some(end) = address.checked_add(len) else {
            return false;
        };
        let mut at = address;
        loop {
            let holds = |block: &&Block| block.base <= at && at - block.base < block.size;
            match self.0.iter().find(holds) {
                Some(block) if block.protect == Protect::ReadWrite => {
                    at = block.base + block.size;
                }
                _ => return false,
            }
            if end <= at {
                return true;
            }
        }
    }
}

/// The size of a block that holds so many bytes: whole pages.
fn block_size(bytes: usize) -> Result<usize, &'static str> {
    match bytes {
        1..=MAX_BLOCK => Ok(bytes.div_ceil(PAGE) * PAGE),
        _ => Err("bad-size"),
    }
}

/// The Windows calls of the stand-in. Each acts on this program itself and on nothing else.
mod os {
    use super::{Block, Protect};
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{LocalFree, ERROR_SUCCESS};
    use windows_sys::Win32::Security::Authorization::{
        GetSecurityInfo, SetEntriesInAclW, SetSecurityInfo, DENY_ACCESS, EXPLICIT_ACCESS_W,
        NO_MULTIPLE_TRUSTEE, SE_KERNEL_OBJECT, TRUSTEE_IS_SID, TRUSTEE_IS_WELL_KNOWN_GROUP,
        TRUSTEE_W,
    };
    use windows_sys::Win32::Security::{
        CreateWellKnownSid, WinWorldSid, ACL, DACL_SECURITY_INFORMATION, NO_INHERITANCE,
        PSECURITY_DESCRIPTOR, SECURITY_MAX_SID_SIZE,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Memory::{
        VirtualAlloc, VirtualProtect, MEM_COMMIT, MEM_RESERVE, PAGE_NOACCESS, PAGE_READONLY,
        PAGE_READWRITE,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    /// A new block of whole pages that can be read and written, at `at` (0: where Windows
    /// likes). `None` when Windows refuses, as it does when the address is not free.
    pub fn alloc(at: usize, size: usize) -> Option<usize> {
        // SAFETY: the call is given no memory of this program. `at` only says where the new
        // block should go, and Windows refuses an address that is in use.
        let block = unsafe {
            VirtualAlloc(
                at as *const c_void,
                size,
                MEM_RESERVE | MEM_COMMIT,
                PAGE_READWRITE,
            )
        };
        (!block.is_null()).then_some(block as usize)
    }

    /// Changes what may be done with the bytes of a whole block.
    pub fn protect(block: &Block, protect: Protect) -> bool {
        let protect = match protect {
            Protect::None => PAGE_NOACCESS,
            Protect::Read => PAGE_READONLY,
            Protect::ReadWrite => PAGE_READWRITE,
        };
        let mut before = 0;
        // SAFETY: the range is one whole block from `alloc`, which is never freed, and no
        // Rust value refers to its bytes. `before` is a place for the old setting.
        unsafe {
            VirtualProtect(
                block.base as *const c_void,
                block.size,
                protect,
                &mut before,
            ) != 0
        }
    }

    /// The address where this program's own image starts.
    pub fn image() -> usize {
        // SAFETY: a null name asks for the program itself; no memory is passed in.
        unsafe { GetModuleHandleW(null()) as usize }
    }

    /// Writes the time stamp and the size of image into the header of this program's own image.
    /// Nothing in this program reads them again, and its file stays as it is.
    pub fn header(stamp: u32, size: u32) -> Result<(), &'static str> {
        /// The header lies in the first page of an image.
        const FIRST_PAGE: usize = 0x1000;
        let image = image() as *mut u8;
        // SAFETY: every image starts with a page that can be read, and the number at 0x3C says
        // where in it the header proper starts.
        let start = unsafe { image.add(0x3C).cast::<u32>().read_unaligned() } as usize;
        if start >= FIRST_PAGE - 0x54 {
            return Err("windows");
        }
        let mut before = 0;
        // SAFETY: the range is the first page of this program's own image, and `before` is a
        // place for the old setting. No Rust value refers to that page.
        let opened =
            unsafe { VirtualProtect(image.cast(), FIRST_PAGE, PAGE_READWRITE, &mut before) };
        if opened == 0 {
            return Err("windows");
        }
        // SAFETY: both places lie in that page, which can be written now.
        unsafe {
            image.add(start + 0x08).cast::<u32>().write_unaligned(stamp);
            image.add(start + 0x50).cast::<u32>().write_unaligned(size);
        }
        let mut writable = 0;
        // SAFETY: the same range, and it gets back what it had.
        let closed = unsafe { VirtualProtect(image.cast(), FIRST_PAGE, before, &mut writable) };
        if closed == 0 {
            return Err("windows");
        }
        Ok(())
    }

    /// Adds to this program's own access list: nobody is given these rights on it from now
    /// on. A handle that is already open keeps what it has, and Windows still lets in a
    /// program that has the right to debug programs switched on.
    pub fn refuse(rights: u32) -> Result<(), &'static str> {
        let mut everyone = [0u32; SECURITY_MAX_SID_SIZE as usize / 4];
        let mut everyone_size = SECURITY_MAX_SID_SIZE;
        // SAFETY: `everyone` is as large as any security identifier and aligned for one,
        // and `everyone_size` says how many bytes it has.
        let made = unsafe {
            CreateWellKnownSid(
                WinWorldSid,
                null_mut(),
                everyone.as_mut_ptr().cast(),
                &mut everyone_size,
            )
        };
        if made == 0 {
            return Err("windows");
        }

        let mut list: *mut ACL = null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: the handle is this program itself. Windows writes two pointers into the
        // two places given, and `descriptor` then owns the memory both point into.
        let got = unsafe {
            GetSecurityInfo(
                GetCurrentProcess(),
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                &mut list,
                null_mut(),
                &mut descriptor,
            )
        };
        if got != ERROR_SUCCESS {
            return Err("windows");
        }
        let _descriptor = Local(descriptor);

        let entry = EXPLICIT_ACCESS_W {
            grfAccessPermissions: rights,
            grfAccessMode: DENY_ACCESS,
            grfInheritance: NO_INHERITANCE,
            Trustee: TRUSTEE_W {
                pMultipleTrustee: null_mut(),
                MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                TrusteeForm: TRUSTEE_IS_SID,
                TrusteeType: TRUSTEE_IS_WELL_KNOWN_GROUP,
                ptstrName: everyone.as_mut_ptr().cast(),
            },
        };
        let mut longer: *mut ACL = null_mut();
        // SAFETY: there is one entry, as the count says. It points at `everyone`, and `list`
        // points into the descriptor; both live until the end of this function.
        let added = unsafe { SetEntriesInAclW(1, &entry, list, &mut longer) };
        if added != ERROR_SUCCESS {
            return Err("windows");
        }
        let longer = Local(longer.cast());

        // SAFETY: the handle is this program itself, and `longer` holds the list that
        // Windows just made, which lives until the end of this function.
        let set = unsafe {
            SetSecurityInfo(
                GetCurrentProcess(),
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                longer.0.cast(),
                null(),
            )
        };
        if set == ERROR_SUCCESS {
            Ok(())
        } else {
            Err("windows")
        }
    }

    /// Memory that Windows allocated for this program, freed when the value goes away.
    struct Local(*mut c_void);

    impl Drop for Local {
        fn drop(&mut self) {
            // SAFETY: Windows gave this pointer out to be freed with this call, and this
            // value alone holds it, so it is freed once. Where that fails, nothing is left
            // to do about it here.
            unsafe { LocalFree(self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(base: usize, size: usize, protect: Protect) -> Block {
        Block {
            base,
            size,
            protect,
        }
    }

    #[test]
    fn a_line_is_a_command() {
        assert_eq!(Command::parse("alloc 4096"), Some(Command::Alloc(4096)));
        assert_eq!(
            Command::parse("place c90000 4096"),
            Some(Command::Place(0xc90000, 4096))
        );
        assert_eq!(
            Command::parse("write 1f000 00ff7A"),
            Some(Command::Write(0x1f000, vec![0x00, 0xff, 0x7a]))
        );
        assert_eq!(
            Command::parse("protect 1f000 none"),
            Some(Command::Protect(0x1f000, Protect::None))
        );
        assert_eq!(
            Command::parse("protect 1f000 read"),
            Some(Command::Protect(0x1f000, Protect::Read))
        );
        assert_eq!(Command::parse("refuse 400"), Some(Command::Refuse(0x400)));
        assert_eq!(Command::parse("image"), Some(Command::Image));
        assert_eq!(
            Command::parse("header 6b28bc6d 28cc000"),
            Some(Command::Header(0x6b28_bc6d, 0x28c_c000))
        );
        assert_eq!(Command::parse("quit"), Some(Command::Quit));
    }

    #[test]
    fn anything_else_is_not_a_command() {
        for line in [
            "",
            "alloc",
            "alloc x",
            "alloc 1 2",
            "alloc  1",
            "ALLOC 1",
            "place c90000",
            "place c90000 x",
            "write 1f000",
            "write 1f000 ",
            "write 1f000 abc",
            "write 1f000 zz",
            "write 1f000 00 00",
            "protect 1f000",
            "protect 1f000 write",
            "refuse",
            "refuse 100000000",
            "image 1",
            "header",
            "header 1",
            "header 1 100000000",
            "header 1 2 3",
            "quit now",
            " quit",
            "free 1f000",
        ] {
            assert_eq!(Command::parse(line), None, "{line:?}");
        }
    }

    #[test]
    fn a_write_must_lie_in_writable_blocks() {
        let blocks = Blocks(vec![
            block(0x10000, 0x10000, Protect::ReadWrite),
            block(0x20000, 0x1000, Protect::ReadWrite),
            block(0x40000, 0x1000, Protect::Read),
            block(0x50000, 0x1000, Protect::None),
        ]);
        assert!(blocks.can_write(0x10000, 0x10000));
        assert!(blocks.can_write(0x1ffff, 1));
        assert!(blocks.can_write(0x10000, 0));
        assert!(!blocks.can_write(0x30000, 0));
        // From one block into the next, where the two touch.
        assert!(blocks.can_write(0x1fff0, 0x20));
        assert!(blocks.can_write(0x10000, 0x11000));
        // Past the end of a block, before its start, and between blocks.
        assert!(!blocks.can_write(0x20000, 0x1001));
        assert!(!blocks.can_write(0xffff, 2));
        assert!(!blocks.can_write(0x30000, 1));
        // Blocks that can no longer be written.
        assert!(!blocks.can_write(0x40000, 1));
        assert!(!blocks.can_write(0x50000, 1));
        // A range that would run past the end of all addresses.
        assert!(!blocks.can_write(usize::MAX, 2));
    }

    #[test]
    fn an_empty_or_huge_block_is_refused() {
        let mut blocks = Blocks::default();
        assert_eq!(blocks.alloc(0), Err("bad-size"));
        assert_eq!(blocks.alloc(MAX_BLOCK + 1), Err("bad-size"));
        assert_eq!(blocks.place(START, 0), Err("bad-size"));
        assert_eq!(blocks.place(START + PAGE, 1), Err("bad-address"));
        assert_eq!(blocks.place(usize::MAX, 1), Err("bad-address"));
        assert!(blocks.0.is_empty());
    }
}
