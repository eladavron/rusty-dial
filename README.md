# Rusty Dial

[![CI](https://github.com/eladavron/rusty-dial/actions/workflows/ci.yml/badge.svg)](https://github.com/eladavron/rusty-dial/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)

A small, standalone Windows 11 system-tray app, written in Rust,
that enables and remaps the **Logitech MX Creative Dialpad** (`046d:bc00`) over HID++ 2.0.\
It needs no Logi Options+, runs quietly alongside [OpenLogi](https://github.com/AprilNEA/OpenLogi),
and has a compact settings window for the large dial, the roller, and the four buttons.

> **Unofficial project.**
> Not affiliated with, endorsed by, or supported by Logitech.
> See [AI_NOTICE.md](AI_NOTICE.md) for the Use of AI notice.

## Features

- Works over **Bluetooth LE** (direct) and the **Logi Bolt** receiver (`046d:c548`, device slots 1–6).
- Large dial and roller: system volume (with the Windows volume overlay), vertical scroll, horizontal scroll,
  zoom (`Ctrl`+wheel), custom key chords for clockwise and counter-clockwise, or disabled.
  Each has a sensitivity slider and an *Invert* checkbox.
- Four buttons (Back `0x0053`, Forward `0x0056`, Button 6 `0x0059`, Button 7 `0x005A`):
  passthrough (native behaviour, not diverted), key chord (held while pressed),
  media key, launch a program, document, or URL, or disabled.
- Re-applies everything automatically when the dialpad wakes up or reconnects.
- Settings window that saves every change as soon as you make it, and applies it to the running tray app.
- Tray menu: status, *Pause / Resume Remapping*, *Start with Windows*, *Configure…*,
  *Open Config Folder*, and *Quit* (releases the device cleanly).
- About 6 MB of private memory while idle in the tray.
  The settings window runs as a separate short-lived process, so the tray app never holds a GPU context.

## Install

Download `RustyDial-Setup-<version>.exe` from the [releases page](https://github.com/eladavron/rusty-dial/releases) and run it,
or build it yourself (see [Build](#build)).\
The installer is per-user, so it needs no administrator rights.
It installs to `%LOCALAPPDATA%\Programs\Rusty Dial`,
and can optionally enable *Start with Windows* and add a desktop shortcut.

To uninstall, use *Settings > Apps > Installed apps > Rusty Dial*.\
The uninstaller quits the running app (releasing the dialpad), removes the program files,
the Start menu entry, and the auto-start registry values,
and asks whether to delete your settings and logs as well.

## Build

Requirements: Windows 10 1809 or later (Windows 11 recommended), and Rust with the MSVC toolchain.

```powershell
cargo build --release          # target\release\rusty-dial.exe (no console window)
cargo test                     # protocol, chord parser, and config unit tests
```

Debug builds (`cargo build`) keep the console, which is handy during development.

### Installer

The installer uses [Inno Setup 6](https://jrsoftware.org/isinfo.php),
and the licence bundle uses [cargo-about](https://github.com/EmbarkStudios/cargo-about).

```powershell
winget install JRSoftware.InnoSetup
cargo install cargo-about --locked --features cli
pwsh installer\build-installer.ps1    # dist\RustyDial-Setup-<version>.exe
```

The script builds the release binary, regenerates [THIRD-PARTY-LICENSES.html](THIRD-PARTY-LICENSES.html),
and compiles [installer/rusty-dial.iss](installer/rusty-dial.iss).

## Verify your hardware with `--listen`

Before mapping actions, check that the dialpad is detected and that events arrive.

1. Quit the tray app if it is running (tray menu > *Quit*, or `rusty-dial.exe --quit`).
   Listen mode refuses to start while the tray app owns the device.
2. Run listen mode from a terminal:

   ```powershell
   cargo run -- --listen
   # or, with a release build or an installed copy:
   & "$env:LOCALAPPDATA\Programs\Rusty Dial\rusty-dial.exe" --listen
   ```

3. Turn the large dial and the roller, and press each button.
   You should see lines like these:

   ```text
   [status] found MX Creative Dialpad via BLE (device index 0xff); features: 0x4610@13, 0x1B04@10, 0x1D4B@4
   [status] Connected (BLE)
   [dial] delta +3
   [roller] delta -2
   [button] 0x0059 (Button 6) down
   [button] 0x0059 (Button 6) up
   ```

4. Press `Ctrl+C` (or run `rusty-dial.exe --quit` from another terminal) to stop.
   Diversions are released on exit.

While listening, all four buttons are diverted and no actions run, so Back and Forward don't navigate.\
Unknown `0x4610` notifications are printed as `[4610] unexpected event …` with their hex payload.
If the dialpad is asleep, touch it; it is picked up within a few seconds.

## Command-line options

| Option | Effect |
| --- | --- |
| *(none)* | Start in the tray and open the settings window. If the app is already running, only the settings window opens. |
| `--minimized` | Start silently in the tray. The *Start with Windows* entry uses this. |
| `--settings` | Open only the settings window. |
| `--listen` | Print raw `[button]`, `[roller]`, `[dial]`, and `[status]` events to the console without running actions. |
| `--quit` | Ask a running instance (tray or `--listen`) to release the device and exit. |
| `--help` | Show usage. |

## Configuration

Settings live in a human-readable TOML file:

- **Config:** `%APPDATA%\RustyDial\config.toml`
- **Logs:** `%LOCALAPPDATA%\RustyDial\logs\` (`tray.*.log`, `settings.*.log`, and `listen.*.log`; rotated daily, 7 kept)

Use the tray menu > *Open Config Folder* to jump there.\
The settings window saves each change as soon as it is complete:
selections and checkboxes immediately, sliders when you release them,
and text fields when you press `Enter` or leave the field.
Each save tells the running tray app to reload at once, which also re-applies the button diversions.
If you edit the file by hand, restart the app to apply it.

The defaults are:

```toml
[dial]                      # large dial (0x4610 dial_id 1)
action = "volume"
step = 2.0                  # 2% per step; one step = 1/24 turn (8 raw units)
invert = false

[roller]                    # roller (0x4610 dial_id 0)
action = "vertical_scroll"
step = 1.0                  # 1 wheel notch per step; one step = 4 raw units
invert = true               # the roller reports the opposite sign to the large dial

[buttons.back]              # 0x0053
action = "passthrough"

[buttons.forward]           # 0x0056
action = "passthrough"

[buttons.button_6]          # 0x0059
action = "media"
media = "play_pause"

[buttons.button_7]          # 0x005A
action = "media"
media = "mute"
```

| Setting | Values |
| --- | --- |
| Dial `action` | `volume`, `vertical_scroll`, `horizontal_scroll`, `zoom`, `keys`, `disabled` |
| Dial `step` | Percent (volume), wheel notches (scroll and zoom), or chord repeats (keys) per step. Fractions accumulate; volume changes in 2% volume-key presses. |
| Dial `cw_keys` / `ccw_keys` | Chords for `action = "keys"`, for example `"Ctrl+Shift+Z"` |
| Button `action` | `passthrough`, `keys`, `media`, `command`, `disabled` |
| Button `keys` | Chord held down while the button is pressed, for example `"Ctrl+C"` or `"Win+Tab"` |
| Button `media` | `play_pause`, `mute`, `next`, `prev`, `volume_up`, `volume_down` |
| Button `command` / `args` | Program, document, or URL opened with `ShellExecute`, plus optional arguments |

Chord names are case-insensitive: `Ctrl`, `Alt`, `Shift`, and `Win` modifiers,
plus `A`–`Z`, `0`–`9`, `F1`–`F24`, `Enter`, `Escape`, `Tab`, `Space`, arrows (`Up`, `Down`, `Left`, `Right`),
`Home`, `End`, `PageUp`, `PageDown`, `Insert`, `Delete`, punctuation names such as `Minus` or `Comma`,
and media keys such as `MediaPlayPause`.
The settings window can record a chord for you, but type `Win+` by hand because the Windows key can't be captured.

## How it works

- **Transport:** [hidapi](https://github.com/ruabmbua/hidapi-rs) opens the vendor HID++ collection with shared access,
  so the app coexists with OpenLogi and other HID++ tools.
  - Bluetooth LE: PID `0xBC00`, usage page `0xFF43`, usage `0x0202`, device index `0xFF`.
  - Bolt: PID `0xC548`, usage page `0xFF00`, long-report usage `0x0002`, device indices 1–6.
    The short-report collection (usage `0x0001`) is also read, to catch HID++ 1.0 errors and connection notices.
- **Framing:** 20-byte long reports (`0x11`), with software ID `0x0A` on requests,
  so replies are kept apart from device notifications (software ID 0).
  HID++ 2.0 errors (`0xFF`) and HID++ 1.0 errors (`0x8F`) are both handled.
- **Features** are looked up at runtime through `IRoot` (`0x0000`); no indices are hard-coded.
  - `0x1B04` Reprog Controls v4: `setCidReporting` diverts (flags `0x03`) or releases (`0x02`) each non-passthrough button.
    `divertedButtonsEvent` snapshots are turned into down and up events.
  - `0x4610` dial (this device has no `0x4600` Crown): reporting is enabled for `dial_id` 0 (roller) and 1 (large dial).
    Notifications carry `dial_id` in byte 4 and a signed delta in byte 5.
  - `0x1D4B` Wireless Device Status: any notification (wake or reconnect) clears the button state
    and re-applies diversions and dial reporting.
- **Output:** Win32 `SendInput` for keys, media keys, wheel, horizontal wheel, and `Ctrl`+wheel.
  Volume uses the volume keys, so Windows shows its volume overlay; each press moves the volume 2%.
- **Single instance:** a named mutex prevents two tray apps in the same Windows session from fighting over diversions.
  Across sessions (Remote Desktop or switched users), only the copy in the local session uses the dialpad.
  Named events carry *reload* and *quit* requests between the tray app, the settings window, and the installer.

## Troubleshooting

- **Status says *Sleeping / Disconnected*:** touch the dialpad to wake it.
  It is re-detected within about 5 seconds, and the settings are re-applied.
- **Status says *Inactive for remote sessions* or *Controlled by another session*:**
  this copy runs in a Remote Desktop or switched-out session,
  so it leaves the dialpad to the session at the computer it's connected to.
  Use the dialpad and its settings from that session.
- **Keys don't reach some windows:** Windows blocks injected input into apps running as administrator
  (UIPI) and on secure desktops such as the sign-in screen.
- **Back and Forward stopped working:** another tool (or a crashed listen session) may have left them diverted.
  Run `rusty-dial.exe --listen` and stop it with `Ctrl+C`, or power-cycle the dialpad; diversions reset on reconnect.
- **Check the logs** in `%LOCALAPPDATA%\RustyDial\logs`.

## Contributing

Issues and pull requests are welcome; see [CONTRIBUTING.md](CONTRIBUTING.md) and the [Code of Conduct](CODE_OF_CONDUCT.md).\
Please report security problems privately, as described in [SECURITY.md](SECURITY.md).
Notable changes are listed in [CHANGELOG.md](CHANGELOG.md).

## Credits

Rusty Dial is built on these open-source projects, among others:

- [hidapi](https://github.com/ruabmbua/hidapi-rs) (MIT), Rust bindings for the [HIDAPI](https://github.com/libusb/hidapi) C library (BSD-3-Clause)
- [tray-icon](https://github.com/tauri-apps/tray-icon) and [muda](https://github.com/tauri-apps/muda) (MIT or Apache-2.0), by the Tauri team
- [eframe / egui](https://github.com/emilk/egui) (MIT or Apache-2.0), by Emil Ernerfeldt and contributors
- [windows](https://github.com/microsoft/windows-rs) (MIT or Apache-2.0), by Microsoft
- [serde](https://github.com/serde-rs/serde) and [toml](https://github.com/toml-rs/toml) (MIT or Apache-2.0)
- [directories](https://github.com/soc/directories-rs) (MIT or Apache-2.0)
- [auto-launch](https://github.com/zzzgydi/auto-launch) (MIT)
- [single-instance](https://github.com/WLBF/single-instance) (MIT)
- [tracing](https://github.com/tokio-rs/tracing), tracing-appender, and tracing-subscriber (MIT)
- [anyhow](https://github.com/dtolnay/anyhow) (MIT or Apache-2.0)
- [winresource](https://github.com/BenjaminRi/winresource) (MIT), build-time icon and manifest embedding
- [resvg](https://github.com/linebender/resvg) (Apache-2.0 OR MIT), which rasterises the GitHub mark at build time
- The GitHub mark from [Primer Octicons](https://github.com/primer/octicons) (MIT), used for the project link in the settings window
- [Inno Setup](https://jrsoftware.org/isinfo.php) by Jordan Russell and Martijn Laan, for the installer
- [cargo-about](https://github.com/EmbarkStudios/cargo-about) by Embark Studios, for the licence bundle

The HID++ 2.0 feature details build on public community research,
notably [Solaar](https://github.com/pwr-Solaar/Solaar) and [OpenLogi](https://github.com/AprilNEA/OpenLogi).\
[THIRD-PARTY-LICENSES.html](THIRD-PARTY-LICENSES.html) lists every bundled crate with its full licence text.

## Use of AI

This project was created with the help of AI:
most of the code and documentation was written by an AI coding assistant under human direction,
and tested against real hardware.
See [AI_NOTICE.md](AI_NOTICE.md) for details.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT), at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this project,
as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

## Trademarks

Rusty Dial is an independent, unofficial project.
It is not affiliated with, endorsed by, or supported by Logitech.
"Logitech", "Logi", "MX", and "Bolt" are trademarks of Logitech International S.A.
They are used here only to describe the hardware this tool works with.