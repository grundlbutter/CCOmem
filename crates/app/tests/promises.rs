//! What the documents promise and what holds only because the code has no line that breaks
//! it: held here against the source of every program of this repository. The source is read as
//! text, and lines that are only a comment do not count.

use std::fs;
use std::path::{Path, PathBuf};

/// The module that sends requests over a network. It is the only one that may.
const WEB: &str = "crates/win-user/src/http.rs";

/// The module that listens for the browser on this PC while a link is made.
const LISTENER: &str = "crates/app/src/listener.rs";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every file below `folder` with this end, by its path from the root.
fn files(folder: &str, end: &str) -> Vec<String> {
    let mut found = Vec::new();
    for entry in fs::read_dir(root().join(folder)).unwrap() {
        let entry = entry.unwrap();
        let path = format!("{folder}/{}", entry.file_name().to_string_lossy());
        if entry.path().is_dir() {
            found.extend(files(&path, end));
        } else if path.ends_with(end) {
            found.push(path);
        }
    }
    found.sort();
    found
}

/// The text of a file without the lines that are only a comment, and without its module of
/// tests, which is in no program.
fn code(path: &str) -> String {
    const TESTS: &str = "\n#[cfg(test)]\nmod tests {";
    let text = fs::read_to_string(root().join(path)).unwrap();
    let lines = text.lines().filter(|line| !line.trim().starts_with("//"));
    let text = lines.collect::<Vec<_>>().join("\n");
    let Some((before, tests)) = text.split_once(TESTS) else {
        return text;
    };
    // The module ends with the first bracket at the very left. What follows counts.
    let (_, after) = tests.split_once("\n}").expect("the end of the tests");
    format!("{before}\n{after}")
}

/// The source of the programs and of the libraries they are made of, with the build scripts:
/// path and text. Not in it are the tests and examples of the crates, and the tools for tests.
fn sources() -> Vec<(String, String)> {
    let found: Vec<(String, String)> = files("crates", ".rs")
        .into_iter()
        .filter(|path| path.contains("/src/") || path.ends_with("/build.rs"))
        .map(|path| (path.clone(), code(&path)))
        .collect();
    for known in [
        WEB,
        LISTENER,
        "crates/reader/src/main.rs",
        "crates/setup/build.rs",
    ] {
        assert!(found.iter().any(|(path, _)| path == known), "{known}");
    }
    found
}

/// Every word of the text: a run of letters, digits and underscores.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|letter: char| !letter.is_ascii_alphanumeric() && letter != '_')
        .filter(|word| !word.is_empty())
}

/// The files that hold one of these words, each once.
fn holding(wanted: &[&str]) -> Vec<String> {
    sources()
        .into_iter()
        .filter(|(_, text)| words(text).any(|word| wanted.contains(&word)))
        .map(|(path, _)| path)
        .collect()
}

#[test]
fn one_module_opens_connections() {
    // The parts of `windows-sys` with calls for a network, and the calls that open something
    // there, in case one is declared by hand.
    let of_windows = [
        "Networking",
        "NetworkManagement",
        "Urlmon",
        "WinHttpOpen",
        "WinHttpConnect",
        "WinHttpOpenRequest",
        "WinHttpSendRequest",
        "WinHttpWebSocketCompleteUpgrade",
        "InternetOpenA",
        "InternetOpenW",
        "InternetOpenUrlA",
        "InternetOpenUrlW",
        "InternetConnectA",
        "InternetConnectW",
        "HttpOpenRequestW",
        "HttpSendRequestW",
        "HttpInitialize",
        "FtpOpenFileW",
        "URLDownloadToFileA",
        "URLDownloadToFileW",
        "URLDownloadToCacheFileW",
        "URLOpenStreamW",
        "URLOpenBlockingStreamW",
        "WSAStartup",
        "WSASocketA",
        "WSASocketW",
        "WSAConnect",
        "WSAConnectByNameW",
        "ConnectEx",
        "getaddrinfo",
        "GetAddrInfoW",
        "GetAddrInfoExW",
        "gethostbyname",
        "DnsQuery_W",
        "DnsQueryEx",
        "IcmpSendEcho",
        "IcmpCreateFile",
        "WNetAddConnection2W",
        "WNetAddConnection3W",
        "WNetUseConnectionW",
        "NetUseAdd",
        "BackgroundCopyManager",
    ];
    assert_eq!(holding(&of_windows), [WEB]);

    // Without its feature a part of `windows-sys` cannot be named at all.
    let network = ["Networking", "NetworkManagement", "Urlmon"];
    let mut features = Vec::new();
    for path in files("crates", "Cargo.toml") {
        let text = fs::read_to_string(root().join(&path)).unwrap();
        let named = text
            .split('"')
            .filter(|part| network.iter().any(|name| part.contains(name)));
        features.extend(named.map(|feature| (path.clone(), feature.to_owned())));
    }
    let only = ("crates/win-user/Cargo.toml", "Win32_Networking_WinHttp");
    assert_eq!(features, [(only.0.to_owned(), only.1.to_owned())]);

    // What Rust's own library has for a network. The listener takes what comes from this PC,
    // and opens nothing.
    let of_rust = ["TcpStream", "TcpListener", "UdpSocket", "ToSocketAddrs"];
    assert_eq!(holding(&of_rust), [LISTENER]);
    let listener = code(LISTENER);
    assert!(!listener.contains("TcpStream::"));
    assert_eq!(listener.matches("TcpListener::").count(), 1);
    assert!(listener.contains("TcpListener::bind((Ipv4Addr::LOCALHOST, 0))"));

    // In the app one module asks the web module for anything.
    let asks = ["request_unless"];
    let app = ["crates/app/src/web.rs", WEB, "crates/win-user/src/lib.rs"];
    assert_eq!(holding(&asks), app);
}

/// A process is opened with the right to read its memory in one place of all the programs. The
/// two other places ask for less, and neither can read. The stand-in game and the tests are not
/// looked at here.
#[test]
fn a_process_is_read_in_one_place() {
    let mut calls = Vec::new();
    for (path, text) in sources() {
        let lines = text.lines().map(str::trim);
        let opening = lines.filter(|line| line.contains("OpenProcess("));
        calls.extend(opening.map(|line| format!("{path}: {line}")));
    }
    assert_eq!(
        calls,
        [
            // The reader: with one of the two sets of rights that crates/win-read/tests/rights.rs
            // holds.
            "crates/win-read/src/game.rs: \
             let handle = unsafe { OpenProcess(access.rights(), 0, pid) };",
            // Setup: to wait until the reader's service has ended.
            "crates/win-setup/src/service.rs: \
             let handle = unsafe { OpenProcess(SYNCHRONIZE, 0, id) };",
            // Tests and development builds: the path of the program that made a pipe.
            "crates/win-user/src/pipe.rs: \
             let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id) };",
        ]
    );
    // The last one is in no release.
    let pipe = code("crates/win-user/src/pipe.rs");
    assert!(pipe.contains(
        "#[cfg(any(test, feature = \"stand-in\"))]\nfn is_program(pipe: &Handle, path: &Path)"
    ));

    // The other ways to a process or to its memory.
    assert_eq!(
        holding(&["ReadProcessMemory", "PROCESS_VM_READ"]),
        ["crates/win-read/src/game.rs"]
    );
    let never = [
        "NtOpenProcess",
        "ZwOpenProcess",
        "NtReadVirtualMemory",
        "PROCESS_ALL_ACCESS",
        "WriteProcessMemory",
        "MiniDumpWriteDump",
        "Toolhelp32ReadProcessMemory",
    ];
    assert_eq!(holding(&never), [""; 0]);
}

/// docs/WHAT-IT-SENDS.md: neither name is ever sent. No program even asks for one.
#[test]
fn nobody_asks_for_a_name() {
    let names = [
        "GetComputerNameA",
        "GetComputerNameW",
        "GetComputerNameExA",
        "GetComputerNameExW",
        "GetUserNameA",
        "GetUserNameW",
        "GetUserNameExA",
        "GetUserNameExW",
        "LookupAccountSidA",
        "LookupAccountSidW",
        "gethostname",
        "GetHostNameW",
        "COMPUTERNAME",
        "USERNAME",
        "USERDOMAIN",
    ];
    assert_eq!(holding(&names), [""; 0]);
}

/// Each program asks Windows to leave its memory out of error reports before it does anything
/// else, apart from saying where Windows takes libraries from.
#[test]
fn memory_is_kept_out_of_reports_first() {
    for (path, start) in [
        ("crates/reader/src/main.rs", "fn main() -> ExitCode {"),
        ("crates/setup/src/main.rs", "fn main() -> ExitCode {"),
        ("crates/app/src/program.rs", ") -> Ended {\n    let limited"),
    ] {
        let text = code(path);
        let from = text.find(start).unwrap_or_else(|| panic!("{path}"));
        let rest = &text[from + start.find('{').unwrap()..];
        let call = rest.find("keep_memory_out_of_reports()");
        let before = &rest[..call.unwrap_or_else(|| panic!("{path} does not ask"))];
        assert_eq!(before.matches("limit_library_search()").count(), 1);
        // The calls on the way there: that one, and what is done when it fails.
        let calls: Vec<&str> = before
            .split('(')
            .filter_map(|part| words(part).last())
            .collect();
        for called in &calls[..calls.len() - 1] {
            let known = ["limit_library_search", "and_then", "is_err", "from", "code"];
            assert!(
                known.contains(called) || *called == "Err",
                "{path}: {called}"
            );
        }
    }
    // Both programs of the app start there.
    let program = code("crates/app/src/program.rs");
    for start in [
        "pub fn console() -> ExitCode {\n    let terminal = Terminal::default();\n    \
         let ended = start(",
        "pub fn windowless() -> ExitCode {\n    let ended = start(",
    ] {
        assert!(program.contains(start), "{start}");
    }
    for (path, way) in [("main", "console"), ("mainw", "windowless")] {
        let text = code(&format!("crates/app/src/{path}.rs"));
        let line = format!("{{\n    ccomem_app::program::{way}()\n}}");
        assert!(text.contains(&line), "{path}");
    }
}
