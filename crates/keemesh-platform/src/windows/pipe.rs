//! Named pipes, with a limit for how long everything may take.
//!
//! A call that waits for the other side could do so for ever. So every one is only begun,
//! and called off when its time is over. Such a handle must not be used for the reading and
//! writing of the standard library, which would take "begun" for "done".

use std::{
    fs::File,
    io::{self, Read, Write},
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
    },
    path::Path,
    time::Instant,
};

use windows::{
    Win32::{
        Foundation::{ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL, WAIT_OBJECT_0},
        Security::{
            Authorization::{
                ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
            },
            PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
        },
        Storage::FileSystem::{
            FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX, ReadFile,
            SECURITY_ANONYMOUS, WriteFile,
        },
        System::{
            IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
            Pipes::{
                ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeServerProcessId,
                PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
                PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
            },
            Threading::{
                CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
            },
        },
    },
    core::{Error, Owned, PCWSTR},
};

use super::{system_error, wide};

/// What the system keeps of each direction until the other side reads it. A request with a
/// few files has room, and so has every answer.
const ROOM: u32 = 64 * 1024;

/// Something that happens once.
#[derive(Debug)]
pub(super) struct Event(OwnedHandle);

impl Event {
    pub(super) fn new() -> io::Result<Self> {
        // SAFETY: The event has no name and no rights of its own. The handle belongs to nobody
        // else and is closed once, with the result.
        #[allow(unsafe_code)]
        unsafe {
            let event = CreateEventW(None, true, false, None).map_err(system_error)?;
            Ok(Self(OwnedHandle::from_raw_handle(event.0)))
        }
    }

    /// It has happened now.
    pub(super) fn set(&self) {
        // SAFETY: The handle is open. This cannot fail for an event.
        #[allow(unsafe_code)]
        let _ = unsafe { SetEvent(self.handle()) };
    }

    /// Whether it has happened.
    pub(super) fn has_happened(&self) -> bool {
        // SAFETY: The handle is open.
        #[allow(unsafe_code)]
        let answer = unsafe { WaitForSingleObject(self.handle(), 0) };
        answer == WAIT_OBJECT_0
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }
}

/// How the waiting for a further start ends.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Visit {
    /// Somebody is connected.
    Here,
    /// The event has happened before.
    CalledOff,
}

/// One end of a named pipe.
#[derive(Debug)]
pub(super) struct Pipe(OwnedHandle);

impl Pipe {
    /// A pipe to which nobody is connected yet. Programs on other computers cannot connect.
    ///
    /// `rights` say whose the pipe is and who may use it, in the language of security
    /// descriptors. With `is_first` this fails if there is a pipe with this name already.
    ///
    /// # Errors
    ///
    /// The errors of the system.
    pub(super) fn create(name: &str, rights: &str, is_first: bool) -> io::Result<Self> {
        let (name, rights) = (wide(name)?, wide(rights)?);
        let mut access = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
        if is_first {
            access |= FILE_FLAG_FIRST_PIPE_INSTANCE;
        }
        let mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: Both texts end with a zero and live until the end of the function. The
        // descriptor belongs to the caller and is given back once, by `_descriptor`, after the
        // last use. The handle belongs to nobody else and is closed once, with the result.
        #[allow(unsafe_code)]
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(rights.as_ptr()),
                SDDL_REVISION_1,
                &raw mut descriptor,
                None,
            )
            .map_err(system_error)?;
            let _descriptor = Owned::new(HLOCAL(descriptor.0));
            let attributes = SECURITY_ATTRIBUTES {
                nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).unwrap_or(0),
                lpSecurityDescriptor: descriptor.0,
                bInheritHandle: false.into(),
            };
            let pipe = CreateNamedPipeW(
                PCWSTR(name.as_ptr()),
                access,
                mode,
                PIPE_UNLIMITED_INSTANCES,
                ROOM,
                ROOM,
                0,
                Some(&raw const attributes),
            );
            if pipe.is_invalid() {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(OwnedHandle::from_raw_handle(pipe.0)))
        }
    }

    /// Connects to a pipe with this name, if somebody waits there. Whoever that is learns
    /// nothing of this program and cannot act in its name.
    ///
    /// # Errors
    ///
    /// The errors of the system.
    pub(super) fn open(name: &str) -> io::Result<Self> {
        let pipe = File::options()
            .read(true)
            .write(true)
            .custom_flags(FILE_FLAG_OVERLAPPED.0)
            .security_qos_flags(SECURITY_ANONYMOUS.0)
            .open(Path::new(name))?;
        Ok(Self(pipe.into()))
    }

    /// The program that has created the pipe.
    ///
    /// # Errors
    ///
    /// The errors of the system.
    pub(super) fn creator(&self) -> io::Result<u32> {
        let mut number = 0;
        // SAFETY: The handle is open, and the place has the type that the call fills.
        #[allow(unsafe_code)]
        unsafe { GetNamedPipeServerProcessId(self.handle(), &raw mut number) }
            .map_err(system_error)?;
        Ok(number)
    }

    /// Waits until somebody connects to this pipe, however long that takes.
    ///
    /// # Errors
    ///
    /// The errors of the system, also that somebody was here and has gone again.
    pub(super) fn wait_for_visit(&self, called_off: &Event) -> io::Result<Visit> {
        // SAFETY: `perform` keeps to what such a call needs.
        #[allow(unsafe_code)]
        let begin = |pipe, operation| unsafe { ConnectNamedPipe(pipe, Some(operation)) };
        let was_here = ERROR_PIPE_CONNECTED.0.cast_signed();
        match self.perform(begin, Some(called_off), None) {
            Ok(_) => Ok(Visit::Here),
            // Somebody was faster than this call.
            Err(error) if error.raw_os_error() == Some(was_here) => Ok(Visit::Here),
            Err(error) if error.kind() == io::ErrorKind::TimedOut => Ok(Visit::CalledOff),
            Err(error) => Err(error),
        }
    }

    /// The pipe for everything that has to happen up to this moment. The other side cannot
    /// stretch it by sending one byte after the other.
    pub(super) fn until(&self, until: Instant) -> Timed<'_> {
        Timed { pipe: self, until }
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }

    /// Begins an operation and waits for its end, up to this moment or until the event
    /// happens. Then it is called off, and the error is [`io::ErrorKind::TimedOut`].
    ///
    /// The operation is over in every case when this returns: the system uses neither its
    /// state nor the memory that it reads or fills any more.
    fn perform(
        &self,
        begin: impl FnOnce(HANDLE, *mut OVERLAPPED) -> Result<(), Error>,
        called_off: Option<&Event>,
        until: Option<Instant>,
    ) -> io::Result<usize> {
        let is_over = Event::new()?;
        let mut operation = OVERLAPPED {
            hEvent: is_over.handle(),
            ..OVERLAPPED::default()
        };
        let operation = &raw mut operation;
        match begin(self.handle(), operation) {
            Ok(()) => {}
            Err(error) if error.code() == ERROR_IO_PENDING.to_hresult() => {}
            // Nothing has begun.
            Err(error) => return Err(system_error(error)),
        }
        let wait = until.map_or(INFINITE, |until| {
            let left = until.saturating_duration_since(Instant::now());
            u32::try_from(left.as_millis()).unwrap_or(INFINITE - 1)
        });
        let events = [Some(is_over.handle()), called_off.map(Event::handle)];
        let events: Vec<HANDLE> = events.into_iter().flatten().collect();
        let mut count = 0;
        // SAFETY: The handles are open. The state of the operation is at its place until the
        // last call has returned, and that one waits for the end of the operation.
        #[allow(unsafe_code)]
        unsafe {
            if WaitForMultipleObjects(&events, false, wait) != WAIT_OBJECT_0 {
                // This fails if it has ended by itself meanwhile, which is as good.
                let _ = CancelIoEx(self.handle(), Some(operation));
            }
            GetOverlappedResult(self.handle(), operation, &raw mut count, true)
                .map_err(system_error)?;
        }
        Ok(usize::try_from(count).unwrap_or(0))
    }
}

impl AsRawHandle for Pipe {
    fn as_raw_handle(&self) -> RawHandle {
        self.0.as_raw_handle()
    }
}

/// See [`Pipe::until`].
#[derive(Debug)]
pub(crate) struct Timed<'a> {
    pipe: &'a Pipe,
    until: Instant,
}

impl Read for Timed<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        // SAFETY: `perform` returns when the system does not use the buffer any more.
        #[allow(unsafe_code)]
        let begin =
            |pipe, operation| unsafe { ReadFile(pipe, Some(buffer), None, Some(operation)) };
        match self.pipe.perform(begin, None, Some(self.until)) {
            // The other side has gone.
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(0),
            result => result,
        }
    }
}

impl Write for Timed<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        // SAFETY: As above.
        #[allow(unsafe_code)]
        let begin = |pipe, operation| unsafe { WriteFile(pipe, Some(data), None, Some(operation)) };
        self.pipe.perform(begin, None, Some(self.until))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
