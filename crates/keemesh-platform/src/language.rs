//! The language of the system (I18N-05).

/// The language that the user has chosen in the system, such as `de_DE`, or
/// `None` if there is none or it cannot be found out.
#[must_use]
pub fn system_language() -> Option<String> {
    #[cfg(unix)]
    return by_environment(|name| std::env::var(name).ok());
    // Windows writes the country with another sign.
    #[cfg(windows)]
    return crate::windows::language_of_user().map(|language| language.replace('-', "_"));
    #[cfg(not(any(unix, windows)))]
    None
}

/// The language by the variables that POSIX defines for messages, and by the
/// list of preferred languages that GNU gettext puts in front of them.
#[cfg_attr(not(unix), allow(dead_code))]
fn by_environment(variable: impl Fn(&str) -> Option<String>) -> Option<String> {
    let value = |name| variable(name).filter(|value| !value.is_empty());
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(value)?;
    // The language of programs and not of people. The list does not count
    // then either.
    let locale = language_of(&locale)?;
    let list = value("LANGUAGE").unwrap_or_default();
    let preferred = list.split(':').find_map(language_of);
    Some(preferred.unwrap_or(locale))
}

/// Language and country without the encoding and the variant.
fn language_of(locale: &str) -> Option<String> {
    let language = locale.split(['.', '@']).next()?;
    let is_language = !matches!(language, "" | "C" | "POSIX");
    is_language.then(|| language.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn the_language_of_windows_has_the_same_form() {
        let language = system_language().unwrap();
        assert!(!language.contains('-') && language.len() >= 2, "{language}");
    }

    fn language(variables: &[(&str, &str)]) -> Option<String> {
        by_environment(|name| {
            let found = variables.iter().find(|(key, _)| *key == name);
            found.map(|(_, value)| (*value).to_owned())
        })
    }

    #[test]
    fn the_first_variable_with_a_value_counts() {
        let all = [
            ("LANG", "de_DE.UTF-8"),
            ("LC_MESSAGES", "en_GB.UTF-8"),
            ("LC_ALL", "fr_FR@euro"),
        ];
        assert_eq!(language(&all).as_deref(), Some("fr_FR"));
        assert_eq!(language(&all[..2]).as_deref(), Some("en_GB"));
        assert_eq!(language(&all[..1]).as_deref(), Some("de_DE"));
        let empty = [("LC_ALL", ""), ("LANG", "de")];
        assert_eq!(language(&empty).as_deref(), Some("de"));
    }

    #[test]
    fn the_list_of_preferred_languages_comes_first() {
        let list = [("LANG", "en_US.UTF-8"), ("LANGUAGE", "de:en")];
        assert_eq!(language(&list).as_deref(), Some("de"));
        let list = [("LANG", "en_US.UTF-8"), ("LANGUAGE", ":C:nl_NL.UTF-8")];
        assert_eq!(language(&list).as_deref(), Some("nl_NL"));
    }

    #[test]
    fn the_language_of_programs_is_none() {
        for locale in ["C", "C.UTF-8", "POSIX"] {
            assert_eq!(language(&[("LC_ALL", locale), ("LANGUAGE", "de")]), None);
        }
        assert_eq!(language(&[]), None);
        assert_eq!(language(&[("LANGUAGE", "de")]), None);
    }
}
