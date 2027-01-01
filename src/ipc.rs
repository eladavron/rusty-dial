//! Tiny cross-process signalling between the tray daemon, the settings window, and the installer:
//! named auto-reset events for "reload config" and "quit", plus focusing an existing window.

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent, WaitForMultipleObjects,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow,
};
use windows::core::{HSTRING, PCWSTR, w};

pub const DAEMON_MUTEX: &str = "RustyDial.Daemon.6f1c2e";
pub const SETTINGS_MUTEX: &str = "RustyDial.Settings.6f1c2e";
const RELOAD_EVENT: PCWSTR = w!("Local\\RustyDial.Reload.6f1c2e");
const QUIT_EVENT: PCWSTR = w!("Local\\RustyDial.Quit.6f1c2e");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    Reload,
    Quit,
}

struct OwnedEvents([HANDLE; 2]);

// SAFETY: event handles are process-wide kernel object references, usable from any thread.
unsafe impl Send for OwnedEvents {}

/// Creates both named events and calls `on_signal` from a background thread whenever one fires.
pub fn listen(on_signal: impl Fn(Signal) + Send + 'static) -> anyhow::Result<()> {
    let events = unsafe {
        OwnedEvents([
            CreateEventW(None, false, false, RELOAD_EVENT)?,
            CreateEventW(None, false, false, QUIT_EVENT)?,
        ])
    };
    std::thread::Builder::new()
        .name("ipc".into())
        .spawn(move || {
            let events = events;
            loop {
                let which = unsafe { WaitForMultipleObjects(&events.0, false, INFINITE) };
                match which.0.wrapping_sub(WAIT_OBJECT_0.0) {
                    0 => on_signal(Signal::Reload),
                    1 => on_signal(Signal::Quit),
                    _ => {
                        tracing::error!("IPC wait failed: {which:?}");
                        return;
                    }
                }
            }
        })?;
    Ok(())
}

/// Signals a running daemon. Returns `false` if none is listening.
pub fn send(signal: Signal) -> bool {
    let name = match signal {
        Signal::Reload => RELOAD_EVENT,
        Signal::Quit => QUIT_EVENT,
    };
    unsafe {
        match OpenEventW(EVENT_MODIFY_STATE, false, name) {
            Ok(h) => {
                let ok = SetEvent(h).is_ok();
                let _ = CloseHandle(h);
                ok
            }
            Err(_) => false,
        }
    }
}

/// Restores and focuses a top-level window by exact title.
pub fn focus_window(title: &str) -> bool {
    unsafe {
        let Ok(hwnd) = FindWindowW(PCWSTR::null(), &HSTRING::from(title)) else {
            return false;
        };
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd).as_bool()
    }
}
