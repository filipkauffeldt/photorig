use std::path::{Path, PathBuf};

const MOST_RECENT_TEMPLATES: usize = 8;

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct RecentTemplates {
    pub(crate) recent: Vec<PathBuf>,
    pub(crate) forgotten: Vec<PathBuf>,
}

impl RecentTemplates {
    pub(crate) fn remember(&mut self, template: PathBuf) {
        self.recent.retain(|known| *known != template);
        self.forgotten.retain(|known| *known != template);
        self.recent.insert(0, template);
        self.recent.truncate(MOST_RECENT_TEMPLATES);
    }

    pub(crate) fn forget(&mut self, template: &Path) {
        self.recent.retain(|known| known != template);
        if !self.has_forgotten(template) {
            self.forgotten.push(template.to_owned());
        }
    }

    pub(crate) fn has_forgotten(&self, template: &Path) -> bool {
        self.forgotten.iter().any(|known| known == template)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_each_template_once_newest_first_up_to_eight() {
        let mut templates = RecentTemplates::default();

        for number in 0..10 {
            templates.remember(format!("/t/{number}.toml").into());
        }
        templates.remember("/t/5.toml".into());

        assert_eq!(templates.recent.len(), 8);
        assert_eq!(templates.recent[0], PathBuf::from("/t/5.toml"));
        assert_eq!(templates.recent[1], PathBuf::from("/t/9.toml"));
    }

    #[test]
    fn a_forgotten_template_leaves_the_recent_ones_until_it_is_remembered_again() {
        let mut templates = RecentTemplates::default();
        templates.remember("/t/a.toml".into());
        templates.remember("/t/b.toml".into());

        templates.forget(Path::new("/t/a.toml"));

        assert_eq!(templates.recent, [PathBuf::from("/t/b.toml")]);
        assert!(templates.has_forgotten(Path::new("/t/a.toml")));
        templates.remember("/t/a.toml".into());
        assert!(!templates.has_forgotten(Path::new("/t/a.toml")));
    }
}
