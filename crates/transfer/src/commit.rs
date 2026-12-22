use crate::placement::Placement;
use crate::transport::Transport;
use crate::{IfExists, Result, TransferError};

// What an attempt that lost its server may have left behind, for the next one to settle.
#[derive(Default)]
pub(crate) struct Unsettled {
    unanswered_rename: Option<Placement>,
    old_file: Option<OldFile>,
}

struct OldFile {
    path: String,
    new_file_in_place: bool,
}

impl Unsettled {
    pub(crate) fn holds_an_old_file(&self) -> bool {
        self.old_file.is_some()
    }

    pub(crate) fn explain(self, cause: TransferError) -> TransferError {
        let Some(old_file) = self.old_file else {
            return cause;
        };
        let cause = Box::new(cause);
        match old_file.new_file_in_place {
            true => TransferError::OldFileNotRemoved {
                old_path: old_file.path,
                cause,
            },
            false => TransferError::OldFileLeftBehind {
                old_path: old_file.path,
                cause,
            },
        }
    }
}

pub(crate) fn settle_earlier_attempt(
    transport: &mut dyn Transport,
    wanted: &Placement,
    if_exists: IfExists,
    total_bytes: u64,
    unsettled: &mut Unsettled,
) -> Result<Option<String>> {
    if if_exists == IfExists::Replace {
        put_back_or_remove_old_file(transport, wanted, unsettled)?;
    }
    let Some(renamed) = &unsettled.unanswered_rename else {
        return Ok(None);
    };
    let delivered = transport.remote_file_size(&renamed.part_path)?.is_none()
        && transport.remote_file_size(&renamed.final_path)? == Some(total_bytes);
    Ok(delivered.then(|| renamed.file_name.clone()))
}

pub(crate) fn move_part_file_into_place(
    transport: &mut dyn Transport,
    placement: &Placement,
    unsettled: &mut Unsettled,
) -> Result<()> {
    match rename_part_file(transport, placement, unsettled) {
        Err(refusal @ TransferError::RemoteRenameFailed { .. })
            if placement.replaces_existing_file =>
        {
            match transport.remote_file_size(&placement.final_path)? {
                Some(_) => swap_with_existing_file(transport, placement, unsettled),
                None => Err(refusal),
            }
        }
        renamed => renamed,
    }
}

fn put_back_or_remove_old_file(
    transport: &mut dyn Transport,
    wanted: &Placement,
    unsettled: &mut Unsettled,
) -> Result<()> {
    if transport.remote_file_size(&wanted.old_path)?.is_some() {
        let new_file_in_place = transport.remote_file_size(&wanted.final_path)?.is_some();
        unsettled.old_file = Some(OldFile {
            path: wanted.old_path.clone(),
            new_file_in_place,
        });
        transport.defer_cancel()?;
        match new_file_in_place {
            true => transport.remove_file(&wanted.old_path)?,
            false => transport.rename_file(&wanted.old_path, &wanted.final_path)?,
        }
    }
    unsettled.old_file = None;
    Ok(())
}

fn rename_part_file(
    transport: &mut dyn Transport,
    placement: &Placement,
    unsettled: &mut Unsettled,
) -> Result<()> {
    unsettled.unanswered_rename = Some(placement.clone());
    let renamed = match placement.replaces_existing_file {
        true => transport.rename_over(&placement.part_path, &placement.final_path),
        false => transport.rename_file(&placement.part_path, &placement.final_path),
    };
    if matches!(
        renamed,
        Ok(()) | Err(TransferError::RemoteRenameFailed { .. })
    ) {
        unsettled.unanswered_rename = None;
    }
    renamed
}

// For servers that will not rename over a file: the old one stays on the server under another
// name until the new one has its place.
fn swap_with_existing_file(
    transport: &mut dyn Transport,
    placement: &Placement,
    unsettled: &mut Unsettled,
) -> Result<()> {
    transport.defer_cancel()?;
    move_existing_file_aside(transport, placement, unsettled)?;
    if let Err(failure) = rename_part_file(transport, placement, unsettled) {
        return Err(put_old_file_back(transport, placement, unsettled, failure));
    }
    if let Some(old_file) = &mut unsettled.old_file {
        old_file.new_file_in_place = true;
    }
    transport.remove_file(&placement.old_path)?;
    unsettled.old_file = None;
    Ok(())
}

fn move_existing_file_aside(
    transport: &mut dyn Transport,
    placement: &Placement,
    unsettled: &mut Unsettled,
) -> Result<()> {
    unsettled.old_file = Some(OldFile {
        path: placement.old_path.clone(),
        new_file_in_place: false,
    });
    let moved = transport.rename_file(&placement.final_path, &placement.old_path);
    if matches!(moved, Err(TransferError::RemoteRenameFailed { .. })) {
        unsettled.old_file = None;
    }
    moved
}

fn put_old_file_back(
    transport: &mut dyn Transport,
    placement: &Placement,
    unsettled: &mut Unsettled,
    failure: TransferError,
) -> TransferError {
    if !matches!(failure, TransferError::RemoteRenameFailed { .. }) {
        return failure;
    }
    match transport.rename_file(&placement.old_path, &placement.final_path) {
        Ok(()) => {
            unsettled.old_file = None;
            failure
        }
        Err(TransferError::RemoteRenameFailed { .. }) => failure,
        Err(connection_failure) => connection_failure,
    }
}
