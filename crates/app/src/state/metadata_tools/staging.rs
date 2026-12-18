use super::MetadataTools;
use crate::metadata::CodeTables;

impl MetadataTools {
    pub(crate) fn stage_code_tables(&mut self, tables: CodeTables) {
        self.codes = tables;
    }

    pub(crate) fn stage_template_choices(&mut self, choices: Vec<super::TemplateChoice>) {
        self.template_choices = choices;
    }

    #[cfg(test)]
    pub(crate) fn stage_unsaved_template_edit(&mut self, editor: Box<super::TemplateEditor>) {
        self.unsaved_template_edit = Some(editor);
    }
}
