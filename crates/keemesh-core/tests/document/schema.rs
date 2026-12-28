//! Checks documents against the schema of the format, `KDBX_XML.xsd`.
//!
//! The schema is not part of this repository. Its file is named by the
//! variable `KEEMESH_KDBX_SCHEMA`; without it, the tests that need it say so
//! and pass, unless `KEEMESH_NO_SKIPS` forbids it. `tools/kdbx-schema.sh`
//! prepares the file that the author of the format publishes.

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use crate::{
    optional::{Tool, skip},
    support::scratch_file,
};

/// The file with the schema.
pub(crate) fn schema() -> Option<PathBuf> {
    let path = std::env::var_os("KEEMESH_KDBX_SCHEMA").map(PathBuf::from);
    if path.is_none() {
        skip(Tool::Schema, "KEEMESH_KDBX_SCHEMA does not name it");
    }
    path
}

/// Whether `xmllint` is installed. If not, this has been said.
pub(crate) fn has_xmllint() -> bool {
    let found = Command::new("xmllint").arg("--version").output().is_ok();
    if !found {
        skip(Tool::Xmllint, "not installed");
    }
    found
}

/// Fails if `xmllint` finds that one of the documents is not what the schema
/// asks for. Does nothing without the tool or the schema.
pub(crate) fn assert_valid(documents: &[(String, Vec<u8>)]) {
    let Some(schema) = schema() else { return };
    assert_eq!(violations(&schema, documents), "");
}

/// What `xmllint` says about documents that are not valid.
pub(crate) fn violations(schema: &Path, documents: &[(String, Vec<u8>)]) -> String {
    if !has_xmllint() {
        return String::new();
    }
    let folder = scratch_file("valid");
    std::fs::create_dir_all(&folder).unwrap();
    let mut out = String::new();
    // A process for each: libxml2 2.9.14 can crash when it checks a deeply
    // nested document after another one, although both are valid.
    for (name, document) in documents {
        let file = folder.join(format!("{name}.xml"));
        std::fs::write(&file, document).unwrap();
        let output = Command::new("xmllint")
            .args(["--noout", "--nonet", "--huge", "--schema"])
            .args([schema, &file])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.code().is_some(), "xmllint: {name}: {said}");
        let is_valid = said.lines().any(|line| line.ends_with(" validates"));
        out.extend(said.lines().filter(|line| !line.ends_with(" validates")));
        assert!(is_valid || !out.is_empty(), "{name}: {said}");
    }
    std::fs::remove_dir_all(&folder).unwrap();
    out
}
