//! What Windows says about the PC, and that a test is not a service.

use ccomem_win_read::{
    machine_number, program_data, program_files, run_as_service, Service, WinError,
    NOT_STARTED_AS_A_SERVICE,
};
use std::path::PathBuf;

/// A key that every Windows has, with values of both kinds.
const WINDOWS: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";

#[test]
fn the_folders_are_those_of_the_pc() {
    // Nobody changed the environment of this test, so it says the same.
    let from = |name: &str| PathBuf::from(std::env::var_os(name).unwrap());
    assert_eq!(program_files().unwrap(), from("ProgramFiles"));
    assert_eq!(program_data().unwrap(), from("ProgramData"));
}

#[test]
fn a_number_of_the_registry_is_read() {
    let major = machine_number(WINDOWS, "CurrentMajorVersionNumber");
    assert_eq!(major, Ok(Some(10)));
    assert_eq!(machine_number(WINDOWS, "No such value"), Ok(None));
    assert_eq!(machine_number(r"SOFTWARE\No such key", "RawApi"), Ok(None));
    // This one is text.
    let text = machine_number(WINDOWS, "CurrentBuild").unwrap_err();
    assert_eq!(text.call, "RegGetValueW");
}

#[test]
fn a_test_is_not_a_service() {
    fn body(_: &Service) -> u32 {
        panic!("this must not run");
    }
    let error = WinError {
        call: "StartServiceCtrlDispatcherW",
        code: 1063,
    };
    assert_eq!(NOT_STARTED_AS_A_SERVICE, 1063);
    assert_eq!(run_as_service("ccomem-test", body), Err(error));
}
