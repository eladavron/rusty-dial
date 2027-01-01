//! `config.toml` schema, defaults, `%APPDATA%` load/save, and the auto-start helper.

use std::path::PathBuf;

use anyhow::{Context, Result};
use auto_launch::{AutoLaunch, AutoLaunchBuilder, WindowsEnableMode};
use serde::{Deserialize, Serialize};

/// Folder name under `%APPDATA%` / `%LOCALAPPDATA%` and the `Run` registry value name.
pub const APP_ID: &str = "RustyDial";
pub const APP_DISPLAY_NAME: &str = "Rusty Dial";
pub const REPO_URL: &str = env!("CARGO_PKG_REPOSITORY");

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DialAction {
    #[default]
    Volume,
    VerticalScroll,
    HorizontalScroll,
    Zoom,
    Keys,
    Disabled,
}

impl DialAction {
    pub const ALL: [DialAction; 6] = [
        Self::Volume,
        Self::VerticalScroll,
        Self::HorizontalScroll,
        Self::Zoom,
        Self::Keys,
        Self::Disabled,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Volume => "System volume",
            Self::VerticalScroll => "Vertical scroll",
            Self::HorizontalScroll => "Horizontal scroll",
            Self::Zoom => "Zoom (Ctrl+Wheel)",
            Self::Keys => "Custom key chords",
            Self::Disabled => "Disabled",
        }
    }
}

/// Mapping for one rotary control (`0x4610` dial).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DialConfig {
    pub action: DialAction,
    /// Amount per step: percent for volume, wheel notches for scroll/zoom, chord repeats for
    /// `keys`. One step is 1/24 turn of the large dial (8 raw units) or 4 raw roller units.
    pub step: f32,
    /// Flip the direction of the raw `0x4610` delta.
    pub invert: bool,
    /// Chord sent per clockwise step when `action = "keys"`.
    pub cw_keys: String,
    /// Chord sent per counter-clockwise step when `action = "keys"`.
    pub ccw_keys: String,
}

impl Default for DialConfig {
    fn default() -> Self {
        Self::large_dial()
    }
}

impl DialConfig {
    pub fn large_dial() -> Self {
        Self {
            action: DialAction::Volume,
            step: 2.0,
            invert: false,
            cw_keys: String::new(),
            ccw_keys: String::new(),
        }
    }

    pub fn roller() -> Self {
        Self {
            action: DialAction::VerticalScroll,
            step: 1.0,
            // The roller reports the opposite sign to the large dial.
            invert: true,
            cw_keys: String::new(),
            ccw_keys: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ButtonAction {
    #[default]
    Passthrough,
    Keys,
    Media,
    Command,
    Disabled,
}

impl ButtonAction {
    pub const ALL: [ButtonAction; 5] = [
        Self::Passthrough,
        Self::Keys,
        Self::Media,
        Self::Command,
        Self::Disabled,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Passthrough => "Passthrough (native)",
            Self::Keys => "Key chord",
            Self::Media => "Media key",
            Self::Command => "Launch command / app",
            Self::Disabled => "Disabled",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKey {
    #[default]
    PlayPause,
    Mute,
    Next,
    Prev,
    VolumeUp,
    VolumeDown,
}

impl MediaKey {
    pub const ALL: [MediaKey; 6] = [
        Self::PlayPause,
        Self::Mute,
        Self::Next,
        Self::Prev,
        Self::VolumeUp,
        Self::VolumeDown,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::PlayPause => "Play / Pause",
            Self::Mute => "Mute",
            Self::Next => "Next track",
            Self::Prev => "Previous track",
            Self::VolumeUp => "Volume up",
            Self::VolumeDown => "Volume down",
        }
    }
}

/// Mapping for one `0x1B04` reprogrammable button.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ButtonConfig {
    pub action: ButtonAction,
    /// Chord held while the button is down, e.g. `"Ctrl+Shift+Z"`.
    pub keys: String,
    pub media: MediaKey,
    /// Program, document, or URL opened with `ShellExecute`.
    pub command: String,
    pub args: String,
}

impl ButtonConfig {
    fn with(action: ButtonAction, media: MediaKey) -> Self {
        Self {
            action,
            media,
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Buttons {
    /// CID `0x0053`.
    pub back: ButtonConfig,
    /// CID `0x0056`.
    pub forward: ButtonConfig,
    /// CID `0x0059`.
    pub button_6: ButtonConfig,
    /// CID `0x005A`.
    pub button_7: ButtonConfig,
}

impl Default for Buttons {
    fn default() -> Self {
        Self {
            back: ButtonConfig::default(),
            forward: ButtonConfig::default(),
            button_6: ButtonConfig::with(ButtonAction::Media, MediaKey::PlayPause),
            button_7: ButtonConfig::with(ButtonAction::Media, MediaKey::Mute),
        }
    }
}

impl Buttons {
    /// `(cid, label, mapping)` for every button, in physical order.
    pub fn entries(&self) -> [(u16, &'static str, &ButtonConfig); 4] {
        [
            (0x0053, "Back", &self.back),
            (0x0056, "Forward", &self.forward),
            (0x0059, "Button 6", &self.button_6),
            (0x005A, "Button 7", &self.button_7),
        ]
    }

    pub fn entries_mut(&mut self) -> [(u16, &'static str, &mut ButtonConfig); 4] {
        [
            (0x0053, "Back", &mut self.back),
            (0x0056, "Forward", &mut self.forward),
            (0x0059, "Button 6", &mut self.button_6),
            (0x005A, "Button 7", &mut self.button_7),
        ]
    }

    pub fn get(&self, cid: u16) -> Option<&ButtonConfig> {
        self.entries()
            .into_iter()
            .find(|(c, _, _)| *c == cid)
            .map(|(_, _, b)| b)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Large dial (`dial_id = 1`).
    pub dial: DialConfig,
    /// Roller (`dial_id = 0`).
    #[serde(default = "DialConfig::roller")]
    pub roller: DialConfig,
    pub buttons: Buttons,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            dial: DialConfig::large_dial(),
            roller: DialConfig::roller(),
            buttons: Buttons::default(),
        }
    }
}

impl Config {
    /// CIDs that must be diverted to this app (everything except `passthrough`).
    pub fn diverted_cids(&self) -> Vec<u16> {
        self.buttons
            .entries()
            .into_iter()
            .filter(|(_, _, b)| b.action != ButtonAction::Passthrough)
            .map(|(cid, _, _)| cid)
            .collect()
    }
}

const HEADER: &str = "\
# Rusty Dial configuration (MX Creative Dialpad, HID++ 2.0).
# Edit here or via the tray menu > Configure...; saving from the UI reloads the running app.
#
# [dial] = large dial, [roller] = roller.
#   action: volume | vertical_scroll | horizontal_scroll | zoom | keys | disabled
#   step:   percent (volume), wheel notches (scroll/zoom), or repeats (keys) per step;
#           one step = 1/24 turn of the large dial (8 raw units) or 4 raw roller units
#   invert: flip direction; cw_keys / ccw_keys: chords like \"Ctrl+Shift+Z\" for action = keys
#
# [buttons.back|forward|button_6|button_7]
#   action: passthrough | keys | media | command | disabled
#   keys:   chord held while pressed; media: play_pause | mute | next | prev | volume_up | volume_down
#   command / args: program, document, or URL to open

";

fn base_dirs() -> Result<directories::BaseDirs> {
    directories::BaseDirs::new().context("cannot resolve the user profile folders")
}

/// `%APPDATA%\RustyDial`
pub fn config_dir() -> Result<PathBuf> {
    Ok(base_dirs()?.config_dir().join(APP_ID))
}

/// `%APPDATA%\RustyDial\config.toml`
pub fn config_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("config.toml"))
}

/// `%LOCALAPPDATA%\RustyDial\logs`
pub fn log_dir() -> Result<PathBuf> {
    Ok(base_dirs()?.data_local_dir().join(APP_ID).join("logs"))
}

/// Loads the config, creating it with defaults when missing. Parse errors are returned.
pub fn load_checked() -> Result<Config> {
    let path = config_path()?;
    match std::fs::read_to_string(&path) {
        Ok(text) => toml::from_str(&text).with_context(|| format!("invalid {}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let cfg = Config::default();
            save(&cfg)?;
            Ok(cfg)
        }
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

/// Like [`load_checked`], but falls back to defaults (without overwriting the file) on error.
pub fn load() -> Config {
    load_checked().unwrap_or_else(|e| {
        tracing::error!("{e:#}; using built-in defaults");
        Config::default()
    })
}

pub fn save(cfg: &Config) -> Result<()> {
    let path = config_path()?;
    let dir = path.parent().expect("config path has a parent");
    std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let body = toml::to_string_pretty(cfg).context("cannot serialize config")?;
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, format!("{HEADER}{body}"))
        .with_context(|| format!("cannot write {}", tmp.display()))?;
    std::fs::rename(&tmp, &path).with_context(|| format!("cannot replace {}", path.display()))?;
    Ok(())
}

fn auto_launch() -> Result<AutoLaunch> {
    let exe = std::env::current_exe().context("cannot resolve executable path")?;
    AutoLaunchBuilder::new()
        .set_app_name(APP_ID)
        .set_app_path(&exe.to_string_lossy())
        .set_args(&["--minimized"])
        .set_windows_enable_mode(WindowsEnableMode::CurrentUser)
        .build()
        .context("cannot configure auto-start")
}

/// Whether `HKCU\...\Run\RustyDial` is registered (and not disabled in Task Manager).
pub fn autostart_enabled() -> bool {
    auto_launch()
        .and_then(|a| a.is_enabled().context("cannot query auto-start"))
        .unwrap_or_else(|e| {
            tracing::warn!("{e:#}");
            false
        })
}

pub fn set_autostart(enable: bool) -> Result<()> {
    let launcher = auto_launch()?;
    if enable {
        launcher.enable().context("cannot enable auto-start")?;
    } else {
        launcher.disable().context("cannot disable auto-start")?;
    }
    tracing::info!("start with Windows: {enable}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_config_round_trips_and_partial_files_fill_defaults() {
        let mut cfg = Config::default();
        cfg.buttons.back.action = ButtonAction::Keys;
        cfg.buttons.back.keys = "Ctrl+Z".into();
        let text = toml::to_string_pretty(&cfg).unwrap();
        assert_eq!(toml::from_str::<Config>(&text).unwrap(), cfg);

        let partial: Config = toml::from_str("[dial]\naction = \"zoom\"\n").unwrap();
        assert_eq!(partial.dial.action, DialAction::Zoom);
        assert_eq!(partial.roller, DialConfig::roller());
        assert_eq!(partial.buttons, Buttons::default());
    }
}
