//! The message buses of the computer (D-Bus).

use std::{io, time::Duration};

use zbus::{
    Address,
    address::Transport,
    blocking::{Connection, connection},
};

/// How long a service may take to accept a call. It may have to be started
/// first.
const PATIENCE: Duration = Duration::from_secs(30);

/// A bus.
#[derive(Debug, Clone, Default)]
pub(super) enum Bus {
    /// The one for the programs of the user.
    #[default]
    Session,
    /// The one for the services of the computer.
    System,
    /// Another one. For tests.
    #[cfg(test)]
    At(String),
}

impl Bus {
    /// Connects to the bus.
    ///
    /// The environment can name a bus on another computer. What is told to a
    /// bus, for example the path of a database, is only for this one, so there
    /// is no connection then.
    pub(super) fn connect(&self) -> zbus::Result<Connection> {
        let address = match self {
            Self::Session => Address::session()?,
            Self::System => Address::system()?,
            #[cfg(test)]
            Self::At(address) => address.as_str().try_into()?,
        };
        if !matches!(address.transport(), Transport::Unix(_)) {
            return Err(zbus::Error::Address("not on this computer".to_owned()));
        }
        let builder = connection::Builder::address(address)?;
        builder.method_timeout(PATIENCE).build()
    }
}

/// Keeps the kind of an error and drops its text, which can contain a path.
#[allow(clippy::needless_pass_by_value)]
pub(super) fn error(error: zbus::Error) -> io::Error {
    match error {
        zbus::Error::InputOutput(error) => error.kind().into(),
        // There is a bus, but no service, or one that cannot do this.
        zbus::Error::MethodError(..) | zbus::Error::Address(_) => io::ErrorKind::Unsupported.into(),
        _ => io::ErrorKind::Other.into(),
    }
}

/// Buses for tests, so that nothing reaches the desktop of the user.
#[cfg(test)]
pub(super) mod testing {
    use std::{
        io::{BufRead, BufReader},
        process::{Child, Command, Stdio},
    };

    use super::Bus;
    use crate::testing::{TestFolder, skip};

    /// A bus without any services.
    pub(in crate::linux) struct TestBus {
        daemon: Child,
        pub(in crate::linux) address: String,
        _folder: TestFolder,
    }

    impl TestBus {
        /// The bus, or `None` with a note if there is no program for it.
        pub(in crate::linux) fn start() -> Option<Self> {
            let folder = TestFolder::new();
            let configuration = folder.path().join("bus.conf");
            let text = format!(
                "<busconfig><type>session</type><listen>unix:dir={}</listen>\
                 <policy context=\"default\"><allow send_destination=\"*\" eavesdrop=\"true\"/>\
                 <allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>",
                folder.path().display()
            );
            std::fs::write(&configuration, text).unwrap();
            let daemon = Command::new("dbus-daemon")
                .arg(format!("--config-file={}", configuration.display()))
                .args(["--nofork", "--print-address"])
                .stdout(Stdio::piped())
                .spawn();
            let Ok(mut daemon) = daemon else {
                skip("dbus-daemon", "not installed");
                return None;
            };
            let mut address = String::new();
            let output = daemon.stdout.take().unwrap();
            BufReader::new(output).read_line(&mut address).unwrap();
            Some(Self {
                daemon,
                address: address.trim().to_owned(),
                _folder: folder,
            })
        }

        pub(in crate::linux) fn bus(&self) -> Bus {
            Bus::At(self.address.clone())
        }
    }

    impl Drop for TestBus {
        fn drop(&mut self) {
            let _ = self.daemon.kill();
            let _ = self.daemon.wait();
        }
    }

    #[test]
    fn a_bus_on_another_computer_is_not_used() {
        // Port 9 of this computer, in case the check is missing.
        for address in ["tcp:host=127.0.0.1,port=9", "unixexec:path=true"] {
            let result = Bus::At(address.to_owned()).connect();
            assert!(
                matches!(result, Err(zbus::Error::Address(_))),
                "{address}: {result:?}"
            );
        }
    }
}
