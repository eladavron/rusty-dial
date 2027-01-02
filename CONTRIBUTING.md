# Contributing to Rusty Dial

Thanks for your interest in improving Rusty Dial!
Bug reports, hardware findings, and pull requests are all welcome.

## Getting started

1. Install Rust with the MSVC toolchain on Windows 10 or 11.
2. Clone the repository and build it:

   ```powershell
   cargo build      # debug build, keeps a console for logs
   cargo test
   ```

3. To build the installer, see [README.md](README.md#installer).

## Before opening a pull request

Run the same checks as CI:

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

- Keep changes focused; unrelated clean-ups belong in a separate pull request.
- Add a short entry under *Unreleased* in [CHANGELOG.md](CHANGELOG.md) for user-visible changes.
  When a version is tagged, its changelog section becomes the text of the GitHub release.
- Update [README.md](README.md) when behaviour, options, or the config format change.

## Testing on hardware

HID++ behaviour can only be confirmed on a real MX Creative Dialpad.
Quit the tray app, then run `rusty-dial.exe --listen` (or `cargo run -- --listen`)
to see the raw `[button]`, `[roller]`, `[dial]`, and `[status]` events.
Please mention in your pull request whether you tested over Bluetooth LE or a Logi Bolt receiver.

## AI-assisted contributions

This project was largely written with an AI assistant (see [AI_NOTICE.md](AI_NOTICE.md)).
AI-assisted contributions are welcome, as long as you have reviewed and tested them yourself
and can explain the change.

## Licence

By contributing, you agree that your contributions are dual-licensed under
[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), as described in the [README](README.md#license).

## Code of conduct

Everyone taking part is expected to follow the [Code of Conduct](CODE_OF_CONDUCT.md).
