#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Rusty Dial — a lightweight tray app that remaps the Logitech MX Creative Dialpad over HID++ 2.0.

mod actions;
mod config;
mod hidpp;
mod icon_art;
mod ipc;
mod tray;
mod ui;

use std::path::Path;
use std::sync::mpsc;

use anyhow::{Context, Result};
use single_instance::SingleInstance;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AllocConsole, AttachConsole};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, DispatchMessageW, GetMessageW, MB_ICONINFORMATION, MB_OK,
    MSG, MessageBoxW, PostThreadMessageW, TranslateMessage, WM_APP,
};
use windows::core::HSTRING;

use crate::hidpp::{Command, Status};
use crate::tray::{Tray, TrayAction};

const USAGE: &str = "\
Rusty Dial - MX Creative Dialpad remapper for Windows

Usage: rusty-dial.exe [OPTION]

  (no option)   Start in the tray and open the settings window
                (if already running, just open the settings window)
  --minimized   Start silently in the tray (used by Start with Windows)
  --settings    Open only the settings window
  --listen      Print raw [button]/[roller]/[dial]/[status] events to the console
                without running any actions (quit the tray app first)
  --quit        Ask a running instance (tray or --listen) to release the device and exit
  --help        Show this help
";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Tray { minimized: bool },
    Settings,
    Listen,
    Quit,
    Help,
}

fn parse_args() -> std::result::Result<Mode, String> {
    let mut mode = Mode::Tray { minimized: false };
    for arg in std::env::args().skip(1) {
        mode = match arg.as_str() {
            "--minimized" => Mode::Tray { minimized: true },
            "--settings" => Mode::Settings,
            "--listen" => Mode::Listen,
            "--quit" => Mode::Quit,
            "-h" | "--help" | "/?" => Mode::Help,
            other => return Err(format!("unknown option: {other}\n\n{USAGE}")),
        };
    }
    Ok(mode)
}

/// Gives GUI-subsystem builds a console: the parent's if launched from a terminal, else a new one.
fn attach_console() {
    unsafe {
        if AttachConsole(ATTACH_PARENT_PROCESS).is_err() {
            let _ = AllocConsole();
        }
    }
}

fn init_logging(prefix: &str) -> Option<tracing_appender::non_blocking::WorkerGuard> {
    let file_layer = config::log_dir().ok().and_then(|dir| {
        std::fs::create_dir_all(&dir).ok()?;
        let appender = tracing_appender::rolling::Builder::new()
            .rotation(tracing_appender::rolling::Rotation::DAILY)
            .filename_prefix(prefix)
            .filename_suffix("log")
            .max_log_files(7)
            .build(&dir)
            .ok()?;
        Some(tracing_appender::non_blocking(appender))
    });
    let (file_writer, guard) = match file_layer {
        Some((w, g)) => (Some(w), Some(g)),
        None => (None, None),
    };
    let level = if cfg!(debug_assertions) {
        tracing::level_filters::LevelFilter::DEBUG
    } else {
        tracing::level_filters::LevelFilter::INFO
    };
    let file = file_writer.map(|w| {
        tracing_subscriber::fmt::layer()
            .with_writer(w)
            .with_ansi(false)
            .with_target(false)
    });
    let stderr = cfg!(debug_assertions).then(|| {
        tracing_subscriber::fmt::layer()
            .with_writer(std::io::stderr)
            .with_target(false)
    });
    let _ = tracing_subscriber::registry()
        .with(level)
        .with(file)
        .with(stderr)
        .try_init();
    guard
}

fn main() {
    let mode = match parse_args() {
        Ok(m) => m,
        Err(e) => {
            attach_console();
            eprintln!("{e}");
            std::process::exit(2);
        }
    };

    let code = match mode {
        Mode::Help => {
            attach_console();
            println!("{USAGE}");
            0
        }
        Mode::Quit => i32::from(!ipc::send(ipc::Signal::Quit)),
        Mode::Listen => {
            attach_console();
            let _guard = init_logging("listen");
            report(run_listen())
        }
        Mode::Settings => {
            let _guard = init_logging("settings");
            report(run_settings())
        }
        Mode::Tray { minimized } => {
            let _guard = init_logging("tray");
            report(run_tray(minimized))
        }
    };
    std::process::exit(code);
}

fn report(result: Result<()>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(e) => {
            tracing::error!("{e:#}");
            eprintln!("error: {e:#}");
            1
        }
    }
}

fn run_settings() -> Result<()> {
    // Settings saved here would not reach the copy in the local session, which owns the dialpad.
    if !hidpp::is_local_session() {
        let text = if hidpp::is_remote_session() {
            "Rusty Dial is inactive for remote sessions.\n\
             Open the settings on the computer the dialpad is connected to."
        } else {
            "The dialpad is controlled by another session.\n\
             Switch to that session to change the settings."
        };
        unsafe {
            MessageBoxW(
                None,
                &HSTRING::from(text),
                &HSTRING::from(config::APP_DISPLAY_NAME),
                MB_OK | MB_ICONINFORMATION,
            );
        }
        return Ok(());
    }
    let instance = SingleInstance::new(ipc::SETTINGS_MUTEX).context("single-instance check")?;
    if !instance.is_single() {
        ipc::focus_window(ui::WINDOW_TITLE);
        return Ok(());
    }
    ui::run()
}

fn spawn_settings() {
    let result = std::env::current_exe().and_then(|exe| {
        unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
        }
        std::process::Command::new(exe).arg("--settings").spawn()
    });
    if let Err(e) = result {
        tracing::error!("cannot open settings: {e}");
    }
}

fn open_folder(path: &Path) {
    if let Err(e) = std::fs::create_dir_all(path)
        .and_then(|_| std::process::Command::new("explorer.exe").arg(path).spawn())
    {
        tracing::error!("cannot open {}: {e}", path.display());
    }
}

fn run_listen() -> Result<()> {
    let instance = SingleInstance::new(ipc::DAEMON_MUTEX).context("single-instance check")?;
    if !instance.is_single() {
        anyhow::bail!(
            "the Rusty Dial tray app is running and owns the button diversions; quit it first \
             (tray menu > Quit, or `rusty-dial.exe --quit`)"
        );
    }
    println!("Listening for MX Creative Dialpad events over Bolt / BLE. Press Ctrl+C to stop.");
    println!(
        "All four buttons are diverted and both dials report while listening; no actions run.\n"
    );

    let (tx, rx) = mpsc::channel();
    install_ctrl_c(tx.clone());
    ipc::listen(move |signal| {
        if signal == ipc::Signal::Quit {
            let _ = tx.send(Command::Quit);
        }
    })?;
    let handle = std::thread::Builder::new()
        .name("hidpp".into())
        .spawn(move || hidpp::Worker::new(rx, Box::new(|_| {}), hidpp::Mode::Listen).run())?;
    let _ = handle.join();
    println!("Stopped; diversions released.");
    Ok(())
}

static CTRL_C_TX: std::sync::Mutex<Option<mpsc::Sender<Command>>> = std::sync::Mutex::new(None);

fn install_ctrl_c(tx: mpsc::Sender<Command>) {
    use windows::Win32::System::Console::SetConsoleCtrlHandler;
    use windows::core::BOOL;

    unsafe extern "system" fn handler(_ctrl_type: u32) -> BOOL {
        if let Ok(guard) = CTRL_C_TX.lock()
            && let Some(tx) = guard.as_ref()
        {
            let _ = tx.send(Command::Quit);
        }
        // The handler runs on its own thread; returning TRUE keeps the process alive so the
        // worker can release the device and `main` can exit normally.
        BOOL(1)
    }

    *CTRL_C_TX.lock().unwrap() = Some(tx);
    unsafe {
        let _ = SetConsoleCtrlHandler(Some(handler), true);
    }
}

enum AppEvent {
    Status(Status),
    Ipc(ipc::Signal),
}

const WM_WAKE: u32 = WM_APP + 1;

fn run_tray(minimized: bool) -> Result<()> {
    let instance = SingleInstance::new(ipc::DAEMON_MUTEX).context("single-instance check")?;
    if !instance.is_single() {
        if minimized {
            tracing::info!("already running; exiting");
            return Ok(());
        }
        return run_settings();
    }
    tracing::info!(
        "starting {} v{}",
        config::APP_DISPLAY_NAME,
        env!("CARGO_PKG_VERSION")
    );

    let main_thread = unsafe { GetCurrentThreadId() };
    let wake = move || unsafe {
        let _ = PostThreadMessageW(main_thread, WM_WAKE, WPARAM(0), LPARAM(0));
    };
    let (app_tx, app_rx) = mpsc::channel::<AppEvent>();

    let ipc_tx = app_tx.clone();
    ipc::listen(move |signal| {
        let _ = ipc_tx.send(AppEvent::Ipc(signal));
        wake();
    })?;

    let (cmd_tx, cmd_rx) = mpsc::channel();
    let engine = Box::new(actions::Engine::new(config::load()));
    let on_status = Box::new(move |status| {
        let _ = app_tx.send(AppEvent::Status(status));
        wake();
    });
    let worker = hidpp::Worker::new(cmd_rx, on_status, hidpp::Mode::Daemon(engine));
    let hid_thread = std::thread::Builder::new()
        .name("hidpp".into())
        .spawn(move || worker.run())?;

    let tray = Tray::new(config::autostart_enabled())?;
    if !minimized {
        spawn_settings();
    }

    let mut paused = false;
    let mut status = Status::Searching;
    let mut msg = MSG::default();
    'outer: loop {
        let got = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if got.0 == 0 || got.0 == -1 {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        while let Some(action) = tray.poll() {
            match action {
                TrayAction::TogglePause => {
                    paused = !paused;
                    let _ = cmd_tx.send(Command::SetPaused(paused));
                    tray.set_status(status, paused);
                }
                TrayAction::ToggleAutostart => {
                    if let Err(e) = config::set_autostart(!config::autostart_enabled()) {
                        tracing::error!("{e:#}");
                    }
                    tray.set_autostart(config::autostart_enabled());
                }
                TrayAction::Configure => spawn_settings(),
                TrayAction::OpenConfigFolder => match config::config_dir() {
                    Ok(dir) => open_folder(&dir),
                    Err(e) => tracing::error!("{e:#}"),
                },
                TrayAction::Quit => break 'outer,
            }
        }

        while let Ok(event) = app_rx.try_recv() {
            match event {
                AppEvent::Status(s) => {
                    status = s;
                    tray.set_status(status, paused);
                }
                AppEvent::Ipc(ipc::Signal::Reload) => {
                    let _ = cmd_tx.send(Command::SetConfig(Box::new(config::load())));
                    tray.set_autostart(config::autostart_enabled());
                }
                AppEvent::Ipc(ipc::Signal::Quit) => break 'outer,
            }
        }
    }

    tracing::info!("quitting");
    let _ = cmd_tx.send(Command::Quit);
    let _ = hid_thread.join();
    drop(tray);
    Ok(())
}
