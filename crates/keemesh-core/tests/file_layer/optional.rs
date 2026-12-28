//! Tools that a computer does not need to have. A test that needs a missing
//! one says so and passes.
//!
//! On a computer that has them, a test that silently does nothing would be a
//! gap nobody sees. There the variable `KEEMESH_NO_SKIPS` turns every skip
//! into a failure:
//!
//! ```text
//! KEEMESH_NO_SKIPS="all"
//! KEEMESH_NO_SKIPS="all except original"
//! ```

/// Name of the variable.
pub(crate) const NO_SKIPS: &str = "KEEMESH_NO_SKIPS";

/// Something that can be missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tool {
    /// The other program for the format, `keepassxc-cli`.
    KeepassxcCli,
    /// The parser `xmllint`.
    Xmllint,
    /// The schema of the format, named by `KEEMESH_KDBX_SCHEMA`.
    Schema,
    /// The original with its scripting tool, named by `KEEMESH_KPSCRIPT`.
    Original,
}

impl Tool {
    const ALL: [Tool; 4] = [
        Tool::KeepassxcCli,
        Tool::Xmllint,
        Tool::Schema,
        Tool::Original,
    ];

    fn name(self) -> &'static str {
        match self {
            Tool::KeepassxcCli => "keepassxc-cli",
            Tool::Xmllint => "xmllint",
            Tool::Schema => "schema",
            Tool::Original => "original",
        }
    }
}

/// Whether `rule`, the value of the variable, lets a test pass without the
/// tool. Fails if the rule cannot be understood: a wrong name would otherwise
/// switch off what it was meant to switch on.
fn may_skip(rule: Option<&str>, tool: Tool) -> bool {
    let Some(rule) = rule.filter(|rule| !rule.is_empty()) else {
        return true;
    };
    let exceptions = match rule.strip_prefix("all") {
        Some("") => "",
        Some(rest) => rest.strip_prefix(" except ").unwrap_or(rule),
        None => rule,
    };
    let exceptions: Vec<&str> = exceptions.split([',', ' ']).collect();
    let known = |name: &&str| name.is_empty() || Tool::ALL.iter().any(|tool| tool.name() == *name);
    assert!(
        rule.starts_with("all") && exceptions.iter().all(known),
        "{NO_SKIPS}: {rule:?} is neither \"all\" nor \"all except\" with names of tools"
    );
    exceptions.contains(&tool.name())
}

/// Says that a tool is missing. Fails if it must not be.
pub(crate) fn skip(tool: Tool, reason: &str) {
    let rule = std::env::var(NO_SKIPS).ok();
    assert!(
        may_skip(rule.as_deref(), tool),
        "{NO_SKIPS} asks for every check, but {}: {reason}",
        tool.name()
    );
    eprintln!("SKIPPED: {}: {reason}", tool.name());
}

#[test]
fn a_skip_is_a_failure_where_everything_has_to_be_there() {
    for tool in Tool::ALL {
        assert!(may_skip(None, tool) && may_skip(Some(""), tool));
        assert!(!may_skip(Some("all"), tool));
        let all_but_two = may_skip(Some("all except original, schema"), tool);
        assert_eq!(all_but_two, matches!(tool, Tool::Original | Tool::Schema));
    }
    for wrong in ["1", "original", "all except keepass", "all but original"] {
        let result = std::panic::catch_unwind(|| may_skip(Some(wrong), Tool::Original));
        assert!(result.is_err(), "{wrong}");
    }
}
