//! Output side: Win32 `SendInput` (keys, media, wheel, zoom), Core Audio volume, command launch,
//! and the [`Engine`] that maps dialpad events to those actions using the current config.

use std::collections::HashMap;

use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_WHEEL,
    MOUSEINPUT, MapVirtualKeyW, SendInput, VIRTUAL_KEY,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, w};

use crate::config::{ButtonAction, Config, DialAction, DialConfig, MediaKey};

const VK_SHIFT: u16 = 0x10;
const VK_CONTROL: u16 = 0x11;
const VK_MENU: u16 = 0x12;
const VK_LWIN: u16 = 0x5B;
const WHEEL_DELTA: f32 = 120.0;

/// A parsed key chord: modifiers first, then at most one main key (virtual-key codes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chord(pub Vec<u16>);

fn modifier_vk(name: &str) -> Option<u16> {
    Some(match name {
        "ctrl" | "control" => VK_CONTROL,
        "shift" => VK_SHIFT,
        "alt" => VK_MENU,
        "win" | "windows" | "super" | "meta" | "cmd" => VK_LWIN,
        _ => return None,
    })
}

fn key_vk(name: &str) -> Option<u16> {
    let bytes = name.as_bytes();
    if bytes.len() == 1 && (bytes[0].is_ascii_alphanumeric()) {
        return Some(bytes[0].to_ascii_uppercase() as u16);
    }
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u16>().ok())
        && (1..=24).contains(&n)
    {
        return Some(0x70 + n - 1);
    }
    if let Some(n) = name.strip_prefix("num").and_then(|n| n.parse::<u16>().ok())
        && n <= 9
    {
        return Some(0x30 + n);
    }
    if let Some(n) = name
        .strip_prefix("numpad")
        .and_then(|n| n.parse::<u16>().ok())
        && n <= 9
    {
        return Some(0x60 + n);
    }
    Some(match name {
        "enter" | "return" => 0x0D,
        "escape" | "esc" => 0x1B,
        "tab" => 0x09,
        "space" => 0x20,
        "backspace" => 0x08,
        "delete" | "del" => 0x2E,
        "insert" | "ins" => 0x2D,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" | "pgup" => 0x21,
        "pagedown" | "pgdn" => 0x22,
        "left" | "arrowleft" => 0x25,
        "up" | "arrowup" => 0x26,
        "right" | "arrowright" => 0x27,
        "down" | "arrowdown" => 0x28,
        "printscreen" | "prtsc" => 0x2C,
        "pause" => 0x13,
        "capslock" => 0x14,
        "apps" | "menu" | "contextmenu" => 0x5D,
        "semicolon" | "colon" => 0xBA,
        "equals" | "plus" => 0xBB,
        "comma" => 0xBC,
        "minus" => 0xBD,
        "period" => 0xBE,
        "slash" | "questionmark" => 0xBF,
        "backtick" | "grave" | "tilde" => 0xC0,
        "openbracket" | "opencurlybracket" => 0xDB,
        "backslash" | "pipe" => 0xDC,
        "closebracket" | "closecurlybracket" => 0xDD,
        "quote" | "apostrophe" => 0xDE,
        "exclamationmark" => 0x31,
        "browserback" => 0xA6,
        "browserforward" => 0xA7,
        "browserrefresh" => 0xA8,
        "browserstop" => 0xA9,
        "browsersearch" => 0xAA,
        "browserfavorites" => 0xAB,
        "browserhome" => 0xAC,
        "volumemute" | "audiovolumemute" => 0xAD,
        "volumedown" | "audiovolumedown" => 0xAE,
        "volumeup" | "audiovolumeup" => 0xAF,
        "medianext" | "mediatracknext" => 0xB0,
        "mediaprev" | "mediatrackprevious" => 0xB1,
        "mediastop" => 0xB2,
        "mediaplaypause" | "playpause" => 0xB3,
        _ => return None,
    })
}

/// Parses chords such as `"Ctrl+Shift+Z"`, `"Win+Tab"`, `"Alt+F4"`, `"MediaPlayPause"`, or a lone
/// modifier like `"Ctrl"`. Names are case-insensitive and match egui's key names.
pub fn parse_chord(text: &str) -> Result<Chord, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("empty key chord".into());
    }
    let mut mods = Vec::new();
    let mut key = None;
    // A trailing "+" means the plus key itself, e.g. "Ctrl++".
    let (body, plus_key) = match text.strip_suffix("++") {
        Some(rest) => (rest, true),
        None => (text, false),
    };
    for part in body.split('+') {
        let name = part.trim().to_ascii_lowercase();
        if name.is_empty() {
            return Err(format!("malformed chord \"{text}\""));
        }
        if let Some(vk) = modifier_vk(&name) {
            if !mods.contains(&vk) {
                mods.push(vk);
            }
        } else if let Some(vk) = key_vk(&name) {
            if key.replace(vk).is_some() {
                return Err(format!("\"{text}\" has more than one non-modifier key"));
            }
        } else {
            return Err(format!("unknown key \"{}\"", part.trim()));
        }
    }
    if plus_key && key.replace(0xBB).is_some() {
        return Err(format!("\"{text}\" has more than one non-modifier key"));
    }
    mods.extend(key);
    Ok(Chord(mods))
}

fn is_extended(vk: u16) -> bool {
    matches!(vk, 0x21..=0x28 | 0x2C..=0x2E | 0x5B..=0x5D | 0x6F | 0x90 | 0xA6..=0xB7)
}

fn key_input(vk: u16, up: bool) -> INPUT {
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    if is_extended(vk) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn send(inputs: &[INPUT]) {
    if inputs.is_empty() {
        return;
    }
    let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        tracing::warn!(
            "SendInput injected {sent}/{} events (blocked by UIPI or a secure desktop?)",
            inputs.len()
        );
    }
}

pub fn keys_down(vks: &[u16]) {
    send(
        &vks.iter()
            .map(|&vk| key_input(vk, false))
            .collect::<Vec<_>>(),
    );
}

pub fn keys_up(vks: &[u16]) {
    send(
        &vks.iter()
            .rev()
            .map(|&vk| key_input(vk, true))
            .collect::<Vec<_>>(),
    );
}

pub fn tap(vks: &[u16]) {
    let mut inputs: Vec<INPUT> = vks.iter().map(|&vk| key_input(vk, false)).collect();
    inputs.extend(vks.iter().rev().map(|&vk| key_input(vk, true)));
    send(&inputs);
}

pub fn media(key: MediaKey) {
    let vk = match key {
        MediaKey::PlayPause => 0xB3,
        MediaKey::Mute => 0xAD,
        MediaKey::Next => 0xB0,
        MediaKey::Prev => 0xB1,
        MediaKey::VolumeUp => 0xAF,
        MediaKey::VolumeDown => 0xAE,
    };
    tap(&[vk]);
}

fn wheel_input(amount: i32, horizontal: bool) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: amount as u32,
                dwFlags: if horizontal {
                    MOUSEEVENTF_HWHEEL
                } else {
                    MOUSEEVENTF_WHEEL
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// Sends a wheel event; `amount` is in `WHEEL_DELTA` units (120 = one notch, positive = up/right).
pub fn wheel(amount: i32, horizontal: bool) {
    if amount != 0 {
        send(&[wheel_input(amount, horizontal)]);
    }
}

/// `Ctrl+Wheel`; positive `notches` zoom in.
pub fn zoom(notches: i32) {
    if notches == 0 {
        return;
    }
    let mut inputs = vec![key_input(VK_CONTROL, false)];
    let step = if notches > 0 { 120 } else { -120 };
    inputs.extend((0..notches.abs()).map(|_| wheel_input(step, false)));
    inputs.push(key_input(VK_CONTROL, true));
    send(&inputs);
}

/// Opens a program, document, or URL on a short-lived STA thread (as `ShellExecute` expects).
pub fn launch(command: &str, args: &str) {
    let command = command.trim().to_owned();
    let args = args.trim().to_owned();
    if command.is_empty() {
        tracing::warn!("launch action has no command configured");
        return;
    }
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let file = HSTRING::from(command.as_str());
        let params = HSTRING::from(args.as_str());
        let params = if args.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(params.as_ptr())
        };
        let result = ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(file.as_ptr()),
            params,
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
        if result.0 as usize <= 32 {
            tracing::warn!(
                "failed to launch \"{command}\" (ShellExecute code {})",
                result.0 as usize
            );
        } else {
            tracing::info!("launched \"{command}\" {args}");
        }
    });
}

/// Smooth master-volume control through `IAudioEndpointVolume` on the default render device.
/// The calling thread must have COM initialised.
#[derive(Default)]
pub struct Volume {
    enumerator: Option<IMMDeviceEnumerator>,
}

impl Volume {
    fn endpoint(&mut self) -> windows::core::Result<IAudioEndpointVolume> {
        if self.enumerator.is_none() {
            self.enumerator =
                Some(unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? });
        }
        let enumerator = self.enumerator.as_ref().unwrap();
        // Resolve the default device every time so switching outputs is picked up immediately.
        unsafe {
            let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
            device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
        }
    }

    /// Adjusts the master volume by `delta` (scalar, e.g. `0.02` = +2%).
    pub fn adjust(&mut self, delta: f32) {
        let result = self.endpoint().and_then(|ep| unsafe {
            let level = (ep.GetMasterVolumeLevelScalar()? + delta).clamp(0.0, 1.0);
            ep.SetMasterVolumeLevelScalar(level, std::ptr::null())?;
            if delta > 0.0 && ep.GetMute()?.as_bool() {
                ep.SetMute(false, std::ptr::null())?;
            }
            Ok(level)
        });
        match result {
            Ok(level) => tracing::debug!("volume {:.0}%", level * 100.0),
            Err(e) => {
                tracing::warn!("volume change failed: {e}");
                self.enumerator = None;
            }
        }
    }
}

/// Applies the configured actions to decoded dialpad events.
pub struct Engine {
    cfg: Config,
    volume: Volume,
    /// Fractional remainder per dial (`[roller, large dial]`).
    accum: [f32; 2],
    /// Keys currently held down on behalf of a pressed button, keyed by CID.
    held: HashMap<u16, Vec<u16>>,
}

impl Engine {
    pub fn new(cfg: Config) -> Self {
        Self {
            cfg,
            volume: Volume::default(),
            accum: [0.0; 2],
            held: HashMap::new(),
        }
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }

    pub fn set_config(&mut self, cfg: Config) {
        self.release_all();
        self.accum = [0.0; 2];
        self.cfg = cfg;
    }

    /// Releases any keys still held by button mappings (used on pause, sleep, reload, quit).
    pub fn release_all(&mut self) {
        for (_, vks) in self.held.drain() {
            keys_up(&vks);
        }
    }

    pub fn on_button(&mut self, cid: u16, down: bool) {
        let Some(button) = self.cfg.buttons.get(cid).cloned() else {
            return;
        };
        if !down {
            if let Some(vks) = self.held.remove(&cid) {
                keys_up(&vks);
            }
            return;
        }
        match button.action {
            ButtonAction::Passthrough | ButtonAction::Disabled => {}
            ButtonAction::Keys => match parse_chord(&button.keys) {
                Ok(Chord(vks)) => {
                    keys_down(&vks);
                    if let Some(old) = self.held.insert(cid, vks) {
                        keys_up(&old);
                    }
                }
                Err(e) => tracing::warn!("button {cid:#06x}: {e}"),
            },
            ButtonAction::Media => media(button.media),
            ButtonAction::Command => launch(&button.command, &button.args),
        }
    }

    /// `dial_id` 0 = roller, 1 = large dial; `raw` is the signed `0x4610` delta.
    pub fn on_dial(&mut self, dial_id: u8, raw: i8) {
        let (dial, slot) = match dial_id {
            0 => (self.cfg.roller.clone(), 0),
            1 => (self.cfg.dial.clone(), 1),
            _ => return,
        };
        let units = effective_units(dial_id, &dial, raw);
        let acc = &mut self.accum[slot];
        if acc.signum() != units.signum() {
            *acc = 0.0;
        }
        match dial.action {
            DialAction::Disabled => {}
            DialAction::Volume => self.volume.adjust(units / 100.0),
            DialAction::VerticalScroll | DialAction::HorizontalScroll => {
                *acc += units * WHEEL_DELTA;
                let whole = acc.trunc();
                *acc -= whole;
                let horizontal = dial.action == DialAction::HorizontalScroll;
                // Clockwise scrolls down (vertical) or right (horizontal).
                wheel(
                    if horizontal {
                        whole as i32
                    } else {
                        -whole as i32
                    },
                    horizontal,
                );
            }
            DialAction::Zoom => {
                *acc += units;
                let whole = acc.trunc();
                *acc -= whole;
                zoom(whole as i32);
            }
            DialAction::Keys => {
                *acc += units;
                let whole = acc.trunc();
                *acc -= whole;
                let chord = if whole > 0.0 {
                    &dial.cw_keys
                } else {
                    &dial.ccw_keys
                };
                if whole != 0.0 {
                    match parse_chord(chord) {
                        Ok(Chord(vks)) => (0..whole.abs() as u32).for_each(|_| tap(&vks)),
                        Err(e) => tracing::warn!("dial {dial_id}: {e}"),
                    }
                }
            }
        }
    }
}

/// Raw `0x4610` units that make up one logical "step". The large dial is smooth and
/// high-resolution (192 units per revolution measured), so one step is 1/24 turn.
pub const LARGE_DIAL_UNITS_PER_STEP: f32 = 8.0;
/// The roller is also smooth; a short swipe measured ~14 units, so one step is ~1/4 swipe.
pub const ROLLER_UNITS_PER_STEP: f32 = 4.0;

/// Signed number of (possibly fractional) steps for one raw delta, scaled by `step`
/// (positive = clockwise / increase).
pub fn effective_units(dial_id: u8, dial: &DialConfig, raw: i8) -> f32 {
    let sign = if dial.invert { -1.0 } else { 1.0 };
    let per_step = if dial_id == 0 {
        ROLLER_UNITS_PER_STEP
    } else {
        LARGE_DIAL_UNITS_PER_STEP
    };
    raw as f32 * sign * dial.step / per_step
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_chords_and_egui_key_names() {
        assert_eq!(
            parse_chord("Ctrl+Shift+Z").unwrap().0,
            vec![0x11, 0x10, b'Z' as u16]
        );
        assert_eq!(parse_chord("win + tab").unwrap().0, vec![0x5B, 0x09]);
        assert_eq!(parse_chord("Alt+F4").unwrap().0, vec![0x12, 0x73]);
        assert_eq!(parse_chord("Ctrl+Down").unwrap().0, vec![0x11, 0x28]);
        assert_eq!(parse_chord("Ctrl++").unwrap().0, vec![0x11, 0xBB]);
        assert_eq!(parse_chord("Ctrl").unwrap().0, vec![0x11]);
        assert_eq!(parse_chord("MediaPlayPause").unwrap().0, vec![0xB3]);
    }

    #[test]
    fn rejects_bad_chords() {
        assert!(parse_chord("").is_err());
        assert!(parse_chord("Ctrl+A+B").is_err());
        assert!(parse_chord("Ctrl+Nope").is_err());
        assert!(parse_chord("Ctrl+").is_err());
    }

    #[test]
    fn scales_raw_deltas_to_steps_and_inverts_roller_by_default() {
        // 16 raw units on the large dial = 2 steps = 4% volume at the default 2%/step.
        assert_eq!(effective_units(1, &DialConfig::large_dial(), 16), 4.0);
        assert_eq!(effective_units(0, &DialConfig::roller(), 8), -2.0);
    }
}
