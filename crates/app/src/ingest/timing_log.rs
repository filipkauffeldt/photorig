use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use photorig_core::FileTiming;

#[derive(Default)]
pub(crate) struct TimingLog {
    folder: Option<PathBuf>,
    file: Option<File>,
}

impl TimingLog {
    pub(crate) fn in_folder(folder: Option<PathBuf>) -> Self {
        Self { folder, file: None }
    }

    pub(crate) fn append(&mut self, name: &str, timing: &FileTiming) {
        if self.folder.is_some() && self.file.is_none() && self.open().is_err() {
            self.folder = None;
        }
        let Some(file) = &mut self.file else {
            return;
        };
        let line = csv_line(name, timing);
        let written = writeln!(file, "{line}")
            .and_then(|()| file.flush())
            .map_err(|source| format!("ingest log: {source}"));
        if let Err(problem) = written {
            eprintln!("{problem}");
        }
    }

    fn open(&mut self) -> std::io::Result<()> {
        let folder = self
            .folder
            .as_ref()
            .expect("the folder was checked by the caller");
        std::fs::create_dir_all(folder)?;
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
        let path = folder.join(format!("ingest-{stamp}.csv"));
        let mut file = OpenOptions::new().create(true).append(true).open(path)?;
        writeln!(file, "{HEADER}")?;
        file.flush()?;
        self.file = Some(file);
        Ok(())
    }
}

const HEADER: &str =
    "file,bytes,read_ms,read_mbps,write_ms,sync_ms,write_sync_mbps,verify_ms,meta_ms";

fn csv_line(name: &str, timing: &FileTiming) -> String {
    let read_ms = milliseconds(timing.read);
    let write_ms = milliseconds(timing.write);
    let sync_ms = milliseconds(timing.durability);
    let verify_ms = milliseconds(timing.verify);
    let meta_ms = milliseconds(timing.metadata);
    let read_mbps = megabytes_per_second(timing.bytes, timing.read);
    let write_sync_mbps = megabytes_per_second(timing.bytes, timing.write + timing.durability);
    format!(
        "{name},{},{read_ms},{read_mbps},{write_ms},{sync_ms},{write_sync_mbps},{verify_ms},{meta_ms}",
        timing.bytes
    )
}

fn milliseconds(elapsed: Duration) -> String {
    format!("{:.1}", elapsed.as_secs_f64() * 1e3)
}

fn megabytes_per_second(bytes: u64, elapsed: Duration) -> String {
    match elapsed > Duration::ZERO {
        true => format!("{:.0}", bytes as f64 / elapsed.as_secs_f64() / 1e6),
        false => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_header_and_one_row_per_timed_file() {
        let folder = tempfile::tempdir().unwrap();
        let mut log = TimingLog::in_folder(Some(folder.path().join("logs")));
        let timing = FileTiming {
            bytes: 25_000_000,
            read: Duration::from_millis(100),
            write: Duration::from_millis(150),
            durability: Duration::from_millis(50),
            verify: Duration::from_millis(10),
            metadata: Duration::from_millis(5),
        };

        log.append("_DSC0001.NEF", &timing);

        let written = std::fs::read_to_string(
            std::fs::read_dir(folder.path().join("logs"))
                .unwrap()
                .next()
                .unwrap()
                .unwrap()
                .path(),
        )
        .unwrap();
        let mut lines = written.lines();
        assert_eq!(lines.next(), Some(HEADER));
        let row = lines.next().unwrap();
        assert!(
            row.starts_with("_DSC0001.NEF,25000000,100.0,250,150.0,50.0,125,10.0,5.0"),
            "{row}"
        );
    }

    #[test]
    fn a_log_without_a_folder_stays_quiet() {
        let mut log = TimingLog::in_folder(None);

        log.append("_DSC0001.NEF", &FileTiming::default());

        assert!(log.file.is_none());
    }
}
