//! What concerns the program as a whole: the clock and what is left after a crash.

use std::{io, time::Duration};

use windows::{
    Win32::System::{
        Diagnostics::Debug::{
            GetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode,
            THREAD_ERROR_MODE,
        },
        ErrorReporting::{WER_FAULT_REPORTING_FLAG_NOHEAP, WerAddExcludedApplication, WerSetFlags},
        SystemInformation::GetTickCount64,
    },
    core::PCWSTR,
};

use super::{system_error, wide};

/// The time since the start of the computer, with standby and hibernation. It goes
/// on in steps of up to 16 milliseconds.
pub(crate) fn since_start() -> Duration {
    // SAFETY: The call has no conditions.
    #[allow(unsafe_code)]
    let milliseconds = unsafe { GetTickCount64() };
    Duration::from_millis(milliseconds)
}

/// Keeps Windows from writing the memory of the program into a file after a crash and
/// from sending a report with parts of it to its vendor.
///
/// # Errors
///
/// The first error of the system. Everything that is possible is done all the same.
pub(crate) fn forbid_memory_dumps() -> io::Result<()> {
    // SAFETY: The calls take numbers and have no conditions. The mode is that of the
    // whole program, which is what is wanted.
    #[allow(unsafe_code)]
    let without_heap = unsafe {
        // No report for a crash. The other one keeps the program from standing still
        // with a question of the system if a drive is taken away.
        let mode = THREAD_ERROR_MODE(GetErrorMode());
        SetErrorMode(mode | SEM_NOGPFAULTERRORBOX | SEM_FAILCRITICALERRORS);
        // If there is one all the same, it is at least without the memory in which
        // the databases are.
        WerSetFlags(WER_FAULT_REPORTING_FLAG_NOHEAP)
    };
    let excluded = exclude_from_reports();
    without_heap.map_err(system_error)?;
    excluded
}

/// Some ways to end a program go past its error mode. This one is a note of the user
/// for all programs with this file name, and it stays.
fn exclude_from_reports() -> io::Result<()> {
    let name = name_of_program()?;
    // SAFETY: The text ends with a zero and lives until the end of the call.
    #[allow(unsafe_code)]
    unsafe { WerAddExcludedApplication(PCWSTR(name.as_ptr()), false) }.map_err(system_error)
}

fn name_of_program() -> io::Result<Vec<u16>> {
    let program = std::env::current_exe()?;
    wide(program.file_name().ok_or(io::ErrorKind::NotFound)?)
}

#[cfg(test)]
mod tests {
    use windows::Win32::{
        Foundation::E_NOTIMPL,
        System::{
            ErrorReporting::{WerGetFlags, WerRemoveExcludedApplication},
            Threading::GetCurrentProcess,
        },
    };

    use super::*;

    #[test]
    #[allow(unsafe_code)]
    fn a_crash_leaves_no_dump() {
        for _ in 0..2 {
            forbid_memory_dumps().unwrap();
        }
        // SAFETY: The calls take numbers, and a text that lives long enough.
        unsafe {
            assert!(GetErrorMode() & SEM_NOGPFAULTERRORBOX.0 != 0);
            match WerGetFlags(GetCurrentProcess()) {
                Ok(flags) => assert!(flags.0 & WER_FAULT_REPORTING_FLAG_NOHEAP.0 != 0),
                Err(error) => assert_eq!(error.code(), E_NOTIMPL),
            }
            // It is there, and the test leaves nothing behind.
            let name = name_of_program().unwrap();
            WerRemoveExcludedApplication(PCWSTR(name.as_ptr()), false).unwrap();
        }
    }
}
