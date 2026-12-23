use std::path::Path;

use super::plan::{Content, PlannedFile};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stage {
    // Nothing of it is going out or has arrived, so it can still be taken back.
    Movable,
    Gone,
    Failed,
    // Taken back while deciding: it has to be listed as dropped, or queued again.
    Withdrawn,
}

pub(crate) struct Held<'a> {
    pub(crate) source: &'a Path,
    pub(crate) is_sidecar: bool,
    pub(crate) stage: Stage,
}

pub(crate) struct SecondHalfChange {
    // Positions in the held jobs.
    pub(crate) drop: Vec<usize>,
    pub(crate) add: Vec<PlannedFile>,
    // It takes the place of a job that failed, and waits for the same retry.
    pub(crate) stays_failed: bool,
}

pub(crate) struct SecondHalf<'a> {
    pub(crate) pair_plan: Vec<PlannedFile>,
    pub(crate) first_half_alone_plan: &'a [PlannedFile],
    pub(crate) held: Vec<Held<'a>>,
    pub(crate) was_sent: bool,
    pub(crate) saves_as_jpeg: bool,
    pub(crate) voice_memo: Option<&'a Path>,
}

impl SecondHalf<'_> {
    // `withdraw` is given a position in `held`, and refuses a job that is going out or has arrived.
    pub(crate) fn change_after_withdrawing(
        mut self,
        mut withdraw: impl FnMut(usize) -> bool,
    ) -> SecondHalfChange {
        loop {
            let change = self.change();
            match self.withdraw_until_refused(&change.drop, &mut withdraw) {
                Some(refused) => self.note_as_gone(refused),
                None => return change,
            }
        }
    }

    // Pictures first: a sidecar is of no use to a client without its picture.
    fn withdraw_until_refused(
        &mut self,
        drop: &[usize],
        withdraw: &mut impl FnMut(usize) -> bool,
    ) -> Option<usize> {
        let mut pictures_first = drop.to_vec();
        pictures_first.sort_by_key(|&position| self.held[position].is_sidecar);
        pictures_first.into_iter().find(|&position| {
            let held = &mut self.held[position];
            if held.stage != Stage::Movable {
                return false;
            }
            let was_withdrawn = withdraw(position);
            if was_withdrawn {
                held.stage = Stage::Withdrawn;
            }
            !was_withdrawn
        })
    }

    // A picture that goes out takes its sidecar with it, never the other way round.
    fn note_as_gone(&mut self, refused: usize) {
        self.held[refused].stage = Stage::Gone;
        if !self.is_picture(self.held[refused].source, self.held[refused].is_sidecar) {
            return;
        }
        let picture = self.held[refused].source;
        for held in &mut self.held {
            if held.stage == Stage::Movable && held.is_sidecar && describes(held.source, picture) {
                held.stage = Stage::Gone;
            }
        }
    }

    fn is_picture(&self, source: &Path, is_sidecar: bool) -> bool {
        !is_sidecar && Some(source) != self.voice_memo
    }

    fn change(&self) -> SecondHalfChange {
        let is_picture = |source: &Path, is_sidecar: bool| self.is_picture(source, is_sidecar);
        let is_withdrawn = |file: &PlannedFile| {
            (self.held.iter()).any(|held| held.stage == Stage::Withdrawn && held.is_of(file))
        };
        let held_pictures =
            || (self.held.iter()).filter(|held| is_picture(held.source, held.is_sidecar));
        // One JPEG is made of the two files, so a client who has one has the picture.
        let has_the_picture = self.saves_as_jpeg
            && match held_pictures().next() {
                Some(_) => held_pictures().any(|held| held.stage == Stage::Gone),
                None => self.was_sent,
            };
        let is_wanted = |held: &Held| (self.pair_plan.iter()).any(|file| held.is_of(file));
        let drop: Vec<usize> = (self.held.iter().enumerate())
            .filter(|(_, held)| {
                let goes = held.stage != Stage::Gone
                    && !is_wanted(held)
                    && !(has_the_picture && is_picture(held.source, held.is_sidecar));
                goes || held.stage == Stage::Withdrawn
            })
            .map(|(position, _)| position)
            .collect();
        let stays_failed = self.saves_as_jpeg
            && drop.iter().any(|&position| {
                let held = &self.held[position];
                held.stage == Stage::Failed && is_picture(held.source, held.is_sidecar)
            });
        let went_with_the_first_half = self.was_sent || self.held.is_empty();
        let is_covered = |file: &PlannedFile| {
            let is_held =
                (self.held.iter()).any(|held| held.stage != Stage::Withdrawn && held.is_of(file));
            let went = went_with_the_first_half
                && !is_withdrawn(file)
                && (self.first_half_alone_plan.iter()).any(|first| {
                    file.source == first.source && file.is_sidecar() == first.is_sidecar()
                });
            is_held || went
        };
        let add: Vec<PlannedFile> = (self.pair_plan.iter())
            .filter(|file| !is_covered(file))
            .filter(|file| !(has_the_picture && is_picture(&file.source, file.is_sidecar())))
            .cloned()
            .collect();
        debug_assert!(
            drop.is_empty() || drop.len() < self.held.len() || !add.is_empty(),
            "a shot keeps a file to go"
        );
        SecondHalfChange {
            drop,
            add,
            stays_failed,
        }
    }
}

impl Held<'_> {
    fn is_of(&self, file: &PlannedFile) -> bool {
        file.source == self.source && file.is_sidecar() == self.is_sidecar
    }
}

// An XMP file is named after its picture; a sidecar written from the template names it as source.
fn describes(sidecar_source: &Path, picture: &Path) -> bool {
    if !is_an_xmp_file(sidecar_source) {
        return sidecar_source == picture;
    }
    let named_after = sidecar_source.with_extension("");
    named_after == picture || named_after == picture.with_extension("")
}

fn is_an_xmp_file(path: &Path) -> bool {
    (path.extension()).is_some_and(|extension| extension.eq_ignore_ascii_case("xmp"))
}

impl PlannedFile {
    pub(crate) fn is_sidecar(&self) -> bool {
        matches!(self.content, Content::TemplatedSidecar(_)) || is_an_xmp_file(&self.source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAW: &str = "1.NEF";
    const JPEG: &str = "1.JPG";
    const XMP: &str = "1.xmp";

    fn planned(source: &str) -> PlannedFile {
        PlannedFile {
            source: source.into(),
            metadata_source: None,
            content: Content::Original,
            remote_file_name: source.to_owned(),
        }
    }

    struct Row {
        pair: &'static [&'static str],
        first_alone: &'static [&'static str],
        held: &'static [(&'static str, Stage)],
        was_sent: bool,
        saves_as_jpeg: bool,
        dropped: &'static [usize],
        added: &'static [&'static str],
        stays_failed: bool,
    }

    const BOTH: Row = Row {
        pair: &[RAW, JPEG],
        first_alone: &[RAW],
        held: &[(RAW, Stage::Movable)],
        was_sent: false,
        saves_as_jpeg: false,
        dropped: &[],
        added: &[JPEG],
        stays_failed: false,
    };

    #[test]
    fn a_second_half_changes_only_what_has_not_reached_the_destination() {
        use Stage::{Failed, Gone, Movable};
        let jpeg_wanted = Row {
            pair: &[JPEG],
            ..BOTH
        };
        let one_jpeg = Row {
            pair: &[JPEG],
            saves_as_jpeg: true,
            ..BOTH
        };
        let rows = [
            // Originals, both wanted.
            BOTH,
            Row {
                held: &[(RAW, Gone)],
                ..BOTH
            },
            Row {
                held: &[(RAW, Failed)],
                ..BOTH
            },
            Row {
                held: &[],
                was_sent: true,
                ..BOTH
            },
            // The first file is not wanted beside the second.
            Row {
                dropped: &[0],
                ..jpeg_wanted
            },
            Row {
                held: &[(RAW, Failed)],
                dropped: &[0],
                ..jpeg_wanted
            },
            Row {
                held: &[(RAW, Gone)],
                ..jpeg_wanted
            },
            // The second file is not wanted.
            Row {
                pair: &[RAW],
                added: &[],
                ..BOTH
            },
            // Both are already there or queued.
            Row {
                held: &[(RAW, Gone), (JPEG, Movable)],
                added: &[],
                ..BOTH
            },
            // One JPEG is made of the two.
            Row {
                dropped: &[0],
                ..one_jpeg
            },
            Row {
                pair: &[RAW],
                added: &[],
                saves_as_jpeg: true,
                ..BOTH
            },
            Row {
                held: &[(RAW, Gone)],
                added: &[],
                ..one_jpeg
            },
            Row {
                held: &[],
                was_sent: true,
                added: &[],
                ..one_jpeg
            },
            Row {
                held: &[(RAW, Failed)],
                dropped: &[0],
                stays_failed: true,
                ..one_jpeg
            },
            // A sidecar goes again only if the pair's plan sends another one.
            Row {
                pair: &[RAW, XMP, JPEG],
                first_alone: &[RAW, XMP],
                held: &[],
                was_sent: true,
                ..BOTH
            },
            Row {
                pair: &[RAW, XMP],
                first_alone: &[JPEG],
                held: &[(JPEG, Gone)],
                added: &[RAW, XMP],
                ..BOTH
            },
        ];
        for (number, row) in rows.into_iter().enumerate() {
            let held: Vec<Held> = (row.held.iter())
                .map(|&(source, stage)| Held {
                    source: Path::new(source),
                    is_sidecar: source == XMP,
                    stage,
                })
                .collect();
            let first_alone: Vec<PlannedFile> =
                row.first_alone.iter().copied().map(planned).collect();

            let change = SecondHalf {
                pair_plan: row.pair.iter().copied().map(planned).collect(),
                first_half_alone_plan: &first_alone,
                held,
                was_sent: row.was_sent,
                saves_as_jpeg: row.saves_as_jpeg,
                voice_memo: None,
            }
            .change();

            let added: Vec<&Path> = change
                .add
                .iter()
                .map(|file| file.source.as_path())
                .collect();
            let expected: Vec<&Path> = row.added.iter().map(Path::new).collect();
            assert_eq!(change.drop, row.dropped, "row {number}");
            assert_eq!(added, expected, "row {number}");
            assert_eq!(change.stays_failed, row.stays_failed, "row {number}");
        }
    }

    struct Refusal {
        pair: &'static [&'static str],
        held: &'static [&'static str],
        saves_as_jpeg: bool,
        refused: &'static [&'static str],
        dropped: &'static [&'static str],
        added: &'static [&'static str],
    }

    #[test]
    fn a_job_that_cannot_be_withdrawn_never_leaves_the_destination_without_a_picture() {
        let jpeg_for_raw = Refusal {
            pair: &[JPEG],
            held: &[RAW, XMP],
            saves_as_jpeg: false,
            refused: &[],
            dropped: &[],
            added: &[],
        };
        let rows = [
            Refusal {
                dropped: &[RAW, XMP],
                added: &[JPEG],
                ..jpeg_for_raw
            },
            // The picture is going out, and its sidecar with it.
            Refusal {
                refused: &[RAW],
                added: &[JPEG],
                ..jpeg_for_raw
            },
            Refusal {
                refused: &[XMP],
                dropped: &[RAW],
                added: &[JPEG],
                ..jpeg_for_raw
            },
            Refusal {
                saves_as_jpeg: true,
                refused: &[XMP],
                dropped: &[RAW],
                added: &[JPEG],
                ..jpeg_for_raw
            },
            Refusal {
                saves_as_jpeg: true,
                refused: &[RAW],
                ..jpeg_for_raw
            },
            Refusal {
                refused: &[RAW, XMP],
                added: &[JPEG],
                ..jpeg_for_raw
            },
            // The JPEG shares the raw's name, and says nothing about the raw.
            Refusal {
                pair: &[XMP],
                held: &[RAW, JPEG],
                refused: &[JPEG],
                dropped: &[RAW],
                added: &[XMP],
                ..jpeg_for_raw
            },
        ];
        for (number, row) in rows.into_iter().enumerate() {
            let held: Vec<Held> = (row.held.iter())
                .map(|&source| Held {
                    source: Path::new(source),
                    is_sidecar: source == XMP,
                    stage: Stage::Movable,
                })
                .collect();
            let mut withdrawn = Vec::new();

            let change = SecondHalf {
                pair_plan: row.pair.iter().copied().map(planned).collect(),
                first_half_alone_plan: &[planned(RAW), planned(XMP)],
                held,
                was_sent: false,
                saves_as_jpeg: row.saves_as_jpeg,
                voice_memo: None,
            }
            .change_after_withdrawing(|position| {
                let accepted = !row.refused.contains(&row.held[position]);
                if accepted {
                    withdrawn.push(position);
                }
                accepted
            });

            let dropped: Vec<&str> = (change.drop.iter())
                .map(|&position| row.held[position])
                .collect();
            let added: Vec<&Path> = change
                .add
                .iter()
                .map(|file| file.source.as_path())
                .collect();
            let expected: Vec<&Path> = row.added.iter().map(Path::new).collect();
            assert_eq!(dropped, row.dropped, "row {number}");
            assert_eq!(added, expected, "row {number}");
            assert!(
                withdrawn.iter().all(|taken| change.drop.contains(taken)),
                "row {number}: {withdrawn:?} withdrawn, {:?} dropped",
                change.drop
            );
            let keeps_a_picture = (0..row.held.len())
                .any(|position| row.held[position] != XMP && !change.drop.contains(&position));
            let adds_a_picture = change.add.iter().any(|file| !file.is_sidecar());
            assert!(keeps_a_picture || adds_a_picture, "row {number}");
        }
    }
}
