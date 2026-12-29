//! What Windows sees of the program.
#![cfg(windows)]
#![allow(missing_docs)]

use std::{fs, process::Command};

const PROGRAM: &str = env!("CARGO_BIN_EXE_keemesh");

fn number(program: &[u8], at: usize, size: usize) -> usize {
    let bytes = program.get(at..at + size).unwrap();
    bytes
        .iter()
        .rev()
        .fold(0, |sum, byte| sum << 8 | usize::from(*byte))
}

fn has(program: &[u8], text: &[u8]) -> bool {
    program.windows(text.len()).any(|part| part == text)
}

/// The value 2 in the header stands for a program with windows, 3 for one with a console, which
/// would come up behind the window.
#[test]
fn no_console_comes_up() {
    let program = fs::read(PROGRAM).unwrap();
    let header = number(&program, 0x3C, 4);
    assert_eq!(program.get(header..header + 4).unwrap(), b"PE\0\0");
    assert_eq!(number(&program, header + 24 + 68, 2), 2);
}

/// It goes to whoever has started the program.
#[test]
fn the_version_is_printed_all_the_same() {
    let output = Command::new(PROGRAM).arg("--version").output().unwrap();
    let expected = format!("KeeMesh {}", env!("CARGO_PKG_VERSION"));
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim_end(),
        expected
    );
    assert!(output.status.success());
}

/// The build script says so if there is no tool for them.
#[test]
fn the_file_has_an_icon_a_version_and_a_manifest() {
    if option_env!("KEEMESH_HAS_RESOURCES").is_none() {
        return;
    }
    let program = fs::read(PROGRAM).unwrap();
    let wide = |text: &str| -> Vec<u8> {
        let characters = format!("{text}\0");
        characters
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect()
    };
    let version = env!("CARGO_PKG_VERSION");
    for (name, value) in [
        ("FileDescription", "KeeMesh"),
        ("FileVersion", version),
        ("OriginalFilename", "KeeMesh.exe"),
        ("ProductName", "KeeMesh"),
        ("ProductVersion", version),
    ] {
        // Three numbers with two bytes come before the name, and the value begins at a multiple
        // of four.
        let mut entry = wide(name);
        entry.resize((entry.len() + 6).next_multiple_of(4) - 6, 0);
        entry.extend(wide(value));
        assert!(has(&program, &entry), "{name}");
    }
    for setting in [
        r#"<requestedExecutionLevel level="asInvoker" uiAccess="false"/>"#,
        r#"/2016/WindowsSettings">PerMonitorV2, PerMonitor</dpiAwareness>"#,
        r#"/2016/WindowsSettings">true</longPathAware>"#,
        r#"/2019/WindowsSettings">UTF-8</activeCodePage>"#,
    ] {
        assert!(has(&program, setting.as_bytes()), "{setting}");
    }
    let icon = include_bytes!("../../../assets/icon/keemesh.ico");
    // The picture with 256 pixels is the last one in the file.
    assert!(has(&program, icon.last_chunk::<1000>().unwrap()));
}
