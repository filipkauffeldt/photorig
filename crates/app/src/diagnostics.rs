use crate::problem::Problem;

pub(crate) const RECENT_PROBLEMS_SHOWN: usize = 20;

const REMOVED: &str = "[removed]";

pub(crate) struct Diagnostics {
    pub(crate) version: String,
    pub(crate) commit: String,
    pub(crate) operating_system: String,
    pub(crate) architecture: String,
    pub(crate) window_size: [f32; 2],
    pub(crate) display_scale: f32,
    pub(crate) open_folder: Option<OpenFolder>,
    pub(crate) folders_in_list: usize,
    pub(crate) running_ingests: usize,
    pub(crate) running_uploads: usize,
    pub(crate) recent_problems: Vec<Problem>,
    pub(crate) crash_log: Option<String>,
}

pub(crate) struct OpenFolder {
    pub(crate) path: String,
    pub(crate) photos: usize,
    pub(crate) noun: &'static str,
}

pub(crate) fn render(diagnostics: &Diagnostics, private_words: &[String]) -> String {
    let sections = [
        system_section(diagnostics),
        session_section(diagnostics),
        problems_section(&diagnostics.recent_problems),
        crash_section(diagnostics.crash_log.as_deref()),
    ];
    let text = sections.join("\n\n");
    without_private_words(&text, private_words)
}

fn system_section(diagnostics: &Diagnostics) -> String {
    format!(
        "PhotoRig {} ({})\nOS: {}\nArchitecture: {}\nWindow: {} x {} at scale {}",
        diagnostics.version,
        diagnostics.commit,
        diagnostics.operating_system,
        diagnostics.architecture,
        diagnostics.window_size[0].round(),
        diagnostics.window_size[1].round(),
        diagnostics.display_scale,
    )
}

fn session_section(diagnostics: &Diagnostics) -> String {
    let folder = match &diagnostics.open_folder {
        Some(folder) => format!("{} ({} {}s)", folder.path, folder.photos, folder.noun),
        None => "none".to_owned(),
    };
    format!(
        "Open folder: {folder}\nFolders in the list: {}\nRunning ingests: {}\nRunning uploads: {}",
        diagnostics.folders_in_list, diagnostics.running_ingests, diagnostics.running_uploads,
    )
}

fn problems_section(problems: &[Problem]) -> String {
    let lines: Vec<String> = problems.iter().map(problem_lines).collect();
    match lines.is_empty() {
        true => "Recent problems: none".to_owned(),
        false => format!("Recent problems\n{}", lines.join("\n")),
    }
}

fn problem_lines(problem: &Problem) -> String {
    match &problem.detail {
        Some(detail) => format!("- {}: {detail}", problem.summary),
        None => format!("- {}", problem.summary),
    }
}

fn crash_section(crash_log: Option<&str>) -> String {
    match crash_log {
        Some(text) => format!("Last crash\n{}", text.trim_end()),
        None => "Last crash: none".to_owned(),
    }
}

fn without_private_words(text: &str, private_words: &[String]) -> String {
    private_words
        .iter()
        .filter(|word| !word.is_empty())
        .fold(text.to_owned(), |text, word| text.replace(word, REMOVED))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build_info;

    fn a_report() -> Diagnostics {
        Diagnostics {
            version: build_info::VERSION.into(),
            commit: "40ae014".into(),
            operating_system: "linux 6.8".into(),
            architecture: "x86_64".into(),
            window_size: [1440.0, 900.0],
            display_scale: 1.5,
            open_folder: Some(OpenFolder {
                path: "/photos/match".into(),
                photos: 120,
                noun: "photo",
            }),
            folders_in_list: 3,
            running_ingests: 1,
            running_uploads: 2,
            recent_problems: vec![
                Problem::new("Upload failed", "a.jpg: login refused"),
                Problem::new("Settings error", "Settings error"),
            ],
            crash_log: Some("PhotoRig crash log\nMessage: boom\n".into()),
        }
    }

    #[test]
    fn lists_the_system_the_session_the_problems_and_the_crash() {
        let text = render(&a_report(), &[]);

        let title = format!("PhotoRig {} (40ae014)", build_info::VERSION);
        for expected in [
            title.as_str(),
            "OS: linux 6.8",
            "Architecture: x86_64",
            "Window: 1440 x 900 at scale 1.5",
            "Open folder: /photos/match (120 photos)",
            "Folders in the list: 3",
            "Running ingests: 1",
            "Running uploads: 2",
            "- Upload failed: a.jpg: login refused",
            "- Settings error\n",
            "Last crash\nPhotoRig crash log\nMessage: boom",
        ] {
            assert!(text.contains(expected), "{expected:?} missing from\n{text}");
        }
    }

    #[test]
    fn says_so_when_there_is_no_folder_problem_or_crash() {
        let quiet = Diagnostics {
            open_folder: None,
            recent_problems: Vec::new(),
            crash_log: None,
            ..a_report()
        };

        let text = render(&quiet, &[]);

        assert!(text.contains("Open folder: none"));
        assert!(text.contains("Recent problems: none"));
        assert!(text.contains("Last crash: none"));
    }

    #[test]
    fn private_words_are_removed_wherever_they_appear() {
        let text = render(&a_report(), &["login refused".into(), String::new()]);

        assert!(!text.contains("login refused"));
        assert!(text.contains("- Upload failed: a.jpg: [removed]"));
    }
}
