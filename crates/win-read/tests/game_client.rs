//! Finding, opening and reading a game client. The client is always the stand-in game that
//! the test started itself, chosen by its process id: the real game may be running too.

mod common;

use ccomem_win_read::{
    clients, GameProcess, OpenError, ReadError, WinError, ACCESS_LIMITED_QUERY_AND_READ,
    ACCESS_QUERY_AND_READ, GAME_CLIENT, MAX_READ,
};
use common::{
    beside, debug_is_on, game, may_debug_programs, named, own_session, own_user, pattern, Protect,
    NO_SUCH_PID, RIGHT_TO_ASK, RIGHT_TO_READ,
};
use std::thread::sleep;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// The numbers Windows gives for a region that is in use, for a private one, for what may be
// done with its bytes, and for "access denied".
const MEM_COMMIT: u32 = 0x1000;
const MEM_PRIVATE: u32 = 0x2_0000;
const MEM_IMAGE: u32 = 0x100_0000;
const PAGE_NOACCESS: u32 = 0x01;
const PAGE_READONLY: u32 = 0x02;
const PAGE_READWRITE: u32 = 0x04;
const ERROR_ACCESS_DENIED: u32 = 5;

const KIB: usize = 1024;

fn listed(pid: u32) -> bool {
    clients().unwrap().iter().any(|found| found.pid == pid)
}

#[test]
fn finds_and_opens_the_stand_in() {
    let game = game();
    assert!(listed(game.pid()));
    let process = GameProcess::open(game.pid()).unwrap();
    assert_eq!(process.pid(), game.pid());
    assert_eq!(process.access(), ACCESS_QUERY_AND_READ);
    assert!(process.alive());
}

#[test]
fn the_file_name_is_matched_in_any_case() {
    let game = named("imconquer.EXE");
    assert!(listed(game.pid()));
    let process = GameProcess::open(game.pid()).unwrap();
    assert_eq!(process.pid(), game.pid());
}

#[test]
fn another_name_is_not_a_game_client() {
    // The whole file name counts: neither a longer name that ends like the game's nor one
    // that starts like it is a game client.
    for name in ["NotImConquer.exe", "ImConquer.exe.exe", "ImConquer"] {
        let other = named(name);
        assert!(!listed(other.pid()), "{name}");
        assert_eq!(
            GameProcess::open(other.pid()).unwrap_err(),
            OpenError::NotAGameClient,
            "{name}"
        );
    }
}

#[test]
fn the_image_is_the_file_that_was_started() {
    let game = game();
    let process = GameProcess::open(game.pid()).unwrap();
    let image = process.image().unwrap();
    assert_eq!(image.file_name().unwrap(), GAME_CLIENT);
    assert!(image.is_absolute());
    assert_eq!(
        image.canonicalize().unwrap(),
        game.path().canonicalize().unwrap()
    );
}

#[test]
fn reads_back_a_few_bytes() {
    let mut game = game();
    let block = game.alloc(4096);
    let bytes = pattern(16, 1);
    game.write(block + 100, &bytes);
    let process = GameProcess::open(game.pid()).unwrap();
    assert_eq!(process.read(block + 100, 16).unwrap(), bytes);
    assert_eq!(process.read(block + 101, 1).unwrap(), bytes[1..2]);
    // What was never written is zero, and the last byte of the block can be read.
    assert_eq!(process.read(block + 4095, 1).unwrap(), [0]);
    let mut buf = [0xAA; 16];
    process.read_into(block + 100, &mut buf).unwrap();
    assert_eq!(buf[..], bytes[..]);
    // A later write is seen by a later read.
    game.write(block + 100, &[7, 8, 9]);
    assert_eq!(process.read(block + 100, 4).unwrap(), [7, 8, 9, bytes[3]]);
}

#[test]
fn reads_back_64_kib() {
    let mut game = game();
    let block = game.alloc(64 * KIB);
    let bytes = pattern(64 * KIB, 2);
    game.write(block, &bytes);
    let process = GameProcess::open(game.pid()).unwrap();
    assert_eq!(process.read(block, 64 * KIB).unwrap(), bytes);
}

#[test]
fn reads_back_one_mib() {
    let mut game = game();
    let block = game.alloc(MAX_READ + 4096);
    let bytes = pattern(MAX_READ, 3);
    game.write(block, &bytes);
    let process = GameProcess::open(game.pid()).unwrap();
    assert_eq!(MAX_READ, 1024 * KIB);
    assert!(process.read(block, MAX_READ).unwrap() == bytes);
    let mut buf = vec![0xAA; MAX_READ];
    process.read_into(block, &mut buf).unwrap();
    assert!(buf == bytes);
}

#[test]
fn reads_across_two_blocks_that_touch() {
    let mut game = game();
    let (first, second) = game.alloc_touching(64 * KIB);
    let bytes = pattern(200, 4);
    game.write(second - 100, &bytes);
    let process = GameProcess::open(game.pid()).unwrap();
    assert_eq!(process.read(second - 100, 200).unwrap(), bytes);
    // Both blocks whole, in one read.
    let both = process.read(first, 128 * KIB).unwrap();
    assert_eq!(both[64 * KIB - 100..64 * KIB + 100], bytes[..]);
}

#[test]
fn an_unreadable_block_gives_no_part() {
    let mut game = game();
    let (first, second) = game.alloc_touching(64 * KIB);
    game.write(second - 100, &pattern(200, 5));
    game.protect(second, Protect::None);
    let process = GameProcess::open(game.pid()).unwrap();

    // A read that starts in the readable block and runs into the unreadable one.
    assert_eq!(
        process.read(second - 100, 200).unwrap_err(),
        ReadError::Unreadable
    );
    let mut buf = [0xAA; 200];
    assert_eq!(
        process.read_into(second - 100, &mut buf).unwrap_err(),
        ReadError::Unreadable
    );
    assert_eq!(buf, [0; 200], "the buffer holds a part of the range");
    // A read inside the unreadable block.
    assert_eq!(process.read(second, 16).unwrap_err(), ReadError::Unreadable);
    // The readable block is still read, up to its last byte.
    assert_eq!(
        process.read(second - 100, 100).unwrap(),
        pattern(200, 5)[..100]
    );
    assert_eq!(process.read(first, 64 * KIB).unwrap().len(), 64 * KIB);

    // Made readable again, all of it is read.
    game.protect(second, Protect::Read);
    assert_eq!(process.read(second - 100, 200).unwrap(), pattern(200, 5));
}

#[test]
fn a_read_past_a_block_gives_no_part() {
    let mut game = game();
    // Nothing can lie right after a block of one page: the next block starts 64 KiB on.
    let block = game.alloc(4096);
    game.write(block, &pattern(4096, 6));
    let process = GameProcess::open(game.pid()).unwrap();
    assert_eq!(process.read(block, 4096).unwrap(), pattern(4096, 6));
    assert_eq!(
        process.read(block, 4097).unwrap_err(),
        ReadError::Unreadable
    );
    let mut buf = vec![0xAA; 8192];
    assert_eq!(
        process.read_into(block, &mut buf).unwrap_err(),
        ReadError::Unreadable
    );
    assert!(buf.iter().all(|&byte| byte == 0), "the buffer holds a part");
    assert_eq!(
        process.read(block + 4096, 1).unwrap_err(),
        ReadError::Unreadable
    );
}

#[test]
fn too_large_a_read_is_refused() {
    let mut game = game();
    let block = game.alloc(MAX_READ + 4096);
    let process = GameProcess::open(game.pid()).unwrap();
    assert_eq!(
        process.read(block, MAX_READ + 1).unwrap_err(),
        ReadError::TooLarge
    );
    // Refused before any memory is set aside for the answer.
    assert_eq!(
        process.read(block, usize::MAX).unwrap_err(),
        ReadError::TooLarge
    );
    let mut buf = vec![0xAA; MAX_READ + 1];
    assert_eq!(
        process.read_into(block, &mut buf).unwrap_err(),
        ReadError::TooLarge
    );
    // After this error too the buffer holds zeros, and not what it held before.
    assert!(buf.iter().all(|&byte| byte == 0), "the buffer was kept");
    // Too large also where nothing could be read anyway.
    assert_eq!(
        process.read(u64::MAX, MAX_READ + 1).unwrap_err(),
        ReadError::TooLarge
    );
}

#[test]
fn the_top_of_the_address_space_is_safe() {
    let game = game();
    let process = GameProcess::open(game.pid()).unwrap();
    for (addr, len) in [
        (u64::MAX, 1),
        (u64::MAX, 2),
        (u64::MAX - 1, 2),
        (u64::MAX - 15, 16),
        (u64::MAX - 16, 16),
        (u64::MAX - MAX_READ as u64 + 1, MAX_READ),
        (u64::MAX / 2, 16),
        (1 << 47, 16),
        (0, 16),
    ] {
        assert_eq!(
            process.read(addr, len).unwrap_err(),
            ReadError::Unreadable,
            "{addr:x} {len}"
        );
    }
    let mut buf = [0xAA; 16];
    assert_eq!(
        process.read_into(u64::MAX - 7, &mut buf).unwrap_err(),
        ReadError::Unreadable
    );
    assert_eq!(buf, [0; 16]);
}

#[test]
fn an_empty_read_is_empty() {
    let mut game = game();
    let block = game.alloc(4096);
    let process = GameProcess::open(game.pid()).unwrap();
    assert!(process.read(block, 0).unwrap().is_empty());
    assert!(process.read(u64::MAX, 0).unwrap().is_empty());
    process.read_into(block, &mut []).unwrap();
}

#[test]
fn regions_hold_each_block_with_its_size() {
    let mut game = game();
    // The sizes asked for, and what they come to in whole pages.
    let sizes = [
        (1, 4096),
        (4096, 4096),
        (5000, 8192),
        (64 * KIB, 64 * KIB),
        (MAX_READ, MAX_READ),
    ];
    let blocks: Vec<(u64, usize)> = sizes
        .iter()
        .map(|&(asked, whole)| (game.alloc(asked), whole))
        .collect();
    let unreadable = game.alloc(4096);
    game.protect(unreadable, Protect::None);
    let read_only = game.alloc(4096);
    game.protect(read_only, Protect::Read);

    let process = GameProcess::open(game.pid()).unwrap();
    let regions = process.regions().unwrap();
    let region_at = |base: u64| {
        *regions
            .iter()
            .find(|region| region.base == base)
            .unwrap_or_else(|| panic!("no region starts at {base:x}"))
    };
    for (base, size) in blocks {
        let region = region_at(base);
        assert_eq!(region.size, size as u64, "{base:x}");
        assert_eq!(region.state, MEM_COMMIT);
        assert_eq!(region.protect, PAGE_READWRITE);
        assert_eq!(region.kind, MEM_PRIVATE);
    }
    assert_eq!(region_at(unreadable).protect, PAGE_NOACCESS);
    assert_eq!(region_at(unreadable).size, 4096);
    assert_eq!(region_at(read_only).protect, PAGE_READONLY);
}

#[test]
fn regions_are_in_use_and_in_order() {
    let mut game = game();
    game.alloc(4096);
    let process = GameProcess::open(game.pid()).unwrap();
    let regions = process.regions().unwrap();
    assert!(regions.len() > 10, "a running program has many regions");
    for region in &regions {
        assert_eq!(region.state, MEM_COMMIT);
        assert_ne!(region.size, 0);
    }
    for pair in regions.windows(2) {
        assert!(
            pair[0].base + pair[0].size <= pair[1].base,
            "{:x?} overlaps or follows {:x?}",
            pair[0],
            pair[1]
        );
    }
}

#[test]
fn two_blocks_that_touch_are_two_regions() {
    let mut game = game();
    let (first, second) = game.alloc_touching(64 * KIB);
    let process = GameProcess::open(game.pid()).unwrap();
    let regions = process.regions().unwrap();
    let sizes: Vec<u64> = regions
        .iter()
        .filter(|region| region.base == first || region.base == second)
        .map(|region| region.size)
        .collect();
    assert_eq!(sizes, [64 * KIB as u64, 64 * KIB as u64]);
}

#[test]
fn the_main_module_is_the_stand_ins_image() {
    let mut game = game();
    let image = game.image();
    let process = GameProcess::open(game.pid()).unwrap();
    let (base, size) = process.main_module().unwrap();
    assert_eq!(base, image);

    // The image says its own size in its header, at a place that is the same for every
    // Windows program: 80 bytes after the header that the number at 0x3C points to.
    assert_eq!(process.read(base, 2).unwrap(), b"MZ");
    let at = process.read(base + 0x3C, 4).unwrap();
    let header = base + u64::from(u32::from_le_bytes(at.try_into().unwrap()));
    assert_eq!(process.read(header, 4).unwrap(), b"PE\0\0");
    let said = process.read(header + 80, 4).unwrap();
    assert_eq!(
        size,
        u64::from(u32::from_le_bytes(said.try_into().unwrap()))
    );

    // And Windows lists the image's memory as such, from the base on.
    let regions = process.regions().unwrap();
    let first = regions.iter().find(|region| region.base == image).unwrap();
    assert_eq!(first.kind, MEM_IMAGE);
    let end = base + size;
    assert!(regions
        .iter()
        .filter(|region| base <= region.base && region.base < end)
        .all(|region| region.kind == MEM_IMAGE && region.base + region.size <= end));
}

#[test]
fn session_and_user_are_the_tests_own() {
    let game = game();
    let process = GameProcess::open(game.pid()).unwrap();
    assert_eq!(process.session().unwrap(), own_session());
    assert_eq!(process.user().unwrap(), own_user());
}

#[test]
fn created_is_when_the_stand_in_started() {
    let before = SystemTime::now() - Duration::from_secs(2);
    let game = game();
    let process = GameProcess::open(game.pid()).unwrap();
    let created = process.created().unwrap();
    // Windows counts in steps of 100 nanoseconds from the year 1601, which began
    // 11,644,473,600 seconds before 1970.
    let seconds = created / 10_000_000 - 11_644_473_600;
    let created_at = UNIX_EPOCH + Duration::from_secs(seconds);
    assert!(before <= created_at, "{created_at:?} is before the test");
    assert!(created_at <= SystemTime::now() + Duration::from_secs(2));
    // The same every time, also through another handle.
    assert_eq!(process.created().unwrap(), created);
    let again = GameProcess::open(game.pid()).unwrap();
    assert_eq!(again.created().unwrap(), created);
    // Another stand-in was created at another time.
    let other = named(GAME_CLIENT);
    let other_process = GameProcess::open(other.pid()).unwrap();
    assert!(other_process.created().unwrap() > created);
}

#[test]
fn a_killed_stand_in_is_gone() {
    let mut game = game();
    let block = game.alloc(4096);
    game.write(block, &[1, 2, 3, 4]);
    let process = GameProcess::open(game.pid()).unwrap();
    assert!(process.alive());
    assert_eq!(process.read(block, 4).unwrap(), [1, 2, 3, 4]);

    game.kill();
    assert!(!process.alive());
    assert_eq!(process.read(block, 4).unwrap_err(), ReadError::Gone);
    assert_eq!(process.read(block, 0).unwrap_err(), ReadError::Gone);
    assert_eq!(process.read(u64::MAX, 4).unwrap_err(), ReadError::Gone);
    let mut buf = [0xAA; 4];
    assert_eq!(
        process.read_into(block, &mut buf).unwrap_err(),
        ReadError::Gone
    );
    assert_eq!(buf, [0; 4]);
    // Too large comes first, whatever the process does.
    assert_eq!(
        process.read(block, MAX_READ + 1).unwrap_err(),
        ReadError::TooLarge
    );
    // What Windows no longer knows is an error value. What it still knows stays the same.
    assert!(process.regions().is_err());
    assert!(process.main_module().is_err());
    assert_eq!(process.pid(), game.pid());
    assert!(!listed(game.pid()));
    // The test still holds the ended process, so Windows has not given its id to another.
    assert_eq!(GameProcess::open(game.pid()).unwrap_err(), OpenError::Gone);
}

#[test]
fn a_process_id_nobody_has_is_gone() {
    assert_eq!(GameProcess::open(NO_SUCH_PID).unwrap_err(), OpenError::Gone);
    for number in 0..4 {
        assert_eq!(
            GameProcess::open(number).unwrap_err(),
            OpenError::Gone,
            "{number}"
        );
    }
}

#[test]
fn a_number_beside_a_process_id_is_gone() {
    let game = game();
    let other = named("NotImConquer.exe");
    // Windows opens the stand-in for each of these numbers too, and none of them is the
    // id of a process. So each is gone, whatever Windows found for it.
    for pid in [game.pid(), other.pid()] {
        for number in beside(pid) {
            assert_eq!(
                GameProcess::open(number).unwrap_err(),
                OpenError::Gone,
                "{number}, beside {pid}"
            );
        }
    }
    // The stand-in itself is opened as before, and under the id that the list gives it.
    let process = GameProcess::open(game.pid()).unwrap();
    assert_eq!(process.pid(), game.pid());
    assert!(listed(process.pid()));
}

#[test]
fn the_right_to_debug_is_read_from_a_list() {
    // The two tests below expect less of Windows where this test may debug programs.
    // Whether it may is read from lines like these, which are what `whoami` prints.
    let line = |name: &str, state: &str| format!("\"{name}\",\"What it is for\",\"{state}\"\n");
    let everybody = line("SeChangeNotifyPrivilege", "Enabled");
    assert!(!debug_is_on(&everybody));
    let off = line("SeDebugPrivilege", "Disabled");
    assert!(!debug_is_on(&format!("{everybody}{off}")));
    let on = line("SeDebugPrivilege", "Enabled");
    assert!(debug_is_on(&format!("{everybody}{on}")));
    assert!(debug_is_on(&format!("{on}{everybody}")));
    // Windows prints these words in its own language. Whatever they are, the two lines
    // say the same or they do not.
    let everybody = line("SeChangeNotifyPrivilege", "Yes");
    let off = line("SeDebugPrivilege", "No");
    assert!(!debug_is_on(&format!("{off}{everybody}")));
    let on = line("SeDebugPrivilege", "Yes");
    assert!(debug_is_on(&format!("{on}{everybody}")));
    assert!(!debug_is_on(""));
}

#[test]
fn a_client_that_refuses_reading_is_denied() {
    let mut game = game();
    game.refuse(RIGHT_TO_READ);
    assert!(listed(game.pid()));
    let opened = GameProcess::open(game.pid());
    if may_debug_programs() {
        // Windows refuses such a test nothing, so there is no refusal to see here.
        assert_eq!(opened.unwrap().access(), ACCESS_QUERY_AND_READ);
    } else {
        assert_eq!(opened.unwrap_err(), OpenError::AccessDenied);
    }
    // Windows answers the same for the numbers after the stand-in's id as for the id. No
    // process has those numbers: they are gone, and not a client that refuses.
    for number in beside(game.pid()) {
        assert_eq!(
            GameProcess::open(number).unwrap_err(),
            OpenError::Gone,
            "{number}, beside {}",
            game.pid()
        );
    }
}

#[test]
fn falls_back_to_the_narrower_rights() {
    let mut game = game();
    let block = game.alloc(4096);
    game.write(block, &[1, 2, 3, 4]);
    let image = game.image();
    game.refuse(RIGHT_TO_ASK);

    let process = GameProcess::open(game.pid()).unwrap();
    if may_debug_programs() {
        // Windows refuses such a test nothing, so it is given the first rights it asks for.
        assert_eq!(process.access(), ACCESS_QUERY_AND_READ);
    } else {
        assert_eq!(process.access(), ACCESS_LIMITED_QUERY_AND_READ);
    }
    // Reading, and everything the reader notes about a client, works as before.
    assert_eq!(process.read(block, 4).unwrap(), [1, 2, 3, 4]);
    assert!(process.alive());
    assert_eq!(process.session().unwrap(), own_session());
    assert_eq!(process.user().unwrap(), own_user());
    assert_ne!(process.created().unwrap(), 0);
    assert_eq!(process.image().unwrap().file_name().unwrap(), GAME_CLIENT);
    assert_eq!(process.main_module().unwrap().0, image);
    // Walking the address space is what Windows may refuse to these rights. Then it is an
    // error value that names the call, and where it is allowed the block is listed.
    match process.regions() {
        Ok(regions) => assert!(regions.iter().any(|region| region.base == block)),
        Err(error) => assert_eq!(
            error,
            WinError {
                call: "VirtualQueryEx",
                code: ERROR_ACCESS_DENIED
            }
        ),
    }
    game.kill();
    assert!(!process.alive());
    assert_eq!(process.read(block, 4).unwrap_err(), ReadError::Gone);
}

/// Waits up to a few seconds for a process id to leave the list of game clients. Only the
/// list is read meanwhile: nothing is asked of the process.
fn leaves_the_list(pid: u32) -> bool {
    for _ in 0..100 {
        if !listed(pid) {
            return true;
        }
        sleep(Duration::from_millis(30));
    }
    false
}

#[test]
fn other_clients_are_opened_or_skipped() {
    // The real game may be running, with more rights than this test has. Windows then
    // refuses to open it, and that is all that happens: nothing of it is read here.
    let own = game();
    for found in clients().unwrap() {
        if found.pid == own.pid() {
            continue;
        }
        match GameProcess::open(found.pid) {
            // A stand-in of another test, or a client this test may open.
            Ok(process) => assert_eq!(process.pid(), found.pid),
            // A client with more rights.
            Err(OpenError::AccessDenied) => {}
            Err(OpenError::Other(error)) => panic!("a client could not be opened: {error}"),
            // Left are "gone" and "not a game client". They are right for a client that
            // ended since it was listed, and for a process id that went to another program
            // since then. Such a client leaves the list. For one that still runs, only the
            // answers above are right.
            Err(error) => {
                if leaves_the_list(found.pid) {
                    continue;
                }
                // Still listed: then a new client was given the old process id meanwhile,
                // and it is opened or refused like any other.
                match GameProcess::open(found.pid) {
                    Ok(process) => assert_eq!(process.pid(), found.pid),
                    Err(OpenError::AccessDenied) => {}
                    Err(again) => panic!(
                        "client {} still runs, and opening it gave {error:?}, then {again:?}",
                        found.pid
                    ),
                }
            }
        }
    }
}

#[test]
fn an_open_client_can_be_used_from_threads() {
    let mut game = game();
    let block = game.alloc(64 * KIB);
    let bytes = pattern(64 * KIB, 7);
    game.write(block, &bytes);
    let process = GameProcess::open(game.pid()).unwrap();
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..50 {
                    assert!(process.read(block, 64 * KIB).unwrap() == bytes);
                }
            });
        }
    });
}

#[test]
fn the_list_says_whose_a_client_is() {
    let game = game();
    let process = GameProcess::open(game.pid()).unwrap();
    let list = clients().unwrap();
    let row = list.iter().find(|found| found.pid == game.pid()).unwrap();
    assert_eq!(Ok(row.session), process.session());
    assert_eq!(row.user, process.user().ok());
    assert_eq!(process.elevated(), ccomem_win_read::is_elevated());
}
