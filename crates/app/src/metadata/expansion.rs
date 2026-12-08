use std::ops::Range;

use photorig_meta::ReplacedRange;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TextChange {
    pub(crate) replaced: Range<usize>,
    pub(crate) text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Removal {
    pub(crate) text: String,
    kept_before: Vec<usize>,
}

impl Removal {
    pub(crate) fn caret_at(&self, caret_in_typed_text: usize) -> usize {
        let last = self.kept_before.len() - 1;
        self.kept_before[caret_in_typed_text.min(last)]
    }
}

pub(crate) fn changed_range(before: &str, after: &str) -> TextChange {
    let prefix: usize = before
        .chars()
        .zip(after.chars())
        .take_while(|(old, new)| old == new)
        .map(|(old, _)| old.len_utf8())
        .sum();
    let suffix: usize = before[prefix..]
        .chars()
        .rev()
        .zip(after[prefix..].chars().rev())
        .take_while(|(old, new)| old == new)
        .map(|(old, _)| old.len_utf8())
        .sum();
    TextChange {
        replaced: prefix..before.len() - suffix,
        text: after[prefix..after.len() - suffix].to_owned(),
    }
}

// `photorig_meta::map_caret` underflows when a replacement is shorter than what it replaced.
pub(crate) fn caret_after_passes(caret: usize, passes: &[&[ReplacedRange]]) -> usize {
    passes
        .iter()
        .fold(caret, |caret, pass| caret_after_pass(caret, pass))
}

fn caret_after_pass(caret: usize, pass: &[ReplacedRange]) -> usize {
    let mut shifted = caret;
    for replaced in pass {
        if caret <= replaced.from {
            break;
        }
        if caret <= replaced.to {
            return replaced.new_to;
        }
        shifted = replaced.new_to + (caret - replaced.to);
    }
    shifted
}

pub(crate) fn typed_spans(passes: &[&[ReplacedRange]]) -> Vec<Range<usize>> {
    let mut spans: Vec<Range<usize>> = Vec::new();
    for pass in passes.iter().rev() {
        for span in &mut spans {
            *span = position_before_pass(span.start, pass, Edge::Start)
                ..position_before_pass(span.end, pass, Edge::End);
        }
        spans.extend(pass.iter().map(|replaced| replaced.from..replaced.to));
    }
    merge_overlapping(spans)
}

pub(crate) fn remove_spans(typed: &str, spans: &[Range<usize>]) -> Removal {
    let mut keep = vec![true; typed.len()];
    for span in spans {
        keep[span.clone()].fill(false);
    }
    for span in spans {
        drop_doubled_space(typed.as_bytes(), &mut keep, span);
    }
    let text = typed
        .char_indices()
        .filter(|(position, _)| keep[*position])
        .map(|(_, character)| character)
        .collect();
    let mut kept_before = vec![0];
    for &kept in &keep {
        let so_far = kept_before[kept_before.len() - 1];
        kept_before.push(so_far + usize::from(kept));
    }
    Removal { text, kept_before }
}

fn drop_doubled_space(typed: &[u8], keep: &mut [bool], span: &Range<usize>) {
    let space_before = (0..span.start)
        .rev()
        .find(|&position| keep[position])
        .is_some_and(|position| typed[position] == b' ');
    let after = span.end;
    if space_before && typed.get(after) == Some(&b' ') {
        keep[after] = false;
    }
}

#[derive(Clone, Copy)]
enum Edge {
    Start,
    End,
}

fn position_before_pass(position: usize, pass: &[ReplacedRange], edge: Edge) -> usize {
    let mut shifted = position;
    for replaced in pass {
        let ends_where_this_starts = matches!(edge, Edge::End) && position == replaced.new_from;
        if position < replaced.new_from || ends_where_this_starts {
            break;
        }
        if position < replaced.new_to {
            return match edge {
                Edge::Start => replaced.from,
                Edge::End => replaced.to,
            };
        }
        shifted = replaced.to + (position - replaced.new_to);
    }
    shifted
}

fn merge_overlapping(mut spans: Vec<Range<usize>>) -> Vec<Range<usize>> {
    spans.sort_by_key(|span| (span.start, span.end));
    let mut merged: Vec<Range<usize>> = Vec::new();
    for span in spans {
        match merged.last_mut() {
            Some(last) if span.start <= last.end => last.end = last.end.max(span.end),
            _ => merged.push(span),
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    fn replaced(from: usize, to: usize, new_from: usize, new_to: usize) -> ReplacedRange {
        ReplacedRange {
            from,
            to,
            new_from,
            new_to,
        }
    }

    #[test]
    fn removing_a_code_collapses_the_doubled_space() {
        let removal = remove_spans("met =jd= today", std::slice::from_ref(&(4..8)));

        assert_eq!(removal.text, "met today");
        assert_eq!(removal.caret_at(8), 4);
        assert_eq!(removal.caret_at(14), 9);
    }

    #[test]
    fn traces_a_variable_written_by_a_code_back_to_the_code() {
        let codes = [replaced(3, 7, 3, 11)];
        let variables = [replaced(5, 11, 5, 9)];

        let spans = typed_spans(&[&codes, &variables]);

        assert_eq!((spans.len(), spans[0].clone()), (1, 3..7));
    }

    #[test]
    fn finds_the_one_stretch_that_changed() {
        let change = changed_range("a =jd= b", "a Jane Doe b");

        assert_eq!(change.replaced, 2..6);
        assert_eq!(change.text, "Jane Doe");
    }

    #[test]
    fn keeps_a_caret_behind_a_replacement_shorter_than_its_code() {
        let pass = [replaced(0, 14, 0, 1)];

        assert_eq!(caret_after_passes(16, &[&pass]), 3);
    }
}
