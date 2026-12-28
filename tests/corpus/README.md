# Test databases

Databases written by another program, with everything that is needed to check
whether KeeMesh reads the same from them. The tests of the crate
`keemesh-core` (`crates/keemesh-core/tests/file_layer/`) use every file.

All names, addresses, passwords and keys are invented. The files protect
nothing; their passwords are listed next to them.

| Place | Content |
|---|---|
| `source/classic.xml` | A small database for KDBX 3.1 and 4.0: groups, history, recycle bin, attachments, protected and custom fields, special characters |
| `source/rich.xml` | The same idea for KDBX 4.1: tags, custom data, custom icons, previous parent group, password quality check switched off, attachments of several kinds |
| `make-corpus.sh` | Creates everything under `files/` with `keepassxc-cli` |
| `files/*.kdbx` | The databases, see below |
| `files/passwords.tsv` | Password and key file of every database |
| `files/keys/` | Key files in every form: 32 bytes, 64 hexadecimal digits, any file, XML 1.0 and 2.0. `xml-v2-wrong-hash.keyfile` states a hash that does not fit and must be refused |
| `files/exports/*.xml` | What `keepassxc-cli export` says about each database. The tests compare it with what KeeMesh reads |
| `files/attachments.tsv` | SHA-256 of the attachments as `keepassxc-cli` exports them |

## The databases

`keepassxc-cli` 2.7.10 has written every one of them.

| File | What it is for |
|---|---|
| `kdbx31-password`, `kdbx31-both`, `kdbx31-keyfile-only` | KDBX 3.1 locked with a password, with password and key file, with a key file only |
| `kdbx41-password`, `kdbx41-both`, `kdbx41-keyfile-only` | The same with KDBX 4.1 |
| `keyfile-raw32`, `keyfile-hex64`, `keyfile-any-file`, `keyfile-xml-v1` | The other forms of key files |
| `long-fields` | A readable field with 1 MiB and a protected one with 100 KiB. Has no export because of its size |
| `edited` | Made and edited with the program itself: history, moved, removed and deleted entries, attachments |
| `kdbx31-<cipher>-aeskdf` | KDBX 3.1 with AES-256, ChaCha20 and Twofish; `-uncompressed` without GZip |
| `kdbx40-<cipher>-<key derivation>` | KDBX 4.0 with each cipher and each of AES-KDF, Argon2d and Argon2id; `-uncompressed` without GZip |
| `kdbx40-aes256-argon2d-v10` | Argon2 in its older version 1.0 (`0x10`) |
| `kdbx40-aes256-argon2id-realistic`, `kdbx40-aes256-aeskdf-realistic` | Costs as they are used in practice: 64 MiB with 2 iterations and 2 lanes, one million rounds |

All others use cheap key derivations so that the tests stay fast. The files
that `keepassxc-cli import` has made are the exception: the program chooses
the number of rounds itself.

The program has no option for the cipher and the key derivation, but it keeps
what it finds in a file. For the `kdbx31-<cipher>-…` and `kdbx40-…` files a
test of KeeMesh writes a first version, and then the program adds an entry and
writes the whole file anew.

## Creating them again

```
./make-corpus.sh <new folder>
```

It needs `keepassxc-cli` and Rust. The folder must not exist; the script
replaces nothing. Afterwards the content of the new folder takes the place of
`files/`. Every run gives other bytes, because salts, keys and the times of
edited entries are new.

The script gives `keepassxc-cli` a home folder of its own, so nothing about
the user or the computer gets into the files. Check it all the same before the
files are added to the repository.
