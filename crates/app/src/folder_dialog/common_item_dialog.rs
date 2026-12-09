use std::ffi::{OsString, c_void};
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use rune::raw_window_handle::RawWindowHandle;
use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
    CoInitializeEx, CoTaskMemFree, CoUninitialize, IBindCtx,
};
use windows::Win32::UI::Shell::{
    FOS_ALLOWMULTISELECT, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog,
    IFileDialogCustomize, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName,
    SIGDN_FILESYSPATH,
};
use windows::core::{HSTRING, Interface, PWSTR, w};

use super::{FolderChoice, FolderDialogAnswer, FolderDialogError, TITLE};

const SUBFOLDERS_CHECK_BUTTON: u32 = 1;

pub(super) type Parent = Option<isize>;

pub(super) fn parent_of(window: RawWindowHandle) -> Result<Parent, FolderDialogError> {
    Ok(match window {
        RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
        _ => None,
    })
}

pub(super) fn pick_folder(owner: Parent, start: Option<&Path>) -> FolderDialogAnswer {
    let _apartment = ComApartment::enter()?;
    let dialog = create_multi_folder_dialog_with_an_unticked_subfolders_box()?;
    if let Some(start) = start {
        start_in(&dialog, start);
    }
    if !show_until_closed(&dialog, owner)? {
        return Ok(None);
    }
    read_choice(&dialog).map(Some)
}

struct ComApartment;

impl ComApartment {
    fn enter() -> Result<Self, FolderDialogError> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok()?;
        Ok(Self)
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

fn create_multi_folder_dialog_with_an_unticked_subfolders_box()
-> Result<IFileOpenDialog, FolderDialogError> {
    let dialog: IFileOpenDialog =
        unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }?;
    unsafe {
        dialog.SetOptions(
            dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_ALLOWMULTISELECT,
        )?;
        dialog.SetTitle(&HSTRING::from(TITLE))?;
        dialog.cast::<IFileDialogCustomize>()?.AddCheckButton(
            SUBFOLDERS_CHECK_BUTTON,
            w!("Include subfolders"),
            false,
        )?;
    }
    Ok(dialog)
}

fn start_in(dialog: &IFileOpenDialog, folder: &Path) {
    let path = HSTRING::from(folder.as_os_str());
    if let Ok(item) =
        unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(&path, None::<&IBindCtx>) }
    {
        let _ = unsafe { dialog.SetFolder(&item) };
    }
}

fn show_until_closed(dialog: &IFileOpenDialog, owner: Parent) -> Result<bool, FolderDialogError> {
    let owner = owner.map(|handle| HWND(handle as *mut c_void));
    match unsafe { dialog.Show(owner) } {
        Ok(()) => Ok(true),
        Err(error) if error.code() == ERROR_CANCELLED.to_hresult() => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn read_choice(dialog: &IFileOpenDialog) -> Result<FolderChoice, FolderDialogError> {
    let folders = read_chosen_folders(dialog)?;
    let ticked = unsafe {
        dialog
            .cast::<IFileDialogCustomize>()?
            .GetCheckButtonState(SUBFOLDERS_CHECK_BUTTON)
    }?;
    Ok(FolderChoice {
        folders,
        includes_subfolders: ticked.as_bool(),
    })
}

fn read_chosen_folders(dialog: &IFileOpenDialog) -> Result<Vec<PathBuf>, FolderDialogError> {
    let chosen = unsafe { dialog.GetResults() }?;
    let count = unsafe { chosen.GetCount() }?;
    (0..count)
        .map(|index| {
            let item = unsafe { chosen.GetItemAt(index) }?;
            let path = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }?;
            Ok(take_path(path))
        })
        .collect()
}

fn take_path(allocated_by_the_shell: PWSTR) -> PathBuf {
    let path = OsString::from_wide(unsafe { allocated_by_the_shell.as_wide() });
    unsafe { CoTaskMemFree(Some(allocated_by_the_shell.0 as *const c_void)) };
    PathBuf::from(path)
}
