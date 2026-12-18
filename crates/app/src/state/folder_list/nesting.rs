use std::cmp::Reverse;
use std::path::{Path, PathBuf};

use super::super::{Folder, State};
use super::{FolderList, FolderRow};
use crate::folder_identity::NamesFromTheRoot;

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

struct OpenFolder<'rows> {
    position: usize,
    row: &'rows FolderRow,
    names: NamesFromTheRoot,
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

pub(crate) fn folders_above_the_open_folder(
    folder: &Folder,
    folder_list: &FolderList,
) -> Vec<Crumb> {
    match folder.path.as_deref() {
        Some(path) => crumbs_above(path, folder_list.rows()),
        None => Vec::new(),
    }
}

impl State {
    pub(crate) fn nested_name_of_the_open_folder(&self) -> Option<String> {
        let path = self.folder.path.as_deref()?;
        let open = with_their_names(self.folder_list.rows());
        let nesting = nesting_below(&open_ancestors(&NamesFromTheRoot::of(path), &open))?;
        Some(nesting.name_with_parent(&self.folder.name))
    }
}

pub(crate) fn folder_with_those_nested_under_it(
    listed: &[FolderRow],
    position: usize,
) -> &[FolderRow] {
    let Some(folder) = listed.get(position) else {
        return &[];
    };
    let nested = listed[position + 1..]
        .iter()
        .take_while(|below| below.depth() > folder.depth())
        .count();
    &listed[position..=position + nested]
}

pub(crate) fn nested_under_open_ancestors(listed: Vec<FolderRow>) -> Vec<FolderRow> {
    let open = with_their_names(&listed);
    let mut placed: Vec<(Vec<usize>, FolderRow)> = open
        .iter()
        .map(|folder| {
            let above = open_ancestors(&folder.names, &open);
            let place_in_tree = above.iter().map(|ancestor| ancestor.position);
            let nested = FolderRow {
                nesting: nesting_below(&above),
                ..folder.row.clone()
            };
            (place_in_tree.chain([folder.position]).collect(), nested)
        })
        .collect();
    placed.sort_by(|(left, _), (right, _)| left.cmp(right));
    placed.into_iter().map(|(_, row)| row).collect()
}

fn with_their_names(rows: &[FolderRow]) -> Vec<OpenFolder<'_>> {
    rows.iter()
        .enumerate()
        .map(|(position, row)| OpenFolder {
            position,
            row,
            names: NamesFromTheRoot::of(&row.path),
        })
        .collect()
}

fn open_ancestors<'rows>(
    folder: &NamesFromTheRoot,
    open: &[OpenFolder<'rows>],
) -> Vec<OpenAncestor<'rows>> {
    let mut outermost_first: Vec<OpenAncestor> = open
        .iter()
        .filter_map(|candidate| {
            Some(OpenAncestor {
                position: candidate.position,
                row: candidate.row,
                names_down_to_the_folder: folder.below(&candidate.names)?.to_vec(),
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

fn crumbs_above(folder: &Path, rows: &[FolderRow]) -> Vec<Crumb> {
    let open = with_their_names(rows);
    let ancestors = open_ancestors(&NamesFromTheRoot::of(folder), &open);
    let Some(outermost) = ancestors.into_iter().next() else {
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
