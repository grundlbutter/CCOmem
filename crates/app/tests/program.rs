//! Runs the built program `ccomem` and looks at what it says.

use std::os::windows::process::CommandExt;
use std::process::Command;

/// Tells Windows to give the started program no console window of its own.
const NO_WINDOW: u32 = 0x0800_0000;

#[test]
fn ccomem_says_its_version() {
    let program = env!("CARGO_BIN_EXE_ccomem");
    let output = Command::new(program)
        .creation_flags(NO_WINDOW)
        .output()
        .unwrap();
    assert!(output.status.success());
    let expected = format!("CCOmem {}\n", ccomem_app::version());
    assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
    assert_eq!(output.stderr, b"");
}
