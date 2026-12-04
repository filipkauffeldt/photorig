use std::cmp::Reverse;
use std::path::{Path, PathBuf};

use super::{FolderRow, State};
use crate::folder_identity::names_below;

const SEPARATOR: &str = " / ";

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Nesting {
    depth: usize,
    parent_name: String,
    unopened_between: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Crumb {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
}

struct OpenAncestor<'rows> {
    position: usize,
    row: &'rows FolderRow,
    names_down_to_the_folder: Vec<String>,
}

impl Nesting {
    fn label(&self, name: &str) -> String {
        self.unopened_between
            .iter()
            .map(String::as_str)
            .chain([name])
            .collect::<Vec<_>>()
            .join(SEPARATOR)
    }

    fn name_with_parent(&self, name: &str) -> String {
        format!("{}{SEPARATOR}{}", self.parent_name, self.label(name))
    }
}

impl FolderRow {
    pub(crate) fn depth(&self) -> usize {
        self.nesting.as_ref().map_or(0, |nesting| nesting.depth)
    }

    pub(crate) fn label(&self) -> String {
        match &self.nesting {
            Some(nesting) => nesting.label(&self.name),
            None => self.name.clone(),
        }
    }

    pub(crate) fn dim_label_prefix(&self) -> String {
        match &self.nesting {
            Some(nesting) if !nesting.unopened_between.is_empty() => {
                format!("{} /", nesting.unopened_between.join(SEPARATOR))
            }
            _ => String::new(),
        }
    }

    pub(crate) fn name_with_parent(&self) -> String {
        match &self.nesting {
            Some(nesting) => nesting.name_with_parent(&self.name),
            None => self.name.clone(),
        }
    }
}

impl State {
    pub(crate) fn nested_name_of_the_open_folder(&self) -> Option<String> {
        let path = self.folder.path.as_deref()?;
        let nesting = nesting_below(&open_ancestors(path, &self.recent_folders))?;
        Some(nesting.name_with_parent(&self.folder.name))
    }

    pub(crate) fn folders_above_the_open_folder(&self) -> Vec<Crumb> {
        match self.folder.path.as_deref() {
            Some(path) => crumbs_above(path, &self.recent_folders),
            None => Vec::new(),
        }
    }
}

pub(super) fn nested_under_open_ancestors(listed: Vec<FolderRow>) -> Vec<FolderRow> {
    let mut placed: Vec<(Vec<usize>, FolderRow)> = listed
        .iter()
        .enumerate()
        .map(|(position, row)| {
            let above = open_ancestors(&row.path, &listed);
            let place_in_tree = above.iter().map(|ancestor| ancestor.position);
            let nested = FolderRow {
                nesting: nesting_below(&above),
                ..row.clone()
            };
            (place_in_tree.chain([position]).collect(), nested)
        })
        .collect();
    placed.sort_by(|(left, _), (right, _)| left.cmp(right));
    placed.into_iter().map(|(_, row)| row).collect()
}

fn open_ancestors<'rows>(folder: &Path, open: &'rows [FolderRow]) -> Vec<OpenAncestor<'rows>> {
    let mut outermost_first: Vec<OpenAncestor> = open
        .iter()
        .enumerate()
        .filter_map(|(position, row)| {
            Some(OpenAncestor {
                position,
                row,
                names_down_to_the_folder: names_below(&row.path, folder)?,
            })
        })
        .collect();
    outermost_first.sort_by_key(|ancestor| Reverse(ancestor.names_down_to_the_folder.len()));
    outermost_first
}

fn nesting_below(outermost_first: &[OpenAncestor]) -> Option<Nesting> {
    let parent = outermost_first.last()?;
    let (_, unopened_between) = parent.names_down_to_the_folder.split_last()?;
    Some(Nesting {
        depth: outermost_first.len(),
        parent_name: parent.row.name.clone(),
        unopened_between: unopened_between.to_vec(),
    })
}

fn crumbs_above(folder: &Path, open: &[FolderRow]) -> Vec<Crumb> {
    let Some(outermost) = open_ancestors(folder, open).into_iter().next() else {
        return Vec::new();
    };
    let top = Crumb {
        name: outermost.row.name.clone(),
        path: outermost.row.path.clone(),
    };
    let mut crumbs = vec![top];
    let (_, between) = outermost
        .names_down_to_the_folder
        .split_last()
        .expect("an ancestor is at least one name above");
    let mut path = outermost.row.path.clone();
    for name in between {
        path.push(name);
        crumbs.push(Crumb {
            name: name.clone(),
            path: path.clone(),
        });
    }
    crumbs
}
