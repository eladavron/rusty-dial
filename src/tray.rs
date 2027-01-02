//! System-tray icon, status line, and `muda` context menu.

use anyhow::{Context, Result};
use muda::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::config::APP_DISPLAY_NAME;
use crate::hidpp::Status;
use crate::icon_art;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAction {
    TogglePause,
    ToggleAutostart,
    Configure,
    OpenConfigFolder,
    Quit,
}

pub struct Tray {
    icon: TrayIcon,
    status_item: MenuItem,
    pause_item: MenuItem,
    autostart_item: CheckMenuItem,
    configure_item: MenuItem,
    folder_item: MenuItem,
    quit_item: MenuItem,
    icons: [Icon; 3],
}

fn make_icon(accent: [u8; 3]) -> Result<Icon> {
    const SIZE: u32 = 32;
    Icon::from_rgba(icon_art::render_rgba(SIZE, accent), SIZE, SIZE)
        .context("cannot build tray icon")
}

impl Tray {
    pub fn new(autostart: bool) -> Result<Self> {
        let status_item = MenuItem::new(Status::Searching.label(), false, None);
        let pause_item = MenuItem::new("Pause Remapping", true, None);
        let autostart_item = CheckMenuItem::new("Start with Windows", true, autostart, None);
        let configure_item = MenuItem::new("Configure…", true, None);
        let folder_item = MenuItem::new("Open Config Folder", true, None);
        let quit_item = MenuItem::new("Quit", true, None);

        let menu = Menu::new();
        menu.append_items(&[
            &status_item,
            &PredefinedMenuItem::separator(),
            &pause_item,
            &autostart_item,
            &PredefinedMenuItem::separator(),
            &configure_item,
            &folder_item,
            &PredefinedMenuItem::separator(),
            &quit_item,
        ])
        .context("cannot build tray menu")?;

        let icons = [
            make_icon(icon_art::ACCENT_CONNECTED)?,
            make_icon(icon_art::ACCENT_PAUSED)?,
            make_icon(icon_art::ACCENT_OFFLINE)?,
        ];
        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip(format!(
                "{APP_DISPLAY_NAME} — {}",
                Status::Searching.label()
            ))
            .with_icon(icons[2].clone())
            .build()
            .context("cannot create tray icon")?;

        Ok(Self {
            icon,
            status_item,
            pause_item,
            autostart_item,
            configure_item,
            folder_item,
            quit_item,
            icons,
        })
    }

    pub fn set_status(&self, status: Status, paused: bool) {
        let label = status.label();
        self.status_item.set_text(&label);
        self.configure_item.set_enabled(!status.is_yielded());
        self.pause_item.set_text(if paused {
            "Resume Remapping"
        } else {
            "Pause Remapping"
        });
        let (icon, suffix) = match (status, paused) {
            (_, true) => (&self.icons[1], " (paused)"),
            (Status::Connected(_), false) => (&self.icons[0], ""),
            _ => (&self.icons[2], ""),
        };
        let _ = self.icon.set_icon(Some(icon.clone()));
        let _ = self
            .icon
            .set_tooltip(Some(format!("{APP_DISPLAY_NAME} — {label}{suffix}")));
    }

    pub fn set_autostart(&self, enabled: bool) {
        self.autostart_item.set_checked(enabled);
    }

    /// Next pending user action from the menu or a left click on the icon.
    pub fn poll(&self) -> Option<TrayAction> {
        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                return Some(TrayAction::Configure);
            }
        }
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            let id = event.id();
            let action = if id == self.pause_item.id() {
                TrayAction::TogglePause
            } else if id == self.autostart_item.id() {
                TrayAction::ToggleAutostart
            } else if id == self.configure_item.id() {
                TrayAction::Configure
            } else if id == self.folder_item.id() {
                TrayAction::OpenConfigFolder
            } else if id == self.quit_item.id() {
                TrayAction::Quit
            } else {
                continue;
            };
            return Some(action);
        }
        None
    }
}
