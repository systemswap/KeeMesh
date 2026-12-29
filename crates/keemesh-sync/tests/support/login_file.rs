//! The files from which the tests against a real server take the login. Nothing of
//! them gets into a message.

/// Reads the words of a file in the format netrc. Some are in quotation marks.
fn words(text: &str) -> Vec<String> {
    let lines = text.lines().filter(|line| !line.starts_with('#'));
    let mut words = Vec::new();
    for line in lines {
        let mut letters = line.chars().peekable();
        while let Some(first) = letters.next() {
            if first.is_whitespace() {
                continue;
            }
            let is_quoted = first == '"';
            let mut word = String::new();
            if !is_quoted {
                word.push(first);
            }
            while let Some(letter) = letters.next() {
                match letter {
                    '"' if is_quoted => break,
                    '\\' if is_quoted => word.extend(letters.next()),
                    letter if letter.is_whitespace() && !is_quoted => break,
                    letter => word.push(letter),
                }
            }
            words.push(word);
        }
    }
    words
}

/// The name and the password for this host, and for no other one, from a file in the
/// format netrc.
pub(crate) fn netrc(text: &str, host: &str) -> Option<(String, String)> {
    let words = words(text);
    let (mut user, mut password) = (None, None);
    let mut is_here = false;
    for pair in words.windows(2) {
        match pair[0].as_str() {
            "machine" => is_here = pair[1].eq_ignore_ascii_case(host),
            "login" if is_here => user = user.or_else(|| Some(pair[1].clone())),
            "password" if is_here => password = password.or_else(|| Some(pair[1].clone())),
            _ => {}
        }
    }
    user.zip(password)
}

/// The name and the password from a file with the lines "username = ",
/// "password = " and perhaps "domain = ".
pub(crate) fn lines(text: &str) -> Option<(String, String)> {
    let line = |name: &str| {
        let mut lines = text.lines().filter_map(|line| line.split_once('='));
        let line = lines.find(|(key, _)| key.trim().eq_ignore_ascii_case(name));
        line.map(|(_, value)| value.trim_start().to_owned())
    };
    let user = line("username")?;
    let user = match line("domain") {
        Some(domain) if !domain.is_empty() => format!("{domain}\\{user}"),
        _ => user,
    };
    Some((user, line("password")?))
}
