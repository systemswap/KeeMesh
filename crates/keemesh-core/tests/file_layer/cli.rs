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

/// What the tool says when the last block of a stream cipher is empty.
const EMPTY_LAST_BLOCK: &str = "Cannot process 0 length data";

/// How often a call is repeated after [`EMPTY_LAST_BLOCK`].
const FURTHER_ATTEMPTS: usize = 3;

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
    ///
    /// The tool adds a filler of a random length to every file it writes. With
    /// a stream cipher it cannot write content that comes to a multiple of
    /// 1024 bytes: it says so and leaves the file as it was. That is about one
    /// attempt in a thousand and says nothing about the file it was given, so
    /// the call is repeated then, which draws another filler.
    pub(crate) fn call(
        &self,
        before: &[&str],
        file: &Path,
        after: &[&str],
        key: &TestKey,
    ) -> Result<Vec<u8>, String> {
        let content = std::fs::read(file).ok();
        let mut result = self.once(before, file, after, key);
        for _ in 0..FURTHER_ATTEMPTS {
            if !matches!(&result, Err(message) if message.contains(EMPTY_LAST_BLOCK)) {
                break;
            }
            let left = std::fs::read(file).ok();
            assert!(
                left == content,
                "the tool changed a file it could not write"
            );
            eprintln!("keepassxc-cli drew a length it cannot write, once more: {before:?}");
            result = self.once(before, file, after, key);
        }
        result
    }

    fn once(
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
