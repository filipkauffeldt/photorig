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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_counts_by_thousands() {
        assert_eq!(
            [0, 999, 1000, 10_000, 1_234_567].map(grouped_thousands),
            ["0", "999", "1,000", "10,000", "1,234,567"]
        );
    }
}
