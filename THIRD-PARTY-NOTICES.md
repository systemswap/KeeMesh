# Third-party components

KeeMesh contains the components listed below. Each keeps its own licence;
the full texts are in the folder `licenses/` and ship with the program.

This file is written by `tools/third-party-notices.py`. Do not edit it by
hand: change the dependencies and run the script again.

## Part of the program

| Name | Version | Licence | Source | Used | Licence text |
|---|---|---|---|---|---|
| adler2 | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | https://github.com/oyvindln/adler2 | indirectly by `keemesh-core` | `licenses/adler2-2.0.1/LICENSE-0BSD`<br>`licenses/adler2-2.0.1/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| aes | 0.9.4 | MIT OR Apache-2.0 | https://github.com/RustCrypto/block-ciphers | directly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/aes-0.9.4/LICENSE-MIT` |
| argon2 | 0.6.0 | MIT OR Apache-2.0 | https://github.com/RustCrypto/password-hashes | directly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/argon2-0.6.0/LICENSE-MIT` |
| autocfg | 1.5.2 | Apache-2.0 OR MIT | https://github.com/cuviper/autocfg | indirectly by `keemesh-core` | `licenses/autocfg-1.5.2/LICENSE-APACHE`<br>`licenses/autocfg-1.5.2/LICENSE-MIT` |
| base64 | 0.23.1 | MIT OR Apache-2.0 | https://github.com/marshallpierce/rust-base64 | directly by `keemesh-core` | `licenses/autocfg-1.5.2/LICENSE-APACHE`<br>`licenses/base64-0.23.1/LICENSE-MIT` |
| base64ct | 1.8.3 | Apache-2.0 OR MIT | https://github.com/RustCrypto/formats | indirectly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/base64ct-1.8.3/LICENSE-MIT` |
| bitflags | 2.13.2 | MIT OR Apache-2.0 | https://github.com/bitflags/bitflags | indirectly by `keemesh-core` | `licenses/autocfg-1.5.2/LICENSE-APACHE`<br>`licenses/bitflags-2.13.2/LICENSE-MIT` |
| blake2 | 0.11.0 | MIT OR Apache-2.0 | https://github.com/RustCrypto/hashes | indirectly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/blake2-0.11.0/LICENSE-MIT` |
| block-buffer | 0.12.3 | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils | indirectly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/block-buffer-0.12.3/LICENSE-MIT` |
| block-padding | 0.4.2 | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils | indirectly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/block-buffer-0.12.3/LICENSE-MIT` |
| bytemuck | 1.25.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/Lokathor/bytemuck | indirectly by `keemesh-core` | `licenses/bytemuck-1.25.2/LICENSE-APACHE`<br>`licenses/bytemuck-1.25.2/LICENSE-MIT`<br>`licenses/bytemuck-1.25.2/LICENSE-ZLIB` |
| byteorder-lite | 0.1.0 | Unlicense OR MIT | https://github.com/image-rs/byteorder-lite | indirectly by `keemesh-core` | `licenses/byteorder-lite-0.1.0/LICENSE-MIT`<br>`licenses/byteorder-lite-0.1.0/UNLICENSE` |
| cbc | 0.2.1 | MIT OR Apache-2.0 | https://github.com/RustCrypto/block-modes | directly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/cbc-0.2.1/LICENSE-MIT` |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 | https://github.com/rust-lang/cfg-if | indirectly by `keemesh-core` | `licenses/autocfg-1.5.2/LICENSE-APACHE`<br>`licenses/cfg-if-1.0.5/LICENSE-MIT` |
| chacha20 | 0.10.2 | MIT OR Apache-2.0 | https://github.com/RustCrypto/stream-ciphers | directly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/chacha20-0.10.2/LICENSE-MIT` |
| cipher | 0.5.3 | MIT OR Apache-2.0 | https://github.com/RustCrypto/traits | indirectly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/cipher-0.5.3/LICENSE-MIT` |
| cmov | 0.5.4 | Apache-2.0 OR MIT | https://github.com/RustCrypto/utils | indirectly by `keemesh-core` | `licenses/cmov-0.5.4/LICENSE-APACHE`<br>`licenses/cmov-0.5.4/LICENSE-MIT` |
| cpubits | 0.1.1 | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils | indirectly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/cpubits-0.1.1/LICENSE-MIT` |
| cpufeatures | 0.3.2 | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils | indirectly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/cpufeatures-0.3.2/LICENSE-MIT` |
| crc32fast | 1.5.6 | MIT OR Apache-2.0 | https://github.com/srijs/rust-crc32fast | indirectly by `keemesh-core` | `licenses/crc32fast-1.5.6/LICENSE-APACHE`<br>`licenses/crc32fast-1.5.6/LICENSE-MIT` |
| crossbeam-deque | 0.8.8 | MIT OR Apache-2.0 | https://github.com/crossbeam-rs/crossbeam | indirectly by `keemesh-core` | `licenses/autocfg-1.5.2/LICENSE-APACHE`<br>`licenses/crossbeam-deque-0.8.8/LICENSE-MIT` |
| crossbeam-epoch | 0.9.21 | MIT OR Apache-2.0 | https://github.com/crossbeam-rs/crossbeam | indirectly by `keemesh-core` | `licenses/autocfg-1.5.2/LICENSE-APACHE`<br>`licenses/crossbeam-deque-0.8.8/LICENSE-MIT` |
| crossbeam-utils | 0.8.23 | MIT OR Apache-2.0 | https://github.com/crossbeam-rs/crossbeam | indirectly by `keemesh-core` | `licenses/autocfg-1.5.2/LICENSE-APACHE`<br>`licenses/crossbeam-deque-0.8.8/LICENSE-MIT` |
| crypto-common | 0.2.2 | MIT OR Apache-2.0 | https://github.com/RustCrypto/traits | indirectly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/crypto-common-0.2.2/LICENSE-MIT` |
| ctutils | 0.4.9 | Apache-2.0 OR MIT | https://github.com/RustCrypto/utils | indirectly by `keemesh-core` | `licenses/cmov-0.5.4/LICENSE-APACHE`<br>`licenses/ctutils-0.4.9/LICENSE-MIT` |
| digest | 0.11.3 | MIT OR Apache-2.0 | https://github.com/RustCrypto/traits | indirectly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/digest-0.11.3/LICENSE-MIT` |
| either | 1.19.0 | MIT OR Apache-2.0 | https://github.com/rayon-rs/either | indirectly by `keemesh-core` | `licenses/autocfg-1.5.2/LICENSE-APACHE`<br>`licenses/either-1.19.0/LICENSE-MIT` |
| fdeflate | 0.3.7 | MIT OR Apache-2.0 | https://github.com/image-rs/fdeflate | indirectly by `keemesh-core` | `licenses/fdeflate-0.3.7/LICENSE-APACHE`<br>`licenses/fdeflate-0.3.7/LICENSE-MIT` |
| flate2 | 1.1.11 | MIT OR Apache-2.0 | https://github.com/rust-lang/flate2-rs | directly by `keemesh-core` | `licenses/autocfg-1.5.2/LICENSE-APACHE`<br>`licenses/flate2-1.1.11/LICENSE-MIT` |
| getrandom | 0.4.4 | MIT OR Apache-2.0 | https://github.com/rust-random/getrandom | directly by `keemesh-core` | `licenses/getrandom-0.4.4/LICENSE-APACHE`<br>`licenses/getrandom-0.4.4/LICENSE-MIT` |
| hmac | 0.13.0 | MIT OR Apache-2.0 | https://github.com/RustCrypto/MACs | directly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/hmac-0.13.0/LICENSE-MIT` |
| hybrid-array | 0.4.16 | MIT OR Apache-2.0 | https://github.com/RustCrypto/hybrid-array | indirectly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/cmov-0.5.4/LICENSE-MIT` |
| image | 0.25.10 | MIT OR Apache-2.0 | https://github.com/image-rs/image | directly by `keemesh-core` | `licenses/fdeflate-0.3.7/LICENSE-APACHE`<br>`licenses/fdeflate-0.3.7/LICENSE-MIT` |
| inout | 0.2.6 | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils | indirectly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/inout-0.2.6/LICENSE-MIT` |
| libc | 0.2.192 | MIT OR Apache-2.0 | https://github.com/rust-lang/libc | indirectly by `keemesh-core` | `licenses/libc-0.2.192/LICENSE-APACHE`<br>`licenses/libc-0.2.192/LICENSE-MIT` |
| memchr | 2.8.4 | Unlicense OR MIT | https://github.com/BurntSushi/memchr | indirectly by `keemesh-core` | `licenses/memchr-2.8.4/COPYING`<br>`licenses/byteorder-lite-0.1.0/LICENSE-MIT`<br>`licenses/byteorder-lite-0.1.0/UNLICENSE` |
| miniz_oxide | 0.8.9 | MIT OR Zlib OR Apache-2.0 | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide | indirectly by `keemesh-core` | `licenses/miniz_oxide-0.8.9/LICENSE`<br>`licenses/fdeflate-0.3.7/LICENSE-APACHE`<br>`licenses/miniz_oxide-0.8.9/LICENSE-MIT.md`<br>`licenses/miniz_oxide-0.8.9/LICENSE-ZLIB.md` |
| miniz_oxide | 0.9.1 | MIT OR Zlib OR Apache-2.0 | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide | indirectly by `keemesh-core` | `licenses/miniz_oxide-0.8.9/LICENSE`<br>`licenses/fdeflate-0.3.7/LICENSE-APACHE`<br>`licenses/miniz_oxide-0.8.9/LICENSE-MIT.md`<br>`licenses/miniz_oxide-0.8.9/LICENSE-ZLIB.md` |
| moxcms | 0.8.2 | BSD-3-Clause OR Apache-2.0 | https://github.com/awxkee/moxcms.git | indirectly by `keemesh-core` | `licenses/moxcms-0.8.2/LICENSE-APACHE.md`<br>`licenses/moxcms-0.8.2/LICENSE.md` |
| num-traits | 0.2.19 | MIT OR Apache-2.0 | https://github.com/rust-num/num-traits | indirectly by `keemesh-core` | `licenses/autocfg-1.5.2/LICENSE-APACHE`<br>`licenses/bitflags-2.13.2/LICENSE-MIT` |
| png | 0.18.1 | MIT OR Apache-2.0 | https://github.com/image-rs/image-png | indirectly by `keemesh-core` | `licenses/autocfg-1.5.2/LICENSE-APACHE`<br>`licenses/png-0.18.1/LICENSE-MIT` |
| pxfm | 0.2.4 | BSD-3-Clause OR Apache-2.0 | https://github.com/awxkee/pxfm | indirectly by `keemesh-core` | `licenses/moxcms-0.8.2/LICENSE-APACHE.md`<br>`licenses/moxcms-0.8.2/LICENSE.md` |
| quick-xml | 0.42.0 | MIT | https://github.com/tafia/quick-xml | directly by `keemesh-core` | `licenses/quick-xml-0.42.0/LICENSE-MIT.md` |
| rayon | 1.12.0 | MIT OR Apache-2.0 | https://github.com/rayon-rs/rayon | directly by `keemesh-core` | `licenses/autocfg-1.5.2/LICENSE-APACHE`<br>`licenses/rayon-1.12.0/LICENSE-MIT` |
| rayon-core | 1.13.0 | MIT OR Apache-2.0 | https://github.com/rayon-rs/rayon | indirectly by `keemesh-core` | `licenses/autocfg-1.5.2/LICENSE-APACHE`<br>`licenses/rayon-1.12.0/LICENSE-MIT` |
| salsa20 | 0.11.0 | MIT OR Apache-2.0 | https://github.com/RustCrypto/stream-ciphers | directly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/salsa20-0.11.0/LICENSE-MIT` |
| sha1 | 0.11.0 | MIT OR Apache-2.0 | https://github.com/RustCrypto/hashes | directly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/sha1-0.11.0/LICENSE-MIT` |
| sha2 | 0.11.3 | MIT OR Apache-2.0 | https://github.com/RustCrypto/hashes | directly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/sha1-0.11.0/LICENSE-MIT` |
| simd-adler32 | 0.3.10 | MIT | https://github.com/mcountryman/simd-adler32 | indirectly by `keemesh-core` | `licenses/simd-adler32-0.3.10/LICENSE.md` |
| tinyvec | 1.13.3 | Zlib OR Apache-2.0 OR MIT | https://github.com/Lokathor/tinyvec | indirectly by `keemesh-core` | `licenses/cmov-0.5.4/LICENSE-APACHE`<br>`licenses/tinyvec-1.13.3/LICENSE-MIT.md`<br>`licenses/bytemuck-1.25.2/LICENSE-ZLIB` |
| twofish | 0.8.0 | MIT OR Apache-2.0 | https://github.com/RustCrypto/block-ciphers | directly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/twofish-0.8.0/LICENSE-MIT` |
| typenum | 1.20.1 | MIT OR Apache-2.0 | https://github.com/paholg/typenum | indirectly by `keemesh-core` | `licenses/typenum-1.20.1/LICENSE`<br>`licenses/typenum-1.20.1/LICENSE-APACHE`<br>`licenses/typenum-1.20.1/LICENSE-MIT` |
| unicode-normalization | 0.1.26 | (MIT OR Apache-2.0) AND Unicode-3.0 | https://github.com/unicode-rs/unicode-normalization | directly by `keemesh-core` | `licenses/unicode-normalization-0.1.26/COPYRIGHT`<br>`licenses/autocfg-1.5.2/LICENSE-APACHE`<br>`licenses/unicode-normalization-0.1.26/LICENSE-MIT`<br>`licenses/unicode-normalization-0.1.26/LICENSE-UNICODE` |
| zeroize | 1.9.2 | Apache-2.0 OR MIT | https://github.com/RustCrypto/utils | directly by `keemesh-core` | `licenses/cmov-0.5.4/LICENSE-APACHE`<br>`licenses/zeroize-1.9.2/LICENSE-MIT` |
| zune-core | 0.5.6 | MIT OR Apache-2.0 OR Zlib | https://github.com/etemesi254/zune-image | indirectly by `keemesh-core` | `licenses/zune-core-0.5.6/LICENSE-APACHE`<br>`licenses/zune-core-0.5.6/LICENSE-MIT`<br>`licenses/zune-core-0.5.6/LICENSE-ZLIB` |
| zune-jpeg | 0.5.19 | MIT OR Apache-2.0 OR Zlib | https://github.com/etemesi254/zune-image/tree/dev/crates/zune-jpeg | indirectly by `keemesh-core` | `licenses/zune-core-0.5.6/LICENSE-APACHE`<br>`licenses/zune-core-0.5.6/LICENSE-MIT`<br>`licenses/zune-core-0.5.6/LICENSE-ZLIB` |

## Used by the tests only, not part of the program

| Name | Version | Licence | Source |
|---|---|---|---|
| android_system_properties | 0.1.7 | MIT OR Apache-2.0 | https://github.com/nical/android_system_properties |
| arrayvec | 0.7.9 | MIT OR Apache-2.0 | https://github.com/bluss/arrayvec |
| base64 | 0.22.1 | MIT OR Apache-2.0 | https://github.com/marshallpierce/rust-base64 |
| blake2b_simd | 1.0.5 | MIT | https://github.com/oconnor663/blake2_simd |
| byteorder | 1.5.1 | Unlicense OR MIT | https://github.com/BurntSushi/byteorder |
| chrono | 0.4.46 | MIT OR Apache-2.0 | https://github.com/chronotope/chrono |
| const-oid | 0.10.3 | Apache-2.0 OR MIT | https://github.com/RustCrypto/formats |
| constant_time_eq | 0.4.2 | CC0-1.0 OR MIT-0 OR Apache-2.0 | https://github.com/cesarb/constant_time_eq |
| equivalent | 1.0.3 | Apache-2.0 OR MIT | https://github.com/indexmap-rs/equivalent |
| hashbrown | 0.17.2 | MIT OR Apache-2.0 | https://github.com/rust-lang/hashbrown |
| hex | 0.4.3 | MIT OR Apache-2.0 | https://github.com/KokaKiwi/rust-hex |
| hex-literal | 1.1.0 | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils |
| iana-time-zone | 0.1.65 | MIT OR Apache-2.0 | https://github.com/strawlab/iana-time-zone |
| indexmap | 2.15.0 | Apache-2.0 OR MIT | https://github.com/indexmap-rs/indexmap |
| keepass | 0.18.11 | MIT | https://github.com/sseemayer/keepass-rs |
| proc-macro2 | 1.0.113 | MIT OR Apache-2.0 | https://github.com/dtolnay/proc-macro2 |
| quote | 1.0.47 | MIT OR Apache-2.0 | https://github.com/dtolnay/quote |
| rust-argon2 | 3.0.0 | MIT/Apache-2.0 | https://github.com/sru-systems/rust-argon2 |
| secrecy | 0.10.3 | Apache-2.0 OR MIT | https://github.com/iqlusioninc/crates/tree/main/secrecy |
| serde | 1.0.230 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| serde_core | 1.0.230 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| serde_derive | 1.0.230 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| syn | 2.0.119 | MIT OR Apache-2.0 | https://github.com/dtolnay/syn |
| syn | 3.0.11 | MIT OR Apache-2.0 | https://github.com/dtolnay/syn |
| thiserror | 2.0.24 | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror |
| thiserror-impl | 2.0.24 | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror |
| unicode-ident | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | https://github.com/dtolnay/unicode-ident |
| uuid | 1.30.0 | Apache-2.0 OR MIT | https://github.com/uuid-rs/uuid |
| windows-core | 0.62.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-implement | 0.60.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-interface | 0.59.3 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-link | 0.2.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-result | 0.4.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-strings | 0.5.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| zeroize_derive | 1.5.0 | Apache-2.0 OR MIT | https://github.com/RustCrypto/utils |
| zlib-rs | 0.6.10 | Zlib | https://github.com/trifectatechfoundation/zlib-rs |
