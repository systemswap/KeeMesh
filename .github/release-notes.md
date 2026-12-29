The first public release of KeeMesh: one KeePass database for the whole family, up to date on every device, without a special server.

**What it does**

- Opens and saves KeePass databases (KDBX 4), so that KeePass and the programs compatible with it can go on using the same file. A database in the older format KDBX 3.1 is converted after asking you.
- Every device works with its own local copy, also offline. As soon as the central database can be reached, KeeMesh merges both sides, saves, and checks that the change has arrived.
- The central database can be in a folder or on a drive, on a WebDAV server (HTTP or HTTPS) or on an SMB share, for example on a NAS.
- Every entry shows its earlier versions; a version or a single field can be brought back.
- English and German.
- No telemetry. KeeMesh connects only to the servers that you set up.

**Which file**

| System | File |
|---|---|
| Windows 10 and 11 (x86_64) | `KeeMesh-@VERSION@-windows-x64.zip` |
| Linux (x86_64): Debian 13, Ubuntu 24.04, Fedora 40 or later | `KeeMesh-@VERSION@-linux-x64.tar.gz` |

**Windows:** unpack the ZIP file and start `KeeMesh.exe`. The program is not signed yet, so Windows warns of an unknown publisher at the first start: choose "More info", then "Run anyway".

**Linux:** unpack the archive and start `KeeMesh-x86_64.AppImage`. `./einrichten.sh` adds it to the application menu and makes it the default program for `.kdbx` files, `./entfernen.sh` undoes that. If it does not start on a desktop with X11, install `libxkbcommon-x11-0` (Debian, Ubuntu) or `libxkbcommon-x11` (Fedora).

**Good to know**

- Keep a backup of your database.
- Nextcloud and ownCloud can be set up, but have not been tried with a real server yet.
- KeeMesh does not tell you about new versions yet.
- The program for Android follows.

**Licence:** MIT with the Commons Clause. Everyone may use KeeMesh free of charge, companies as well. Nobody may sell it. The file `KeeMesh-@VERSION@-appimage-runtime-sources.tar.gz` is not needed to use KeeMesh: it is the source code of the part that starts the AppImage, as its licence asks for.

**SHA-256**

```
@SUMS@
```
