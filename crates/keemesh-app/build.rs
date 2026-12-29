//! Gives the program for Windows what Windows wants to know of it before it runs: the icon, the
//! version and the manifest (REL-01).
//!
//! They are compiled by a tool that comes with every linker for Windows. If it is missing, the
//! program is built without them, and a warning says so.

// This is how a build script talks to cargo.
#![allow(clippy::print_stdout)]

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

/// What the program needs from Windows and what it can deal with.
///
/// It runs with the rights of the user. Paths can be longer than 260 characters, where the user
/// has allowed that, texts of the older interfaces are UTF-8, and the size of everything
/// follows the screen on which the window is. The last part brings the controls of today for
/// message boxes.
const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="KeeMesh" version="@NUMBERS@"/>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <!-- Windows 10 and 11 -->
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2, PerMonitor</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
      <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
    </windowsSettings>
  </application>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
        processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
</assembly>
"#;

/// The list of what is put into the program. Windows takes the icon with the lowest number for
/// the file. The language of the texts is English, and they are Unicode.
const RESOURCES: &str = r#"1 ICON "keemesh.ico"
1 24 "keemesh.manifest"
1 VERSIONINFO
FILEVERSION @LIST@
PRODUCTVERSION @LIST@
FILEFLAGSMASK 0x3FL
FILEFLAGS @FLAGS@
FILEOS 0x40004L
FILETYPE 0x1L
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "FileDescription", "KeeMesh"
      VALUE "FileVersion", "@VERSION@"
      VALUE "InternalName", "KeeMesh"
      VALUE "OriginalFilename", "KeeMesh.exe"
      VALUE "ProductName", "KeeMesh"
      VALUE "ProductVersion", "@VERSION@"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#;

const ICON: &str = "../../assets/icon/keemesh.ico";

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed={ICON}");
    if variable("CARGO_CFG_TARGET_OS") != "windows" {
        return;
    }
    match resources() {
        Ok(file) => {
            println!("cargo::rustc-link-arg-bins={}", file.display());
            println!("cargo::rustc-env=KEEMESH_HAS_RESOURCES=1");
        }
        Err(error) => {
            println!("cargo::warning=the program gets no icon, no version and no manifest: {error}")
        }
    }
}

fn variable(name: &str) -> String {
    env::var(name).unwrap_or_default()
}

/// Compiles the resources and returns the file for the linker.
fn resources() -> io::Result<PathBuf> {
    let folder = PathBuf::from(variable("OUT_DIR"));
    let version = variable("CARGO_PKG_VERSION");
    let numbers = ["MAJOR", "MINOR", "PATCH"];
    let numbers = numbers.map(|part| variable(&format!("CARGO_PKG_VERSION_{part}")));
    let numbers = format!("{}.0", numbers.join("."));
    // The mark for a version that is not final.
    let flags = if version.contains('-') {
        "0x2L"
    } else {
        "0x0L"
    };
    fs::copy(ICON, folder.join("keemesh.ico"))?;
    fs::write(
        folder.join("keemesh.manifest"),
        MANIFEST.replace("@NUMBERS@", &numbers),
    )?;
    let list = RESOURCES
        .replace("@LIST@", &numbers.replace('.', ","))
        .replace("@FLAGS@", flags)
        .replace("@VERSION@", &version);
    fs::write(folder.join("keemesh.rc"), list)?;
    if variable("CARGO_CFG_TARGET_ENV") == "msvc" {
        by_microsoft(&folder)
    } else {
        by_gnu(&folder)
    }
}

fn by_gnu(folder: &Path) -> io::Result<PathBuf> {
    let own = format!("{}-w64-mingw32-windres", variable("CARGO_CFG_TARGET_ARCH"));
    let arguments = ["-O", "coff", "-i", "keemesh.rc", "-o", "keemesh.o"];
    first_that_runs(folder, [own.into(), "windres".into()], &arguments)?;
    Ok(folder.join("keemesh.o"))
}

fn by_microsoft(folder: &Path) -> io::Result<PathBuf> {
    let mut tools = vec![PathBuf::from("rc.exe")];
    tools.extend(newest_kit());
    let arguments = ["/nologo", "/fo", "keemesh.res", "keemesh.rc"];
    first_that_runs(folder, tools, &arguments).or_else(|_| {
        let arguments = ["/no-preprocess", "/fo", "keemesh.res", "keemesh.rc"];
        first_that_runs(folder, ["llvm-rc".into()], &arguments)
    })?;
    Ok(folder.join("keemesh.res"))
}

/// The tool in the newest "Windows Kit" that is installed. It is only in the search path of the
/// command line for developers.
fn newest_kit() -> Option<PathBuf> {
    let programs = env::var_os("ProgramFiles(x86)")?;
    let kits = Path::new(&programs).join("Windows Kits/10/bin");
    let tools = fs::read_dir(kits).ok()?.flatten();
    // The folders are called "10.0.26100.0".
    let number = |path: &Path| -> Option<Vec<u32>> {
        let name = path.file_name()?.to_str()?;
        name.split('.').map(|part| part.parse().ok()).collect()
    };
    tools
        .filter_map(|folder| {
            let tool = folder.path().join("x64/rc.exe");
            Some((number(&folder.path())?, tool))
        })
        .filter(|(_, tool)| tool.is_file())
        .max()
        .map(|(_, tool)| tool)
}

/// Runs the first of these tools that is there. All names are short and relative to the folder:
/// some tools cannot deal with spaces in a path.
fn first_that_runs(
    folder: &Path,
    tools: impl IntoIterator<Item = PathBuf>,
    arguments: &[&str],
) -> io::Result<()> {
    let mut last = io::Error::from(io::ErrorKind::NotFound);
    for tool in tools {
        let run = Command::new(&tool)
            .current_dir(folder)
            .args(arguments)
            .output();
        match run {
            Ok(output) if output.status.success() => return Ok(()),
            Ok(output) => {
                let text = String::from_utf8_lossy(&output.stderr);
                let line = text.lines().next().unwrap_or_default();
                last = io::Error::other(format!("{}: {line}", tool.display()));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => last = error,
        }
    }
    Err(last)
}
