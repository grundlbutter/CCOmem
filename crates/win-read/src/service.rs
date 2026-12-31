//! Running as a Windows service.
//!
//! Windows' service manager starts the program. The program connects to it, says how far
//! it is, and is told when to stop. A program that was started in any other way has no such
//! connection to make, and Windows says so.

use crate::pipe::StopFlag;
use crate::{last_error, Result};
use std::ffi::c_void;
use std::process::exit;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use windows_sys::core::PWSTR;
use windows_sys::Win32::Foundation::{
    ERROR_CALL_NOT_IMPLEMENTED, ERROR_FAILED_SERVICE_CONTROLLER_CONNECT,
    ERROR_SERVICE_SPECIFIC_ERROR, NO_ERROR,
};
use windows_sys::Win32::System::Services::{
    RegisterServiceCtrlHandlerExW, SetServiceStatus, StartServiceCtrlDispatcherW,
    SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP, SERVICE_CONTROL_INTERROGATE,
    SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP, SERVICE_RUNNING, SERVICE_START_PENDING,
    SERVICE_STATUS, SERVICE_STATUS_HANDLE, SERVICE_STOPPED, SERVICE_STOP_PENDING,
    SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS,
};

/// The error code of [`run_as_service`] when the program was not started by Windows' service
/// manager.
pub const NOT_STARTED_AS_A_SERVICE: u32 = ERROR_FAILED_SERVICE_CONTROLLER_CONNECT;

/// How long Windows is told that starting or stopping may take, in milliseconds.
const PATIENCE: u32 = 10_000;

/// What a service does. It comes back when the service has ended, with 0 when all went
/// well and else with a number of its own, which Windows writes to its event log.
pub type ServiceBody = fn(&Service) -> u32;

/// How far a service is. It only ever goes forward through these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum State {
    Starting,
    Running,
    Stopping,
    /// It has ended with this number.
    Stopped(u32),
}

impl State {
    /// What Windows is told.
    fn status(self) -> SERVICE_STATUS {
        let mut status = SERVICE_STATUS {
            dwServiceType: SERVICE_WIN32_OWN_PROCESS,
            dwWin32ExitCode: NO_ERROR,
            ..Default::default()
        };
        match self {
            State::Starting => {
                status.dwCurrentState = SERVICE_START_PENDING;
                status.dwWaitHint = PATIENCE;
            }
            State::Running => {
                status.dwCurrentState = SERVICE_RUNNING;
                status.dwControlsAccepted = SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN;
            }
            State::Stopping => {
                status.dwCurrentState = SERVICE_STOP_PENDING;
                status.dwWaitHint = PATIENCE;
            }
            State::Stopped(code) => {
                status.dwCurrentState = SERVICE_STOPPED;
                if code != 0 {
                    status.dwWin32ExitCode = ERROR_SERVICE_SPECIFIC_ERROR;
                    status.dwServiceSpecificExitCode = code;
                }
            }
        }
        status
    }
}

/// What the service manager gives out to report to it with.
struct Handle(SERVICE_STATUS_HANDLE);

// SAFETY: this is a number that Windows gave out for the whole program. Every thread may use
// it, and it is never closed.
unsafe impl Send for Handle {}

/// How far the service is, and what to report it with.
struct Reported {
    handle: Handle,
    state: State,
}

/// This program as a service that Windows started.
pub struct Service {
    stop: StopFlag,
    reported: Mutex<Reported>,
}

impl Service {
    /// The flag that is set when Windows tells the service to stop, or when the PC shuts
    /// down.
    pub fn stop_flag(&self) -> &StopFlag {
        &self.stop
    }

    /// Tells Windows that the service has started. Only from now on is it told to stop.
    pub fn running(&self) -> Result<()> {
        self.report(State::Running)
    }

    fn reported(&self) -> MutexGuard<'_, Reported> {
        self.reported.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Tells Windows how far the service is, unless Windows was told of a later state
    /// already.
    fn report(&self, state: State) -> Result<()> {
        let mut reported = self.reported();
        if state <= reported.state {
            return Ok(());
        }
        tell(&reported.handle, state)?;
        reported.state = state;
        Ok(())
    }

    /// Does what Windows tells the service to do. Gives back Windows' code for "done" or for
    /// "this service does not know that".
    fn control(&self, control: u32) -> u32 {
        match control {
            SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
                // If Windows does not take the report, the service stops all the same. If
                // the flag cannot be set, nothing is left but to end here.
                let _ = self.report(State::Stopping);
                if self.stop.set().is_err() {
                    exit(1);
                }
                NO_ERROR
            }
            // Windows knows the state already, and only wants an answer.
            SERVICE_CONTROL_INTERROGATE => NO_ERROR,
            _ => ERROR_CALL_NOT_IMPLEMENTED,
        }
    }
}

fn tell(handle: &Handle, state: State) -> Result<()> {
    // SAFETY: the handle is the one that Windows gave out for this service, and the status
    // is whole and lives until the call has returned.
    if unsafe { SetServiceStatus(handle.0, &state.status()) } == 0 {
        return Err(last_error("SetServiceStatus"));
    }
    Ok(())
}

/// The name of the service, in UTF-16 with a zero at its end, and what it does.
static PLAN: OnceLock<(Vec<u16>, ServiceBody)> = OnceLock::new();

/// The service, from the moment Windows has started it.
static SERVICE: OnceLock<Service> = OnceLock::new();

/// The number that the service ended with.
static ENDED: AtomicU32 = AtomicU32::new(0);

/// Runs this program as the service of this name, and comes back when the service has ended,
/// with the number that `body` gave back.
///
/// Only Windows' service manager can start a service. When the program was started in
/// another way, that is an error with the code [`NOT_STARTED_AS_A_SERVICE`], and `body` is
/// not run. A program calls this once.
pub fn run_as_service(name: &str, body: ServiceBody) -> Result<u32> {
    let (name, _) = PLAN.get_or_init(|| (name.encode_utf16().chain([0]).collect(), body));
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: name.as_ptr().cast_mut(),
            lpServiceProc: Some(service_main),
        },
        // An empty row ends the table.
        SERVICE_TABLE_ENTRYW {
            lpServiceName: null_mut(),
            lpServiceProc: None,
        },
    ];
    // SAFETY: the table ends with an empty row and lives until the call has returned. The
    // name in it ends with a zero and is never changed or freed: Windows does not write to
    // it. `service_main` is a function of the kind Windows calls here.
    if unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } == 0 {
        return Err(last_error("StartServiceCtrlDispatcherW"));
    }
    Ok(ENDED.load(Ordering::SeqCst))
}

/// Windows calls this on a thread of its own when it has started the service.
unsafe extern "system" fn service_main(_count: u32, _arguments: *mut PWSTR) {
    let Some((name, body)) = PLAN.get() else {
        return;
    };
    // Without a flag or a handle Windows can be told nothing. The program ends, and that is
    // what Windows then sees.
    let Ok(service) = begin(name) else { exit(1) };
    let code = body(service);
    ENDED.store(code, Ordering::SeqCst);
    // Once Windows knows this, the program may end at any moment.
    if service.report(State::Stopped(code)).is_err() {
        exit(1);
    }
}

/// Connects the service to what Windows tells it, and says that it is starting.
fn begin(name: &[u16]) -> Result<&'static Service> {
    let stop = StopFlag::new()?;
    // SAFETY: `name` is a UTF-16 string that ends with a zero. `on_control` is a function of
    // the kind Windows calls here, and the null pointer that it is given is never used.
    let handle = unsafe { RegisterServiceCtrlHandlerExW(name.as_ptr(), Some(on_control), null()) };
    if handle.is_null() {
        return Err(last_error("RegisterServiceCtrlHandlerExW"));
    }
    let handle = Handle(handle);
    tell(&handle, State::Starting)?;
    Ok(SERVICE.get_or_init(|| Service {
        stop,
        reported: Mutex::new(Reported {
            handle,
            state: State::Starting,
        }),
    }))
}

/// Windows calls this when it has something to tell the service.
unsafe extern "system" fn on_control(
    control: u32,
    _event: u32,
    _data: *mut c_void,
    _context: *mut c_void,
) -> u32 {
    match SERVICE.get() {
        Some(service) => service.control(control),
        // It says that it can be told to stop only later.
        None => ERROR_CALL_NOT_IMPLEMENTED,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_is_told_these_states() {
        let told = |state: State| {
            let status = state.status();
            assert_eq!(status.dwServiceType, SERVICE_WIN32_OWN_PROCESS);
            (
                status.dwCurrentState,
                status.dwControlsAccepted,
                status.dwWin32ExitCode,
                status.dwServiceSpecificExitCode,
                status.dwWaitHint,
            )
        };
        let stop = SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN;
        assert_eq!(
            told(State::Starting),
            (SERVICE_START_PENDING, 0, 0, 0, 10_000)
        );
        assert_eq!(told(State::Running), (SERVICE_RUNNING, stop, 0, 0, 0));
        assert_eq!(
            told(State::Stopping),
            (SERVICE_STOP_PENDING, 0, 0, 0, 10_000)
        );
        assert_eq!(told(State::Stopped(0)), (SERVICE_STOPPED, 0, 0, 0, 0));
        assert_eq!(told(State::Stopped(3)), (SERVICE_STOPPED, 0, 1066, 3, 0));
    }

    /// A service in this state that Windows knows nothing of.
    fn service(state: State) -> Service {
        Service {
            stop: StopFlag::new().unwrap(),
            reported: Mutex::new(Reported {
                handle: Handle(null_mut()),
                state,
            }),
        }
    }

    #[test]
    fn stop_and_shutdown_set_the_flag() {
        for control in [SERVICE_CONTROL_STOP, SERVICE_CONTROL_SHUTDOWN] {
            let service = service(State::Running);
            assert!(!service.stop_flag().is_set().unwrap());
            assert_eq!(service.control(SERVICE_CONTROL_INTERROGATE), NO_ERROR);
            // 2 is "pause", which the service does not know.
            assert_eq!(service.control(2), ERROR_CALL_NOT_IMPLEMENTED);
            assert!(!service.stop_flag().is_set().unwrap());
            assert_eq!(service.control(control), NO_ERROR);
            assert!(service.stop_flag().is_set().unwrap());
        }
    }

    #[test]
    fn a_state_never_goes_back() {
        // Windows refuses a report with this handle. So no error means that none was made.
        let service = service(State::Stopping);
        assert!(service.report(State::Running).is_ok());
        assert!(service.report(State::Stopping).is_ok());
        assert!(service.report(State::Stopped(0)).is_err());
        assert_eq!(service.reported().state, State::Stopping);
    }
}
