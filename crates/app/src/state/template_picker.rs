use std::path::{Path, PathBuf};

use photorig_core::{ImageId, Rating};
use photorig_meta::{
    MetadataTemplate, TemplateApplication, TemplateLabel, apply_template, load_template,
};
use rune::Tx;

use super::overlay::Overlay;
use super::{DialogPlace, State, TemplateChoice, TemplatePickerPurpose, TemplateSource, titled};
use crate::metadata::{Marks, TemplatedWrite, expansion_context};
use crate::view_text::counted;

const TEMPLATE_EXTENSIONS: [&str; 2] = ["toml", "xmp"];
const TEMPLATE_JOB_LABEL: &str = "Applying template";

impl State {
    pub(crate) fn open_template_chooser(&mut self) {
        self.show_template_picker(TemplatePickerPurpose::ChooseActive);
    }

    pub(super) fn apply_active_template(&mut self, transaction: &mut Tx) -> bool {
        if self.browsing.focused_index().is_none() {
            return false;
        }
        match self.metadata_tools.active_template_file.clone() {
            Some(active) => self.apply_template_file(&active, transaction),
            None => self.show_template_picker(TemplatePickerPurpose::ApplyOnce),
        }
        true
    }

    fn show_template_picker(&mut self, purpose: TemplatePickerPurpose) {
        self.commit_open_field();
        let choices = self.templates_to_choose_from();
        self.metadata_tools
            .prepare_template_picker(choices, purpose);
        self.overlay.top = Overlay::TemplatePicker;
    }

    pub(crate) fn browse_for_template_file(&mut self, transaction: &mut Tx) {
        self.ask_for_file(
            DialogPlace::SetupFiles,
            titled("Template"),
            transaction,
            |state, path, transaction| state.pick_template_file(&path, transaction),
        );
    }

    pub(crate) fn pick_template_file(&mut self, path: &Path, transaction: &mut Tx) {
        match self.metadata_tools.template_picker_purpose() {
            TemplatePickerPurpose::ChooseActive => self.choose_active_template(path),
            TemplatePickerPurpose::ApplyOnce => self.apply_template_file(path, transaction),
        }
    }

    fn choose_active_template(&mut self, path: &Path) {
        if let Err(error) = load_template(path) {
            self.notices.report_problem("Unreadable template", &error);
            return;
        }
        self.close_overlay();
        self.make_template_active(path);
    }

    fn apply_template_file(&mut self, path: &Path, transaction: &mut Tx) {
        let template = match load_template(path) {
            Ok(template) => template,
            Err(error) => {
                self.notices.report_problem("Unreadable template", &error);
                return;
            }
        };
        self.close_overlay();
        self.apply_to_the_selection(&template, transaction);
        self.make_template_active(path);
    }

    pub(super) fn apply_to_the_selection(
        &mut self,
        template: &MetadataTemplate,
        transaction: &mut Tx,
    ) {
        self.commit_typing();
        let targets = self.browsing.action_targets();
        let template = template.clone();
        self.apply_once_opened(
            targets,
            TEMPLATE_JOB_LABEL,
            transaction,
            move |state, targets, _| {
                state.apply_template_to_opened(&template, &targets);
            },
        );
    }

    fn apply_template_to_opened(&mut self, template: &MetadataTemplate, targets: &[usize]) {
        let writes = targets
            .iter()
            .filter_map(|&index| {
                let photo = self.photos.record(index)?.id;
                self.templated_write(template, index, photo)
            })
            .collect();
        let written = self.metadata.write_templated(writes);
        self.photos.adopt_marks_of_open_photos(&self.metadata);
        self.refresh_inspector();
        match written {
            Some(written) => {
                let message = format!(
                    "Applied {} to {}",
                    counted(written.field_count, "field"),
                    counted(written.photo_count, self.photos.counts().noun())
                );
                self.notices.show_undo_toast(message, written.step);
            }
            None => self.notices.show_notice("No changes".to_owned()),
        }
    }

    fn templated_write(
        &self,
        template: &MetadataTemplate,
        index: usize,
        photo: ImageId,
    ) -> Option<TemplatedWrite> {
        let record = self.photos.record(index)?;
        let current = self.metadata.fields(photo)?;
        let context = expansion_context(record, current);
        let applied = apply_template(
            template,
            current,
            &context,
            Some(self.metadata_tools.codes().set()),
        );
        Some(TemplatedWrite {
            photo,
            marks: marks_after(self.metadata.marks(photo)?, &applied),
            contact_info: contact_info_after(self.metadata.contact_info(photo)?, &applied),
            fields: applied.fields,
        })
    }

    fn make_template_active(&mut self, path: &Path) {
        self.metadata_tools
            .recent_templates
            .remember(path.to_owned());
        self.save_recent_templates();
        self.set_metadata_template(Some(path.to_owned()));
    }

    pub(super) fn templates_to_choose_from(&self) -> Vec<TemplateChoice> {
        let saved = self
            .config
            .templates
            .as_deref()
            .map(saved_templates_in)
            .unwrap_or_default()
            .into_iter()
            .filter(|path| !self.metadata_tools.recent_templates.has_forgotten(path))
            .collect::<Vec<_>>();
        let recent = self
            .metadata_tools
            .recent_templates
            .recent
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

fn marks_after(now: Marks, applied: &TemplateApplication) -> Marks {
    Marks {
        rating: applied.rating.and_then(Rating::new).unwrap_or(now.rating),
        label: applied.label.map_or(now.label, TemplateLabel::color),
        tagged: applied.tagged.unwrap_or(now.tagged),
        ..now
    }
}

fn contact_info_after(now: Option<String>, applied: &TemplateApplication) -> Option<String> {
    applied.preserved_xmp.clone().or(now)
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
    use photorig_core::{ColorLabel, MetadataFields};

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
    fn a_template_sets_the_marks_it_ticks_and_leaves_the_others() {
        let now = Marks {
            rating: Rating::new(2).unwrap(),
            label: Some(ColorLabel::Green),
            ..Marks::default()
        };
        let template = applied(Some(4), None, Some(true), None);

        let after = marks_after(now, &template);

        assert_eq!(after.rating, Rating::new(4).unwrap());
        assert_eq!(after.label, Some(ColorLabel::Green));
        assert!(after.tagged);
    }

    #[test]
    fn the_templates_contact_info_replaces_what_a_photo_holds_only_when_it_has_some() {
        let held = Some("<old/>".to_owned());

        let with_contact_info = applied(None, None, None, Some("<new/>"));
        assert_eq!(
            contact_info_after(held.clone(), &with_contact_info).as_deref(),
            Some("<new/>")
        );
        let silent = applied(None, None, None, None);
        assert_eq!(contact_info_after(held.clone(), &silent), held);
    }
}
