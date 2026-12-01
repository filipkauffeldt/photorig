use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Shared<Value> {
    Same(Value),
    Differs,
}

pub(crate) fn shared<Value: PartialEq + Default>(
    values: impl IntoIterator<Item = Value>,
) -> Shared<Value> {
    let mut values = values.into_iter();
    let first = values.next().unwrap_or_default();
    match values.all(|value| value == first) {
        true => Shared::Same(first),
        false => Shared::Differs,
    }
}

pub(crate) fn shared_keywords<'lists>(
    lists: impl IntoIterator<Item = &'lists [String]>,
) -> Shared<Vec<String>> {
    let sets = lists.into_iter().map(|list| {
        let set: BTreeSet<String> = list.iter().cloned().collect();
        set.into_iter().collect::<Vec<_>>()
    });
    shared(sets)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_a_shared_value_from_differing_ones() {
        assert_eq!(shared(["a", "a"]), Shared::Same("a"));
        assert_eq!(shared(["a", ""]), Shared::Differs);
    }

    #[test]
    fn ignores_the_order_of_keywords() {
        let first = ["fans".to_owned(), "derby".to_owned()];
        let second = ["derby".to_owned(), "fans".to_owned()];

        let keywords = shared_keywords([&first[..], &second[..]]);

        assert_eq!(
            keywords,
            Shared::Same(vec!["derby".to_owned(), "fans".to_owned()])
        );
    }
}
