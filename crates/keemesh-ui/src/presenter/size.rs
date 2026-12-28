//! Sizes of files.

/// The size in the unit that fits, with at most one digit behind the point.
/// `point` separates it: a comma in German.
pub(crate) fn text(bytes: usize, point: char) -> String {
    const UNITS: [&str; 3] = ["KB", "MB", "GB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    // In tenths of the unit, rounded.
    let mut tenths = (bytes + 50) / 100;
    let mut unit = 0;
    while tenths >= 10_000 && unit + 1 < UNITS.len() {
        tenths = (tenths + 500) / 1000;
        unit += 1;
    }
    let name = UNITS[unit];
    let (whole, rest) = (tenths / 10, tenths % 10);
    if whole >= 10 || rest == 0 {
        format!("{} {name}", (tenths + 5) / 10)
    } else {
        format!("{whole}{point}{rest} {name}")
    }
}

#[cfg(test)]
mod tests {
    use super::text;

    #[test]
    fn sizes_have_a_fitting_unit() {
        let sizes = [
            (0, "0 B"),
            (999, "999 B"),
            (1000, "1 KB"),
            (1240, "1,2 KB"),
            (45_678, "46 KB"),
            (999_949, "1000 KB"),
            (1_500_000, "1,5 MB"),
            (5_242_880, "5,2 MB"),
            (2_000_000_000, "2 GB"),
        ];
        for (bytes, expected) in sizes {
            assert_eq!(text(bytes, ','), expected);
        }
        assert_eq!(text(1500, '.'), "1.5 KB");
    }
}
