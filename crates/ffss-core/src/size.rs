//! Sizes and counts as people read them.

/// A number with its thousands apart: `1 234 567`.
pub fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            // A narrow space that does not break the number over two lines.
            out.push('\u{202f}');
        }
        out.push(c);
    }
    out
}

/// A size in bytes in the unit that keeps it short: `0 B`, `1.5 kB`,
/// `12 MB`. Units are powers of 1024, as file managers count.
pub fn human(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["kB", "MB", "GB", "TB", "PB", "EB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    // One decimal while the number is short, none once it has three digits.
    if value < 100.0 {
        format!("{value:.1} {}", UNITS[unit])
    } else {
        format!("{value:.0} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_grouped_in_thousands() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1000), "1\u{202f}000");
        assert_eq!(thousands(1234567), "1\u{202f}234\u{202f}567");
    }

    #[test]
    fn sizes_take_the_unit_that_keeps_them_short() {
        assert_eq!(human(0), "0 B");
        assert_eq!(human(1023), "1023 B");
        assert_eq!(human(1024), "1.0 kB");
        assert_eq!(human(1536), "1.5 kB");
        assert_eq!(human(150 * 1024), "150 kB");
        assert_eq!(human(12 * 1024 * 1024), "12.0 MB");
        assert_eq!(human(u64::MAX), "16.0 EB");
    }
}
