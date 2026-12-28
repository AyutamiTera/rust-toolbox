//! Which of W, A, S and D are held while the game has the keyboard. Only these four, by their
//! place on the keyboard, so it works with every layout.
use anyhow::Result;
use std::sync::{Arc, Mutex};
use toolbox_input::{Factory, Session, WakeSlot};

/// The places of W, A, S and D.
const PLACES: [u32; 4] = [0x11, 0x1e, 0x1f, 0x20];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub focused: bool,
    /// Keys that were pressed on the keyboard itself.
    pub physical: u8,
    /// Everything Windows takes for held, so remote play (Parsec) works too.
    pub remote: u8,
}
/// Where the keys come from. Tests have their own.
pub trait Source: Send + Sync {
    /// `physical`: also watch the keyboard itself, which takes a listener.
    fn start(&self, physical: bool) -> Result<()>;
    fn stop(&self);
    fn held(&self) -> Held;
}

pub struct Windows {
    pub factory: Arc<dyn Factory>,
    pub wake: WakeSlot,
    pub pid: u32,
    pub session: Mutex<Option<Arc<dyn Session>>>,
}
impl Source for Windows {
    fn start(&self, physical: bool) -> Result<()> {
        anyhow::ensure!(self.pid != 0, "the game's process is unknown");
        let mut session = self.session.lock().unwrap();
        if physical && session.is_none() {
            *session = Some(self.factory.open(self.pid, self.wake.clone())?);
        }
        Ok(())
    }
    fn stop(&self) {
        let session = self.session.lock().unwrap().take();
        if let Some(session) = session {
            session.close();
        }
    }
    fn held(&self) -> Held {
        let Some(layout) = focused_layout(self.pid) else { return Held::default() };
        let mut held = Held { focused: true, ..Held::default() };
        let session = self.session.lock().unwrap().clone();
        for (at, place) in PLACES.into_iter().enumerate() {
            let key = key_at(place, layout);
            if is_down(key) {
                held.remote |= 1 << at;
            }
            if session.as_ref().is_some_and(|session| session.physical_down(key)) {
                held.physical |= 1 << at;
            }
        }
        held
    }
}

/// The keyboard layout of the game, if it is in front.
#[cfg(windows)]
fn focused_layout(pid: u32) -> Option<usize> {
    use windows_sys::Win32::UI::{Input::KeyboardAndMouse::GetKeyboardLayout, WindowsAndMessaging::*};
    unsafe {
        let mut front = 0;
        let thread = GetWindowThreadProcessId(GetForegroundWindow(), &mut front);
        (pid != 0 && front == pid).then(|| GetKeyboardLayout(thread) as usize)
    }
}
#[cfg(windows)]
fn key_at(place: u32, layout: usize) -> u16 {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MapVirtualKeyExW, MAPVK_VSC_TO_VK};
    unsafe { MapVirtualKeyExW(place, MAPVK_VSC_TO_VK, layout as _) as u16 }
}
#[cfg(windows)]
fn is_down(key: u16) -> bool {
    // Only the high bit says that it is held.
    key != 0 && unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(key.into()) } < 0
}
#[cfg(not(windows))]
fn focused_layout(_: u32) -> Option<usize> {
    None
}
#[cfg(not(windows))]
fn key_at(_: u32, _: usize) -> u16 {
    0
}
#[cfg(not(windows))]
fn is_down(_: u16) -> bool {
    false
}
