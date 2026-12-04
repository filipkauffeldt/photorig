#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Problem {
    pub(crate) summary: String,
    pub(crate) detail: Option<String>,
}

impl Problem {
    pub(crate) fn new(summary: impl Into<String>, detail: impl Into<String>) -> Self {
        let summary = summary.into();
        let detail = detail.into();
        Self {
            detail: (detail != summary).then_some(detail),
            summary,
        }
    }
}
