//! The socket through which further starts reach the running program.
//!
//! Where it is stands in the file with the lock of the configuration.

#[cfg(test)]
mod tests;

use std::{
    ffi::OsString,
    fs::{self, DirBuilder, File, Permissions},
    io::{self, Read, Write},
    os::{
        fd::{AsFd, AsRawFd},
        unix::{
            ffi::{OsStrExt, OsStringExt},
            fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt},
            net::{SocketAddr, UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use rustix::{
    net::{
        AddressFamily, Shutdown, SocketAddrUnix, SocketFlags, SocketType, connect, shutdown,
        socket_with, sockopt,
    },
    process::{Uid, geteuid},
};

/// How many names are tried if something else has the first one.
const NAMES: u32 = 8;

/// No path to a socket is longer.
const LONGEST_ADDRESS: u64 = 4096;

/// Who talks here, and where sockets belong.
#[derive(Debug, Clone)]
pub(crate) struct Environment {
    /// Whose programs talk to each other.
    user: Uid,
    /// The folder of the system for sockets, if there is one.
    runtime: Option<PathBuf>,
}

impl Environment {
    pub(crate) fn of_system() -> Self {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        Self {
            user: geteuid(),
            // By the "XDG Base Directory Specification", a relative path is
            // invalid.
            runtime: runtime.filter(|folder| folder.is_absolute()),
        }
    }

    /// Opens a socket for the program that has locked the file `lock`, and notes there
    /// where it is.
    ///
    /// The folder of the system for this purpose belongs to the user, it is on this
    /// computer, and it is emptied when the user signs out. Where there is none, or not
    /// such a one, the folder of the lock takes its place. A folder for temporary files
    /// does not: everybody can write there and take the name first.
    pub(crate) fn listen(&self, lock: &Path) -> io::Result<(Endpoint, Visitors)> {
        // Each configuration has its own lock, and with it a name of its own.
        let file = fs::metadata(lock)?;
        let name = format!("{:x}-{:x}", file.dev(), file.ino());
        let in_runtime = || {
            let folder = self.runtime.as_ref()?.join("keemesh");
            // It can be there already. What counts is what is found now.
            let _ = DirBuilder::new().mode(0o700).create(&folder);
            is_own(&folder)
                .then(|| listen_in(&folder, &name).ok())
                .flatten()
        };
        let (listener, path) = match in_runtime() {
            Some(found) => found,
            None => listen_in(lock.parent().unwrap_or(Path::new("/")), &name)?,
        };
        let listener = Arc::new(listener);
        let endpoint = Endpoint {
            listener: Arc::clone(&listener),
            path,
            lock: lock.to_owned(),
        };
        let mut address = endpoint.path.as_os_str().as_bytes().to_vec();
        // Without it, the address has just been written in part.
        address.push(0);
        fs::write(lock, address)?;
        let visitors = Visitors {
            listener,
            user: self.user,
        };
        Ok((endpoint, visitors))
    }

    /// Connects to the program that has locked the file `lock`. Never waits: if too many
    /// others do already, this is an error.
    pub(crate) fn connect(&self, lock: &Path) -> io::Result<Connection> {
        let path = address_in(lock)?.ok_or(io::ErrorKind::NotFound)?;
        let stream = connect_to(&path)?;
        // The paths are nobody else's business.
        if !is_from(self.user, &stream) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(Connection(stream))
    }
}

/// The socket of the running program. Nobody can connect any more once it is dropped.
#[derive(Debug)]
pub(crate) struct Endpoint {
    listener: Arc<UnixListener>,
    /// Its name in the file system.
    path: PathBuf,
    /// The file in which this name stands.
    lock: PathBuf,
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        // The lock is still there, so both files belong to this program.
        let _ = fs::write(&self.lock, "");
        let _ = fs::remove_file(&self.path);
        // Ends the iterator.
        let _ = shutdown(&*self.listener, Shutdown::Both);
    }
}

/// Waits for further starts of the program. There is an error for a connection that
/// has failed or comes from somebody else. It ends with the [`Endpoint`].
#[derive(Debug)]
pub(crate) struct Visitors {
    listener: Arc<UnixListener>,
    user: Uid,
}

impl Iterator for Visitors {
    type Item = io::Result<Connection>;

    fn next(&mut self) -> Option<io::Result<Connection>> {
        match self.listener.accept() {
            Ok((stream, _)) if is_from(self.user, &stream) => Some(Ok(Connection(stream))),
            Ok(_) => Some(Err(io::ErrorKind::PermissionDenied.into())),
            // The socket was shut down.
            Err(error) if error.kind() == io::ErrorKind::InvalidInput => None,
            Err(error) => Some(Err(error)),
        }
    }
}

/// Where the program that has the lock can be reached, unless it has just started or is
/// about to end.
fn address_in(lock: &Path) -> io::Result<Option<PathBuf>> {
    // Nothing else is read: a pipe would have no end, and nobody would ever be told.
    if !fs::metadata(lock)?.is_file() {
        return Ok(None);
    }
    let mut content = Vec::new();
    File::open(lock)?
        .take(LONGEST_ADDRESS)
        .read_to_end(&mut content)?;
    let is_whole = content.pop() == Some(0) && !content.contains(&0);
    let address = PathBuf::from(OsString::from_vec(content));
    Ok(Some(address).filter(|address| is_whole && address.is_absolute()))
}

/// Whether only the user can put something into the folder.
fn is_own(folder: &Path) -> bool {
    let user = geteuid().as_raw();
    fs::symlink_metadata(folder)
        .is_ok_and(|folder| folder.is_dir() && folder.uid() == user && folder.mode() & 0o022 == 0)
}

fn listen_in(folder: &Path, name: &str) -> io::Result<(UnixListener, PathBuf)> {
    for number in 0..NAMES {
        let end = match number {
            0 => String::new(),
            number => format!("-{number}"),
        };
        let path = folder.join(format!("{name}{end}.socket"));
        // A socket with this name is left over from a program that crashed:
        // the one that holds the lock is this one. Everything else belongs to
        // somebody who will miss it.
        match fs::symlink_metadata(&path) {
            Ok(there) if there.file_type().is_socket() => fs::remove_file(&path)?,
            Ok(_) => continue,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let listener = UnixListener::bind(Address::of(&path)?.path)?;
        // Whoever cannot write to a socket cannot connect to it. This comes
        // after `is_from` for every connection, not in place of it.
        fs::set_permissions(&path, Permissions::from_mode(0o600))?;
        return Ok((listener, path));
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// The name of a socket as the system takes it.
struct Address {
    path: PathBuf,
    /// Has to stay open as long as `path` is used.
    _folder: Option<File>,
}

impl Address {
    /// The system takes 107 bytes at most. A longer path goes through the
    /// folder, which is opened for that.
    fn of(path: &Path) -> io::Result<Self> {
        if SocketAddr::from_pathname(path).is_ok() {
            return Ok(Self {
                path: path.to_owned(),
                _folder: None,
            });
        }
        let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        let folder = File::open(folder)?;
        let short = PathBuf::from(format!("/proc/self/fd/{}", folder.as_raw_fd()));
        Ok(Self {
            path: short.join(name),
            _folder: Some(folder),
        })
    }
}

fn connect_to(path: &Path) -> io::Result<UnixStream> {
    let address = Address::of(path)?;
    let flags = SocketFlags::CLOEXEC | SocketFlags::NONBLOCK;
    let socket = socket_with(AddressFamily::UNIX, SocketType::STREAM, flags, None)?;
    connect(&socket, &SocketAddrUnix::new(&address.path)?)?;
    let stream = UnixStream::from(socket);
    stream.set_nonblocking(false)?;
    Ok(stream)
}

/// Whether the program at the other end belongs to this user. The system
/// answers that, not the other program.
fn is_from(user: Uid, stream: impl AsFd) -> bool {
    sockopt::socket_peercred(stream).is_ok_and(|peer| peer.uid == user)
}

/// A connection to another start of the program.
#[derive(Debug)]
pub(crate) struct Connection(UnixStream);

impl Connection {
    /// The connection for everything that has to happen up to this moment. The other side
    /// cannot stretch it by sending one byte after the other.
    pub(crate) fn until(&self, until: Instant) -> Timed<'_> {
        Timed {
            stream: &self.0,
            until,
        }
    }
}

/// See [`Connection::until`].
pub(crate) struct Timed<'a> {
    stream: &'a UnixStream,
    until: Instant,
}

impl Timed<'_> {
    fn left(&self) -> io::Result<Duration> {
        let left = self.until.saturating_duration_since(Instant::now());
        // Zero would stand for "for ever".
        Some(left)
            .filter(|left| !left.is_zero())
            .ok_or_else(|| io::ErrorKind::TimedOut.into())
    }
}

impl Read for Timed<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.stream.set_read_timeout(Some(self.left()?))?;
        self.stream.read(buffer)
    }
}

impl Write for Timed<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.stream.set_write_timeout(Some(self.left()?))?;
        self.stream.write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
