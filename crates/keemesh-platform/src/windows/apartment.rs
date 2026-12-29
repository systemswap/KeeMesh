//! A thread for the parts of the system that are built with COM.

use std::{io, thread};

use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};

use super::system_error;

/// Does something with objects of the desktop, in a thread of its own.
///
/// A thread has to be registered for COM before, and the desktop wants to have one that
/// belongs to its objects alone. A thread of the caller could be registered in another
/// way.
///
/// # Errors
///
/// Those of `act`, and those of the system if there is no such thread.
pub(crate) fn in_apartment<T: Send>(act: impl FnOnce() -> io::Result<T> + Send) -> io::Result<T> {
    thread::scope(|scope| {
        let thread = thread::Builder::new().name("desktop".into());
        let run = || {
            let _apartment = Apartment::enter()?;
            act()
        };
        let running = thread.spawn_scoped(scope, run)?;
        running
            .join()
            .unwrap_or_else(|_| Err(io::ErrorKind::Other.into()))
    })
}

/// The registration of this thread. It ends after everything that was made in it.
struct Apartment;

impl Apartment {
    fn enter() -> io::Result<Self> {
        // SAFETY: The thread is new, so nobody else has registered it. Every successful
        // call has its counterpart in `drop`.
        #[allow(unsafe_code)]
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }
            .ok()
            .map_err(system_error)?;
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: The thread was registered once, and all objects are gone.
        #[allow(unsafe_code)]
        unsafe {
            CoUninitialize();
        }
    }
}
