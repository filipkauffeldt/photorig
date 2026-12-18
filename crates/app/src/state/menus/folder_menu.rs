#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FolderMenu {
    pub(crate) target: FolderMenuTarget,
    pub(crate) point: (f32, f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FolderMenuTarget {
    Row(usize),
    All,
}
