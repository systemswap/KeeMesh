//! The trash, by the "XDG Desktop Portal".
//!
//! The desktop knows where the trash of each drive is and remembers where a
//! file came from.

use std::{fs::File, io, path::Path};

use zbus::zvariant::Fd;

use super::{
    bus::{Bus, error},
    portal::{OBJECT, SERVICE},
};
use crate::Trash;

const TRASH: &str = "org.freedesktop.portal.Trash";

/// The answer if the file is in the trash. Zero is a failure, and other values
/// have no meaning yet.
const SUCCEEDED: u32 = 1;

/// The trash of the desktop.
#[derive(Debug, Default)]
pub(crate) struct DesktopTrash {
    bus: Bus,
}

impl Trash for DesktopTrash {
    /// The desktop gets the open file and finds its name itself.
    fn take(&self, _: &Path, file: &File) -> io::Result<()> {
        let connection = self.bus.connect().map_err(error)?;
        let arguments = (Fd::from(file),);
        let reply = connection
            .call_method(Some(SERVICE), OBJECT, Some(TRASH), "TrashFile", &arguments)
            .map_err(error)?;
        let result: u32 = reply.body().deserialize().map_err(error)?;
        if result == SUCCEEDED {
            Ok(())
        } else {
            Err(io::ErrorKind::Other.into())
        }
    }
}

/// Plays the desktop on a bus of its own. Nothing gets into the trash of the
/// user.
#[cfg(test)]
mod tests {
    use std::{fs, os::fd::AsRawFd, path::PathBuf};

    use rustix::fs::{OFlags, fcntl_getfl};
    use zbus::{
        blocking::{Connection, connection::Builder},
        zvariant::OwnedFd,
    };

    use super::*;
    use crate::{linux::bus::testing::TestBus, testing::TestFolder};

    /// A trash that is a folder and gives this answer.
    struct Desktop {
        trash: PathBuf,
        answer: u32,
    }

    #[zbus::interface(name = "org.freedesktop.portal.Trash")]
    #[allow(clippy::needless_pass_by_value)]
    impl Desktop {
        fn trash_file(&self, file: OwnedFd) -> u32 {
            let file = std::os::fd::OwnedFd::from(file);
            // The desktop accepts only a file that the caller may change.
            let access = fcntl_getfl(&file).unwrap() & OFlags::ACCMODE;
            if access != OFlags::RDWR {
                return 0;
            }
            if self.answer == 1 {
                let link = format!("/proc/self/fd/{}", file.as_raw_fd());
                let path = fs::read_link(link).unwrap();
                fs::rename(&path, self.trash.join(path.file_name().unwrap())).unwrap();
            }
            self.answer
        }
    }

    fn start(bus: &TestBus, trash: &TestFolder, answer: u32) -> Connection {
        let desktop = Desktop {
            trash: trash.path().to_owned(),
            answer,
        };
        Builder::address(bus.address.as_str())
            .and_then(|builder| builder.serve_at(OBJECT, desktop))
            .and_then(|builder| builder.name(SERVICE)?.build())
            .unwrap()
    }

    fn take(bus: &TestBus, path: &Path) -> io::Result<()> {
        let mut options = File::options();
        let file = options.read(true).write(true).open(path).unwrap();
        DesktopTrash { bus: bus.bus() }.take(path, &file)
    }

    #[test]
    fn the_desktop_takes_the_file() {
        let Some(bus) = TestBus::start() else { return };
        let (folder, trash) = (TestFolder::new(), TestFolder::new());
        let path = folder.path().join("a b.kdbx");
        fs::write(&path, "content").unwrap();
        let _desktop = start(&bus, &trash, 1);
        take(&bus, &path).unwrap();
        assert_eq!(folder.names(), [""; 0]);
        assert_eq!(fs::read(trash.path().join("a b.kdbx")).unwrap(), b"content");
    }

    #[test]
    fn a_file_that_nobody_takes_is_reported() {
        let Some(bus) = TestBus::start() else { return };
        let (folder, trash) = (TestFolder::new(), TestFolder::new());
        let path = folder.path().join("a.kdbx");
        fs::write(&path, "content").unwrap();
        // Without a desktop.
        let error = take(&bus, &path).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Unsupported);
        // No drive has to have a trash. A value without a meaning is no yes.
        for answer in [0, 2] {
            let desktop = start(&bus, &trash, answer);
            assert!(take(&bus, &path).is_err(), "{answer}");
            desktop.close().unwrap();
        }
        assert_eq!(fs::read(&path).unwrap(), b"content");
    }
}
