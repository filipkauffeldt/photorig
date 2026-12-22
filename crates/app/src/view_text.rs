use chrono::{DateTime, Local, Utc};

pub(crate) fn counted_noun(holds_a_video: bool) -> &'static str {
    match holds_a_video {
        true => "file",
        false => "photo",
    }
}

pub(crate) fn counted(count: usize, noun: &str) -> String {
    match count {
        1 => format!("1 {noun}"),
        _ => format!("{count} {noun}s"),
    }
}

pub(crate) fn grouped_thousands(number: usize) -> String {
    let digits = number.to_string();
    let mut grouped = String::new();
    for (position, digit) in digits.chars().enumerate() {
        if position > 0 && (digits.len() - position).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

const SIZE_UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
const BYTES_PER_UNIT_STEP: f64 = 1024.0;

pub(crate) fn byte_size_text(bytes: u64) -> String {
    if bytes == 0 {
        return "0 KB".to_owned();
    }
    let mut amount = bytes as f64 / BYTES_PER_UNIT_STEP;
    let mut unit = 0;
    while amount.round() >= BYTES_PER_UNIT_STEP && unit + 1 < SIZE_UNITS.len() {
        amount /= BYTES_PER_UNIT_STEP;
        unit += 1;
    }
    let decimals = usize::from((amount * 10.0).round() < 1000.0);
    format!("{amount:.decimals$} {}", SIZE_UNITS[unit])
}

pub(crate) fn local_minute(at: DateTime<Utc>) -> String {
    at.with_timezone(&Local)
        .format("%Y-%m-%d %H:%M")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_step_by_1024_with_one_decimal_under_a_hundred() {
        const KB: u64 = 1024;
        const GB: u64 = KB * KB * KB;
        assert_eq!(
            [
                0,
                KB / 2,
                10 * KB,
                GB * 106 / 10,
                128 * GB,
                GB * 12 * 1024 / 10,
            ]
            .map(byte_size_text),
            ["0 KB", "0.5 KB", "10.0 KB", "10.6 GB", "128 GB", "1.2 TB"]
        );
    }

    #[test]
    fn a_size_that_rounds_up_to_the_next_step_is_written_in_it() {
        const KB: u64 = 1024;
        const MB: u64 = KB * KB;
        assert_eq!(
            [
                MB * 9996 / 100,
                MB * 10236 / 10,
                MB - 1,
                2000 * KB * MB * KB
            ]
            .map(byte_size_text),
            ["100 MB", "1.0 GB", "1.0 MB", "2000 TB"]
        );
    }

    #[test]
    fn groups_counts_by_thousands() {
        assert_eq!(
            [0, 999, 1000, 10_000, 1_234_567].map(grouped_thousands),
            ["0", "999", "1,000", "10,000", "1,234,567"]
        );
    }
}
