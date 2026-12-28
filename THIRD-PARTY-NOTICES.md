# Third-party components

KeeMesh contains the components listed below. Each keeps its own licence;
the full texts are in the folder `licenses/` and ship with the program.

This file is written by `tools/third-party-notices.py`. Do not edit it by
hand: change the dependencies and run the script again.

## Part of the program

| Name | Version | Licence | Source | Used | Licence text |
|---|---|---|---|---|---|
| adler2 | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | https://github.com/oyvindln/adler2 | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/adler2-2.0.1/LICENSE-0BSD`<br>`licenses/adler2-2.0.1/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| aes | 0.9.4 | MIT OR Apache-2.0 | https://github.com/RustCrypto/block-ciphers | directly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/aes-0.9.4/LICENSE-MIT` |
| arboard | 3.7.0 | MIT OR Apache-2.0 | https://github.com/1Password/arboard | directly by `keemesh-platform` | `licenses/arboard-3.7.0/LICENSE-APACHE.txt`<br>`licenses/arboard-3.7.0/LICENSE-MIT.txt` |
| argon2 | 0.6.0 | MIT OR Apache-2.0 | https://github.com/RustCrypto/password-hashes | directly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/argon2-0.6.0/LICENSE-MIT` |
| async-broadcast | 0.7.2 | MIT OR Apache-2.0 | https://github.com/smol-rs/async-broadcast | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-broadcast-0.7.2/LICENSE-APACHE`<br>`licenses/async-broadcast-0.7.2/LICENSE-MIT` |
| async-channel | 2.5.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/async-channel | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| async-executor | 1.14.1 | Apache-2.0 OR MIT | https://github.com/smol-rs/async-executor | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| async-io | 2.7.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/async-io | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| async-lock | 3.5.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/async-lock | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| async-process | 2.6.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/async-process | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| async-recursion | 1.2.0 | MIT OR Apache-2.0 | https://github.com/dcchut/async-recursion | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| async-signal | 0.2.15 | Apache-2.0 OR MIT | https://github.com/smol-rs/async-signal | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| async-task | 4.8.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/async-task | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| async-trait | 0.1.95 | MIT OR Apache-2.0 | https://github.com/dtolnay/async-trait | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-trait-0.1.95/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| atomic-waker | 1.1.2 | Apache-2.0 OR MIT | https://github.com/smol-rs/atomic-waker | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT`<br>`licenses/atomic-waker-1.1.2/LICENSE-THIRD-PARTY` |
| autocfg | 1.5.2 | Apache-2.0 OR MIT | https://github.com/cuviper/autocfg | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/autocfg-1.5.2/LICENSE-MIT` |
| base64 | 0.23.1 | MIT OR Apache-2.0 | https://github.com/marshallpierce/rust-base64 | directly by `keemesh-core` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/base64-0.23.1/LICENSE-MIT` |
| base64ct | 1.8.3 | Apache-2.0 OR MIT | https://github.com/RustCrypto/formats | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/base64ct-1.8.3/LICENSE-MIT` |
| bitflags | 2.13.2 | MIT OR Apache-2.0 | https://github.com/bitflags/bitflags | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/bitflags-2.13.2/LICENSE-MIT` |
| blake2 | 0.11.0 | MIT OR Apache-2.0 | https://github.com/RustCrypto/hashes | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/blake2-0.11.0/LICENSE-MIT` |
| block-buffer | 0.12.3 | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/block-buffer-0.12.3/LICENSE-MIT` |
| block-padding | 0.4.2 | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/block-buffer-0.12.3/LICENSE-MIT` |
| blocking | 1.7.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/blocking | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| bytemuck | 1.25.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/Lokathor/bytemuck | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/bytemuck-1.25.2/LICENSE-APACHE`<br>`licenses/bytemuck-1.25.2/LICENSE-MIT`<br>`licenses/bytemuck-1.25.2/LICENSE-ZLIB` |
| byteorder-lite | 0.1.0 | Unlicense OR MIT | https://github.com/image-rs/byteorder-lite | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/byteorder-lite-0.1.0/LICENSE-MIT`<br>`licenses/byteorder-lite-0.1.0/UNLICENSE` |
| cbc | 0.2.1 | MIT OR Apache-2.0 | https://github.com/RustCrypto/block-modes | directly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/cbc-0.2.1/LICENSE-MIT` |
| cc | 1.16.0 | MIT OR Apache-2.0 | https://github.com/rust-lang/cc-rs | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/cc-1.16.0/LICENSE-MIT` |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 | https://github.com/rust-lang/cfg-if | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/cc-1.16.0/LICENSE-MIT` |
| chacha20 | 0.10.2 | MIT OR Apache-2.0 | https://github.com/RustCrypto/stream-ciphers | directly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/chacha20-0.10.2/LICENSE-MIT` |
| cipher | 0.5.3 | MIT OR Apache-2.0 | https://github.com/RustCrypto/traits | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/cipher-0.5.3/LICENSE-MIT` |
| cmov | 0.5.4 | Apache-2.0 OR MIT | https://github.com/RustCrypto/utils | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/cmov-0.5.4/LICENSE-APACHE`<br>`licenses/cmov-0.5.4/LICENSE-MIT` |
| concurrent-queue | 2.5.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/concurrent-queue | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| cpubits | 0.1.1 | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/cpubits-0.1.1/LICENSE-MIT` |
| cpufeatures | 0.3.2 | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/cpufeatures-0.3.2/LICENSE-MIT` |
| crc32fast | 1.5.6 | MIT OR Apache-2.0 | https://github.com/srijs/rust-crc32fast | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/crc32fast-1.5.6/LICENSE-APACHE`<br>`licenses/crc32fast-1.5.6/LICENSE-MIT` |
| crossbeam-deque | 0.8.8 | MIT OR Apache-2.0 | https://github.com/crossbeam-rs/crossbeam | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/crossbeam-deque-0.8.8/LICENSE-MIT` |
| crossbeam-epoch | 0.9.21 | MIT OR Apache-2.0 | https://github.com/crossbeam-rs/crossbeam | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/crossbeam-deque-0.8.8/LICENSE-MIT` |
| crossbeam-utils | 0.8.23 | MIT OR Apache-2.0 | https://github.com/crossbeam-rs/crossbeam | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/crossbeam-deque-0.8.8/LICENSE-MIT` |
| crypto-common | 0.2.2 | MIT OR Apache-2.0 | https://github.com/RustCrypto/traits | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/crypto-common-0.2.2/LICENSE-MIT` |
| ctutils | 0.4.9 | Apache-2.0 OR MIT | https://github.com/RustCrypto/utils | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/cmov-0.5.4/LICENSE-APACHE`<br>`licenses/ctutils-0.4.9/LICENSE-MIT` |
| digest | 0.11.3 | MIT OR Apache-2.0 | https://github.com/RustCrypto/traits | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/digest-0.11.3/LICENSE-MIT` |
| downcast-rs | 1.2.1 | MIT/Apache-2.0 | https://github.com/marcianx/downcast-rs | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/downcast-rs-1.2.1/LICENSE-APACHE`<br>`licenses/downcast-rs-1.2.1/LICENSE-MIT` |
| either | 1.19.0 | MIT OR Apache-2.0 | https://github.com/rayon-rs/either | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/either-1.19.0/LICENSE-MIT` |
| endi | 1.1.1 | MIT | https://github.com/zeenix/endi | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/adler2-2.0.1/LICENSE-MIT` |
| enumflags2 | 0.7.12 | MIT OR Apache-2.0 | https://github.com/meithecatte/enumflags2 | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/enumflags2-0.7.12/LICENSE-APACHE`<br>`licenses/enumflags2-0.7.12/LICENSE-MIT` |
| enumflags2_derive | 0.7.12 | MIT OR Apache-2.0 | https://github.com/meithecatte/enumflags2 | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/enumflags2_derive-0.7.12/LICENSE-APACHE`<br>`licenses/enumflags2_derive-0.7.12/LICENSE-MIT` |
| equivalent | 1.0.3 | Apache-2.0 OR MIT | https://github.com/indexmap-rs/equivalent | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/equivalent-1.0.3/LICENSE-MIT` |
| errno | 0.3.15 | MIT OR Apache-2.0 | https://github.com/lambda-fairy/rust-errno | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/errno-0.3.15/LICENSE-MIT` |
| event-listener | 5.4.2 | Apache-2.0 OR MIT | https://github.com/smol-rs/event-listener | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| event-listener-strategy | 0.5.4 | Apache-2.0 OR MIT | https://github.com/smol-rs/event-listener-strategy | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| fastrand | 2.5.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/fastrand | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| fdeflate | 0.3.7 | MIT OR Apache-2.0 | https://github.com/image-rs/fdeflate | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/arboard-3.7.0/LICENSE-APACHE.txt`<br>`licenses/fdeflate-0.3.7/LICENSE-MIT` |
| find-msvc-tools | 0.1.18 | MIT OR Apache-2.0 | https://github.com/rust-lang/cc-rs | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/cc-1.16.0/LICENSE-MIT` |
| fixedbitset | 0.5.9 | MIT OR Apache-2.0 | https://github.com/petgraph/fixedbitset | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/fixedbitset-0.5.9/LICENSE-MIT` |
| flate2 | 1.1.11 | MIT OR Apache-2.0 | https://github.com/rust-lang/flate2-rs | directly by `keemesh-core` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/flate2-1.1.11/LICENSE-MIT` |
| foldhash | 0.1.5 | Zlib | https://github.com/orlp/foldhash | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/foldhash-0.1.5/LICENSE` |
| futures-core | 0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/futures-core-0.3.34/LICENSE-APACHE`<br>`licenses/futures-core-0.3.34/LICENSE-MIT` |
| futures-io | 0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/futures-core-0.3.34/LICENSE-APACHE`<br>`licenses/futures-core-0.3.34/LICENSE-MIT` |
| futures-lite | 2.7.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/futures-lite | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT`<br>`licenses/atomic-waker-1.1.2/LICENSE-THIRD-PARTY` |
| gethostname | 1.1.0 | Apache-2.0 | https://codeberg.org/swsnr/gethostname.rs.git | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE` |
| getrandom | 0.4.4 | MIT OR Apache-2.0 | https://github.com/rust-random/getrandom | directly by `keemesh-core` | `licenses/getrandom-0.4.4/LICENSE-APACHE`<br>`licenses/getrandom-0.4.4/LICENSE-MIT` |
| hashbrown | 0.15.5 | MIT OR Apache-2.0 | https://github.com/rust-lang/hashbrown | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/hashbrown-0.15.5/LICENSE-MIT` |
| hashbrown | 0.17.2 | MIT OR Apache-2.0 | https://github.com/rust-lang/hashbrown | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/hashbrown-0.15.5/LICENSE-MIT` |
| hex | 0.4.3 | MIT OR Apache-2.0 | https://github.com/KokaKiwi/rust-hex | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/crc32fast-1.5.6/LICENSE-APACHE`<br>`licenses/hex-0.4.3/LICENSE-MIT` |
| hmac | 0.13.0 | MIT OR Apache-2.0 | https://github.com/RustCrypto/MACs | directly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/hmac-0.13.0/LICENSE-MIT` |
| hybrid-array | 0.4.16 | MIT OR Apache-2.0 | https://github.com/RustCrypto/hybrid-array | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/cmov-0.5.4/LICENSE-MIT` |
| image | 0.25.10 | MIT OR Apache-2.0 | https://github.com/image-rs/image | directly by `keemesh-core` | `licenses/arboard-3.7.0/LICENSE-APACHE.txt`<br>`licenses/fdeflate-0.3.7/LICENSE-MIT` |
| indexmap | 2.15.0 | Apache-2.0 OR MIT | https://github.com/indexmap-rs/indexmap | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/indexmap-2.15.0/LICENSE-MIT` |
| inout | 0.2.6 | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/inout-0.2.6/LICENSE-MIT` |
| itoa | 1.0.19 | MIT OR Apache-2.0 | https://github.com/dtolnay/itoa | indirectly by `keemesh-service` | `licenses/async-trait-0.1.95/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| libc | 0.2.192 | MIT OR Apache-2.0 | https://github.com/rust-lang/libc | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/async-trait-0.1.95/LICENSE-APACHE`<br>`licenses/libc-0.2.192/LICENSE-MIT` |
| linux-raw-sys | 0.12.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/sunfishcode/linux-raw-sys | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/linux-raw-sys-0.12.1/COPYRIGHT`<br>`licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/linux-raw-sys-0.12.1/LICENSE-Apache-2.0_WITH_LLVM-exception`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| lock_api | 0.4.14 | MIT OR Apache-2.0 | https://github.com/Amanieu/parking_lot | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/lock_api-0.4.14/LICENSE-MIT` |
| log | 0.4.35 | MIT OR Apache-2.0 | https://github.com/rust-lang/log | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/bitflags-2.13.2/LICENSE-MIT` |
| memchr | 2.8.4 | Unlicense OR MIT | https://github.com/BurntSushi/memchr | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/memchr-2.8.4/COPYING`<br>`licenses/byteorder-lite-0.1.0/LICENSE-MIT`<br>`licenses/byteorder-lite-0.1.0/UNLICENSE` |
| miniz_oxide | 0.8.9 | MIT OR Zlib OR Apache-2.0 | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/miniz_oxide-0.8.9/LICENSE`<br>`licenses/arboard-3.7.0/LICENSE-APACHE.txt`<br>`licenses/miniz_oxide-0.8.9/LICENSE-MIT.md`<br>`licenses/miniz_oxide-0.8.9/LICENSE-ZLIB.md` |
| miniz_oxide | 0.9.1 | MIT OR Zlib OR Apache-2.0 | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/miniz_oxide-0.8.9/LICENSE`<br>`licenses/arboard-3.7.0/LICENSE-APACHE.txt`<br>`licenses/miniz_oxide-0.8.9/LICENSE-MIT.md`<br>`licenses/miniz_oxide-0.8.9/LICENSE-ZLIB.md` |
| moxcms | 0.8.2 | BSD-3-Clause OR Apache-2.0 | https://github.com/awxkee/moxcms.git | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/moxcms-0.8.2/LICENSE-APACHE.md`<br>`licenses/moxcms-0.8.2/LICENSE.md` |
| nom | 8.0.0 | MIT | https://github.com/rust-bakery/nom | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/nom-8.0.0/LICENSE` |
| num-traits | 0.2.19 | MIT OR Apache-2.0 | https://github.com/rust-num/num-traits | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/bitflags-2.13.2/LICENSE-MIT` |
| ordered-stream | 0.2.1 | MIT OR Apache-2.0 | https://github.com/z-galaxy/ordered-stream | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| os_pipe | 1.2.4 | MIT | https://github.com/oconnor663/os_pipe.rs | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/os_pipe-1.2.4/LICENSE` |
| parking | 2.2.1 | Apache-2.0 OR MIT | https://github.com/smol-rs/parking | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT`<br>`licenses/parking-2.2.1/LICENSE-THIRD-PARTY` |
| parking_lot | 0.12.5 | MIT OR Apache-2.0 | https://github.com/Amanieu/parking_lot | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/lock_api-0.4.14/LICENSE-MIT` |
| parking_lot_core | 0.9.12 | MIT OR Apache-2.0 | https://github.com/Amanieu/parking_lot | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/lock_api-0.4.14/LICENSE-MIT` |
| percent-encoding | 2.3.2 | MIT OR Apache-2.0 | https://github.com/servo/rust-url/ | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/percent-encoding-2.3.2/LICENSE-MIT` |
| petgraph | 0.8.3 | MIT OR Apache-2.0 | https://github.com/petgraph/petgraph | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/either-1.19.0/LICENSE-MIT` |
| pin-project-lite | 0.2.19 | Apache-2.0 OR MIT | https://github.com/taiki-e/pin-project-lite | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/arboard-3.7.0/LICENSE-APACHE.txt`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| piper | 0.2.5 | MIT OR Apache-2.0 | https://github.com/smol-rs/piper | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| pkg-config | 0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/pkg-config-rs | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/cc-1.16.0/LICENSE-MIT` |
| png | 0.18.1 | MIT OR Apache-2.0 | https://github.com/image-rs/image-png | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/png-0.18.1/LICENSE-MIT` |
| polling | 3.12.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/polling | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| proc-macro-crate | 3.5.0 | MIT OR Apache-2.0 | https://github.com/bkchr/proc-macro-crate | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/adler2-2.0.1/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| proc-macro2 | 1.0.113 | MIT OR Apache-2.0 | https://github.com/dtolnay/proc-macro2 | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/async-trait-0.1.95/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| pxfm | 0.2.4 | BSD-3-Clause OR Apache-2.0 | https://github.com/awxkee/pxfm | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/moxcms-0.8.2/LICENSE-APACHE.md`<br>`licenses/moxcms-0.8.2/LICENSE.md` |
| quick-xml | 0.41.0 | MIT | https://github.com/tafia/quick-xml | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/quick-xml-0.41.0/LICENSE-MIT.md` |
| quick-xml | 0.42.0 | MIT | https://github.com/tafia/quick-xml | directly by `keemesh-core` | `licenses/quick-xml-0.41.0/LICENSE-MIT.md` |
| quote | 1.0.47 | MIT OR Apache-2.0 | https://github.com/dtolnay/quote | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/async-trait-0.1.95/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| rayon | 1.12.0 | MIT OR Apache-2.0 | https://github.com/rayon-rs/rayon | directly by `keemesh-core` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/rayon-1.12.0/LICENSE-MIT` |
| rayon-core | 1.13.0 | MIT OR Apache-2.0 | https://github.com/rayon-rs/rayon | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/rayon-1.12.0/LICENSE-MIT` |
| rustix | 1.1.7 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/bytecodealliance/rustix | directly by `keemesh-platform` | `licenses/rustix-1.1.7/COPYRIGHT`<br>`licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/linux-raw-sys-0.12.1/LICENSE-Apache-2.0_WITH_LLVM-exception`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| salsa20 | 0.11.0 | MIT OR Apache-2.0 | https://github.com/RustCrypto/stream-ciphers | directly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/salsa20-0.11.0/LICENSE-MIT` |
| scopeguard | 1.2.0 | MIT OR Apache-2.0 | https://github.com/bluss/scopeguard | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/scopeguard-1.2.0/LICENSE-MIT` |
| serde | 1.0.230 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/async-trait-0.1.95/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| serde_core | 1.0.230 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/async-trait-0.1.95/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| serde_derive | 1.0.230 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/async-trait-0.1.95/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| serde_json | 1.0.157 | MIT OR Apache-2.0 | https://github.com/serde-rs/json | directly by `keemesh-service` | `licenses/async-trait-0.1.95/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| serde_repr | 0.1.21 | MIT OR Apache-2.0 | https://github.com/dtolnay/serde-repr | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-trait-0.1.95/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| sha1 | 0.11.0 | MIT OR Apache-2.0 | https://github.com/RustCrypto/hashes | directly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/sha1-0.11.0/LICENSE-MIT` |
| sha2 | 0.11.3 | MIT OR Apache-2.0 | https://github.com/RustCrypto/hashes | directly by `keemesh-core`, `keemesh-service` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/sha1-0.11.0/LICENSE-MIT` |
| shlex | 2.0.1 | MIT OR Apache-2.0 | https://github.com/comex/rust-shlex | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/shlex-2.0.1/LICENSE-APACHE`<br>`licenses/shlex-2.0.1/LICENSE-MIT` |
| signal-hook-registry | 1.4.9 | MIT OR Apache-2.0 | https://github.com/vorner/signal-hook | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/signal-hook-registry-1.4.9/LICENSE-MIT` |
| simd-adler32 | 0.3.10 | MIT | https://github.com/mcountryman/simd-adler32 | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/simd-adler32-0.3.10/LICENSE.md` |
| slab | 0.4.12 | MIT | https://github.com/tokio-rs/slab | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/slab-0.4.12/LICENSE` |
| smallvec | 1.16.7 | MIT OR Apache-2.0 | https://github.com/smallvec/smallvec | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/smallvec-1.16.7/LICENSE-MIT` |
| syn | 2.0.119 | MIT OR Apache-2.0 | https://github.com/dtolnay/syn | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/async-trait-0.1.95/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| syn | 3.0.11 | MIT OR Apache-2.0 | https://github.com/dtolnay/syn | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/async-trait-0.1.95/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| thiserror | 2.0.24 | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-trait-0.1.95/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| thiserror-impl | 2.0.24 | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-trait-0.1.95/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT` |
| tinyvec | 1.13.3 | Zlib OR Apache-2.0 OR MIT | https://github.com/Lokathor/tinyvec | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/cmov-0.5.4/LICENSE-APACHE`<br>`licenses/tinyvec-1.13.3/LICENSE-MIT.md`<br>`licenses/bytemuck-1.25.2/LICENSE-ZLIB` |
| toml_datetime | 1.1.3+spec-1.1.0 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/toml_datetime-1.1.3+spec-1.1.0/LICENSE-APACHE`<br>`licenses/toml_datetime-1.1.3+spec-1.1.0/LICENSE-MIT` |
| toml_edit | 0.25.22+spec-1.1.0 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/toml_datetime-1.1.3+spec-1.1.0/LICENSE-APACHE`<br>`licenses/toml_datetime-1.1.3+spec-1.1.0/LICENSE-MIT` |
| toml_parser | 1.1.7+spec-1.1.0 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/toml_datetime-1.1.3+spec-1.1.0/LICENSE-APACHE`<br>`licenses/toml_datetime-1.1.3+spec-1.1.0/LICENSE-MIT` |
| tracing | 0.1.45 | MIT | https://github.com/tokio-rs/tracing | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/tracing-0.1.45/LICENSE` |
| tracing-attributes | 0.1.32 | MIT | https://github.com/tokio-rs/tracing | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/tracing-0.1.45/LICENSE` |
| tracing-core | 0.1.37 | MIT | https://github.com/tokio-rs/tracing | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/tracing-0.1.45/LICENSE` |
| tree_magic_mini | 3.2.2 | MIT | https://github.com/mbrubeck/tree_magic/ | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/tree_magic_mini-3.2.2/LICENSE` |
| twofish | 0.8.0 | MIT OR Apache-2.0 | https://github.com/RustCrypto/block-ciphers | directly by `keemesh-core` | `licenses/aes-0.9.4/LICENSE-APACHE`<br>`licenses/twofish-0.8.0/LICENSE-MIT` |
| typenum | 1.20.1 | MIT OR Apache-2.0 | https://github.com/paholg/typenum | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/typenum-1.20.1/LICENSE`<br>`licenses/typenum-1.20.1/LICENSE-APACHE`<br>`licenses/typenum-1.20.1/LICENSE-MIT` |
| unicode-ident | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | https://github.com/dtolnay/unicode-ident | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/async-trait-0.1.95/LICENSE-APACHE`<br>`licenses/adler2-2.0.1/LICENSE-MIT`<br>`licenses/unicode-ident-1.0.27/LICENSE-UNICODE` |
| unicode-normalization | 0.1.26 | (MIT OR Apache-2.0) AND Unicode-3.0 | https://github.com/unicode-rs/unicode-normalization | directly by `keemesh-core` | `licenses/unicode-normalization-0.1.26/COPYRIGHT`<br>`licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/unicode-normalization-0.1.26/LICENSE-MIT`<br>`licenses/unicode-ident-1.0.27/LICENSE-UNICODE` |
| uuid | 1.30.0 | Apache-2.0 OR MIT | https://github.com/uuid-rs/uuid | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/uuid-1.30.0/LICENSE-MIT` |
| wayland-backend | 0.3.17 | MIT | https://github.com/smithay/wayland-rs | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/wayland-backend-0.3.17/LICENSE.txt` |
| wayland-client | 0.31.15 | MIT | https://github.com/smithay/wayland-rs | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/wayland-backend-0.3.17/LICENSE.txt` |
| wayland-protocols | 0.32.13 | MIT | https://github.com/smithay/wayland-rs | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/wayland-backend-0.3.17/LICENSE.txt` |
| wayland-protocols-wlr | 0.3.12 | MIT | https://github.com/smithay/wayland-rs | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/wayland-backend-0.3.17/LICENSE.txt` |
| wayland-scanner | 0.31.11 | MIT | https://github.com/smithay/wayland-rs | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/wayland-backend-0.3.17/LICENSE.txt` |
| wayland-sys | 0.31.11 | MIT | https://github.com/smithay/wayland-rs | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/wayland-backend-0.3.17/LICENSE.txt` |
| winnow | 1.0.5 | MIT | https://github.com/winnow-rs/winnow | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/winnow-1.0.5/LICENSE-MIT` |
| wl-clipboard-rs | 0.9.5 | MIT OR Apache-2.0 | https://github.com/YaLTeR/wl-clipboard-rs | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/async-channel-2.5.0/LICENSE-APACHE`<br>`licenses/wl-clipboard-rs-0.9.5/LICENSE-MIT` |
| x11rb | 0.13.2 | MIT OR Apache-2.0 | https://github.com/psychon/x11rb | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/cmov-0.5.4/LICENSE-APACHE`<br>`licenses/x11rb-0.13.2/LICENSE-MIT` |
| x11rb-protocol | 0.13.2 | MIT OR Apache-2.0 | https://github.com/psychon/x11rb | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/cmov-0.5.4/LICENSE-APACHE`<br>`licenses/x11rb-0.13.2/LICENSE-MIT` |
| zbus | 5.19.1 | MIT | https://github.com/z-galaxy/zbus/ | directly by `keemesh-platform` | `licenses/zbus-5.19.1/LICENSE` |
| zbus_macros | 5.19.1 | MIT | https://github.com/z-galaxy/zbus/ | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/zbus-5.19.1/LICENSE` |
| zbus_names | 4.3.5 | MIT | https://github.com/z-galaxy/zbus/ | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/zbus-5.19.1/LICENSE` |
| zcheapstr | 1.4.0 | MIT | https://github.com/z-galaxy/zcheapstr/ | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/zcheapstr-1.4.0/LICENSE` |
| zeroize | 1.9.2 | Apache-2.0 OR MIT | https://github.com/RustCrypto/utils | directly by `keemesh-core` | `licenses/cmov-0.5.4/LICENSE-APACHE`<br>`licenses/zeroize-1.9.2/LICENSE-MIT` |
| zmij | 1.0.23 | MIT | https://github.com/dtolnay/zmij | indirectly by `keemesh-service` | `licenses/adler2-2.0.1/LICENSE-MIT` |
| zune-core | 0.5.6 | MIT OR Apache-2.0 OR Zlib | https://github.com/etemesi254/zune-image | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/zune-core-0.5.6/LICENSE-APACHE`<br>`licenses/zune-core-0.5.6/LICENSE-MIT`<br>`licenses/zune-core-0.5.6/LICENSE-ZLIB` |
| zune-jpeg | 0.5.19 | MIT OR Apache-2.0 OR Zlib | https://github.com/etemesi254/zune-image/tree/dev/crates/zune-jpeg | indirectly by `keemesh-core`, `keemesh-platform`, `keemesh-service` | `licenses/zune-core-0.5.6/LICENSE-APACHE`<br>`licenses/zune-core-0.5.6/LICENSE-MIT`<br>`licenses/zune-core-0.5.6/LICENSE-ZLIB` |
| zvariant | 5.15.1 | MIT | https://github.com/z-galaxy/zbus/ | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/zbus-5.19.1/LICENSE` |
| zvariant_derive | 5.15.1 | MIT | https://github.com/z-galaxy/zbus/ | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/zbus-5.19.1/LICENSE` |
| zvariant_utils | 4.2.0 | MIT | https://github.com/z-galaxy/zbus/ | indirectly by `keemesh-platform`, `keemesh-service` | `licenses/adler2-2.0.1/LICENSE-MIT` |

## Used by the tests only, not part of the program

| Name | Version | Licence | Source |
|---|---|---|---|
| android_system_properties | 0.1.7 | MIT OR Apache-2.0 | https://github.com/nical/android_system_properties |
| arrayvec | 0.7.9 | MIT OR Apache-2.0 | https://github.com/bluss/arrayvec |
| base64 | 0.22.1 | MIT OR Apache-2.0 | https://github.com/marshallpierce/rust-base64 |
| blake2b_simd | 1.0.5 | MIT | https://github.com/oconnor663/blake2_simd |
| byteorder | 1.5.1 | Unlicense OR MIT | https://github.com/BurntSushi/byteorder |
| chrono | 0.4.46 | MIT OR Apache-2.0 | https://github.com/chronotope/chrono |
| clipboard-win | 5.5.1 | BSL-1.0 | https://github.com/DoumanAsh/clipboard-win |
| const-oid | 0.10.3 | Apache-2.0 OR MIT | https://github.com/RustCrypto/formats |
| constant_time_eq | 0.4.2 | CC0-1.0 OR MIT-0 OR Apache-2.0 | https://github.com/cesarb/constant_time_eq |
| error-code | 3.4.1 | BSL-1.0 | https://github.com/DoumanAsh/error-code |
| hex-literal | 1.1.0 | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils |
| iana-time-zone | 0.1.65 | MIT OR Apache-2.0 | https://github.com/strawlab/iana-time-zone |
| keepass | 0.18.11 | MIT | https://github.com/sseemayer/keepass-rs |
| memoffset | 0.9.1 | MIT | https://github.com/Gilnaa/memoffset |
| once_cell | 1.21.4 | MIT OR Apache-2.0 | https://github.com/matklad/once_cell |
| rust-argon2 | 3.0.0 | MIT/Apache-2.0 | https://github.com/sru-systems/rust-argon2 |
| secrecy | 0.10.3 | Apache-2.0 OR MIT | https://github.com/iqlusioninc/crates/tree/main/secrecy |
| tempfile | 3.27.0 | MIT OR Apache-2.0 | https://github.com/Stebalien/tempfile |
| uds_windows | 1.2.1 | MIT | https://github.com/haraldh/rust_uds_windows |
| windows-core | 0.62.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-implement | 0.60.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-interface | 0.59.3 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-link | 0.101.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-link | 0.2.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-result | 0.4.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-strings | 0.5.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-sys | 0.101.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-sys | 0.61.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| zeroize_derive | 1.5.0 | Apache-2.0 OR MIT | https://github.com/RustCrypto/utils |
| zlib-rs | 0.6.10 | Zlib | https://github.com/trifectatechfoundation/zlib-rs |
