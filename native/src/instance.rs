//! One Toolbox per folder. A second one would keep the program files in use, so an update could
//! never be installed, and it can't run its own proxy anyway. Opening Toolbox again shows the one
//! that already runs, which may be hidden in the tray.
use anyhow::{ensure, Result};
use std::{path::Path, ptr::null};
use windows_sys::Win32::{
    Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_OBJECT_0},
    System::Threading::{CreateEventW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE, INFINITE},
    UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY},
};

/// The same for the launcher and the app, however the folder is written.
fn name(root: &Path) -> Vec<u16> {
    let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_owned());
    let folder = root.to_string_lossy().to_lowercase();
    let hash = folder.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3));
    format!("Local\\RustToolbox-{hash:016x}").encode_utf16().chain([0]).collect()
}

struct Event(HANDLE);
// An event may be used from any thread.
unsafe impl Send for Event {}
unsafe impl Sync for Event {}
impl Drop for Event {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// Asks the Toolbox that runs from this folder to show its window. False if none does.
pub fn show_running(root: &Path) -> bool {
    unsafe {
        let event = OpenEventW(EVENT_MODIFY_STATE, 0, name(root).as_ptr());
        if event.is_null() {
            return false;
        }
        let event = Event(event);
        // Only the program that was just opened may bring another one to the front.
        AllowSetForegroundWindow(ASFW_ANY);
        SetEvent(event.0) != 0
    }
}

/// This is the Toolbox of its folder until the program ends.
pub struct Instance(Event);
impl Instance {
    /// Nothing if one runs already. That one shows its window then.
    pub fn claim(root: &Path) -> Result<Option<Self>> {
        let event = unsafe { CreateEventW(null(), 0, 0, name(root).as_ptr()) };
        let exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        ensure!(!event.is_null(), "Couldn't check whether Rust Toolbox is already open: {}", std::io::Error::last_os_error());
        let instance = Self(Event(event));
        if exists {
            show_running(root);
            return Ok(None);
        }
        Ok(Some(instance))
    }
    /// Waits until Toolbox is opened again. False if that can't be known anymore.
    pub fn asked(&self) -> bool {
        unsafe { WaitForSingleObject(self.0 .0, INFINITE) == WAIT_OBJECT_0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_has_one_toolbox_and_opening_it_again_shows_that_one() {
        let (folder, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        assert!(!show_running(folder.path()));
        let first = Instance::claim(folder.path()).unwrap().unwrap();
        // The launcher, and the app opened by itself with the folder written differently.
        assert!(show_running(folder.path()));
        assert!(first.asked());
        let loud = folder.path().to_string_lossy().to_uppercase();
        assert!(Instance::claim(Path::new(&loud)).unwrap().is_none());
        assert!(first.asked());
        // Another folder has its own.
        assert!(Instance::claim(other.path()).unwrap().is_some());
        drop(first);
        assert!(!show_running(folder.path()));
        assert!(Instance::claim(folder.path()).unwrap().is_some());
    }
}
