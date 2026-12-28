//! What became of the files that were to be icons (ICON-11, ICON-13).

/// Something to tell the user about files that did not become an icon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Note {
    /// These files cannot be used, all for the same reason.
    Rejected {
        code: &'static str,
        files: Vec<String>,
    },
    /// The picture is there already, as the icon with this name.
    Known { file: String, name: String },
}

/// The notes about one choice of files, in the order of the files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Report(Vec<Note>);

impl Report {
    pub(crate) fn notes(&self) -> &[Note] {
        &self.0
    }

    /// Whether one of the files cannot be used.
    pub(crate) fn has_rejected(&self) -> bool {
        let mut notes = self.0.iter();
        notes.any(|note| matches!(note, Note::Rejected { .. }))
    }

    /// Notes a file that cannot be used.
    pub(crate) fn reject(&mut self, file: String, code: &'static str) {
        for note in &mut self.0 {
            if let Note::Rejected { code: same, files } = note
                && *same == code
            {
                files.push(file);
                return;
            }
        }
        let files = vec![file];
        self.0.push(Note::Rejected { code, files });
    }

    /// Notes a picture that is there already.
    pub(crate) fn know(&mut self, file: String, name: &str) {
        let name = name.to_owned();
        self.0.push(Note::Known { file, name });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_with_the_same_problem_are_named_together() {
        let mut report = Report::default();
        report.know("d".to_owned(), "Bank");
        assert!(!report.has_rejected());
        for (file, code) in [("a", "one"), ("b", "two"), ("c", "one")] {
            report.reject(file.to_owned(), code);
        }
        assert!(report.has_rejected());
        let rejected = |code, files: &[&str]| Note::Rejected {
            code,
            files: files.iter().map(|file| (*file).to_owned()).collect(),
        };
        let known = Note::Known {
            file: "d".to_owned(),
            name: "Bank".to_owned(),
        };
        let expected = [known, rejected("one", &["a", "c"]), rejected("two", &["b"])];
        assert_eq!(report.notes(), expected);
    }
}
