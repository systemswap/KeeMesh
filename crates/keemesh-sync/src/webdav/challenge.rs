//! What a server says about the ways to sign in: the header `WWW-Authenticate`
//! (RFC 9110, section 11.6.1).

/// One way that a server offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Challenge {
    scheme: String,
    parameters: Vec<(String, String)>,
}

impl Challenge {
    /// Whether it is this way. Upper and lower case make no difference.
    pub(super) fn is(&self, scheme: &str) -> bool {
        self.scheme.eq_ignore_ascii_case(scheme)
    }

    /// The value of a parameter, without the quotation marks.
    pub(super) fn get(&self, name: &str) -> Option<&str> {
        let mut parameters = self.parameters.iter();
        let found = parameters.find(|(it, _)| it.eq_ignore_ascii_case(name));
        found.map(|(_, value)| value.as_str())
    }
}

/// Reads a header. Several challenges can be in one, and commas separate both
/// the challenges and their parameters. What makes no sense is passed over.
pub(super) fn parse(header: &str) -> Vec<Challenge> {
    let mut challenges: Vec<Challenge> = Vec::new();
    for item in split(header) {
        let end = item
            .find(|c: char| c == '=' || c.is_ascii_whitespace())
            .unwrap_or(item.len());
        let (word, rest) = item.split_at_checked(end).unwrap_or((item, ""));
        let parameter = if rest.trim_start().starts_with('=') {
            item
        } else {
            challenges.push(Challenge {
                scheme: word.to_owned(),
                parameters: Vec::new(),
            });
            rest
        };
        if let Some((name, value)) = parameter.split_once('=')
            && let Some(challenge) = challenges.last_mut()
        {
            let value = (name.trim().to_owned(), unquoted(value.trim()));
            challenge.parameters.push(value);
        }
    }
    challenges
}

/// Splits at the commas that are not in a quoted text.
fn split(header: &str) -> impl Iterator<Item = &str> {
    let (mut is_quoted, mut is_escaped) = (false, false);
    let items = header.split(move |c| {
        let is_plain = !is_escaped;
        is_escaped = is_quoted && is_plain && c == '\\';
        if c == '"' && is_plain {
            is_quoted = !is_quoted;
        }
        c == ',' && !is_quoted
    });
    items.map(str::trim).filter(|item| !item.is_empty())
}

fn unquoted(value: &str) -> String {
    let Some(inner) = value.strip_prefix('"') else {
        return value.to_owned();
    };
    let inner = inner.strip_suffix('"').unwrap_or(inner);
    let mut text = String::with_capacity(inner.len());
    let mut characters = inner.chars();
    while let Some(c) = characters.next() {
        let c = if c == '\\' {
            characters.next()
        } else {
            Some(c)
        };
        text.extend(c);
    }
    text
}

/// Puts a text into quotation marks.
pub(super) fn quoted(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len().saturating_add(2));
    quoted.push('"');
    for c in text.chars() {
        if matches!(c, '"' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    quoted
}

#[cfg(test)]
mod tests {
    use super::*;

    fn challenge(scheme: &str, parameters: &[(&str, &str)]) -> Challenge {
        let parameters = parameters.iter();
        Challenge {
            scheme: scheme.to_owned(),
            parameters: parameters
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
        }
    }

    #[test]
    fn headers() {
        for (header, expected) in [
            ("", vec![]),
            (" , ,", vec![]),
            ("Negotiate", vec![challenge("Negotiate", &[])]),
            (
                "Basic realm=\"NAS\"",
                vec![challenge("Basic", &[("realm", "NAS")])],
            ),
            (
                "Basic realm = NAS , charset=\"UTF-8\"",
                vec![challenge(
                    "Basic",
                    &[("realm", "NAS"), ("charset", "UTF-8")],
                )],
            ),
            (
                "Digest realm=\"a, b\", nonce=\"x==\", qop=\"auth,auth-int\",Basic realm=\"c\"",
                vec![
                    challenge(
                        "Digest",
                        &[
                            ("realm", "a, b"),
                            ("nonce", "x=="),
                            ("qop", "auth,auth-int"),
                        ],
                    ),
                    challenge("Basic", &[("realm", "c")]),
                ],
            ),
            (
                "NTLM, Basic\trealm=\"a \\\"b\\\" \\\\, c\"",
                vec![
                    challenge("NTLM", &[]),
                    challenge("Basic", &[("realm", "a \"b\" \\, c")]),
                ],
            ),
            // A parameter without a challenge, and a text without an end.
            ("realm=\"a\"", vec![]),
            (
                "Basic realm=\"a, Digest nonce=1",
                vec![challenge("Basic", &[("realm", "a, Digest nonce=1")])],
            ),
        ] {
            assert_eq!(parse(header), expected, "{header}");
        }
    }

    #[test]
    fn names_have_no_case() {
        let challenges = parse("DIGEST Realm=a, REALM=b");
        assert!(challenges[0].is("Digest"));
        assert!(!challenges[0].is("Basic"));
        assert_eq!(challenges[0].get("realm"), Some("a"));
        assert_eq!(challenges[0].get("nonce"), None);
    }

    #[test]
    fn quotation_marks() {
        for text in ["", "a", "a \"b\" \\ c", "\\", "\"", "ä, b"] {
            assert_eq!(unquoted(&quoted(text)), text);
        }
        assert_eq!(quoted("a\"b"), "\"a\\\"b\"");
    }
}
