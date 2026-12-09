use std::collections::HashMap;
use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_lite::{FutureExt, StreamExt, future};
use percent_encoding::percent_decode_str;
use rune::raw_window_handle::RawWindowHandle;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zbus::{Connection, Proxy};

use super::{FolderChoice, FolderDialogAnswer, FolderDialogError, TITLE};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const FILE_CHOOSER: &str = "org.freedesktop.portal.FileChooser";
const REQUEST: &str = "org.freedesktop.portal.Request";
const REQUEST_TOKEN: &str = "photorig_open_folder";
const CALL_TIMEOUT: Duration = Duration::from_secs(30);
const SUBFOLDERS_CHOICE: &str = "subfolders";
const TICKED: &str = "true";
const UNTICKED: &str = "false";

type Results = HashMap<String, OwnedValue>;

pub(super) type Parent = String;

pub(super) fn parent_of(window: RawWindowHandle) -> Result<Parent, FolderDialogError> {
    Ok(match window {
        RawWindowHandle::Xlib(x11) => format!("x11:{:x}", x11.window),
        RawWindowHandle::Xcb(x11) => format!("x11:{:x}", x11.window.get()),
        _ => String::new(),
    })
}

pub(super) fn pick_folder(parent: Parent, start: Option<&Path>) -> FolderDialogAnswer {
    future::block_on(ask_the_portal(&parent, start))
}

async fn ask_the_portal(parent: &str, start: Option<&Path>) -> FolderDialogAnswer {
    let connection = zbus::connection::Builder::session()?
        .method_timeout(CALL_TIMEOUT)
        .build()
        .await?;
    let (status, results) = request_a_folder(&connection, parent, start).await?;
    read_response(status, &results)
}

async fn request_a_folder(
    connection: &Connection,
    parent: &str,
    start: Option<&Path>,
) -> Result<(u32, Results), FolderDialogError> {
    let expected_path = request_path(connection)?;
    let mut responses = subscribe_to_the_response(connection, &expected_path).await?;
    let chooser = Proxy::new(connection, PORTAL, PORTAL_PATH, FILE_CHOOSER).await?;
    let arguments = (parent, TITLE, open_folder_options(REQUEST_TOKEN, start));
    let actual_path: OwnedObjectPath = chooser.call("OpenFile", &arguments).await?;
    if actual_path.as_str() != expected_path {
        responses = subscribe_to_the_response(connection, actual_path.as_str()).await?;
    }
    let mut portal_owners = chooser.receive_owner_changed().await?;
    let response = async {
        let message = responses
            .next()
            .await
            .ok_or(FolderDialogError::PortalGone)?;
        Ok(message.body().deserialize::<(u32, Results)>()?)
    };
    let portal_exit = async {
        portal_owners.next().await;
        Err(FolderDialogError::PortalGone)
    };
    response.or(portal_exit).await
}

fn request_path(connection: &Connection) -> Result<String, FolderDialogError> {
    let unique_name = connection
        .unique_name()
        .ok_or(FolderDialogError::PortalGone)?;
    let sender = unique_name.trim_start_matches(':').replace('.', "_");
    Ok(format!("{PORTAL_PATH}/request/{sender}/{REQUEST_TOKEN}"))
}

async fn subscribe_to_the_response(
    connection: &Connection,
    request_path: &str,
) -> Result<zbus::proxy::SignalStream<'static>, FolderDialogError> {
    let request = Proxy::new(connection, PORTAL, request_path.to_owned(), REQUEST).await?;
    Ok(request.receive_signal("Response").await?)
}

fn open_folder_options<'a>(
    token: &'a str,
    start: Option<&Path>,
) -> HashMap<&'static str, Value<'a>> {
    let no_alternatives = Vec::<(&str, &str)>::new();
    let include_subfolders = (
        SUBFOLDERS_CHOICE,
        "Include subfolders",
        no_alternatives,
        UNTICKED,
    );
    let mut options = HashMap::from([
        ("handle_token", Value::from(token)),
        ("modal", Value::from(true)),
        ("directory", Value::from(true)),
        ("multiple", Value::from(true)),
        ("choices", Value::from(vec![include_subfolders])),
    ]);
    if let Some(start) = start {
        options.insert("current_folder", Value::from(null_terminated(start)));
    }
    options
}

fn null_terminated(path: &Path) -> Vec<u8> {
    let mut bytes = path.as_os_str().as_bytes().to_vec();
    bytes.push(0);
    bytes
}

fn read_response(status: u32, results: &Results) -> FolderDialogAnswer {
    const CHOSEN: u32 = 0;
    const CANCELLED: u32 = 1;
    const DISMISSED: u32 = 2;
    match status {
        CHOSEN => chosen_folders(results),
        CANCELLED | DISMISSED => Ok(None),
        unknown => Err(FolderDialogError::PortalStatus(unknown)),
    }
}

fn chosen_folders(results: &Results) -> FolderDialogAnswer {
    let uris = read_value::<Vec<String>>(results, "uris").unwrap_or_default();
    if uris.is_empty() {
        return Ok(None);
    }
    let folders = uris
        .iter()
        .map(|uri| local_path(uri))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Some(FolderChoice {
        folders,
        includes_subfolders: is_subfolders_box_ticked(results),
    }))
}

fn is_subfolders_box_ticked(results: &Results) -> bool {
    read_value::<Vec<(String, String)>>(results, "choices")
        .unwrap_or_default()
        .iter()
        .any(|(id, value)| id == SUBFOLDERS_CHOICE && value == TICKED)
}

fn read_value<Wanted: TryFrom<OwnedValue>>(results: &Results, name: &str) -> Option<Wanted> {
    let value = results.get(name)?.try_clone().ok()?;
    Wanted::try_from(value).ok()
}

fn local_path(uri: &str) -> Result<PathBuf, FolderDialogError> {
    let after_host = uri
        .strip_prefix("file://")
        .map(|rest| rest.strip_prefix("localhost").unwrap_or(rest))
        .filter(|path| path.starts_with('/'));
    let Some(encoded) = after_host else {
        return Err(FolderDialogError::NotALocalFolder(uri.to_owned()));
    };
    let bytes = percent_decode_str(encoded).collect();
    Ok(PathBuf::from(OsString::from_vec(bytes)))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::folder_dialog::{FolderChoice, FolderDialogError};

    fn owned(value: impl Into<Value<'static>>) -> OwnedValue {
        OwnedValue::try_from(value.into()).unwrap()
    }

    fn chosen(uri: &str, choices: Option<&[(&str, &str)]>) -> HashMap<String, OwnedValue> {
        chosen_several(&[uri], choices)
    }

    fn chosen_several(
        uris: &[&str],
        choices: Option<&[(&str, &str)]>,
    ) -> HashMap<String, OwnedValue> {
        let uris: Vec<String> = uris.iter().map(|uri| (*uri).to_owned()).collect();
        let mut results = HashMap::from([("uris".to_owned(), owned(uris))]);
        if let Some(choices) = choices {
            let choices: Vec<(String, String)> = choices
                .iter()
                .map(|(id, value)| ((*id).to_owned(), (*value).to_owned()))
                .collect();
            results.insert("choices".to_owned(), owned(choices));
        }
        results
    }

    fn choice(folder: &str, includes_subfolders: bool) -> Option<FolderChoice> {
        several_choice(&[folder], includes_subfolders)
    }

    fn several_choice(folders: &[&str], includes_subfolders: bool) -> Option<FolderChoice> {
        Some(FolderChoice {
            folders: folders.iter().map(PathBuf::from).collect(),
            includes_subfolders,
        })
    }

    #[test]
    fn a_ticked_box_includes_the_subfolders() {
        let results = chosen("file:///photos/match", Some(&[("subfolders", "true")]));

        assert_eq!(
            read_response(0, &results).unwrap(),
            choice("/photos/match", true)
        );
    }

    #[test]
    fn an_unticked_box_leaves_the_subfolders_out() {
        let results = chosen("file:///photos/match", Some(&[("subfolders", "false")]));

        assert_eq!(
            read_response(0, &results).unwrap(),
            choice("/photos/match", false)
        );
    }

    #[test]
    fn a_portal_that_ignores_the_box_counts_as_unticked() {
        for choices in [None, Some(&[][..]), Some(&[("other", "true")][..])] {
            let results = chosen("file:///photos/match", choices);

            assert_eq!(
                read_response(0, &results).unwrap(),
                choice("/photos/match", false),
                "{choices:?}"
            );
        }
    }

    #[test]
    fn choices_of_an_unexpected_type_count_as_unticked() {
        let mut results = chosen("file:///photos/match", None);
        results.insert("choices".to_owned(), owned(7u32));

        assert_eq!(
            read_response(0, &results).unwrap(),
            choice("/photos/match", false)
        );
    }

    #[test]
    fn the_folder_is_read_from_a_percent_encoded_uri() {
        for (uri, folder) in [
            ("file:///home/a/Match%20day%20%C3%B6", "/home/a/Match day ö"),
            ("file://localhost/photos", "/photos"),
            ("file:///photos/100%", "/photos/100%"),
        ] {
            assert_eq!(
                read_response(0, &chosen(uri, None)).unwrap(),
                choice(folder, false),
                "{uri}"
            );
        }
    }

    #[test]
    fn a_folder_that_is_not_on_this_machine_is_an_error() {
        for uri in ["file://server/share", "https://example.com/photos"] {
            assert!(
                matches!(
                    read_response(0, &chosen(uri, None)),
                    Err(FolderDialogError::NotALocalFolder(_))
                ),
                "{uri}"
            );
        }
    }

    #[test]
    fn every_chosen_folder_is_read_in_the_order_the_portal_lists_them() {
        let results = chosen_several(
            &[
                "file:///photos/b",
                "file:///photos/a",
                "file:///photos/Match%20day",
            ],
            Some(&[("subfolders", "true")]),
        );

        assert_eq!(
            read_response(0, &results).unwrap(),
            several_choice(&["/photos/b", "/photos/a", "/photos/Match day"], true)
        );
    }

    #[test]
    fn one_folder_that_is_not_on_this_machine_among_several_is_an_error() {
        let results = chosen_several(&["file:///photos/a", "file://server/share"], None);

        assert!(matches!(
            read_response(0, &results),
            Err(FolderDialogError::NotALocalFolder(uri)) if uri == "file://server/share"
        ));
    }

    #[test]
    fn a_response_without_any_uri_chooses_nothing() {
        assert_eq!(read_response(0, &chosen_several(&[], None)).unwrap(), None);
    }

    #[test]
    fn a_cancelled_or_dismissed_dialog_chooses_nothing() {
        for status in [1, 2] {
            let results = chosen("file:///photos", Some(&[("subfolders", "true")]));

            assert_eq!(read_response(status, &results).unwrap(), None);
        }
        assert_eq!(read_response(0, &HashMap::new()).unwrap(), None);
    }

    #[test]
    fn an_unknown_status_is_an_error() {
        assert!(matches!(
            read_response(3, &HashMap::new()),
            Err(FolderDialogError::PortalStatus(3))
        ));
    }

    #[test]
    fn asks_for_folders_with_an_unticked_include_subfolders_box() {
        let options = open_folder_options("token", None);

        assert_eq!(options.get("directory"), Some(&Value::from(true)));
        assert_eq!(options.get("multiple"), Some(&Value::from(true)));
        assert_eq!(options.get("handle_token"), Some(&Value::from("token")));
        let box_without_alternatives = (
            "subfolders",
            "Include subfolders",
            Vec::<(&str, &str)>::new(),
            "false",
        );
        assert_eq!(
            options.get("choices"),
            Some(&Value::from(vec![box_without_alternatives]))
        );
        assert_eq!(
            options["choices"].value_signature().to_string(),
            "a(ssa(ss)s)"
        );
        assert_eq!(options.get("current_folder"), None);
    }

    #[test]
    fn starts_in_the_given_folder_as_a_null_terminated_path() {
        let options = open_folder_options("token", Some(Path::new("/photos/shoots")));

        assert_eq!(
            options.get("current_folder"),
            Some(&Value::from(b"/photos/shoots\0".to_vec()))
        );
        assert_eq!(
            options["current_folder"].value_signature().to_string(),
            "ay"
        );
    }
}
