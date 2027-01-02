# Changelog

All notable changes to this project are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.1.1] - 2027-01-02

### Fixed

- Buttons and dials no longer stop working after the dialpad wakes up
  when another copy of Rusty Dial is running in a different Windows session,
  such as a Remote Desktop or switched-user session.
  Only the copy in the local session, at the computer the dialpad is connected to, now uses the dialpad.
  Copies in Remote Desktop sessions show *Inactive for remote sessions* in the tray,
  copies in switched-out sessions show *Controlled by another session*,
  and neither opens the settings window.

## [0.1.0] - 2027-01-01

### Added

- First version of Rusty Dial: a Windows 11 tray app that remaps the Logitech MX Creative Dialpad over HID++ 2.0,
  over Bluetooth LE or a Logi Bolt receiver.
- Large dial and roller actions: system volume (with the Windows volume overlay), vertical or horizontal scroll,
  zoom, key chords, or disabled.
- Button actions: passthrough, key chord, media key, launch a program, or disabled.
- Automatic re-apply after the dialpad wakes up or reconnects.
- Settings window that saves every change automatically, follows the Windows light or dark theme
  (with a toggle to switch), and links to the project on GitHub.
- `--listen` mode for checking raw hardware events.
- Inno Setup installer and uninstaller, with optional *Start with Windows*.

[Unreleased]: https://github.com/eladavron/rusty-dial/compare/v0.1.1...HEAD
[0.1.1]: https://github.com/eladavron/rusty-dial/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/eladavron/rusty-dial/releases/tag/v0.1.0
