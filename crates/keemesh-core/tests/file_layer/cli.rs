//! Calls the installed `keepassxc-cli` as an independent second opinion.

use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use crate::{
    optional::{Tool, skip},
    support::{TestKey, scratch_file},
};

pub(crate) struct Cli {
    /// Home folder for the tool, so that it never touches the settings of
    /// the user.
    home: PathBuf,
}

impl Cli {
    /// The tool, or `None` with a note if it is not installed.
    pub(crate) fn find() -> Option<Self> {
        let home = scratch_file("home");
        std::fs::create_dir_all(&home).expect("a home folder for the tool");
        let cli = Cli { home };
        let found = cli.command().arg("--version").output();
        if found.is_ok_and(|output| output.status.success()) {
            Some(cli)
        } else {
            skip(Tool::KeepassxcCli, "not installed");
            None
        }
    }

    /// The whole database as XML, or what the tool says. For KDBX 4 it leaves
    /// out the contents of attachments.
    pub(crate) fn export(&self, file: &Path, key: &TestKey) -> Result<Vec<u8>, String> {
        self.call(&["export", "-q", "-f", "xml"], file, &[], key)
    }

    /// Like [`Cli::export`] for a file that is only in memory.
    pub(crate) fn export_data(&self, data: &[u8], key: &TestKey) -> Result<Vec<u8>, String> {
        let file = scratch_file("saved.kdbx");
        std::fs::write(&file, data).expect("a test file");
        self.export(&file, key)
    }

    /// The content of an attachment. The entry is a path such as
    /// `/Group/Title`.
    pub(crate) fn attachment(
        &self,
        file: &Path,
        entry: &str,
        name: &str,
        key: &TestKey,
    ) -> Result<Vec<u8>, String> {
        // To a file and not to the standard output, where the tool changes
        // bytes that are no text.
        let target = scratch_file("attachment");
        let after = [entry, name, target.to_str().expect("UTF-8")];
        self.call(&["attachment-export", "-q"], file, &after, key)?;
        Ok(std::fs::read(&target).expect("the attachment"))
    }

    fn command(&self) -> Command {
        let mut command = Command::new("keepassxc-cli");
        command
            .env("HOME", &self.home)
            .env("XDG_CONFIG_HOME", self.home.join("config"))
            .env("XDG_CACHE_HOME", self.home.join("cache"))
            .env("LC_ALL", "C.UTF-8");
        command
    }

    /// Calls the tool: a command with its options, the file, and what follows
    /// it. Returns what it writes to the standard output, or its messages.
    pub(crate) fn call(
        &self,
        before: &[&str],
        file: &Path,
        after: &[&str],
        key: &TestKey,
    ) -> Result<Vec<u8>, String> {
        let mut command = self.command();
        command.args(before);
        if let Some(content) = &key.key_file {
            let path = scratch_file("key");
            std::fs::write(&path, content).expect("a test file");
            command.arg("-k").arg(path);
        }
        if key.password.is_none() {
            command.arg("--no-password");
        }
        let mut child = command
            .arg(file)
            .args(after)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the tool starts");
        let line = format!("{}\n", key.password.as_deref().unwrap_or_default());
        // The tool may end before it reads the password. What it says then is
        // more useful than an error here.
        let _ = child
            .stdin
            .take()
            .expect("a pipe")
            .write_all(line.as_bytes());
        let output = child.wait_with_output().expect("the tool ends");
        if output.status.success() {
            Ok(output.stdout)
        } else {
            let messages = String::from_utf8_lossy(&output.stderr);
            Err(format!("{}: {}", output.status, messages.trim()))
        }
    }
}
