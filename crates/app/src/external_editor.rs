use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::error::AppError;
use crate::settings::ExternalEditor;

const FILES_PLACEHOLDER: &str = "{files}";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Launch {
    SystemOpener(Vec<PathBuf>),
    Program {
        program: String,
        arguments: Vec<String>,
    },
}

pub(crate) fn plan_launch(editor: &ExternalEditor, files: &[PathBuf]) -> Launch {
    let command = editor.command.trim();
    if command.is_empty() {
        return Launch::SystemOpener(files.to_vec());
    }
    let arguments = fill_in_files(&split_words(&editor.arguments), files);
    match is_macos_application_bundle(command) {
        true => Launch::Program {
            program: "open".into(),
            arguments: ["-a".into(), command.into()]
                .into_iter()
                .chain(arguments)
                .collect(),
        },
        false => Launch::Program {
            program: command.into(),
            arguments,
        },
    }
}

pub(crate) fn start_program(program: &str, arguments: &[String]) -> Result<(), AppError> {
    let mut child = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .spawn()
        .map_err(|source| AppError::StartEditor {
            program: program.to_owned(),
            source,
        })?;
    std::thread::Builder::new()
        .name("editor-reaper".into())
        .spawn(move || child.wait())
        .map_err(|source| AppError::SpawnWorkerThread { source })?;
    Ok(())
}

fn is_macos_application_bundle(command: &str) -> bool {
    cfg!(target_os = "macos")
        && Path::new(command)
            .extension()
            .is_some_and(|extension| extension == "app")
}

fn fill_in_files(templates: &[String], files: &[PathBuf]) -> Vec<String> {
    let names: Vec<String> = files
        .iter()
        .map(|file| file.to_string_lossy().into_owned())
        .collect();
    let mut arguments = Vec::new();
    for template in templates {
        match template.as_str() {
            FILES_PLACEHOLDER => arguments.extend(names.iter().cloned()),
            _ if template.contains(FILES_PLACEHOLDER) => arguments.extend(
                names
                    .iter()
                    .map(|name| template.replace(FILES_PLACEHOLDER, name)),
            ),
            _ => arguments.push(template.clone()),
        }
    }
    if !templates
        .iter()
        .any(|template| template.contains(FILES_PLACEHOLDER))
    {
        arguments.extend(names);
    }
    arguments
}

fn split_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = None::<String>;
    let mut open_quote = None;
    for character in text.chars() {
        match open_quote {
            Some(quote) if character == quote => open_quote = None,
            Some(_) => word.get_or_insert_default().push(character),
            None if character == '"' || character == '\'' => {
                word.get_or_insert_default();
                open_quote = Some(character);
            }
            None if character.is_whitespace() => words.extend(word.take()),
            None => word.get_or_insert_default().push(character),
        }
    }
    words.extend(word);
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor(command: &str, arguments: &str) -> ExternalEditor {
        ExternalEditor {
            command: command.into(),
            arguments: arguments.into(),
            ..ExternalEditor::default()
        }
    }

    fn files() -> Vec<PathBuf> {
        vec!["/photos/a b.NEF".into(), "/photos/c.NEF".into()]
    }

    fn arguments_of(launch: Launch) -> Vec<String> {
        match launch {
            Launch::Program { arguments, .. } => arguments,
            Launch::SystemOpener(_) => panic!("expected a program"),
        }
    }

    #[test]
    fn uses_the_system_opener_when_no_command_is_set() {
        assert_eq!(
            plan_launch(&editor("  ", "{files}"), &files()),
            Launch::SystemOpener(files())
        );
    }

    #[test]
    fn puts_the_files_where_the_placeholder_is_and_keeps_quoted_words() {
        let launch = plan_launch(&editor("darktable", "--conf 'a b' {files} --end"), &files());

        assert_eq!(
            arguments_of(launch),
            ["--conf", "a b", "/photos/a b.NEF", "/photos/c.NEF", "--end"]
        );
    }

    #[test]
    fn repeats_an_argument_that_embeds_the_placeholder_and_appends_without_one() {
        let embedded = plan_launch(&editor("gimp", "--open={files}"), &files());
        let without = plan_launch(&editor("gimp", "-n"), &files());

        assert_eq!(
            arguments_of(embedded),
            ["--open=/photos/a b.NEF", "--open=/photos/c.NEF"]
        );
        assert_eq!(
            arguments_of(without),
            ["-n", "/photos/a b.NEF", "/photos/c.NEF"]
        );
    }

    #[test]
    fn reports_a_program_that_cannot_start() {
        let result = start_program("/no/such/editor", &[]);

        assert!(matches!(result, Err(AppError::StartEditor { .. })));
    }
}
