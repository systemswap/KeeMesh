# KeeMesh

**KeePass for families: one file for all devices, without a special server.**

KeeMesh is a KeePass-compatible password manager for Windows, Linux and
Android, written in Rust with Slint. iPhone and iPad may follow later.

- Works with a local copy of the `.kdbx` file, also offline.
- Merges the database with a NAS or storage service by itself (SMB, WebDAV,
  later cloud providers) and checks that the change has arrived.
- Needs no server of its own. The file stays a KDBX file without additions.
  The tests let the original KeePass and KeePassXC read it.

## Status

KeeMesh is a **beta version**. There are programs for Windows and Linux. It
exchanges the database over a folder or a drive, over WebDAV (HTTP and HTTPS)
and over SMB. Nextcloud and ownCloud are set up over WebDAV and have not been
tried with a real server yet. SFTP and the program for Android follow.

## Your data

No program can rule out that data gets lost, and neither can KeeMesh. Keep a
copy of your database file yourself, in another place, and renew it from time
to time.

KeeMesh is free of charge and comes without any warranty. You use it at your
own risk. The limits of the liability are in [LICENSE](LICENSE).

## Installing

Every release has a file for Windows and one for Linux, both for x86_64, and
a list of their SHA-256 checksums.

**Windows 10 and 11:** unpack the ZIP file and start `KeeMesh.exe`. It needs no
installation and no rights of an administrator. The program is not signed yet,
so Windows warns of an unknown publisher at the first start: choose "More
info", then "Run anyway".

**Linux:** unpack the archive and start `KeeMesh-x86_64.AppImage`. `./einrichten.sh` adds it to
the application menu and makes it the default program for `.kdbx` files,
without root rights; other programs stay available under "Open with ...".
`./entfernen.sh` removes all of it again. KeeMesh needs glibc 2.39 or newer
(Debian 13, Ubuntu 24.04, Fedora 40 and everything after them). Fontconfig and
FUSE, which it needs as well, come with every usual desktop. If it does not
start on a desktop with X11, a small library is missing: `sudo apt install
libxkbcommon-x11-0 libxcursor1 libxi6` (Debian, Ubuntu) or `sudo dnf install
libxkbcommon-x11 libXcursor libXi` (Fedora).

## Building

KeeMesh is written in Rust. The compiler version is pinned in
`rust-toolchain.toml`; `rustup` installs it on the first build.

```
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release
```

On Linux the program finds the fonts of the system with Fontconfig. Building
it needs `libfontconfig-dev` (Debian: `sudo apt install libfontconfig-dev`) or
`fontconfig-devel` (Fedora: `sudo dnf install fontconfig-devel`).

The dependencies are checked with `cargo deny check` (licences, sources) and
`cargo audit` (known vulnerabilities).

## Publishing

`./publish.sh linux` and `./publish.sh windows` build the release programs and
put them into `published/`, together with the licence texts. Both run under
Linux. The one for Windows needs the compiler of mingw-w64 (Debian: `sudo apt
install gcc-mingw-w64-x86-64 nasm`, Fedora: `sudo dnf install mingw64-gcc
mingw64-binutils nasm`) with binutils 2.44 or newer. The tools for the AppImage
are downloaded once and checked. `tools/pack-release.sh` makes the files of a
release from both.

A release is built on GitHub: a tag `v<version>` runs
`.github/workflows/release.yml`, which builds and packs both programs, starts
them under Linux and Windows, and makes a draft of the release.

## Structure

The crates and what they may use:

```
keemesh-core  <-  keemesh-sync  <-  keemesh-service  <-  keemesh-ui  <-  keemesh-app
                     keemesh-platform (used by service, ui and app)
```

| Folder | Content |
|---|---|
| `tests/corpus/` | Test databases with invented content; the tests of `keemesh-core` read all of them |
| `tools/` | Helper programs for the development |
| `i18n/` | Translations of the user interface, compiled into the program. A test finds missing ones |
| `licenses/` | Licence texts of the components in `THIRD-PARTY-NOTICES.md`. Both are written by `tools/third-party-notices.py`; run it after every change of a dependency |

A few tests compare KeeMesh with `keepassxc-cli`. They are skipped if it is
not installed.

## Licence

MIT with the Commons Clause, see [LICENSE](LICENSE). Everyone may use KeeMesh
free of charge, companies as well, read and change the source code and pass it
on, with the copyright notice. Nobody may sell it, or a service that is
essentially KeeMesh, without the permission of the rights holder. This is
"source available", not "open source" in the sense of the Open Source
Initiative.

KeeMesh is not part of the KeePass project and not endorsed by it.
