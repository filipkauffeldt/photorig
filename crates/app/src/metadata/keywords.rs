pub(crate) fn add_keyword(keywords: &mut Vec<String>, typed: &str) {
    let keyword = typed.trim();
    if keyword.is_empty() || keywords.iter().any(|existing| existing == keyword) {
        return;
    }
    keywords.push(keyword.to_owned());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_a_trimmed_keyword_once() {
        let mut keywords = vec!["derby".to_owned()];

        for typed in [" fans ", "derby", "  "] {
            add_keyword(&mut keywords, typed);
        }

        assert_eq!(keywords, ["derby", "fans"]);
    }
}
