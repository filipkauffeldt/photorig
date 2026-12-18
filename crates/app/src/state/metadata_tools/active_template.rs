use photorig_meta::MetadataTemplate;

use super::MetadataTools;

impl MetadataTools {
    pub(in crate::state) fn use_active_template(&mut self, template: Option<MetadataTemplate>) {
        self.template = template;
    }
}
