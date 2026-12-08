use std::io::Write;
use std::path::Path;

use chrono::NaiveDateTime;
use photorig_transfer::UploadEvent;

use super::error::SendError;

const LOG_FILE: &str = "upload-log.txt";
const TIME_FORMAT: &str = "%Y-%m-%d %H:%M:%S";

pub(crate) struct LogLine<'a> {
    pub(crate) time: NaiveDateTime,
    pub(crate) destination: &'a str,
    pub(crate) name: &'a str,
    pub(crate) result: &'a str,
}

pub(crate) fn format_log_line(line: &LogLine) -> String {
    let fields = [
        line.time.format(TIME_FORMAT).to_string(),
        one_line(line.destination),
        one_line(line.name),
        one_line(line.result),
    ];
    fields.join("\t")
}

fn one_line(text: &str) -> String {
    text.replace(['\t', '\r', '\n'], " ")
}

pub(crate) fn append_to_upload_log(folder: &Path, line: &str) -> Result<(), SendError> {
    std::fs::create_dir_all(folder).map_err(|failure| SendError::unwritable(folder, failure))?;
    let log = folder.join(LOG_FILE);
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)
        .map_err(|failure| SendError::unwritable(&log, failure))?;
    writeln!(file, "{line}").map_err(|failure| SendError::unwritable(&log, failure))
}

pub(crate) fn result_of(event: &UploadEvent, shown_name: &str) -> Option<String> {
    match event {
        UploadEvent::Succeeded {
            remote_file_name, ..
        } if remote_file_name == shown_name => Some("sent".to_owned()),
        UploadEvent::Succeeded {
            remote_file_name, ..
        } => Some(format!("sent as {remote_file_name}")),
        UploadEvent::Skipped { .. } => Some("skipped, already on the server".to_owned()),
        UploadEvent::Failed { reason, .. } => Some(format!("failed: {reason}")),
        UploadEvent::Canceled { .. } => Some("canceled".to_owned()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;
    use photorig_transfer::JobId;

    use super::*;

    fn noon() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 2)
            .unwrap()
            .and_hms_opt(12, 30, 5)
            .unwrap()
    }

    #[test]
    fn a_log_line_has_the_time_destination_name_and_result() {
        let line = format_log_line(&LogLine {
            time: noon(),
            destination: "agency",
            name: "DSC_0001.jpg",
            result: "sent",
        });

        assert_eq!(line, "2026-12-02 12:30:05\tagency\tDSC_0001.jpg\tsent");
    }

    #[test]
    fn a_failure_reason_stays_on_one_line() {
        let line = format_log_line(&LogLine {
            time: noon(),
            destination: "agency",
            name: "a.jpg",
            result: "failed: line one\nline two\tmore",
        });

        assert_eq!(line.lines().count(), 1);
        assert_eq!(line.split('\t').count(), 4);
    }

    #[test]
    fn every_file_adds_a_line_to_the_same_log() {
        let folder = tempfile::tempdir().unwrap();
        let logs = folder.path().join("logs");

        append_to_upload_log(&logs, "first").unwrap();
        append_to_upload_log(&logs, "second").unwrap();

        let written = std::fs::read_to_string(logs.join(LOG_FILE)).unwrap();
        assert_eq!(written, "first\nsecond\n");
    }

    #[test]
    fn results_read_as_what_happened_to_the_file() {
        let job = JobId(1);
        let sent = |remote: &str| UploadEvent::Succeeded {
            job,
            file_name: "a.jpg".into(),
            remote_file_name: remote.into(),
        };

        assert_eq!(result_of(&sent("a.jpg"), "a.jpg").as_deref(), Some("sent"));
        assert_eq!(
            result_of(&sent("a_1.jpg"), "a.jpg").as_deref(),
            Some("sent as a_1.jpg")
        );
        assert_eq!(
            result_of(
                &UploadEvent::Skipped {
                    job,
                    file_name: "a.jpg".into()
                },
                "a.jpg"
            )
            .as_deref(),
            Some("skipped, already on the server")
        );
        assert_eq!(
            result_of(
                &UploadEvent::Progress {
                    job,
                    bytes_sent: 1,
                    bytes_total: 2
                },
                "a.jpg"
            ),
            None
        );
    }
}
