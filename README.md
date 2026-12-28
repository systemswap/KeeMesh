# KeeMesh

**KeePass for families: one file, all devices up to date, no server.**

KeeMesh is a KeePass-compatible password manager for Windows, Linux and
Android, written in Rust with Slint. iPhone and iPad may follow later.

- Always works with a local copy of the `.kdbx` file, even offline.
- Merges the database with a NAS or storage service by itself (SMB, WebDAV,
  later cloud providers) and checks that the change has arrived.
- Needs no server. The file remains a standard KDBX file and is 100% usable
  with the original KeePass.

## Status

In development. There is a first version of the program for Linux, without
the exchange with other devices. It is not ready for daily use yet.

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

`./publish.sh linux` builds the release program and puts it into
`published/linux-x64/`, together with its icon, the licence texts and two
scripts. `einrichten.sh` adds KeeMesh to the application menu of the user
and makes it the default program for `.kdbx` files, without root rights;
other programs stay available under "Open with ...". `entfernen.sh` removes
all of it again.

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

All rights reserved. A "source-available" model is planned: anyone may use
the app and view the source code; making money with it is only permitted
with the express approval of the rights holder. The licence text has not
been finalised yet.
