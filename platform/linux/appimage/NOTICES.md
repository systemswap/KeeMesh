# What the AppImage contains besides KeeMesh

An AppImage begins with a small program of its own, the runtime. It makes the
content of the file available and starts KeeMesh, which is a separate program
in it. KeeMesh is not linked with the runtime or with any part of it. The
components of KeeMesh itself are in `THIRD-PARTY-NOTICES.md`.

The runtime is the unchanged file `runtime-x86_64` of the AppImage project,
release 20251108
(https://github.com/AppImage/type2-runtime/releases/tag/20251108). It is not
in the source repository of KeeMesh; `publish.sh` downloads it and checks its
SHA-256 checksum. It consists of:

| Name | Version | Licence | Source | Licence text |
|---|---|---|---|---|
| type2-runtime | 20251108 | MIT | https://github.com/AppImage/type2-runtime | `licenses/type2-runtime-LICENSE` |
| libfuse, the library | 3.15.0, with the patch of type2-runtime | LGPL-2.1 | https://github.com/libfuse/libfuse | `licenses/libfuse-LICENSE`, `licenses/libfuse-LGPL2.txt` |
| squashfuse | 0.5.2 | BSD-2-Clause | https://github.com/vasi/squashfuse | `licenses/squashfuse-LICENSE` |
| zstd | as in Alpine Linux 3.21 | BSD-3-Clause | https://github.com/facebook/zstd | `licenses/zstd-LICENSE` |
| zlib | 1.3.1 | Zlib | https://github.com/madler/zlib | `licenses/zlib-LICENSE` |
| mimalloc | as in Alpine Linux 3.21 | MIT | https://github.com/microsoft/mimalloc | `licenses/mimalloc-LICENSE` |
| musl | as in Alpine Linux 3.21 | MIT | https://musl.libc.org/ | `licenses/musl-COPYRIGHT` |

The source code of the runtime, with its build scripts, its patch and the
source code of libfuse and squashfuse, is offered next to every AppImage of
KeeMesh, in the file whose name ends with `-appimage-runtime-sources.tar.gz`.
With it everybody can change the library, build the runtime again and put it in
front of the content of the AppImage.
