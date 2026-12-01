const DATE_DIGITS: usize = 8;

pub(crate) fn caption_caret_position(caption: &str) -> usize {
    let Some(after_date) = text_after_leading_date(caption) else {
        return 0;
    };
    caption.len() - after_date.trim_start().len()
}

fn text_after_leading_date(caption: &str) -> Option<&str> {
    let (date, rest) = caption.split_at_checked(DATE_DIGITS)?;
    let is_date = date.bytes().all(|byte| byte.is_ascii_digit());
    let ends_there = rest.chars().next().is_none_or(char::is_whitespace);
    (is_date && ends_there).then_some(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puts_the_caret_after_a_leading_date_and_its_spaces() {
        assert_eq!(caption_caret_position("20261201 Fans arrive"), 9);
        assert_eq!(caption_caret_position("20261201   Fans"), 11);
        assert_eq!(caption_caret_position("20261201"), 8);
    }

    #[test]
    fn puts_the_caret_at_the_start_of_any_other_caption() {
        for caption in [
            "",
            "Fans arrive",
            "2026120 x",
            "202612010 x",
            "2026-12-01 x",
            "åäöåäö",
        ] {
            assert_eq!(caption_caret_position(caption), 0, "{caption:?}");
        }
    }
}
