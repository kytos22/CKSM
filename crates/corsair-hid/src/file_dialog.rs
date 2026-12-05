use raw_window_handle::{RawWindowHandle, WindowHandle};
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
use windows::{
    Win32::{
        Foundation::{E_HANDLE, ERROR_CANCELLED, HWND},
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize,
        },
        UI::Shell::{
            Common::COMDLG_FILTERSPEC, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_NOTESTFILECREATE,
            FOS_OVERWRITEPROMPT, FOS_STRICTFILETYPES, FileOpenDialog, FileSaveDialog, IFileDialog,
            SIGDN_FILESYSPATH,
        },
    },
    core::{HRESULT, HSTRING, w},
};

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: This guard is created after successful initialization on this thread.
        unsafe { CoUninitialize() };
    }
}

/// Open the Windows picker. Pass a default name to export a new JSON file.
pub fn choose_json_file(
    owner: WindowHandle<'_>,
    title: &str,
    file_name: Option<&str>,
) -> windows::core::Result<Option<PathBuf>> {
    let RawWindowHandle::Win32(handle) = owner.as_raw() else {
        return Err(windows::core::Error::from_hresult(E_HANDLE));
    };
    // SAFETY: COM is initialized on the GUI thread. The caller keeps the owner
    // window alive for the modal call and strings live through their COM calls.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _apartment = Apartment;
        let class = if file_name.is_some() {
            FileSaveDialog
        } else {
            FileOpenDialog
        };
        let dialog: IFileDialog = CoCreateInstance(&class, None, CLSCTX_INPROC_SERVER)?;
        let mut options = dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR;
        if let Some(file_name) = file_name {
            // SPM's atomic export exclusively creates new files.
            options = (options | FOS_STRICTFILETYPES | FOS_NOTESTFILECREATE) & !FOS_OVERWRITEPROMPT;
            dialog.SetFileName(&HSTRING::from(file_name))?;
        }
        dialog.SetOptions(options)?;
        dialog.SetTitle(&HSTRING::from(title))?;
        dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
            pszName: w!("JSON (*.json)"),
            pszSpec: w!("*.json"),
        }])?;
        dialog.SetDefaultExtension(w!("json"))?;
        match dialog.Show(Some(HWND(handle.hwnd.get() as *mut _))) {
            Ok(()) => {}
            Err(error) if error.code() == HRESULT::from_win32(ERROR_CANCELLED.0) => {
                return Ok(None);
            }
            Err(error) => return Err(error),
        }
        let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = PathBuf::from(OsString::from_wide(name.as_wide()));
        CoTaskMemFree(Some(name.0.cast()));
        Ok(Some(path))
    }
}
