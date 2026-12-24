use std::ffi::OsString;

use crate::LocalError;

pub(crate) const USAGE: &str = "usage: cargo local [<pull request> | <branch>] [-- <app arguments>]
       cargo local --list";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Target {
    PullRequest(u32),
    Branch(String),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Command {
    List,
    Run {
        target: Option<Target>,
        app_arguments: Vec<OsString>,
    },
}

pub(crate) fn parse(arguments: Vec<OsString>) -> Result<Command, LocalError> {
    let mut arguments = arguments.into_iter();
    let own: Vec<OsString> = arguments
        .by_ref()
        .take_while(|argument| argument != "--")
        .collect();
    let app_arguments: Vec<OsString> = arguments.collect();
    let usage = |problem: &str| LocalError::Usage(problem.to_owned());
    match own.as_slice() {
        [] => Ok(Command::Run {
            target: None,
            app_arguments,
        }),
        [list] if list == "--list" && app_arguments.is_empty() => Ok(Command::List),
        [name] => {
            let name = name.to_str().ok_or_else(|| usage("not a branch name"))?;
            if name.starts_with('-') {
                return Err(usage("unknown option; the app's own go after --"));
            }
            Ok(Command::Run {
                target: Some(target_named(name)),
                app_arguments,
            })
        }
        _ => Err(usage("name one branch or pull request")),
    }
}

fn target_named(name: &str) -> Target {
    match name.parse() {
        Ok(number) => Target::PullRequest(number),
        Err(_) => Target::Branch(name.to_owned()),
    }
}
