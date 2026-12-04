use std::path::{Path, PathBuf};

use cull_core::{ImageId, Rating};
use cull_meta::{FieldMode, MetadataTemplate, TemplateApplication, apply_template, load_template};
use rune::Tx;

use super::State;
use super::metadata_commands::counted;
use super::overlay::Overlay;
use crate::metadata::{Marks, TemplatedWrite, expansion_context};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum TemplatePickerPurpose {
    #[default]
    ChooseActive,
    ApplyOnce,
}

impl State {
    pub(crate) fn open_template_chooser(&mut self) {
        self.show_template_picker(TemplatePickerPurpose::ChooseActive);
    }

    pub(super) fn apply_active_template(&mut self) -> bool {
        if self.focused_index().is_none() {
            return false;
        }
        match self.settings.metadata_template.clone() {
            Some(active) => self.apply_template_file(&active),
            None => self.show_template_picker(TemplatePickerPurpose::ApplyOnce),
        }
        true
    }

    fn show_template_picker(&mut self, purpose: TemplatePickerPurpose) {
        self.commit_open_field();
        self.template_choices = self.templates_to_choose_from();
        self.template_picker_purpose = purpose;
        self.overlay = Overlay::TemplatePicker;
    }

    pub(crate) fn set_apply_mode(&mut self, mode: ApplyMode) {
        self.settings.apply_mode = mode;
        self.save_settings();
    }

    pub(crate) fn browse_for_template_file(&mut self, transaction: &mut Tx) {
        let options = rune::FileDialogOptions {
            title: "Template".into(),
            ..rune::FileDialogOptions::default()
        };
        transaction.open_file(options, |state: &mut State, chosen, transaction| {
            transaction.instant();
            match chosen {
                Ok(Some(path)) => state.pick_template_file(&path),
                Ok(None) => {}
                Err(error) => state.report_problem("File dialog failed", &error),
            }
        });
    }

    pub(crate) fn pick_template_file(&mut self, path: &Path) {
        match self.template_picker_purpose {
            TemplatePickerPurpose::ChooseActive => self.choose_active_template(path),
            TemplatePickerPurpose::ApplyOnce => self.apply_template_file(path),
        }
    }

    fn choose_active_template(&mut self, path: &Path) {
        let mode = self.settings.apply_mode.field_mode();
        if let Err(error) = load_template(path, mode) {
            self.report_problem("Unreadable template", &error);
            return;
        }
        self.close_overlay();
        self.make_template_active(path);
    }

    fn apply_template_file(&mut self, path: &Path) {
        let mode = self.settings.apply_mode;
        let template = match load_template(path, mode.field_mode()) {
            Ok(template) => with_every_entry_in(mode.field_mode(), template),
            Err(error) => {
                self.report_problem("Unreadable template", &error);
                return;
            }
        };
        self.close_overlay();
        self.apply_to_the_selection(&template, self.settings.apply_mode);
        self.make_template_active(path);
    }

    pub(super) fn apply_to_the_selection(
        &mut self,
        template: &MetadataTemplate,
        mode: ApplyMode,
    ) {
        self.commit_typing();
        let targets: Vec<(usize, ImageId)> = self
            .selected_indices()
            .into_iter()
            .filter_map(|index| Some((index, self.open_metadata(index)?)))
            .collect();
        let writes = targets
            .into_iter()
            .filter_map(|(index, photo)| self.templated_write(template, mode, index, photo))
            .collect();
        let written = self.metadata.write_templated(writes);
        self.adopt_marks_of_open_photos();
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

    fn templated_write(
        &self,
        template: &MetadataTemplate,
        mode: ApplyMode,
        index: usize,
        photo: ImageId,
    ) -> Option<TemplatedWrite> {
        let record = self.records.get(index)?;
        let current = self.metadata.fields(photo)?;
        let context = expansion_context(record, current);
        let applied = apply_template(template, current, &context, Some(self.codes.set()));
        Some(TemplatedWrite {
            photo,
            marks: marks_after(mode, self.metadata.marks(photo)?, &applied),
            contact_info: contact_info_after(mode, self.metadata.contact_info(photo)?, &applied),
            fields: applied.fields,
        })
    }

    pub(super) fn adopt_marks_of_open_photos(&mut self) {
        for record in &mut self.records {
            if let Some(marks) = self.metadata.marks(record.id) {
                record.rating = marks.rating;
                record.label = marks.label;
                record.tagged = marks.tagged;
            }
        }
        self.counts_stale = true;
    }

    fn make_template_active(&mut self, path: &Path) {
        self.settings.remember_template(path.to_owned());
        self.set_metadata_template(Some(path.to_owned()));
    }

    pub(super) fn templates_to_choose_from(&self) -> Vec<TemplateChoice> {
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

fn marks_after(mode: ApplyMode, now: Marks, applied: &TemplateApplication) -> Marks {
    let replaces = mode == ApplyMode::Replace;
    let rating = match applied.rating {
        Some(rating) if replaces || now.rating.0 == 0 => Rating(rating),
        _ => now.rating,
    };
    let label = match applied.label {
        Some(label) if replaces || now.label.is_none() => label.color(),
        _ => now.label,
    };
    let tagged = match applied.tagged {
        Some(tagged) if replaces || !now.tagged => tagged,
        _ => now.tagged,
    };
    Marks {
        rating,
        label,
        tagged,
        ..now
    }
}

fn contact_info_after(
    mode: ApplyMode,
    now: Option<String>,
    applied: &TemplateApplication,
) -> Option<String> {
    match &applied.preserved_xmp {
        Some(contact_info) if mode == ApplyMode::Replace || now.is_none() => {
            Some(contact_info.clone())
        }
        _ => now,
    }
}

pub(crate) fn with_every_entry_in(
    mode: FieldMode,
    mut template: MetadataTemplate,
) -> MetadataTemplate {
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
    use cull_core::{ColorLabel, MetadataFields};
    use cull_meta::TemplateLabel;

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

    fn applied(
        rating: Option<u8>,
        label: Option<ColorLabel>,
        tagged: Option<bool>,
        contact_info: Option<&str>,
    ) -> TemplateApplication {
        TemplateApplication {
            fields: MetadataFields::default(),
            overwritten: MetadataFields::default(),
            unresolved: Vec::new(),
            rating,
            label: label.map(TemplateLabel::Color),
            tagged,
            preserved_xmp: contact_info.map(str::to_owned),
        }
    }

    #[test]
    fn replace_sets_the_marks_the_template_allows_and_leaves_the_others() {
        let now = Marks {
            rating: Rating(2),
            label: Some(ColorLabel::Green),
            ..Marks::default()
        };
        let template = applied(Some(4), None, Some(true), None);

        let after = marks_after(ApplyMode::Replace, now, &template);

        assert_eq!(after.rating, Rating(4));
        assert_eq!(after.label, Some(ColorLabel::Green));
        assert!(after.tagged);
    }

    #[test]
    fn fill_empty_only_marks_what_is_not_marked_yet() {
        let now = Marks {
            rating: Rating(2),
            ..Marks::default()
        };
        let template = applied(Some(5), Some(ColorLabel::Red), Some(true), None);

        let after = marks_after(ApplyMode::FillEmpty, now, &template);

        assert_eq!(after.rating, Rating(2));
        assert_eq!(after.label, Some(ColorLabel::Red));
        assert!(after.tagged);
    }

    #[test]
    fn the_templates_contact_info_replaces_or_fills_by_mode() {
        let template = applied(None, None, None, Some("<new/>"));
        let held = Some("<old/>".to_owned());

        assert_eq!(
            contact_info_after(ApplyMode::Replace, held.clone(), &template).as_deref(),
            Some("<new/>")
        );
        assert_eq!(
            contact_info_after(ApplyMode::FillEmpty, held.clone(), &template),
            held
        );
        assert_eq!(
            contact_info_after(ApplyMode::FillEmpty, None, &template).as_deref(),
            Some("<new/>")
        );
        let silent = applied(None, None, None, None);
        assert_eq!(
            contact_info_after(ApplyMode::Replace, held.clone(), &silent),
            held
        );
    }
}
