//! Compact `eframe`/`egui` settings window, run as a short-lived `--settings` process.
//! Every change is saved to `config.toml` as soon as it is complete and pushed to the tray app.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Key, Margin, Modifiers, Pos2, RichText, Sense,
    Stroke, TextStyle, Theme, vec2,
};

use crate::actions::{self, parse_chord};
use crate::config::{
    self, APP_DISPLAY_NAME, ButtonAction, ButtonConfig, Config, DialAction, DialConfig, MediaKey,
    REPO_URL,
};
use crate::{icon_art, ipc};

pub const WINDOW_TITLE: &str = "Rusty Dial Settings";

const ACCENT: Color32 = Color32::from_rgb(0x2F, 0x8F, 0xF0);
const ACCENT_STRONG: Color32 = Color32::from_rgb(0x1F, 0x6F, 0xD0);
const HEADER_TEXT_DIM: Color32 = Color32::from_rgb(0xD6, 0xE8, 0xFF);
const OK_GREEN: Color32 = Color32::from_rgb(0x2E, 0xA0, 0x62);
const ERROR_RED: Color32 = Color32::from_rgb(0xE0, 0x50, 0x50);

/// GitHub mark (Primer Octicons, MIT) rasterised by `build.rs` as a square alpha mask.
const GITHUB_MARK_PX: usize = 48;
const GITHUB_MARK: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/github-mark.alpha"));

pub fn run() -> anyhow::Result<()> {
    let (cfg, load_error) = match config::load_checked() {
        Ok(cfg) => (cfg, None),
        Err(e) => (Config::default(), Some(format!("{e:#}"))),
    };
    let icon = egui::IconData {
        rgba: icon_art::render_rgba(64, icon_art::ACCENT_CONNECTED),
        width: 64,
        height: 64,
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(WINDOW_TITLE)
            .with_inner_size([860.0, 600.0])
            .with_min_inner_size([760.0, 460.0])
            .with_icon(icon),
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        WINDOW_TITLE,
        options,
        Box::new(|cc| {
            apply_theme(&cc.egui_ctx);
            Ok(Box::new(SettingsApp::new(&cc.egui_ctx, cfg, load_error)))
        }),
    )
    .map_err(|e| anyhow::anyhow!("settings window failed: {e}"))
}

// ---------------------------------------------------------------------------------------------
// Theme and hand-drawn icons (the bundled fonts lack most symbol glyphs)
// ---------------------------------------------------------------------------------------------

struct Palette {
    background: Color32,
    card: Color32,
    card_stroke: Color32,
    control: Color32,
    control_hover: Color32,
    field: Color32,
    text: Color32,
    strong: Color32,
    weak: Color32,
}

fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            background: Color32::from_rgb(0x12, 0x15, 0x1B),
            card: Color32::from_rgb(0x1C, 0x21, 0x29),
            card_stroke: Color32::from_rgb(0x2B, 0x32, 0x3D),
            control: Color32::from_rgb(0x27, 0x2E, 0x39),
            control_hover: Color32::from_rgb(0x32, 0x3B, 0x48),
            field: Color32::from_rgb(0x10, 0x13, 0x18),
            text: Color32::from_rgb(0xE6, 0xEA, 0xF0),
            strong: Color32::WHITE,
            weak: Color32::from_rgb(0x8E, 0x98, 0xA8),
        }
    } else {
        Palette {
            background: Color32::from_rgb(0xE4, 0xEA, 0xF3),
            card: Color32::WHITE,
            card_stroke: Color32::from_rgb(0xCC, 0xD5, 0xE2),
            control: Color32::from_rgb(0xE8, 0xEE, 0xF7),
            control_hover: Color32::from_rgb(0xD6, 0xE3, 0xF6),
            field: Color32::from_rgb(0xF6, 0xF8, 0xFC),
            text: Color32::from_rgb(0x1A, 0x20, 0x2B),
            strong: Color32::from_rgb(0x0B, 0x10, 0x18),
            weak: Color32::from_rgb(0x5C, 0x67, 0x78),
        }
    }
}

fn apply_theme(ctx: &egui::Context) {
    for theme in [Theme::Light, Theme::Dark] {
        let dark = theme == Theme::Dark;
        let p = palette(dark);
        ctx.style_mut_of(theme, |style| {
            style
                .text_styles
                .insert(TextStyle::Body, FontId::proportional(14.5));
            style
                .text_styles
                .insert(TextStyle::Button, FontId::proportional(14.5));
            style
                .text_styles
                .insert(TextStyle::Heading, FontId::proportional(17.0));
            style
                .text_styles
                .insert(TextStyle::Small, FontId::proportional(12.5));
            style.spacing.item_spacing = vec2(10.0, 8.0);
            style.spacing.button_padding = vec2(10.0, 5.0);
            style.spacing.interact_size.y = 26.0;
            style.spacing.slider_width = 130.0;

            let v = &mut style.visuals;
            v.panel_fill = p.background;
            v.window_fill = p.card;
            v.extreme_bg_color = p.field;
            v.faint_bg_color = p.control;
            v.override_text_color = Some(p.text);
            v.weak_text_color = Some(p.weak);
            v.hyperlink_color = if dark { ACCENT } else { ACCENT_STRONG };
            v.selection.bg_fill = ACCENT;
            v.selection.stroke = Stroke::new(1.5, Color32::WHITE);
            v.slider_trailing_fill = true;
            v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.card_stroke);
            for (w, fill) in [
                (&mut v.widgets.inactive, p.control),
                (&mut v.widgets.hovered, p.control_hover),
                (&mut v.widgets.active, ACCENT),
                (&mut v.widgets.open, p.control_hover),
            ] {
                w.bg_fill = fill;
                w.weak_bg_fill = fill;
                w.corner_radius = CornerRadius::same(6);
            }
            v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.card_stroke);
            v.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
            v.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT_STRONG);
            v.widgets.active.fg_stroke = Stroke::new(1.5, Color32::WHITE);
        });
    }
}

fn check_icon(ui: &mut egui::Ui, color: Color32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
    let c = rect.center();
    let stroke = Stroke::new(2.2, color);
    let (a, b, d) = (
        c + vec2(-5.0, 0.5),
        c + vec2(-1.5, 4.0),
        c + vec2(5.5, -4.5),
    );
    ui.painter().line_segment([a, b], stroke);
    ui.painter().line_segment([b, d], stroke);
    response
}

fn warning_icon(ui: &mut egui::Ui) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 7.5, ERROR_RED);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        "!",
        FontId::proportional(12.0),
        Color32::WHITE,
    );
    response
}

fn paint_sun(painter: &egui::Painter, c: Pos2, color: Color32) {
    painter.circle_filled(c, 4.5, color);
    for i in 0..8 {
        let dir = egui::Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4);
        painter.line_segment([c + dir * 7.0, c + dir * 9.5], Stroke::new(1.8, color));
    }
}

fn paint_moon(painter: &egui::Painter, c: Pos2, color: Color32, background: Color32) {
    painter.circle_filled(c, 8.0, color);
    painter.circle_filled(c + vec2(4.0, -3.5), 6.5, background);
}

/// A titled, rounded content card. The subtitle sits on the title line to save height.
fn card(ui: &mut egui::Ui, title: &str, subtitle: &str, add: impl FnOnce(&mut egui::Ui)) {
    let p = palette(ui.visuals().dark_mode);
    egui::Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.card_stroke))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(4.0, 18.0), Sense::hover());
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(2), ACCENT);
                ui.label(RichText::new(title).heading().color(p.strong));
                if !subtitle.is_empty() {
                    ui.label(RichText::new(subtitle).small().weak());
                }
            });
            ui.add_space(4.0);
            add(ui);
        });
}

// ---------------------------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------------------------

/// Which chord field is currently recording key presses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CaptureTarget {
    DialCw,
    DialCcw,
    RollerCw,
    RollerCcw,
    Button(usize),
}

enum Status {
    Idle,
    Saved { applied: bool },
    Error(String),
}

struct SettingsApp {
    cfg: Config,
    saved: Config,
    autostart: bool,
    capture: Option<CaptureTarget>,
    /// Set by widgets whose edit is complete (selection made, slider released, focus left).
    commit: bool,
    confirm_defaults: bool,
    status: Status,
    logo: egui::TextureHandle,
    github: egui::TextureHandle,
}

impl SettingsApp {
    fn new(ctx: &egui::Context, cfg: Config, load_error: Option<String>) -> Self {
        let logo = ctx.load_texture(
            "logo",
            egui::ColorImage::from_rgba_unmultiplied(
                [96, 96],
                &icon_art::render_rgba(96, icon_art::ACCENT_CONNECTED),
            ),
            egui::TextureOptions::LINEAR,
        );
        let white_mark: Vec<u8> = GITHUB_MARK.iter().flat_map(|&a| [a, a, a, a]).collect();
        let github = ctx.load_texture(
            "github-mark",
            egui::ColorImage::from_rgba_premultiplied(
                [GITHUB_MARK_PX, GITHUB_MARK_PX],
                &white_mark,
            ),
            egui::TextureOptions::LINEAR,
        );
        Self {
            saved: cfg.clone(),
            cfg,
            autostart: config::autostart_enabled(),
            capture: None,
            commit: false,
            confirm_defaults: false,
            status: match load_error {
                Some(e) => Status::Error(format!(
                    "{e}. Showing defaults; your next change overwrites the file."
                )),
                None => Status::Idle,
            },
            logo,
            github,
        }
    }

    fn chord_mut(&mut self, target: CaptureTarget) -> &mut String {
        match target {
            CaptureTarget::DialCw => &mut self.cfg.dial.cw_keys,
            CaptureTarget::DialCcw => &mut self.cfg.dial.ccw_keys,
            CaptureTarget::RollerCw => &mut self.cfg.roller.cw_keys,
            CaptureTarget::RollerCcw => &mut self.cfg.roller.ccw_keys,
            CaptureTarget::Button(i) => &mut self.cfg.buttons.entries_mut()[i].2.keys,
        }
    }

    /// Consumes the next key press while recording, so it doesn't also activate a widget.
    fn handle_capture(&mut self, ctx: &egui::Context) {
        let Some(target) = self.capture else { return };
        let pressed = ctx.input_mut(|i| {
            let mut found = None;
            i.events.retain(|e| match e {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if found.is_none() => {
                    found = Some((*key, *modifiers));
                    false
                }
                egui::Event::Text(_) => false,
                _ => true,
            });
            found
        });
        if let Some((key, mods)) = pressed {
            self.capture = None;
            if key == Key::Escape && mods.is_none() {
                return;
            }
            *self.chord_mut(target) = chord_text(key, mods);
            self.commit = true;
        }
    }

    fn validate(&self) -> Result<(), String> {
        let check = |what: &str, s: &str| parse_chord(s).map_err(|e| format!("{what}: {e}"));
        for (name, dial) in [("Large dial", &self.cfg.dial), ("Roller", &self.cfg.roller)] {
            if dial.action == DialAction::Keys {
                check(&format!("{name} clockwise"), &dial.cw_keys)?;
                check(&format!("{name} counter-clockwise"), &dial.ccw_keys)?;
            }
        }
        for (_, label, b) in self.cfg.buttons.entries() {
            match b.action {
                ButtonAction::Keys => check(label, &b.keys).map(|_| ())?,
                ButtonAction::Command if b.command.trim().is_empty() => {
                    return Err(format!("{label}: enter a program, file, or URL"));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Writes `config.toml` and tells the tray app to reload, if anything changed and is valid.
    fn persist(&mut self) {
        if self.cfg == self.saved {
            return;
        }
        if let Err(e) = self.validate() {
            self.status = Status::Error(format!("Not saved yet: {e}"));
            return;
        }
        match config::save(&self.cfg) {
            Ok(()) => {
                self.saved = self.cfg.clone();
                self.status = Status::Saved {
                    applied: ipc::send(ipc::Signal::Reload),
                };
            }
            Err(e) => self.status = Status::Error(format!("{e:#}")),
        }
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        egui::Frame::new()
            .fill(ACCENT_STRONG)
            .inner_margin(Margin::symmetric(18, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(egui::Image::new((self.logo.id(), vec2(40.0, 40.0))));
                    ui.vertical(|ui| {
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(APP_DISPLAY_NAME)
                                .size(21.0)
                                .color(Color32::WHITE),
                        );
                        ui.label(
                            RichText::new(format!(
                                "MX Creative Dialpad remapper · v{}",
                                env!("CARGO_PKG_VERSION")
                            ))
                            .small()
                            .color(HEADER_TEXT_DIM),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        self.theme_toggle(ui);
                        ui.add_space(8.0);
                        self.github_link(ui);
                    });
                });
            });
    }

    /// Sun/moon button; the window starts in the system theme and this just flips it.
    fn theme_toggle(&self, ui: &mut egui::Ui) {
        let dark = ui.visuals().dark_mode;
        let (rect, response) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
        // Opaque, so the moon's cut-out can be painted in exactly the same colour.
        let background = if response.hovered() {
            let hover = ACCENT_STRONG.lerp_to_gamma(Color32::WHITE, 0.16);
            ui.painter().rect_filled(rect, CornerRadius::same(6), hover);
            hover
        } else {
            ACCENT_STRONG
        };
        if dark {
            paint_sun(ui.painter(), rect.center(), Color32::WHITE);
        } else {
            paint_moon(ui.painter(), rect.center(), Color32::WHITE, background);
        }
        let response = response
            .on_hover_text(if dark {
                "Switch to light mode"
            } else {
                "Switch to dark mode"
            })
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.clicked() {
            ui.ctx()
                .set_theme(if dark { Theme::Light } else { Theme::Dark });
        }
    }

    fn github_link(&self, ui: &mut egui::Ui) {
        let text = ui
            .add(
                egui::Label::new(RichText::new("GitHub").color(Color32::WHITE))
                    .sense(Sense::click()),
            )
            .on_hover_text(REPO_URL)
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let mark = ui
            .add(egui::Image::new((self.github.id(), vec2(22.0, 22.0))).sense(Sense::click()))
            .on_hover_text(REPO_URL)
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if text.clicked() || mark.clicked() {
            actions::launch(REPO_URL, "");
        }
    }

    fn footer(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let toggle = ui
                .checkbox(&mut self.autostart, "Start with Windows")
                .on_hover_text(
                    "Adds a per-user Run entry that starts the tray app with --minimized.",
                );
            if toggle.changed() {
                match config::set_autostart(self.autostart) {
                    Ok(()) => {
                        self.status = Status::Saved {
                            applied: ipc::send(ipc::Signal::Reload),
                        };
                    }
                    Err(e) => {
                        self.autostart = config::autostart_enabled();
                        self.status = Status::Error(format!("{e:#}"));
                    }
                }
            }
            ui.separator();
            match &self.status {
                Status::Error(e) => {
                    warning_icon(ui);
                    ui.colored_label(ERROR_RED, e);
                }
                _ if self.cfg != self.saved => {
                    ui.weak("Editing… saved on Enter or when you leave the field");
                }
                Status::Saved { applied } => {
                    check_icon(ui, OK_GREEN);
                    let label = ui.colored_label(
                        OK_GREEN,
                        if *applied {
                            "Saved and applied"
                        } else {
                            "Saved"
                        },
                    );
                    if !applied {
                        label.on_hover_text(
                            "The tray app isn't running; it uses these settings when it starts.",
                        );
                    }
                }
                Status::Idle => {
                    ui.weak("Changes are saved automatically");
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Close").clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
                let label = if self.confirm_defaults {
                    RichText::new("Click again to reset").color(ERROR_RED)
                } else {
                    RichText::new("Restore defaults")
                };
                let reset = ui.button(label).on_hover_text(
                    "Reset every mapping to its default (Start with Windows is kept)",
                );
                if reset.clicked() {
                    if self.confirm_defaults {
                        self.cfg = Config::default();
                        self.commit = true;
                    }
                    self.confirm_defaults = !self.confirm_defaults;
                } else if self.confirm_defaults && ui.input(|i| i.pointer.any_click()) {
                    self.confirm_defaults = false;
                }
                if let Ok(dir) = config::config_dir()
                    && ui
                        .link("Settings folder")
                        .on_hover_text(dir.join("config.toml").display().to_string())
                        .clicked()
                {
                    let _ = std::fs::create_dir_all(&dir);
                    actions::launch(&dir.display().to_string(), "");
                }
            });
        });
        ui.add_space(6.0);
    }
}

fn chord_text(key: Key, mods: Modifiers) -> String {
    let mut parts = Vec::new();
    if mods.ctrl {
        parts.push("Ctrl");
    }
    if mods.alt {
        parts.push("Alt");
    }
    if mods.shift {
        parts.push("Shift");
    }
    parts.push(key.name());
    parts.join("+")
}

/// A combo box over `options`; returns `true` when the user picked a different value.
fn combo<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id: impl egui::AsIdSalt,
    value: &mut T,
    options: &[T],
    label: fn(T) -> &'static str,
    width: f32,
) -> bool {
    let before = *value;
    egui::ComboBox::from_id_salt(id)
        .selected_text(label(*value))
        .width(width)
        .show_ui(ui, |ui| {
            for &o in options {
                ui.selectable_value(value, o, label(o));
            }
        });
    *value != before
}

/// Single-line text field; returns `true` when editing finishes (Enter or focus lost).
fn text_field(ui: &mut egui::Ui, text: &mut String, hint: &str, width: f32) -> bool {
    ui.add(
        egui::TextEdit::singleline(text)
            .hint_text(hint)
            .desired_width(width),
    )
    .lost_focus()
}

fn chord_field(
    ui: &mut egui::Ui,
    text: &mut String,
    target: CaptureTarget,
    capture: &mut Option<CaptureTarget>,
) -> bool {
    let mut commit = false;
    ui.horizontal(|ui| {
        let recording = *capture == Some(target);
        commit = text_field(ui, text, "e.g. Ctrl+Shift+Z", 130.0);
        let label = if recording { "Press keys…" } else { "Record" };
        let button = ui
            .add(egui::Button::new(label).selected(recording))
            .on_hover_text(
                "Click, then press the key combination (Esc cancels). \
                 Type \"Win+\" by hand for the Windows key.",
            );
        if button.clicked() {
            *capture = if recording { None } else { Some(target) };
        }
        if !text.trim().is_empty()
            && let Err(e) = parse_chord(text)
        {
            warning_icon(ui).on_hover_text(e);
        }
    });
    commit
}

fn dial_section(
    ui: &mut egui::Ui,
    id: &str,
    dial: &mut DialConfig,
    targets: (CaptureTarget, CaptureTarget),
    capture: &mut Option<CaptureTarget>,
) -> bool {
    let mut commit = false;
    egui::Grid::new(id)
        .num_columns(2)
        .spacing([14.0, 8.0])
        .show(ui, |ui| {
            ui.label("Action");
            commit |= combo(
                ui,
                (id, "action"),
                &mut dial.action,
                &DialAction::ALL,
                DialAction::label,
                200.0,
            );
            ui.end_row();

            if dial.action != DialAction::Disabled {
                let (range, suffix, hint) = match dial.action {
                    DialAction::Volume => (
                        0.5..=10.0,
                        " %/step",
                        "Volume change per step (large dial: 24 steps per turn). \
                         Sent as volume-key presses, which show the Windows volume overlay \
                         and move the volume 2% each.",
                    ),
                    DialAction::VerticalScroll | DialAction::HorizontalScroll => (
                        0.05..=5.0,
                        " notches/step",
                        "Wheel notches per step; fractions scroll smoothly.",
                    ),
                    DialAction::Zoom => {
                        (0.05..=3.0, " notches/step", "Ctrl+Wheel notches per step.")
                    }
                    _ => (0.05..=3.0, "×/step", "Key chord repeats per step."),
                };
                ui.label("Sensitivity").on_hover_text(hint);
                let slider = ui.add(
                    egui::Slider::new(&mut dial.step, range)
                        .suffix(suffix)
                        .max_decimals(2),
                );
                // Save once the drag ends, or right away for clicks and keyboard nudges.
                commit |= slider.drag_stopped() || (slider.changed() && !slider.dragged());
                ui.end_row();

                ui.label("Direction");
                commit |= ui.checkbox(&mut dial.invert, "Invert").changed();
                ui.end_row();
            }

            if dial.action == DialAction::Keys {
                ui.label("Clockwise");
                commit |= chord_field(ui, &mut dial.cw_keys, targets.0, capture);
                ui.end_row();
                ui.label("Counter-cw");
                commit |= chord_field(ui, &mut dial.ccw_keys, targets.1, capture);
                ui.end_row();
            }
        });
    commit
}

fn button_row(
    ui: &mut egui::Ui,
    index: usize,
    cid: u16,
    label: &str,
    button: &mut ButtonConfig,
    capture: &mut Option<CaptureTarget>,
) -> bool {
    let strong = palette(ui.visuals().dark_mode).strong;
    ui.label(RichText::new(label).color(strong))
        .on_hover_text(format!("CID {cid:#06x}"));
    let mut commit = combo(
        ui,
        ("button.action", index),
        &mut button.action,
        &ButtonAction::ALL,
        ButtonAction::label,
        190.0,
    );
    match button.action {
        ButtonAction::Passthrough => {
            ui.weak("Native behaviour, not diverted");
        }
        ButtonAction::Disabled => {
            ui.weak("Diverted and ignored");
        }
        ButtonAction::Keys => {
            commit |= chord_field(ui, &mut button.keys, CaptureTarget::Button(index), capture);
        }
        ButtonAction::Media => {
            commit |= combo(
                ui,
                ("button.media", index),
                &mut button.media,
                &MediaKey::ALL,
                MediaKey::label,
                160.0,
            );
        }
        ButtonAction::Command => {
            ui.horizontal(|ui| {
                commit |= text_field(ui, &mut button.command, "Program, file, or URL", 200.0);
                commit |= text_field(ui, &mut button.args, "Arguments", 120.0);
            });
        }
    }
    ui.end_row();
    commit
}

impl eframe::App for SettingsApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.handle_capture(&ctx);
        let p = palette(ui.visuals().dark_mode);

        egui::Panel::top("header")
            .frame(egui::Frame::new())
            .show(ui, |ui| self.header(ui));

        egui::Panel::bottom("footer")
            .frame(
                egui::Frame::new()
                    .fill(p.card)
                    .stroke(Stroke::new(1.0, p.card_stroke))
                    .inner_margin(Margin::symmetric(16, 0)),
            )
            .show(ui, |ui| self.footer(ui));

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(p.background)
                    .inner_margin(Margin::symmetric(14, 12)),
            )
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let capture = &mut self.capture;
                    let mut commit = false;
                    ui.columns(2, |cols| {
                        let (left, right) = cols.split_at_mut(1);
                        card(&mut left[0], "Large dial", "24 steps per turn", |ui| {
                            commit |= dial_section(
                                ui,
                                "dial",
                                &mut self.cfg.dial,
                                (CaptureTarget::DialCw, CaptureTarget::DialCcw),
                                capture,
                            );
                        });
                        card(&mut right[0], "Roller", "inverted by default", |ui| {
                            commit |= dial_section(
                                ui,
                                "roller",
                                &mut self.cfg.roller,
                                (CaptureTarget::RollerCw, CaptureTarget::RollerCcw),
                                capture,
                            );
                        });
                    });
                    ui.add_space(10.0);
                    card(ui, "Buttons", "passthrough keeps the native action", |ui| {
                        egui::Grid::new("buttons")
                            .num_columns(3)
                            .spacing([14.0, 8.0])
                            .show(ui, |ui| {
                                for (i, (cid, label, button)) in
                                    self.cfg.buttons.entries_mut().into_iter().enumerate()
                                {
                                    commit |= button_row(ui, i, cid, label, button, capture);
                                }
                            });
                    });
                    self.commit |= commit;
                });
            });

        if std::mem::take(&mut self.commit) {
            self.confirm_defaults = false;
            self.persist();
        }
        if self.capture.is_some() {
            ctx.request_repaint();
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Flush an edit that was still in progress (e.g. a focused text field) when closing.
        self.persist();
    }
}
