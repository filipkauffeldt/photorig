const BULLET: &str = "• ";

pub(crate) fn readable_release_notes(markdown: &str) -> String {
    let lines: Vec<String> = markdown
        .lines()
        .filter(|line| !is_code_fence(line))
        .map(readable_line)
        .collect();
    without_repeated_blank_lines(&lines).trim().to_owned()
}

fn is_code_fence(line: &str) -> bool {
    line.trim_start().starts_with("```")
}

fn readable_line(line: &str) -> String {
    let line = line.trim_end();
    let indent_width = line.len() - line.trim_start().len();
    let (indent, content) = line.split_at(indent_width);
    let content = without_heading_marks(content);
    let (bullet, content) = split_bullet(content);
    format!("{indent}{bullet}{}", plain_inline_text(content))
}

fn without_heading_marks(content: &str) -> &str {
    let unmarked = content.trim_start_matches('#');
    match unmarked.len() < content.len() && unmarked.starts_with(' ') {
        true => unmarked.trim_start(),
        false => content,
    }
}

fn split_bullet(content: &str) -> (&'static str, &str) {
    ["* ", "- ", "+ "]
        .iter()
        .find_map(|marker| content.strip_prefix(marker))
        .map_or(("", content), |rest| (BULLET, rest))
}

fn plain_inline_text(content: &str) -> String {
    let linked = link_texts_only(content);
    let unemphasised = linked.replace(['*', '`'], "").replace("__", "");
    with_credits_shortened(&unemphasised)
}

fn with_credits_shortened(text: &str) -> String {
    let words: Vec<&str> = text.split(' ').collect();
    let mut kept = Vec::with_capacity(words.len());
    let mut index = 0;
    while index < words.len() {
        let (word, consumed) = shortened_credit(&words[index..]);
        kept.extend(word);
        index += consumed;
    }
    kept.join(" ")
}

fn shortened_credit(words: &[&str]) -> (Option<String>, usize) {
    let word = words[0];
    let next = words.get(1).copied().unwrap_or_default();
    if word == "by" && is_mention(next) {
        return (None, 2);
    }
    if word == "in"
        && let Some(number) = pull_request_number(next)
    {
        return (Some(format!("(#{number})")), 2);
    }
    let plain = match pull_request_number(word) {
        Some(number) => format!("#{number}"),
        None => word
            .strip_prefix('@')
            .filter(|_| is_mention(word))
            .unwrap_or(word)
            .to_owned(),
    };
    (Some(plain), 1)
}

fn is_mention(word: &str) -> bool {
    word.strip_prefix('@')
        .and_then(|name| name.chars().next())
        .is_some_and(|first| first.is_ascii_alphanumeric())
}

fn pull_request_number(word: &str) -> Option<&str> {
    if !word.starts_with("https://") && !word.starts_with("http://") {
        return None;
    }
    let (_, number) = word.rsplit_once("/pull/")?;
    let is_number = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());
    is_number.then_some(number)
}

fn link_texts_only(content: &str) -> String {
    let mut plain = String::with_capacity(content.len());
    let mut rest = content;
    while let Some(link) = next_link(rest) {
        plain.push_str(&rest[..link.start]);
        plain.push_str(link.text);
        rest = &rest[link.end..];
    }
    plain.push_str(rest);
    plain
}

struct Link<'text> {
    start: usize,
    text: &'text str,
    end: usize,
}

fn next_link(content: &str) -> Option<Link<'_>> {
    let mut search_from = 0;
    while let Some(offset) = content[search_from..].find('[') {
        let open = search_from + offset;
        if let Some(link) = link_opening_at(content, open) {
            return Some(link);
        }
        search_from = open + 1;
    }
    None
}

fn link_opening_at(content: &str, open: usize) -> Option<Link<'_>> {
    let text_end = open + content[open..].find(']')?;
    if !content[text_end + 1..].starts_with('(') {
        return None;
    }
    let target_end = text_end + content[text_end..].find(')')?;
    let start = match content[..open].ends_with('!') {
        true => open - 1,
        false => open,
    };
    Some(Link {
        start,
        text: &content[open + 1..text_end],
        end: target_end + 1,
    })
}

fn without_repeated_blank_lines(lines: &[String]) -> String {
    let mut kept: Vec<&str> = Vec::with_capacity(lines.len());
    for line in lines {
        let repeats_a_blank = line.is_empty() && kept.last().is_some_and(|last| last.is_empty());
        if !repeats_a_blank {
            kept.push(line);
        }
    }
    kept.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const GENERATED_NOTES: &str = "## What's Changed\r\n\
        * Add the About tab with every licence by @filipkauffeldt in https://github.com/filipkauffeldt/photorig/pull/104\r\n\
        * Faster previews for Nikon Z 8 NEFs by @filipkauffeldt in https://github.com/filipkauffeldt/photorig/pull/123\r\n\
        * Bump ring from 0.17.13 to 0.17.14 by @dependabot[bot] in https://github.com/filipkauffeldt/photorig/pull/125\r\n\
        \r\n\
        ## New Contributors\r\n\
        * @someone made their first contribution in https://github.com/filipkauffeldt/photorig/pull/120\r\n\
        \r\n\
        **Full Changelog**: https://github.com/filipkauffeldt/photorig/compare/v0.1.0...v0.2.0";

    #[test]
    fn github_generated_notes_keep_their_text_pull_request_numbers_and_changelog_link() {
        assert_eq!(
            readable_release_notes(GENERATED_NOTES),
            "What's Changed\n\
             • Add the About tab with every licence (#104)\n\
             • Faster previews for Nikon Z 8 NEFs (#123)\n\
             • Bump ring from 0.17.13 to 0.17.14 (#125)\n\
             \n\
             New Contributors\n\
             • someone made their first contribution (#120)\n\
             \n\
             Full Changelog: https://github.com/filipkauffeldt/photorig/compare/v0.1.0...v0.2.0"
        );
    }

    #[test]
    fn emphasis_and_code_marks_go() {
        assert_eq!(
            readable_release_notes("* **Fewer** crashes in `ingest`"),
            "• Fewer crashes in ingest"
        );
    }

    #[test]
    fn bare_urls_and_email_like_at_signs_stay() {
        assert_eq!(
            readable_release_notes("Docs at https://example.com/guide, mail a@b.org or @ alone"),
            "Docs at https://example.com/guide, mail a@b.org or @ alone"
        );
    }

    #[test]
    fn links_and_images_keep_only_their_text() {
        assert_eq!(
            readable_release_notes("See [the guide](https://example.com) and ![a chart](c.png)."),
            "See the guide and a chart."
        );
    }

    #[test]
    fn a_bracket_that_starts_no_link_is_kept() {
        assert_eq!(
            readable_release_notes("Ranges like [0, 1] stay [as written](x)"),
            "Ranges like [0, 1] stay as written"
        );
    }

    #[test]
    fn code_fences_go_but_the_code_and_its_indent_stay() {
        assert_eq!(
            readable_release_notes("Run:\n```\n  photorig --folder x\n```"),
            "Run:\n  photorig --folder x"
        );
    }

    #[test]
    fn nested_bullets_keep_their_indent_and_hashes_inside_words_stay() {
        assert_eq!(
            readable_release_notes("- Top\n  - Nested #42\n#hashtag"),
            "• Top\n  • Nested #42\n#hashtag"
        );
    }

    #[test]
    fn snake_case_names_keep_their_underscores() {
        assert_eq!(
            readable_release_notes("Fixed check_at_startup"),
            "Fixed check_at_startup"
        );
    }
}
