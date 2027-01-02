//! The named pipe through which further starts reach the running program.
//!
//! Its name comes from the file with the lock of the configuration, so each configuration has
//! its own. The names of pipes are the same for all users of a computer, and everybody can
//! create one with any name. So the pipe belongs to the user and lets nobody else in, and who
//! connects looks first whose it is. Somebody who has taken the name can keep two starts from
//! talking to each other, but learns nothing, and the lock still counts.

#[cfg(test)]
mod tests;

use std::{io, path::Path, sync::Arc, time::Instant};

use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

use super::{
    identity::{own_user, owner_of},
    number_of, open_for_a_look,
    pipe::{Event, Pipe, Timed, Visit},
};

/// Who talks here.
#[derive(Debug, Clone)]
pub(crate) struct Environment {
    /// Whose programs talk to each other. Without it, nobody does.
    user: Option<String>,
}

impl Environment {
    pub(crate) fn of_system() -> Self {
        Self {
            user: own_user().ok(),
        }
    }

    fn user(&self) -> io::Result<&str> {
        let user = self.user.as_deref();
        user.ok_or_else(|| io::ErrorKind::PermissionDenied.into())
    }

    /// Opens a pipe for the program that has locked the file `lock`.
    ///
    /// The name can still be taken for a moment, by the program that had the lock before. The
    /// visitors try it again then.
    pub(crate) fn listen(&self, lock: &Path) -> io::Result<(Endpoint, Visitors)> {
        let (name, rights) = (name_for(lock)?, only_for(self.user()?));
        let is_over = Arc::new(Event::new()?);
        let visitors = Visitors {
            waiting: Pipe::create(&name, &rights, true).ok(),
            name,
            rights,
            is_over: Arc::clone(&is_over),
        };
        Ok((Endpoint { is_over }, visitors))
    }

    /// Connects to the program that has locked the file `lock`, and lets it come to the front.
    /// Never waits: if it is just taking somebody else, this is an error.
    pub(crate) fn connect(&self, lock: &Path) -> io::Result<Connection> {
        let pipe = Pipe::open(&name_for(lock)?)?;
        // The paths are nobody else's business. The system answers this, not the other program.
        if owner_of(&pipe)? != self.user()? {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if let Ok(program) = pipe.creator() {
            // The user has just started this program, so it may come to the front, and only it
            // can pass that on. Where it may not, the window asks for attention.
            // SAFETY: The call takes a number and has no conditions.
            #[allow(unsafe_code)]
            let _ = unsafe { AllowSetForegroundWindow(program) };
        }
        Ok(Connection(pipe))
    }
}

/// The name of the pipe that belongs to a lock.
///
/// A file has one number, however its path is written. What stands in the file could not tell
/// more: nobody can read a file that is locked.
fn name_for(lock: &Path) -> io::Result<String> {
    let number = number_of(&open_for_a_look(lock, false)?)?;
    let number = number.ok_or(io::ErrorKind::Unsupported)?;
    Ok(format!(
        r"\\.\pipe\KeeMesh-{:x}-{:x}",
        number.device, number.file
    ))
}

/// A security descriptor for something that belongs to this user and is for nobody else, not
/// even for administrators. The owner has to be named: for a program with the rights of an
/// administrator, it would be their group.
fn only_for(user: &str) -> String {
    format!("O:{user}D:P(A;;GA;;;{user})")
}

/// The pipe of the running program. Nobody can connect any more once it is dropped.
#[derive(Debug)]
pub(crate) struct Endpoint {
    is_over: Arc<Event>,
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        // Ends the iterator, which has the pipe.
        self.is_over.set();
    }
}

/// Waits for further starts of the program. There is an error for a connection that has
/// failed, and as long as somebody else has the name. It ends with the [`Endpoint`].
#[derive(Debug)]
pub(crate) struct Visitors {
    /// The end to which nobody is connected yet.
    waiting: Option<Pipe>,
    name: String,
    rights: String,
    is_over: Arc<Event>,
}

impl Iterator for Visitors {
    type Item = io::Result<Connection>;

    fn next(&mut self) -> Option<io::Result<Connection>> {
        // Without an own one that is open, a pipe with this name would be somebody else's. Then
        // this must not become a part of it.
        let waiting = match self.waiting.take() {
            Some(waiting) => Ok(waiting),
            None => Pipe::create(&self.name, &self.rights, true),
        };
        let waiting = match waiting {
            Ok(waiting) => waiting,
            Err(_) if self.is_over.has_happened() => return None,
            Err(error) => return Some(Err(error)),
        };
        let visit = waiting.wait_for_visit(&self.is_over);
        if matches!(visit, Ok(Visit::CalledOff)) {
            return None;
        }
        // Before the other one can be closed, so that the name is never free.
        self.waiting = Pipe::create(&self.name, &self.rights, false).ok();
        Some(visit.map(|_| Connection(waiting)))
    }
}

/// A connection to another start of the program.
#[derive(Debug)]
pub(crate) struct Connection(Pipe);

impl Connection {
    /// The connection for everything that has to happen up to this moment.
    pub(crate) fn until(&self, until: Instant) -> Timed<'_> {
        self.0.until(until)
    }
}
