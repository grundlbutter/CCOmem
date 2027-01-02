//! The reader's service: its state, making or changing it, starting, stopping, removing it.

use std::mem::{size_of, size_of_val};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{from_mut, from_ref, null, null_mut};
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    ERROR_INSUFFICIENT_BUFFER, ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_CANNOT_ACCEPT_CTRL,
    ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_MARKED_FOR_DELETE, ERROR_SERVICE_NOT_ACTIVE,
    ERROR_SERVICE_REQUEST_TIMEOUT, ERROR_SERVICE_SPECIFIC_ERROR, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;
use windows_sys::Win32::Storage::FileSystem::{DELETE, READ_CONTROL, SYNCHRONIZE, WRITE_DAC};
use windows_sys::Win32::System::Services::{
    ChangeServiceConfig2W, ChangeServiceConfigW, CloseServiceHandle, ControlService,
    CreateServiceW, DeleteService, OpenSCManagerW, OpenServiceW, QueryServiceConfigW,
    QueryServiceStatusEx, SetServiceObjectSecurity, StartServiceW, QUERY_SERVICE_CONFIGW,
    SC_ACTION, SC_HANDLE, SC_MANAGER_CONNECT, SC_MANAGER_CREATE_SERVICE, SC_STATUS_PROCESS_INFO,
    SERVICE_AUTO_START, SERVICE_CHANGE_CONFIG, SERVICE_CONFIG_DESCRIPTION,
    SERVICE_CONFIG_FAILURE_ACTIONS, SERVICE_CONTROL_STOP, SERVICE_DEMAND_START,
    SERVICE_DESCRIPTIONW, SERVICE_DISABLED, SERVICE_ERROR_NORMAL, SERVICE_FAILURE_ACTIONSW,
    SERVICE_QUERY_CONFIG, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START, SERVICE_STATUS,
    SERVICE_STATUS_PROCESS, SERVICE_STOP, SERVICE_STOPPED, SERVICE_WIN32_OWN_PROCESS,
};
use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject};

use crate::access::Descriptor;
use crate::text::wide;
use crate::{last_error, Result, WinError};

/// From here on the code of an error is one that a service itself ended with: this and the
/// service's own number, which is 1 to 0xFFF. Windows' own numbers end far below.
pub const SERVICE_NUMBERS: u32 = 0xF000;

/// How long it takes until a state is asked for again.
const BETWEEN_LOOKS: Duration = Duration::from_millis(100);

/// The state of a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceState {
    /// There is no service with this name.
    NotInstalled,
    /// It is there and does not run.
    Stopped,
    /// It runs.
    Running,
    /// It is on its way from one state to another, or it pauses.
    Other,
}

/// How a service starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceStart {
    /// Windows starts it when the PC starts.
    Automatic,
    /// It starts when a program asks for it.
    OnDemand,
    /// It is switched off.
    Disabled,
    /// None of the three.
    Other,
}

/// All that Windows is told about a service. It always runs in a process of its own, and it
/// is never started again by itself after it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceConfig {
    /// The name that Windows' lists show.
    pub display_name: String,
    /// The description that Windows' lists show.
    pub description: String,
    /// The command: the path of the program between double quotes, and its words.
    pub command: String,
    /// The account that it runs as.
    pub account: String,
    /// How it starts: [`ServiceStart::Automatic`] or [`ServiceStart::OnDemand`].
    pub start: ServiceStart,
    /// Who may do what with it, in Windows' own language for access lists.
    pub access_list: String,
}

/// A handle of the service manager or of a service. It is closed when it is dropped.
struct Handle(SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: Windows gave out this handle, nothing else holds it, and it is closed once.
        unsafe { CloseServiceHandle(self.0) };
    }
}

impl Handle {
    /// Takes a handle that a call just gave, or the call's error.
    fn take(call: &'static str, handle: SC_HANDLE) -> Result<Handle> {
        if handle.is_null() {
            return Err(last_error(call));
        }
        Ok(Handle(handle))
    }
}

/// Opens this PC's service manager.
fn manager(access: u32) -> Result<Handle> {
    // SAFETY: the two null pointers stand for this PC and its usual list of services.
    let handle = unsafe { OpenSCManagerW(null(), null(), access) };
    Handle::take("OpenSCManagerW", handle)
}

/// Opens a service, when there is one with this name.
fn open(manager: &Handle, name: &str, access: u32) -> Result<Option<Handle>> {
    let name = wide(name)?;
    // SAFETY: the manager is open, and the name ends with a zero.
    let handle = unsafe { OpenServiceW(manager.0, name.as_ptr(), access) };
    match Handle::take("OpenServiceW", handle) {
        Err(error) if error.code == ERROR_SERVICE_DOES_NOT_EXIST => Ok(None),
        opened => opened.map(Some),
    }
}

/// The state of a service as Windows gives it, with the number of its process.
fn status(service: &Handle) -> Result<SERVICE_STATUS_PROCESS> {
    let mut status = SERVICE_STATUS_PROCESS::default();
    let mut needed = 0;
    // SAFETY: the service is open. `status` may be written and is as long as the length
    // given, and `needed` is a place for one number.
    let asked = unsafe {
        QueryServiceStatusEx(
            service.0,
            SC_STATUS_PROCESS_INFO,
            from_mut(&mut status).cast(),
            size_of::<SERVICE_STATUS_PROCESS>() as u32,
            &mut needed,
        )
    };
    if asked == 0 {
        return Err(last_error("QueryServiceStatusEx"));
    }
    Ok(status)
}

/// The state of the service with this name.
pub fn service_state(name: &str) -> Result<ServiceState> {
    let manager = manager(SC_MANAGER_CONNECT)?;
    let Some(service) = open(&manager, name, SERVICE_QUERY_STATUS)? else {
        return Ok(ServiceState::NotInstalled);
    };
    Ok(match status(&service)?.dwCurrentState {
        SERVICE_STOPPED => ServiceState::Stopped,
        SERVICE_RUNNING => ServiceState::Running,
        _ => ServiceState::Other,
    })
}

/// How the service with this name starts, when there is one.
pub fn service_start(name: &str) -> Result<Option<ServiceStart>> {
    let manager = manager(SC_MANAGER_CONNECT)?;
    let Some(service) = open(&manager, name, SERVICE_QUERY_CONFIG)? else {
        return Ok(None);
    };
    // Windows' answer is never longer than 8 KiB. It begins with numbers and pointers, so
    // its place must begin where a pointer can.
    let mut answer =
        vec![QUERY_SERVICE_CONFIGW::default(); 8192 / size_of::<QUERY_SERVICE_CONFIGW>()];
    let mut needed = 0;
    // SAFETY: the service is open. `answer` may be written and is as long as the length
    // given, and `needed` is a place for one number.
    let asked = unsafe {
        QueryServiceConfigW(
            service.0,
            answer.as_mut_ptr(),
            size_of_val(answer.as_slice()) as u32,
            &mut needed,
        )
    };
    if asked == 0 {
        return Err(last_error("QueryServiceConfigW"));
    }
    let start = answer.first().ok_or(WinError {
        call: "QueryServiceConfigW",
        code: ERROR_INSUFFICIENT_BUFFER,
    })?;
    Ok(Some(match start.dwStartType {
        SERVICE_AUTO_START => ServiceStart::Automatic,
        SERVICE_DEMAND_START => ServiceStart::OnDemand,
        SERVICE_DISABLED => ServiceStart::Disabled,
        _ => ServiceStart::Other,
    }))
}

/// Makes the service, or changes the one that is there, so that it is as `config` says. A
/// new one that cannot be made whole is removed again.
pub fn create_or_change(name: &str, config: &ServiceConfig) -> Result<()> {
    let manager = manager(SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE)?;
    let access = SERVICE_CHANGE_CONFIG | SERVICE_START | READ_CONTROL | WRITE_DAC | DELETE;

    let command = wide(&config.command)?;
    let account = wide(&config.account)?;
    let shown = wide(&config.display_name)?;
    // An empty password is what Windows wants for its own accounts, and an empty list says
    // that the service needs no other one.
    let nothing = [0_u16; 2];
    let start = match config.start {
        ServiceStart::Automatic => SERVICE_AUTO_START,
        _ => SERVICE_DEMAND_START,
    };

    if let Some(service) = open(&manager, name, access)? {
        // SAFETY: the service is open, and every text ends with a zero. A null pointer means
        // that this part stays as it is.
        let changed = unsafe {
            ChangeServiceConfigW(
                service.0,
                SERVICE_WIN32_OWN_PROCESS,
                start,
                SERVICE_ERROR_NORMAL,
                command.as_ptr(),
                null(),
                null_mut(),
                nothing.as_ptr(),
                account.as_ptr(),
                nothing.as_ptr(),
                shown.as_ptr(),
            )
        };
        if changed == 0 {
            return Err(last_error("ChangeServiceConfigW"));
        }
        return finish(&service, config);
    }

    let wide_name = wide(name)?;
    // SAFETY: the manager is open, and every text ends with a zero. A null pointer means
    // that there is no such part.
    let made = unsafe {
        CreateServiceW(
            manager.0,
            wide_name.as_ptr(),
            shown.as_ptr(),
            access,
            SERVICE_WIN32_OWN_PROCESS,
            start,
            SERVICE_ERROR_NORMAL,
            command.as_ptr(),
            null(),
            null_mut(),
            nothing.as_ptr(),
            account.as_ptr(),
            nothing.as_ptr(),
        )
    };
    let service = Handle::take("CreateServiceW", made)?;
    let finished = finish(&service, config);
    if finished.is_err() {
        // SAFETY: the service is open with the right to remove it. The first failure is the
        // one to tell of, so the outcome of this call is not asked.
        unsafe { DeleteService(service.0) };
    }
    finished
}

/// Sets what a service has besides its command: the description, that nothing happens after
/// it ended, and who may do what with it.
fn finish(service: &Handle, config: &ServiceConfig) -> Result<()> {
    let mut description = wide(&config.description)?;
    let description = SERVICE_DESCRIPTIONW {
        lpDescription: description.as_mut_ptr(),
    };
    // SAFETY: the service is open, and the value and the text in it live until after the
    // call.
    let set = unsafe {
        ChangeServiceConfig2W(
            service.0,
            SERVICE_CONFIG_DESCRIPTION,
            from_ref(&description).cast(),
        )
    };
    if set == 0 {
        return Err(last_error("ChangeServiceConfig2W"));
    }

    // A list with no action in it takes away what was there. Windows wants it to be
    // somewhere all the same.
    let mut no_action = SC_ACTION::default();
    let after_the_end = SERVICE_FAILURE_ACTIONSW {
        dwResetPeriod: 0,
        lpRebootMsg: null_mut(),
        lpCommand: null_mut(),
        cActions: 0,
        lpsaActions: &mut no_action,
    };
    // SAFETY: the service is open, and the value and the action it names live until after
    // the call.
    let set = unsafe {
        ChangeServiceConfig2W(
            service.0,
            SERVICE_CONFIG_FAILURE_ACTIONS,
            from_ref(&after_the_end).cast(),
        )
    };
    if set == 0 {
        return Err(last_error("ChangeServiceConfig2W"));
    }

    let mut descriptor = Descriptor::new(&config.access_list)?;
    // SAFETY: the service is open with the right to change the list, and the descriptor is
    // whole and lives until after the call.
    let set = unsafe {
        SetServiceObjectSecurity(
            service.0,
            DACL_SECURITY_INFORMATION,
            descriptor.0.as_mut_ptr(),
        )
    };
    if set == 0 {
        return Err(last_error("SetServiceObjectSecurity"));
    }
    Ok(())
}

/// Starts a service and waits until it runs. One that runs already is no error. For one that
/// ended instead, the error has the number that it ended with: see [`SERVICE_NUMBERS`].
pub fn start_and_wait(name: &str, limit: Duration) -> Result<()> {
    let until = Instant::now() + limit;
    let manager = manager(SC_MANAGER_CONNECT)?;
    let access = SERVICE_START | SERVICE_QUERY_STATUS;
    let service = open(&manager, name, access)?.ok_or(not_there())?;
    // SAFETY: the service is open, and it is given no words besides those of its command.
    if unsafe { StartServiceW(service.0, 0, null()) } == 0 {
        let error = last_error("StartServiceW");
        if error.code != ERROR_SERVICE_ALREADY_RUNNING {
            return Err(error);
        }
    }
    loop {
        let now = status(&service)?;
        match now.dwCurrentState {
            SERVICE_RUNNING => return Ok(()),
            SERVICE_STOPPED => {
                return Err(ended(now.dwWin32ExitCode, now.dwServiceSpecificExitCode))
            }
            _ => wait_a_little("StartServiceW", until)?,
        }
    }
}

/// The error for a service that ended when it was to run: with a number of Windows, or with
/// the one for a number of the service's `own`.
fn ended(number: u32, own: u32) -> WinError {
    WinError {
        call: "StartServiceW",
        code: match (number, own) {
            (0, _) => ERROR_SERVICE_NOT_ACTIVE,
            (ERROR_SERVICE_SPECIFIC_ERROR, 1..=0xFFF) => SERVICE_NUMBERS + own,
            (number, _) => number,
        },
    }
}

/// Stops a service and waits until it has stopped and its process has ended, so that its
/// file can be replaced. A service that does not run, or is not there, is no error.
pub fn stop_and_wait(name: &str, limit: Duration) -> Result<()> {
    let until = Instant::now() + limit;
    let manager = manager(SC_MANAGER_CONNECT)?;
    let Some(service) = open(&manager, name, SERVICE_STOP | SERVICE_QUERY_STATUS)? else {
        return Ok(());
    };

    let mut process = None;
    loop {
        let now = status(&service)?;
        if now.dwCurrentState == SERVICE_STOPPED {
            break;
        }
        if process.is_none() && now.dwProcessId != 0 {
            process = opened_process(now.dwProcessId);
        }
        let mut answer = SERVICE_STATUS::default();
        // SAFETY: the service is open with the right to stop it, and `answer` is a place for
        // one such value.
        if unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut answer) } == 0 {
            let error = last_error("ControlService");
            // It stopped by itself, or it is on its way up or down and takes no word now.
            if !matches!(
                error.code,
                ERROR_SERVICE_NOT_ACTIVE | ERROR_SERVICE_CANNOT_ACCEPT_CTRL
            ) {
                return Err(error);
            }
        }
        wait_a_little("ControlService", until)?;
    }

    if let Some(process) = process {
        let left = until.saturating_duration_since(Instant::now());
        // SAFETY: the handle is open with the right to wait on it.
        let waited =
            unsafe { WaitForSingleObject(process.as_raw_handle(), left.as_millis() as u32) };
        if waited != WAIT_OBJECT_0 {
            return Err(too_late("WaitForSingleObject"));
        }
    }
    Ok(())
}

/// A process to wait on. Where Windows does not allow that there is nothing to wait on, and
/// whether its file is still in use is seen later.
fn opened_process(id: u32) -> Option<OwnedHandle> {
    // SAFETY: the call takes three numbers and no memory.
    let handle = unsafe { OpenProcess(SYNCHRONIZE, 0, id) };
    if handle.is_null() {
        return None;
    }
    // SAFETY: Windows just gave out this handle and nothing else holds it.
    Some(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// Removes a service and waits until it is gone. One that is not there is no error.
pub fn remove(name: &str, limit: Duration) -> Result<()> {
    let until = Instant::now() + limit;
    let manager = manager(SC_MANAGER_CONNECT)?;
    let Some(service) = open(&manager, name, DELETE)? else {
        return Ok(());
    };
    // SAFETY: the service is open with the right to remove it.
    if unsafe { DeleteService(service.0) } == 0 {
        let error = last_error("DeleteService");
        if error.code != ERROR_SERVICE_MARKED_FOR_DELETE {
            return Err(error);
        }
    }
    // Windows keeps the service until the last handle on it is closed, and this is one.
    drop(service);
    while open(&manager, name, SERVICE_QUERY_STATUS)?.is_some() {
        wait_a_little("DeleteService", until)?;
    }
    Ok(())
}

/// Waits a moment, or says that the time is over.
fn wait_a_little(call: &'static str, until: Instant) -> Result<()> {
    if Instant::now() >= until {
        return Err(too_late(call));
    }
    sleep(BETWEEN_LOOKS);
    Ok(())
}

/// The error for a wait that took too long.
fn too_late(call: &'static str) -> WinError {
    WinError {
        call,
        code: ERROR_SERVICE_REQUEST_TIMEOUT,
    }
}

/// The error for a service that has to be there and is not.
fn not_there() -> WinError {
    WinError {
        call: "OpenServiceW",
        code: ERROR_SERVICE_DOES_NOT_EXIST,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{
        create_or_change, ended, remove, service_start, service_state, start_and_wait,
        stop_and_wait, ServiceConfig, ServiceStart, ServiceState,
    };
    use crate::is_elevated;

    /// A name that no service has.
    fn made_up() -> String {
        format!("CCOmem-test-{}", std::process::id())
    }

    #[test]
    fn a_made_up_service_is_not_installed() {
        let name = made_up();
        let limit = Duration::from_millis(1);

        assert_eq!(service_state(&name), Ok(ServiceState::NotInstalled));
        assert_eq!(service_start(&name), Ok(None));
        // Where there is nothing, there is nothing to stop or to remove.
        assert_eq!(stop_and_wait(&name, limit), Ok(()));
        assert_eq!(remove(&name, limit), Ok(()));
        let started = start_and_wait(&name, limit);
        assert_eq!(started.map_err(|error| error.code), Err(1060));
    }

    /// 0 would say that all is well. 1066 says only that the service has a number of its own,
    /// so that one is given where there is room for it.
    #[test]
    fn a_service_that_ended_is_an_error() {
        for (number, own, code) in [
            (0, 0, 1062),
            (0, 4, 1062),
            (5, 0, 5),
            (5, 4, 5),
            (1066, 1, 0xF001),
            (1066, 4, 0xF004),
            (1066, 0xFFF, 0xFFFF),
            (1066, 0x1000, 1066),
            (1066, 0, 1066),
        ] {
            assert_eq!(ended(number, own).code, code, "{number} {own}");
        }
    }

    /// The service that starts all others is on every PC. It is only asked about.
    #[test]
    fn a_service_of_windows_is_seen() {
        assert_eq!(service_state("RpcSs"), Ok(ServiceState::Running));
        assert_eq!(service_start("RpcSs"), Ok(Some(ServiceStart::Automatic)));
    }

    #[test]
    fn a_service_cannot_be_made_without_rights() {
        if is_elevated() != Ok(false) {
            println!("skipped: this test process has administrator rights");
            return;
        }
        let name = made_up();
        let config = ServiceConfig {
            display_name: name.clone(),
            description: "Made up for a test.".to_string(),
            command: "\"X:\\made-up\\alpha.exe\" service".to_string(),
            account: "LocalSystem".to_string(),
            start: ServiceStart::OnDemand,
            access_list: "D:(A;;FA;;;SY)".to_string(),
        };

        let error = create_or_change(&name, &config).expect_err("Windows refuses");

        assert_eq!((error.call, error.code), ("OpenSCManagerW", 5));
        assert_eq!(service_state(&name), Ok(ServiceState::NotInstalled));
    }
}
