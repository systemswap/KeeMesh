//! The sizes of texts and icons have one place, the theme (UI-05a).

use super::catalogue::slint_files;

/// Whether this line gives a text or an icon a size of its own.
fn has_own_size(line: &str) -> bool {
    let line = line.split("//").next().unwrap_or_default();
    line.split([';', '{', ',']).any(|part| {
        let Some((name, value)) = part.split_once(':') else {
            return false;
        };
        let name = name.trim();
        let is_size = name == "size" || name.ends_with("font-size") || name.ends_with("icon-size");
        let starts_as_number = value.trim().starts_with(|sign: char| sign.is_ascii_digit());
        is_size && starts_as_number && value.contains("px")
    })
}

#[test]
fn no_text_and_no_icon_has_a_size_of_its_own() {
    assert!(has_own_size("    font-size: 13px;"));
    assert!(has_own_size("Icon { name: IconName.key; size: 16px; }"));
    assert!(!has_own_size("    font-size: Metrics.font-small;"));
    let mut found = Vec::new();
    let mut files = 0;
    for (path, text) in slint_files() {
        if path.components().any(|part| part.as_os_str() == "theme") {
            continue;
        }
        files += 1;
        for (number, line) in text.lines().enumerate() {
            if has_own_size(line) {
                found.push(format!(
                    "{}:{}: {}",
                    path.display(),
                    number + 1,
                    line.trim()
                ));
            }
        }
    }
    assert!(files > 50, "{files} files");
    assert!(found.is_empty(), "{}", found.join("\n"));
}
