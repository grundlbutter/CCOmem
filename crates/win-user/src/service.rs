//! Asking about a Windows service, and starting it. There is no function here
//! that stops, changes or removes one.

use crate::{last_error, len32, Error, Result};
use std::mem::{size_of, size_of_val};
use std::ptr::{from_mut, null};
use windows_sys::Win32::Foundation::{ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_DOES_NOT_EXIST};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceConfigW, QueryServiceStatusEx,
    StartServiceW, QUERY_SERVICE_CONFIGW, SC_HANDLE, SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO,
    SERVICE_AUTO_START, SERVICE_QUERY_CONFIG, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START,
    SERVICE_START_PENDING, SERVICE_STATUS_PROCESS, SERVICE_STOPPED,
};

/// How it stands with a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceState {
    /// There is no service of this name.
    NotInstalled,
    Stopped,
    /// It was started and is not ready yet.
    Starting,
    Running,
    /// It is about to stop, or it pauses.
    Other,
}

/// A handle of the service manager or of a service. Dropping it closes it.
struct Handle(SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from a call that succeeded, and it is closed only here.
        let _nothing_to_do_if_it_fails = unsafe { CloseServiceHandle(self.0) };
    }
}

/// Opens a service of this PC with exactly these rights. `None` when there is
/// no service of this name.
fn open(name: &str, rights: u32) -> Result<Option<Handle>> {
    const CALL: &str = "OpenServiceW";
    if name.is_empty() || name.contains('\0') {
        return Err(Error::Input { call: CALL });
    }
    // SAFETY: the two null pointers stand for this PC and its usual list of services.
    let manager = unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT) };
    if manager.is_null() {
        return Err(last_error("OpenSCManagerW"));
    }
    let manager = Handle(manager);
    let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    // SAFETY: the manager is open, and the name ends with a zero.
    let service = unsafe { OpenServiceW(manager.0, name.as_ptr(), rights) };
    if !service.is_null() {
        return Ok(Some(Handle(service)));
    }
    match last_error(CALL) {
        Error::Windows {
            code: ERROR_SERVICE_DOES_NOT_EXIST,
            ..
        } => Ok(None),
        error => Err(error),
    }
}

/// How it stands with the service of this name. The service is opened with
/// the right to ask that, and with no other.
pub fn service_state(name: &str) -> Result<ServiceState> {
    const CALL: &str = "QueryServiceStatusEx";
    let Some(service) = open(name, SERVICE_QUERY_STATUS)? else {
        return Ok(ServiceState::NotInstalled);
    };
    let mut status = SERVICE_STATUS_PROCESS::default();
    let length = len32(CALL, size_of::<SERVICE_STATUS_PROCESS>())?;
    let mut needed = 0;
    // SAFETY: the service is open, `status` is writable for the length given, and `needed` is a place for one number.
    let told = unsafe {
        QueryServiceStatusEx(
            service.0,
            SC_STATUS_PROCESS_INFO,
            from_mut(&mut status).cast(),
            length,
            &mut needed,
        )
    };
    if told == 0 {
        return Err(last_error(CALL));
    }
    Ok(match status.dwCurrentState {
        SERVICE_STOPPED => ServiceState::Stopped,
        SERVICE_START_PENDING => ServiceState::Starting,
        SERVICE_RUNNING => ServiceState::Running,
        _ => ServiceState::Other,
    })
}

/// Whether Windows starts the service of this name by itself when the PC
/// starts. `None` when there is no such service.
pub fn starts_with_windows(name: &str) -> Result<Option<bool>> {
    const CALL: &str = "QueryServiceConfigW";
    let Some(service) = open(name, SERVICE_QUERY_CONFIG)? else {
        return Ok(None);
    };
    // Windows' answer is never longer than 8 KiB. Texts follow the numbers in it.
    let count = 8192 / size_of::<QUERY_SERVICE_CONFIGW>();
    let mut answer = vec![QUERY_SERVICE_CONFIGW::default(); count];
    let length = len32(CALL, size_of_val(answer.as_slice()))?;
    let mut needed = 0;
    // SAFETY: the service is open, `answer` is writable for the length given and placed as its type asks, and `needed` is a place for one number.
    let told = unsafe { QueryServiceConfigW(service.0, answer.as_mut_ptr(), length, &mut needed) };
    if told == 0 {
        return Err(last_error(CALL));
    }
    let config = answer.first().ok_or(Error::Answer { call: CALL })?;
    Ok(Some(config.dwStartType == SERVICE_AUTO_START))
}

/// Starts the service of this name, and does not wait until it is ready. It
/// is opened with the right to start it, and with no other. One that runs
/// already is no error.
pub fn start_service(name: &str) -> Result<()> {
    const CALL: &str = "StartServiceW";
    let service = open(name, SERVICE_START)?.ok_or(Error::Windows {
        call: "OpenServiceW",
        code: ERROR_SERVICE_DOES_NOT_EXIST,
    })?;
    // SAFETY: the service is open, and it is given no words, so the pointer to them may be null.
    if unsafe { StartServiceW(service.0, 0, null()) } != 0 {
        return Ok(());
    }
    match last_error(CALL) {
        Error::Windows {
            code: ERROR_SERVICE_ALREADY_RUNNING,
            ..
        } => Ok(()),
        error => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // These tests only ask. The one start is of a service that does not exist.

    const NONE: &str = "ccomem-test-no-such-service";

    #[test]
    fn a_service_that_is_not_there_is_no_error() {
        assert_eq!(service_state(NONE), Ok(ServiceState::NotInstalled));
        assert_eq!(starts_with_windows(NONE), Ok(None));
        let refused = Error::Windows {
            call: "OpenServiceW",
            code: ERROR_SERVICE_DOES_NOT_EXIST,
        };
        assert_eq!(start_service(NONE), Err(refused));
        for name in ["", "a\0b"] {
            assert!(service_state(name).is_err());
        }
    }

    #[test]
    fn a_service_of_windows_is_told() {
        // The remote procedure call service runs on every Windows, for nothing works without it.
        assert_eq!(service_state("RpcSs"), Ok(ServiceState::Running));
        assert_eq!(starts_with_windows("RpcSs"), Ok(Some(true)));
    }
}
