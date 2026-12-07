use super::*;
use crate::state::canonical;

const ONE_PHOTO: &[(&str, &str, &str)] = &[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00")];

fn photo_folders(count: usize) -> Vec<TempDir> {
    (0..count).map(|_| photo_folder(ONE_PHOTO)).collect()
}

impl Harness {
    fn open_each(&mut self, folders: &[TempDir]) {
        for folder in folders {
            self.runtime.update(|state, transaction| {
                state.open_folder(folder.path(), transaction);
            });
            self.settle();
        }
    }

    fn every_listed_path(&self) -> Vec<PathBuf> {
        (self.state().recent_folders.iter())
            .map(|row| row.path.clone())
            .collect()
    }
}

#[test]
fn thirty_opened_folders_are_all_listed_and_stay_listed_after_a_restart() {
    let folders = photo_folders(30);
    let mut app = open(&folders[0]);

    app.open_each(&folders[1..]);

    let every_folder: Vec<PathBuf> = (folders.iter().rev())
        .map(|folder| canonical(folder.path()))
        .collect();
    assert_eq!(app.every_listed_path(), every_folder);
    let restarted = restart(app);
    assert_eq!(restarted.every_listed_path(), every_folder);
}
