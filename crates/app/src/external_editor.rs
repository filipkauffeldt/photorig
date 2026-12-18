use std::path::PathBuf;

use rune::OpenWithRequest;

use crate::settings::ExternalEditor;

const FILES_PLACEHOLDER: &str = "{files}";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Launch {
    SystemOpener(Vec<PathBuf>),
    Application(OpenWithRequest),
}

pub(crate) fn plan_launch(editor: &ExternalEditor, files: &[PathBuf]) -> Launch {
    let command = editor.command.trim();
    if command.is_empty() {
        return Launch::SystemOpener(files.to_vec());
    }
    let words = split_words(&editor.arguments);
    let (arguments_before, arguments_after) = split_around_files_placeholder(&words);
    Launch::Application(
        OpenWithRequest::new(command, files)
            .args_before(arguments_before)
            .args_after(arguments_after),
    )
}

fn split_around_files_placeholder(words: &[String]) -> (&[String], &[String]) {
    match words.iter().position(|word| word == FILES_PLACEHOLDER) {
        Some(position) => (&words[..position], &words[position + 1..]),
        None => (words, &[]),
    }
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

    fn request_of(launch: Launch) -> OpenWithRequest {
        match launch {
            Launch::Application(request) => request,
            Launch::SystemOpener(_) => panic!("expected an application"),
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
    fn puts_the_arguments_around_the_files_where_the_placeholder_is_and_keeps_quoted_words() {
        let request = request_of(plan_launch(
            &editor("darktable", "--conf 'a b' {files} --end"),
            &files(),
        ));

        assert_eq!(request.application, PathBuf::from("darktable"));
        assert_eq!(request.paths, files());
        assert_eq!(request.args_before, ["--conf", "a b"]);
        assert_eq!(request.args_after, ["--end"]);
    }

    #[test]
    fn puts_every_argument_before_the_files_without_a_placeholder() {
        let request = request_of(plan_launch(&editor("gimp", "-n"), &files()));

        assert_eq!(request.args_before, ["-n"]);
        assert!(request.args_after.is_empty());
    }

    #[test]
    fn sends_no_arguments_when_only_the_placeholder_is_given() {
        let request = request_of(plan_launch(&editor("gimp", "{files}"), &files()));

        assert!(request.args_before.is_empty());
        assert!(request.args_after.is_empty());
    }
}
