use std::path::{Path, PathBuf};

use cull_core::{ImageId, MetadataFields};
use cull_meta::{FieldMode, MetadataTemplate, apply_template, load_template};
use rune::Tx;

use super::State;
use super::metadata_commands::counted;
use super::overlay::Overlay;
use crate::metadata::expansion_context;
use crate::settings::ApplyMode;

const TEMPLATE_EXTENSIONS: [&str; 2] = ["toml", "xmp"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TemplateSource {
    Saved,
    Recent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TemplateChoice {
    pub(crate) path: PathBuf,
    pub(crate) source: TemplateSource,
}

impl State {
    pub(super) fn open_template_picker(&mut self) -> bool {
        if self.focused_index().is_none() {
            return false;
        }
        self.commit_open_field();
        self.template_choices = self.templates_to_choose_from();
        self.overlay = Overlay::TemplatePicker;
        true
    }

    pub(crate) fn set_apply_mode(&mut self, mode: ApplyMode) {
        self.settings.apply_mode = mode;
        self.save_settings();
    }

    pub(crate) fn choose_template_file(&mut self, transaction: &mut Tx) {
        let options = rune::FileDialogOptions {
            title: "Template".into(),
            ..rune::FileDialogOptions::default()
        };
        transaction.open_file(options, |state: &mut State, chosen, transaction| {
            transaction.instant();
            match chosen {
                Ok(Some(path)) => state.apply_template_file(&path),
                Ok(None) => {}
                Err(error) => state.report_problem("File dialog failed", &error),
            }
        });
    }

    pub(crate) fn apply_template_file(&mut self, path: &Path) {
        let mode = self.settings.apply_mode;
        let template = match load_template(path, mode.field_mode()) {
            Ok(template) => with_every_entry_in(mode.field_mode(), template),
            Err(error) => {
                self.report_problem("Unreadable template", &error);
                return;
            }
        };
        self.close_overlay();
        self.apply_to_the_selection(&template);
        self.make_template_active(path);
    }

    fn apply_to_the_selection(&mut self, template: &MetadataTemplate) {
        self.commit_typing();
        let targets: Vec<(usize, ImageId)> = self
            .selected_indices()
            .into_iter()
            .filter_map(|index| Some((index, self.open_metadata(index)?)))
            .collect();
        let writes = targets
            .into_iter()
            .filter_map(|(index, photo)| Some((photo, self.expanded_for(template, index, photo)?)))
            .collect();
        let written = self.metadata.write(writes);
        self.refresh_inspector();
        match written {
            Some(written) => {
                let message = format!(
                    "Applied {} to {}",
                    counted(written.field_count, "field"),
                    counted(written.photo_count, "photo")
                );
                self.show_undo_toast(message, written.step);
            }
            None => self.show_notice("No changes".to_owned()),
        }
    }

    fn expanded_for(
        &self,
        template: &MetadataTemplate,
        index: usize,
        photo: ImageId,
    ) -> Option<MetadataFields> {
        let record = self.records.get(index)?;
        let current = self.metadata.fields(photo)?;
        let context = expansion_context(record, current);
        let applied = apply_template(template, current, &context, Some(self.codes.set()));
        Some(applied.fields)
    }

    fn make_template_active(&mut self, path: &Path) {
        self.settings.remember_template(path.to_owned());
        self.set_metadata_template(Some(path.to_owned()));
    }

    fn templates_to_choose_from(&self) -> Vec<TemplateChoice> {
        let saved = self
            .config
            .templates
            .as_deref()
            .map(saved_templates_in)
            .unwrap_or_default();
        let recent = self
            .settings
            .recent_templates
            .iter()
            .filter(|path| path.is_file() && !saved.contains(path))
            .cloned();
        let saved = saved
            .iter()
            .cloned()
            .map(|path| (path, TemplateSource::Saved));
        saved
            .chain(recent.map(|path| (path, TemplateSource::Recent)))
            .map(|(path, source)| TemplateChoice { path, source })
            .collect()
    }
}

fn with_every_entry_in(mode: FieldMode, mut template: MetadataTemplate) -> MetadataTemplate {
    for entry in &mut template.entries {
        entry.mode = mode;
    }
    template
}

pub(crate) fn saved_templates_in(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut templates: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && is_template_file(path))
        .collect();
    templates.sort();
    templates
}

fn is_template_file(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        TEMPLATE_EXTENSIONS
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_toml_and_xmp_files_by_name_and_nothing_else() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["b.toml", "a.XMP", "notes.txt", "c.jpg"] {
            std::fs::write(folder.path().join(name), b"").unwrap();
        }
        std::fs::create_dir(folder.path().join("sub.toml")).unwrap();

        let names: Vec<String> = saved_templates_in(folder.path())
            .iter()
            .map(|path| crate::library::file_name(path))
            .collect();

        assert_eq!(names, ["a.XMP", "b.toml"]);
        assert!(saved_templates_in(&folder.path().join("missing")).is_empty());
    }

    #[test]
    fn the_chosen_mode_replaces_the_mode_of_every_entry() {
        let template = MetadataTemplate::from_fields(
            &MetadataFields {
                city: Some("Leipzig".into()),
                headline: Some("Kickoff".into()),
                ..MetadataFields::default()
            },
            FieldMode::Append,
        );

        let filled = with_every_entry_in(FieldMode::FillEmpty, template);

        assert!(
            filled
                .entries
                .iter()
                .all(|entry| entry.mode == FieldMode::FillEmpty)
        );
    }
}
