//! The window layout: sidebar, download form, lists and settings.

use std::process::Command;
use std::time::Duration;

use eframe::egui::{self, Align, Layout, RichText, vec2};

use crate::engine::Format;
use crate::history::{self, Item, Status};
use crate::schedule;
use crate::{App, LOGINS, PARTS, centred, engine, glass, parts_label, theme};

#[derive(Clone, Copy, PartialEq)]
pub enum View {
    Download,
    All,
    Torrents,
    Browser,
    Phone,
    Settings,
}

impl View {
    const ALL: [View; 6] =
        [Self::Download, Self::Torrents, Self::Browser, Self::Phone, Self::All, Self::Settings];

    fn title(self) -> &'static str {
        match self {
            Self::Download => "Link to download",
            Self::All => "Downloads",
            Self::Torrents => "Torrents",
            Self::Browser => "Browser",
            Self::Phone => "Phone",
            Self::Settings => "Settings",
        }
    }
}

const DISCORD: &str = "https://discord.gg/uv6tG258Vv";

/// Column widths. The name column takes whatever is left.
const SIZE: f32 = 130.0;
/// Speed, with the time left under it.
const SPEED: f32 = 105.0;
const STATUS: f32 = 75.0;
const PROGRESS: f32 = 130.0;
const ACTIONS: f32 = 150.0;
const ROW: f32 = 46.0;

enum Action {
    Open,
    Pause,
    Resume,
    Source,
    Delete,
    Remove,
}

fn cell(ui: &mut egui::Ui, width: f32, height: f32, content: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(
        vec2(width, height),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_size(vec2(width, height));
            ui.set_max_width(width);
            content(ui);
        },
    );
}

fn name_width(ui: &egui::Ui) -> f32 {
    let fixed = SIZE + SPEED + STATUS + PROGRESS + ACTIONS;
    (ui.available_width() - fixed - 5.0 * ui.spacing().item_spacing.x).max(120.0)
}

/// The three-dot button on a row, and its menu.
fn more_menu(ui: &mut egui::Ui, item: &Item, action: &mut Option<(u64, Action)>) {
    // No frame until the pointer is over it.
    let (rect, more) = ui.allocate_exact_size(vec2(30.0, 26.0), egui::Sense::click());
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&more));
    let lit = more.hovered() || open;
    if lit {
        ui.painter().rect_filled(rect, 6.0, theme::selected());
    }
    let color = if lit { ui.visuals().strong_text_color() } else { theme::muted() };
    // Drawn, as the font may not have the character.
    for step in [-6.0, 0.0, 6.0] {
        ui.painter().circle_filled(rect.center() + vec2(step, 0.0), 1.6, color);
    }
    let more = more.on_hover_text("More");
    egui::Popup::menu(&more).show(|ui| {
        let source = egui::Button::new("Open source page");
        if ui.add_enabled(item.source_page().is_some(), source).clicked() {
            *action = Some((item.id, Action::Source));
        }
        if ui.add_enabled(item.status != Status::Active, egui::Button::new("Delete")).clicked() {
            *action = Some((item.id, Action::Delete));
        }
    });
}

/// How long the icon takes to reach "Downloads", and the ring that follows.
const FLY: Duration = Duration::from_millis(700);
const GLOW: Duration = Duration::from_millis(450);

/// A small figure running along the bar, as far as the download has got.
fn runner(ui: &egui::Ui, bar: egui::Rect, progress: f32, color: egui::Color32) {
    // Smooth enough, without drawing the window as fast as it can.
    ui.ctx().request_repaint_after(Duration::from_millis(33));
    let stride = (ui.input(|input| input.time) * 11.0 % std::f64::consts::TAU) as f32;
    let x = bar.left() + (bar.width() * progress.clamp(0.0, 1.0)).clamp(9.0, bar.width() - 7.0);
    let line = egui::Stroke::new(1.6, color);
    let painter = ui.painter();
    let draw = |from: egui::Pos2, to: egui::Pos2| painter.line_segment([from, to], line);
    // A limb's far end, for an angle measured forwards from straight down.
    let reach = |from: egui::Pos2, angle: f32, length: f32| {
        from + vec2(angle.sin(), angle.cos()) * length
    };

    // The body rises a little with each step and leans into the run.
    let hip = egui::pos2(x, bar.top() - 7.0 - stride.cos().abs() * 1.2);
    let shoulder = hip + vec2(2.5, -5.5);
    painter.circle_filled(shoulder + vec2(1.5, -3.2), 2.6, color);
    draw(hip, shoulder);

    // The two sides move in turn.
    for side in [0.0, std::f32::consts::PI] {
        let step = stride + side;
        let thigh = 0.9 * step.sin();
        let knee = reach(hip, thigh, 4.0);
        // The leg bends most while it swings forwards.
        let shin = thigh - 0.3 - 1.1 * step.cos().max(0.0);
        draw(hip, knee);
        draw(knee, reach(knee, shin, 4.0));

        let upper = -0.9 * step.sin();
        let elbow = reach(shoulder, upper, 3.5);
        draw(shoulder, elbow);
        draw(elbow, reach(elbow, upper + 1.4, 3.0));
    }

    // Lines of speed behind.
    for (up, length) in [(11.0, 5.0), (6.0, 7.0)] {
        let shift = (stride * 2.0 + up).sin() * 1.5;
        let end = egui::pos2(x - 8.0 + shift, bar.top() - up);
        let faint = egui::Stroke::new(1.0, color.gamma_multiply(0.45));
        painter.line_segment([end - vec2(length, 0.0), end], faint);
    }
}

/// Picks the speed and the time left out of a progress message.
fn speed_and_time(status: &str) -> (&str, &str) {
    let (first, left) = status.split_once(", ").unwrap_or((status, ""));
    // "Unknown B/s" and the notes without a speed are left blank.
    let speed = first
        .split_whitespace()
        .find(|word| word.ends_with("/s") && word.starts_with(|c: char| c.is_ascii_digit()));
    (speed.unwrap_or(""), left)
}

/// The small line drawing beside a page's name in the sidebar, about 16 across.
fn view_icon(painter: &egui::Painter, middle: egui::Pos2, view: View, color: egui::Color32) {
    let line = egui::Stroke::new(1.6, color);
    let point = |x: f32, y: f32| middle + vec2(x, y);
    let path = |points: Vec<egui::Pos2>, stroke: egui::Stroke| {
        painter.add(egui::Shape::line(points, stroke));
    };
    // Points round an ellipse, from one turn to another. Zero is to the right.
    let arc = |x: f32, y: f32, wide: f32, high: f32, from: f32, to: f32| -> Vec<egui::Pos2> {
        (0..=24)
            .map(|step| {
                let angle = (from + (to - from) * step as f32 / 24.0) * std::f32::consts::TAU;
                point(x + wide * angle.cos(), y + high * angle.sin())
            })
            .collect()
    };
    match view {
        // Two joined loops of a chain.
        View::Download => {
            for left in [-8.0, -1.5] {
                let ring = egui::Rect::from_min_size(point(left, -3.5), vec2(9.5, 7.0));
                painter.rect_stroke(ring, 3.5, line, egui::StrokeKind::Middle);
            }
        }
        // A magnet, for magnet links.
        View::Torrents => {
            for radius in [6.5, 2.5] {
                let mut side = arc(0.0, 0.5, radius, radius, 0.0, 0.5);
                side.insert(0, point(radius, -7.0));
                side.push(point(-radius, -7.0));
                path(side, line);
            }
            for x in [-4.5, 4.5] {
                painter.line_segment([point(x - 2.0, -7.0), point(x + 2.0, -7.0)], line);
                painter.line_segment([point(x - 2.0, -3.5), point(x + 2.0, -3.5)], line);
            }
        }
        // A globe.
        View::Browser => {
            painter.circle_stroke(middle, 7.5, line);
            path(arc(0.0, 0.0, 3.3, 7.5, 0.0, 1.0), line);
            painter.line_segment([point(-7.5, 0.0), point(7.5, 0.0)], line);
        }
        // A telephone.
        View::Phone => {
            let body = egui::Rect::from_center_size(middle, vec2(10.0, 16.0));
            painter.rect_stroke(body, 2.5, line, egui::StrokeKind::Middle);
            painter.line_segment([point(-1.5, 5.0), point(1.5, 5.0)], line);
        }
        // An arrow dropping into a tray.
        View::All => {
            painter.line_segment([point(0.0, -7.5), point(0.0, 2.5)], line);
            path(vec![point(-4.0, -1.5), point(0.0, 2.5), point(4.0, -1.5)], line);
            path(vec![point(-7.0, 2.5), point(-7.0, 7.0), point(7.0, 7.0), point(7.0, 2.5)], line);
        }
        // A gear.
        View::Settings => {
            painter.circle_stroke(middle, 4.8, line);
            painter.circle_stroke(middle, 1.6, line);
            for tooth in 0..8 {
                let angle = tooth as f32 / 8.0 * std::f32::consts::TAU;
                let out = vec2(angle.cos(), angle.sin());
                painter.line_segment(
                    [middle + out * 5.0, middle + out * 7.8],
                    egui::Stroke::new(2.4, color),
                );
            }
        }
    }
}

/// Height of the strip along the top that stands in for the title bar.
const TITLE: f32 = 34.0;

fn maximized(ctx: &egui::Context) -> bool {
    ctx.input(|input| input.viewport().maximized.unwrap_or(false))
}

/// Dragging the top of the window moves it; a double click makes it fill the screen.
fn drag_area(ui: &mut egui::Ui) {
    let mut strip = ui.max_rect();
    strip.set_height(TITLE);
    let drag = ui.interact(strip, egui::Id::unique("title"), egui::Sense::click_and_drag());
    if drag.double_clicked() {
        let fill = !maximized(ui.ctx());
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(fill));
    } else if drag.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
}

/// Minimise, maximise and close, drawn straight onto the background.
fn window_buttons(ctx: &egui::Context) {
    let full = maximized(ctx);
    egui::Area::new(egui::Id::unique("window_buttons"))
        .anchor(egui::Align2::RIGHT_TOP, vec2(0.0, 0.0))
        // Above the pop-ups, so the window can always be closed.
        .order(egui::Order::Tooltip)
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.horizontal(|ui| {
                for button in 0..3 {
                    let (rect, response) =
                        ui.allocate_exact_size(vec2(46.0, TITLE - 4.0), egui::Sense::click());
                    let hovered = response.hovered();
                    if hovered {
                        let fill = if button == 2 {
                            egui::Color32::from_rgb(196, 43, 28)
                        } else {
                            theme::selected()
                        };
                        ui.painter().rect_filled(rect, 0.0, fill);
                    }
                    let color = if hovered { egui::Color32::WHITE } else { theme::muted() };
                    let line = egui::Stroke::new(1.2, color);
                    let middle = rect.center();
                    let point = |x: f32, y: f32| middle + vec2(x, y);
                    let square = |x: f32, y: f32, side: f32| {
                        let rect = egui::Rect::from_min_size(point(x, y), vec2(side, side));
                        ui.painter().rect_stroke(rect, 1.0, line, egui::StrokeKind::Middle);
                    };
                    match button {
                        0 => {
                            ui.painter().line_segment([point(-5.0, 0.0), point(5.0, 0.0)], line);
                        }
                        // Two squares once it fills the screen.
                        1 if full => {
                            square(-5.0, -3.0, 8.0);
                            let back = [point(-2.0, -5.0), point(5.0, -5.0), point(5.0, 2.0)];
                            ui.painter().add(egui::Shape::line(back.to_vec(), line));
                        }
                        1 => square(-5.0, -5.0, 10.0),
                        _ => {
                            ui.painter().line_segment([point(-5.0, -5.0), point(5.0, 5.0)], line);
                            ui.painter().line_segment([point(5.0, -5.0), point(-5.0, 5.0)], line);
                        }
                    }
                    if response.clicked() {
                        ui.ctx().send_viewport_cmd(match button {
                            0 => egui::ViewportCommand::Minimized(true),
                            1 => egui::ViewportCommand::Maximized(!full),
                            _ => egui::ViewportCommand::Close,
                        });
                    }
                }
            });
        });
}

/// Without Windows' frame, the edges have to be made to resize the window.
fn resize_edges(ctx: &egui::Context) {
    use egui::viewport::ResizeDirection as Toward;
    if maximized(ctx) {
        return;
    }
    let Some(at) = ctx.input(|input| input.pointer.hover_pos()) else { return };
    let window = ctx.content_rect();
    let near = 5.0;
    let (west, east) = (at.x < window.left() + near, at.x > window.right() - near);
    let (north, south) = (at.y < window.top() + near, at.y > window.bottom() - near);
    let (direction, cursor) = match (north, south, west, east) {
        (true, _, true, _) => (Toward::NorthWest, egui::CursorIcon::ResizeNorthWest),
        (true, _, _, true) => (Toward::NorthEast, egui::CursorIcon::ResizeNorthEast),
        (_, true, true, _) => (Toward::SouthWest, egui::CursorIcon::ResizeSouthWest),
        (_, true, _, true) => (Toward::SouthEast, egui::CursorIcon::ResizeSouthEast),
        (true, ..) => (Toward::North, egui::CursorIcon::ResizeNorth),
        (_, true, ..) => (Toward::South, egui::CursorIcon::ResizeSouth),
        (_, _, true, _) => (Toward::West, egui::CursorIcon::ResizeWest),
        (_, _, _, true) => (Toward::East, egui::CursorIcon::ResizeEast),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|input| input.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(direction));
    }
}

/// Draws a QR code, black on white with the blank border scanners need.
fn qr_code(ui: &mut egui::Ui, text: &str) {
    let Ok(code) = qrcode::QrCode::new(text) else { return };
    let width = code.width();
    let cell = (220.0 / (width + 8) as f32).floor().max(2.0);
    let side = cell * (width + 8) as f32;
    let (rect, _) = ui.allocate_exact_size(vec2(side, side), egui::Sense::hover());
    ui.painter().rect_filled(rect, 4.0, egui::Color32::WHITE);
    for (index, color) in code.to_colors().into_iter().enumerate() {
        if color == qrcode::Color::Dark {
            let at = vec2((index % width + 4) as f32, (index / width + 4) as f32) * cell;
            let square = egui::Rect::from_min_size(rect.min + at, vec2(cell, cell));
            ui.painter().rect_filled(square, 0.0, egui::Color32::BLACK);
        }
    }
}

fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text).color(theme::muted())
}

impl App {
    fn sidebar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        let logo = self.logo.get_or_insert_with(|| {
            let pixels = egui::ColorImage::from_rgba_unmultiplied([256, 256], crate::LOGO);
            // Mipmaps keep the small copy smooth.
            let options = egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
            ui.ctx().load_texture("logo", pixels, options)
        });
        ui.horizontal(|ui| {
            ui.add(egui::Image::new((logo.id(), vec2(30.0, 30.0))));
            ui.label(RichText::new("Tessa Downloader").size(15.0).strong());
        });
        ui.add_space(14.0);

        // Settings sits at the bottom, apart from the others.
        for view in View::ALL.into_iter().filter(|&view| view != View::Settings) {
            self.sidebar_entry(ui, view);
        }

        let icon = self.discord_icon.get_or_insert_with(|| {
            let pixels = egui::ColorImage::from_rgba_unmultiplied([64, 64], crate::DISCORD_ICON);
            let options = egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
            ui.ctx().load_texture("discord", pixels, options)
        }).clone();
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            let image = egui::Image::new((icon.id(), vec2(20.0, 20.0)));
            let text = RichText::new("Discord").color(egui::Color32::WHITE).strong();
            // Discord's own colour.
            let button = egui::Button::image_and_text(image, text)
                .fill(egui::Color32::from_rgb(88, 101, 242))
                .min_size(vec2(ui.available_width(), 34.0));
            if glass::button(ui, true, button).on_hover_text(DISCORD).clicked() {
                // Opens in the default browser.
                let _ = Command::new("explorer").arg(DISCORD).spawn();
            }
            ui.add_space(6.0);
            self.sidebar_entry(ui, View::Settings);
        });
    }

    /// One page's button in the sidebar.
    fn sidebar_entry(&mut self, ui: &mut egui::Ui, view: View) {
        let selected = self.view == view;
        // How many files are downloading right now.
        let count = match view {
            View::All if !self.active.is_empty() => self.active.len().to_string(),
            _ => String::new(),
        };
        // The spaces leave room for the icon.
        let button = egui::Button::new(format!("        {}", view.title()))
            .fill(if selected {
                theme::selected()
            } else {
                egui::Color32::TRANSPARENT
            })
            .stroke(if selected {
                egui::Stroke::new(1.0, theme::highlight())
            } else {
                egui::Stroke::NONE
            })
            .min_size(vec2(ui.available_width(), 30.0))
            .right_text(RichText::new(count).color(theme::highlight()).strong());
        // Only the current page's entry is raised.
        let response = if selected {
            glass::button(ui, true, button)
        } else {
            ui.add(button)
        };
        let clicked = response.clicked();
        let color = if selected { ui.visuals().strong_text_color() } else { theme::muted() };
        view_icon(ui.painter(), response.rect.left_center() + vec2(19.0, 0.0), view, color);
        if clicked {
            self.view = view;
        }
        if view == View::All {
            self.all_entry = response.rect;
            self.finished_unseen &= !clicked;
            // With nothing left running, a dot says something has finished.
            if self.finished_unseen && self.active.is_empty() {
                let at = response.rect.right_center() - vec2(12.0, 0.0);
                ui.painter().circle_filled(at, 4.0, theme::green());
            }
        }
    }

    /// Turns the page for phones on and off, and shows how to open it.
    fn phone_setup(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("Download from your phone").size(22.0).strong());
            ui.label(muted("For iPhone and Android. The phone and this PC must be on the same Wi-Fi."));
            ui.add_space(10.0);
            if self.phone.is_none() {
                let turn_on = theme::primary("Turn on").min_size(vec2(220.0, 42.0));
                if glass::button(ui, true, turn_on).clicked() {
                    self.start_phone(ui.ctx());
                }
                ui.add_space(6.0);
                ui.label(muted("If Windows asks, allow access on private networks only."));
                return;
            }
            match &self.phone_address {
                Some(address) => {
                    ui.label("Scan this with your phone's camera:");
                    ui.add_space(6.0);
                    qr_code(ui, address);
                    ui.add_space(6.0);
                    ui.add(egui::Label::new(RichText::new(address).monospace()).wrap());
                    ui.add_space(6.0);
                    if glass::button(ui, true, egui::Button::new("Copy address")).clicked() {
                        ui.ctx().copy_text(address.clone());
                    }
                }
                None => {
                    ui.label(RichText::new("No home network was found.").color(theme::red()));
                }
            }
            ui.add_space(10.0);
            ui.label(muted("Anyone with this address can send downloads to this PC. Use it on your own Wi-Fi."));
            ui.add_space(6.0);
            if glass::button(ui, true, egui::Button::new("Turn off")).clicked() {
                self.phone = None;
                self.phone_address = None;
            }
        });
    }

    /// How to connect the browser extension, and whether it is talking.
    fn browser_setup(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("Download from your browser").size(22.0).strong());
            let (text, color) = if self.browser.is_none() {
                ("Cannot listen for the extension. Is another copy of the app open?", theme::red())
            } else if self.extension_seen {
                ("The extension is connected.", theme::green())
            } else {
                ("Waiting for the extension. Nothing received yet.", theme::muted())
            };
            ui.label(RichText::new(text).color(color));
            ui.add_space(8.0);
            ui.label("1. In Brave, open brave://extensions and turn on Developer mode (top right).");
            ui.label("2. Click \"Load unpacked\" and choose the extension folder.");
            ui.label("3. Keep this app open. Downloads you click in the browser arrive here.");
            ui.add_space(10.0);
        });
        centred(ui, "browser_row", |ui| {
            if glass::button(ui, true, theme::primary("Open extension folder")).clicked() {
                let folder = self.tools.join("browser-extension");
                let _ = Command::new("explorer").arg(folder).spawn();
            }
            if glass::button(ui, true, egui::Button::new("Copy brave://extensions")).clicked() {
                ui.ctx().copy_text("brave://extensions".to_string());
            }
        });
    }

    /// Asks before a download taken from the browser starts.
    fn offer_dialog(&mut self, ctx: &egui::Context) {
        let Some(session) = self.offered.front() else { return };
        let name = session.file_name();
        let size = match session.size {
            0 => "Not known".to_string(),
            bytes => history::size_text(bytes),
        };
        let from = session.url.clone();
        // Videos and pictures have no advanced settings.
        let advanced = !engine::is_media_name(&name);
        let (mut go, mut cancel) = (false, false);
        egui::Modal::new(egui::Id::unique("offered")).show(ctx, |ui| {
            ui.set_width(480.0);
            ui.label(RichText::new("Download file").size(20.0).strong());
            ui.add_space(8.0);
            egui::Grid::new("offered_grid").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
                ui.label("File");
                ui.add(egui::Label::new(RichText::new(name).strong()).truncate());
                ui.end_row();
                ui.label("Size");
                ui.label(size);
                ui.end_row();
                // The whole address, so it is clear which site the file is on.
                ui.label("From");
                ui.add(egui::Label::new(muted(from)).truncate());
                ui.end_row();
                ui.label("Save to");
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.folder).desired_width(300.0));
                    if glass::button(ui, true, egui::Button::new("Browse")).clicked()
                        && let Some(path) = rfd::FileDialog::new().pick_folder()
                    {
                        self.folder = path.to_string_lossy().into_owned();
                    }
                });
                ui.end_row();
            });
            if advanced {
                ui.add_space(8.0);
                self.advanced_bar(ui, true);
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                go = glass::button(ui, true, theme::primary("Download")).clicked();
                cancel = glass::button(ui, true, egui::Button::new("Cancel")).clicked();
            });
        });
        // Only the two buttons close it: the browser no longer has this download.
        if go && let Some(session) = self.offered.pop_front() {
            self.take_download(ctx, session);
        } else if cancel {
            self.offered.pop_front();
        }
    }

    /// Messages and questions, in the app's own style.
    fn message_dialogs(&mut self, ctx: &egui::Context) {
        if let Some(message) = &self.warning {
            let mut close = false;
            let modal = egui::Modal::new(egui::Id::unique("warning")).show(ctx, |ui| {
                ui.set_width(300.0);
                ui.label(RichText::new("Tessa Downloader").size(18.0).strong());
                ui.add_space(8.0);
                ui.add(egui::Label::new(message.as_str()).wrap());
                ui.add_space(12.0);
                close = glass::button(ui, true, theme::primary("OK")).clicked();
            });
            if close || modal.should_close() {
                self.warning = None;
            }
        }
        self.delete_dialog(ctx);
        if !self.confirm_clear {
            return;
        }
        let (mut yes, mut no) = (false, false);
        let modal = egui::Modal::new(egui::Id::unique("clear")).show(ctx, |ui| {
            ui.set_width(300.0);
            ui.label(RichText::new("Clear the download list?").size(18.0).strong());
            ui.add_space(8.0);
            ui.label("Downloaded files are kept.");
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                yes = glass::button(ui, true, theme::primary("Clear")).clicked();
                no = glass::button(ui, true, egui::Button::new("Cancel")).clicked();
            });
        });
        if yes {
            // Running and waiting downloads stay.
            self.items.retain(|item| !item.is_finished());
            self.save();
        }
        if yes || no || modal.should_close() {
            self.confirm_clear = false;
        }
    }

    fn delete_dialog(&mut self, ctx: &egui::Context) {
        let Some(id) = self.deleting else { return };
        let path = self.items.iter().find(|item| item.id == id).and_then(|item| item.path.clone());
        let Some(path) = path else {
            self.deleting = None;
            return;
        };
        let (mut yes, mut no) = (false, false);
        let modal = egui::Modal::new(egui::Id::unique("delete")).show(ctx, |ui| {
            ui.set_width(360.0);
            ui.label(RichText::new("Delete this download?").size(18.0).strong());
            ui.add_space(8.0);
            ui.add(egui::Label::new(path.display().to_string()).wrap());
            ui.label(muted("It goes to the Recycle Bin."));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                yes = glass::button(ui, true, theme::primary("Delete")).clicked();
                no = glass::button(ui, true, egui::Button::new("Cancel")).clicked();
            });
        });
        if yes {
            self.delete_file(id);
        }
        if yes || no || modal.should_close() {
            self.deleting = None;
        }
    }

    /// The pop-up that appears when a link is pasted.
    fn options_dialog(&mut self, ctx: &egui::Context) {
        if !self.options_open {
            return;
        }
        if let Some(checking) = &self.checking {
            match checking.try_recv() {
                Ok(sizes) => {
                    // A picture's name is enough even if the server did not answer.
                    self.picture |= sizes.is_some();
                    self.sizes = sizes.unwrap_or_default();
                    self.checking = None;
                }
                Err(_) => ctx.request_repaint_after(std::time::Duration::from_millis(200)),
            }
        }
        let title = if engine::is_torrent(&self.link) {
            "Download torrent"
        } else if self.picture {
            "Download picture"
        } else {
            "Download options"
        };
        let label = if self.is_full() { "Add to queue" } else { "Download" };
        let (mut go, mut close) = (false, false);
        let modal = egui::Modal::new(egui::Id::unique("options")).show(ctx, |ui| {
            ui.set_width(540.0);
            ui.label(RichText::new(title).size(20.0).strong());
            ui.add(egui::Label::new(muted(self.link.clone())).truncate());
            ui.add_space(10.0);
            self.options(ui);
            if self.checking.is_some() && !self.picture {
                ui.label(muted("Checking whether this is a picture..."));
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                go = glass::button(ui, true, theme::primary(label)).clicked();
                close = glass::button(ui, true, egui::Button::new("Close")).clicked();
            });
        });
        // A problem with the choices keeps the pop-up open.
        if go && self.start(ctx) {
            self.options_open = false;
        } else if close || modal.should_close() {
            self.options_open = false;
        }
    }

    /// Lets the user pick from the files a web page offers.
    fn files_dialog(&mut self, ctx: &egui::Context) {
        if self.found.is_empty() {
            return;
        }
        let (mut picked, mut close) = (None, false);
        egui::Modal::new(egui::Id::unique("files")).show(ctx, |ui| {
            ui.set_width(520.0);
            ui.label(RichText::new("Files on this page").size(20.0).strong());
            ui.label(muted("Download only the files you trust."));
            ui.add_space(8.0);
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for (index, link) in self.found.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if glass::button(ui, true, egui::Button::new("Download")).clicked() {
                            picked = Some(index);
                        }
                        // The whole address, so it is clear which site the file is on.
                        ui.add(egui::Label::new(link.as_str()).truncate());
                    });
                }
            });
            ui.add_space(8.0);
            close = glass::button(ui, true, egui::Button::new("Close")).clicked();
        });
        if let Some(index) = picked {
            self.link = self.found.remove(index);
            self.start(ctx);
        }
        if close {
            self.found.clear();
        }
    }

    /// A new download's icon arcs over to "Downloads", which then opens and lights up.
    fn flight(&mut self, ctx: &egui::Context) {
        let Some((since, from, opened)) = self.flight else { return };
        let age = since.elapsed();
        // The page opens as the icon lands, once, so the user can still leave it.
        let landed = age >= FLY;
        if landed && !opened {
            self.view = View::All;
            ctx.request_repaint();
        }
        if age >= FLY + GLOW || !self.all_entry.is_positive() {
            self.flight = None;
            return;
        }
        // Sets off from the button that was just clicked.
        let from = from.unwrap_or_else(|| {
            let clicked = ctx.input(|input| input.pointer.interact_pos());
            clicked.unwrap_or_else(|| ctx.content_rect().center())
        });
        self.flight = Some((since, Some(from), landed));
        ctx.request_repaint();

        let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("flight"));
        let painter = ctx.layer_painter(layer);
        let to = self.all_entry.center();
        if age < FLY {
            let done = age.as_secs_f32() / FLY.as_secs_f32();
            let at = |time: f32| {
                // Slow to leave and to land, on a path that bows upwards.
                let time = time * time * (3.0 - 2.0 * time);
                from.lerp(to, time) - vec2(0.0, (time * std::f32::consts::PI).sin() * 90.0)
            };
            // A short trail, fading behind it.
            for step in (1..=5).rev() {
                let past = (done - step as f32 * 0.04).max(0.0);
                let color = theme::highlight().gamma_multiply(0.5 - step as f32 * 0.08);
                painter.circle_filled(at(past), 11.0 - step as f32 * 1.4, color);
            }
            let middle = at(done);
            painter.circle_filled(middle, 14.0, theme::highlight());
            // A download arrow, drawn as the font may not have one.
            let line = egui::Stroke::new(2.0, egui::Color32::WHITE);
            let point = |x: f32, y: f32| middle + vec2(x, y);
            painter.line_segment([point(0.0, -6.0), point(0.0, 3.0)], line);
            painter.line_segment([point(-4.0, -1.0), point(0.0, 3.0)], line);
            painter.line_segment([point(4.0, -1.0), point(0.0, 3.0)], line);
            painter.line_segment([point(-5.0, 7.0), point(5.0, 7.0)], line);
        } else {
            // It has landed: a ring spreads from the entry and fades.
            let done = (age - FLY).as_secs_f32() / GLOW.as_secs_f32();
            let color = theme::highlight().gamma_multiply(1.0 - done);
            let ring = self.all_entry.expand(done * 7.0);
            painter.rect_stroke(ring, 8.0, egui::Stroke::new(2.0, color), egui::StrokeKind::Outside);
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let label = if self.is_full() { "Add to queue" } else { "Download" };
        centred(ui, "download_row", |ui| {
            let button = theme::primary(label).min_size(egui::vec2(220.0, 42.0));
            if glass::button(ui, true, button).clicked() {
                if engine::can_download(&self.link) {
                    self.options_open = true;
                } else {
                    // Says what is wrong with the link box.
                    self.start(ui.ctx());
                }
            }
        });
    }

    /// Every download, old and new: links, torrents and the browser's.
    fn list(&mut self, ui: &mut egui::Ui) {
        let search = self.search.to_lowercase();
        // Newest first.
        let shown: Vec<Item> = self
            .items
            .iter()
            .rev()
            .filter(|item| {
                item.name().to_lowercase().contains(&search)
                    || item.url.to_lowercase().contains(&search)
            })
            .cloned()
            .collect();

        let total: u64 = shown.iter().map(|item| item.size).sum();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Downloads").size(22.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text("Search downloads")
                        .desired_width(230.0)
                        .margin(vec2(10.0, 6.0)),
                );
            });
        });
        let plural = if shown.len() == 1 { "item" } else { "items" };
        ui.label(muted(format!(
            "{} {plural}{}",
            shown.len(),
            if total > 0 {
                format!(", {} total", history::size_text(total))
            } else {
                String::new()
            }
        )));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("At a time");
            self.at_once_box(ui, "all_at_once");
        });
        ui.add_space(8.0);

        let name = name_width(ui);
        ui.horizontal(|ui| {
            for (title, width) in [
                ("Name", name),
                ("Status", STATUS),
                ("Progress", PROGRESS),
                ("Size", SIZE),
                ("Speed", SPEED),
                ("", ACTIONS),
            ] {
                cell(ui, width, 18.0, |ui| {
                    ui.label(muted(title).strong());
                });
            }
        });
        ui.separator();

        if shown.is_empty() {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                ui.label(muted(if search.is_empty() {
                    "No downloads yet."
                } else {
                    "No downloads found."
                }));
            });
            return;
        }

        let now = history::now();
        let mut action = None;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                for item in &shown {
                    // Keeps an open menu with its own row when new ones arrive.
                    ui.push_id(item.id, |ui| self.row(ui, item, name, now, &mut action));
                    ui.separator();
                }
            });

        if let Some((id, action)) = action {
            self.perform(ui.ctx(), id, action);
        }
    }

    fn row(
        &self,
        ui: &mut egui::Ui,
        item: &Item,
        name: f32,
        now: u64,
        action: &mut Option<(u64, Action)>,
    ) {
        let active = item.status == Status::Active;
        let running = self.active.iter().find(|running| running.job.id == item.id);
        let (color, progress) = match item.status {
            Status::Active => (theme::highlight(), running.map_or(0.0, |running| running.progress)),
            Status::Completed => (theme::green(), 1.0),
            Status::Failed => (theme::red(), 0.0),
            Status::Cancelled | Status::Queued => (theme::muted(), 0.0),
            Status::Paused => (
                theme::muted(),
                self.paused.iter().find(|job| job.id == item.id).map_or(0.0, |job| job.progress),
            ),
        };
        ui.horizontal(|ui| {
            cell(ui, name, ROW, |ui| {
                ui.vertical(|ui| {
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(RichText::new(item.name()).strong()).truncate());
                    let site = item.url.split('/').nth(2).unwrap_or("");
                    ui.add(egui::Label::new(muted(site).size(11.0)).truncate());
                });
            });
            cell(ui, STATUS, ROW, |ui| {
                let waiting = self.queue.iter().find(|job| job.id == item.id && job.not_before > now);
                // How far it has got, or a word where a number says nothing.
                let status = waiting.map_or_else(
                    || match item.status {
                        Status::Active | Status::Paused | Status::Completed => {
                            format!("{}%", (progress * 100.0) as u32)
                        }
                        _ => item.status.label().to_string(),
                    },
                    |job| format!("At {}", schedule::clock(job.not_before)),
                );
                ui.label(RichText::new(status).color(color));
            });
            cell(ui, PROGRESS, ROW, |ui| {
                ui.vertical(|ui| {
                    // A running download needs room for its runner.
                    ui.add_space(if active { 17.0 } else { 20.0 });
                    let bar = ui.add(
                        egui::ProgressBar::new(progress)
                            .desired_width(PROGRESS - 10.0)
                            .desired_height(5.0)
                            .fill(color),
                    );
                    if active {
                        runner(ui, bar.rect, progress, color);
                    }
                    // Only notes such as "Converting to 30 fps...", not speed or time.
                    if let Some(running) = running.filter(|running| running.status.ends_with("...")) {
                        ui.add(egui::Label::new(muted(&running.status).size(10.0)).truncate())
                            .on_hover_text(&running.status);
                    }
                });
            });
            cell(ui, SIZE, ROW, |ui| {
                // Until it is finished: what has arrived, out of the whole size.
                let amount = self.amounts.get(&item.id).filter(|_| item.status != Status::Completed);
                let text = match amount {
                    Some(&(done, total)) => {
                        let so_far = match done {
                            0 => "0 KB".to_string(),
                            bytes => history::size_text(bytes),
                        };
                        let whole = match total {
                            0 => "?".to_string(),
                            bytes => history::size_text(bytes),
                        };
                        format!("{so_far} / {whole}")
                    }
                    None => history::size_text(item.size),
                };
                ui.label(RichText::new(text).size(12.0));
            });
            cell(ui, SPEED, ROW, |ui| {
                let Some(running) = running.filter(|_| active) else { return };
                let (speed, left) = speed_and_time(&running.status);
                ui.vertical(|ui| {
                    ui.add_space(if left.is_empty() { 14.0 } else { 6.0 });
                    ui.label(RichText::new(speed).size(12.0));
                    if !left.is_empty() {
                        ui.label(muted(left).size(11.0));
                    }
                });
            });
            cell(ui, ACTIONS, ROW, |ui| {
                let exists = item.path.as_ref().is_some_and(|path| path.exists());
                // The first button follows what the row can do.
                let first = match item.status {
                    Status::Active => ("Pause", true, Action::Pause),
                    Status::Paused => ("Resume", true, Action::Resume),
                    Status::Failed if self.paused.iter().any(|job| job.id == item.id) => {
                        ("Retry", true, Action::Resume)
                    }
                    _ => ("Open", exists, Action::Open),
                };
                for (label, enabled, choice) in [
                    first,
                    ("×", !active, Action::Remove),
                ] {
                    let hint = match choice {
                        Action::Open => "Open the file",
                        Action::Pause => "Stop for now and keep what has arrived",
                        Action::Resume => "Carry on from where it stopped",
                        Action::Source | Action::Delete => "",
                        Action::Remove => "Remove from the list (the file is kept)",
                    };
                    // The menu sits just before the remove button.
                    if matches!(choice, Action::Remove) {
                        more_menu(ui, item, action);
                    }
                    // Plain words and signs; a box shows only under the pointer.
                    let button = egui::Button::new(label)
                        .frame_when_inactive(false)
                        .min_size(vec2(30.0, 26.0));
                    if ui
                        .add_enabled(enabled, button)
                        .on_hover_text(hint)
                        .clicked()
                    {
                        *action = Some((item.id, choice));
                    }
                }
            });
        });
    }

    fn perform(&mut self, ctx: &egui::Context, id: u64, action: Action) {
        let Some(item) = self.items.iter().find(|item| item.id == id) else {
            return;
        };
        match (action, &item.path) {
            (Action::Pause, _) => self.pause(id),
            (Action::Resume, _) => self.resume(ctx, id),
            (Action::Open, Some(path)) => {
                let _ = Command::new("explorer").arg(path).spawn();
            }
            (Action::Source, _) => {
                if let Some(page) = item.source_page() {
                    // Hands the address to the default browser without a shell.
                    let _ = Command::new("rundll32").args(["url.dll,FileProtocolHandler", page]).spawn();
                }
            }
            (Action::Delete, _) => self.ask_delete(id),
            (Action::Remove, _) => self.forget(id),
            _ => {}
        }
    }

    fn settings_page(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("SETTINGS").size(22.0).strong());
        ui.label(muted("Saved automatically and used for your next downloads."));
        ui.add_space(10.0);
        // Scrolls only if the window is too short.
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            section(ui, Sign::Folder, "Save to", 0.0, |ui| {
                ui.horizontal(|ui| {
                    let width = ui.available_width() - 100.0;
                    ui.add(
                        egui::TextEdit::singleline(&mut self.folder)
                            .margin(vec2(10.0, 6.0))
                            .desired_width(width),
                    );
                    if glass::button(ui, true, egui::Button::new("Browse")).clicked()
                        && let Some(path) = rfd::FileDialog::new().pick_folder()
                    {
                        self.folder = path.to_string_lossy().into_owned();
                    }
                });
            });

            ui.add_space(8.0);
            ui.columns(2, |columns| {
                section(&mut columns[0], Sign::Film, "Video and audio", 112.0, |ui| {
                    rows(ui, "settings_video", |ui| {
                        ui.label("Format");
                        egui::ComboBox::from_id_salt("default_format")
                            .width(BOX)
                            .selected_text(self.format.label())
                            .height(320.0)
                            .show_ui(ui, |ui| {
                                for format in Format::ALL {
                                    ui.selectable_value(&mut self.format, format, format.label());
                                }
                            });
                        ui.end_row();

                        ui.label("Quality");
                        self.quality_box(ui, "default_quality");
                        ui.end_row();

                        ui.label("Audio quality");
                        if self.format.is_audio() {
                            self.audio_box(ui, "default_audio");
                        } else {
                            ui.label(muted("For MP3 and other audio"));
                        }
                        ui.end_row();
                    });
                });
                section(&mut columns[1], Sign::Bolt, "Speed", 112.0, |ui| {
                    rows(ui, "settings_speed", |ui| {
                        ui.label("Split");
                        egui::ComboBox::from_id_salt("default_parts")
                            .width(BOX)
                            .selected_text(parts_label(self.parts))
                            .show_ui(ui, |ui| {
                                for parts in PARTS {
                                    ui.selectable_value(&mut self.parts, parts, parts_label(parts));
                                }
                            });
                        ui.end_row();

                        ui.label("At a time");
                        self.at_once_box(ui, "default_at_once");
                        ui.end_row();

                        ui.label("Speed limit");
                        self.speed_box(ui, "speed_limit", BOX);
                        ui.end_row();
                    });
                });
            });

            ui.add_space(8.0);
            ui.columns(2, |columns| {
                section(&mut columns[0], Sign::Plus, "Video extras", 72.0, |ui| {
                    ui.checkbox(&mut self.extras.subtitles, "Add English subtitles");
                    ui.checkbox(&mut self.extras.chapters, "Add chapters");
                    ui.checkbox(&mut self.extras.skip_sponsors, "Cut out sponsor parts (YouTube)");
                });
                section(&mut columns[1], Sign::Key, "Login", 72.0, |ui| {
                    egui::ComboBox::from_id_salt("default_login")
                        .width(BOX)
                        .selected_text(self.login)
                        .show_ui(ui, |ui| {
                            for login in LOGINS {
                                ui.selectable_value(&mut self.login, login, login);
                            }
                        });
                    ui.add_space(4.0);
                    ui.label(muted("Only for private videos and stories."));
                });
            });

            ui.add_space(12.0);
            let busy = !self.active.is_empty() || self.updating.is_some();
            ui.horizontal(|ui| {
                if glass::button(ui, true, theme::primary("Save settings")).clicked() {
                    self.save_settings_now();
                }
                if glass::button(ui, !busy, egui::Button::new("Update downloader")).clicked() {
                    let tools = self.tools.clone();
                    let (events, _) = crate::spawn(ui.ctx(), move |cancel, emit| {
                        engine::update(&tools, cancel, emit)
                    });
                    self.updating = Some(events);
                }
                if glass::button(ui, !busy, egui::Button::new("Clear download list")).clicked() {
                    self.confirm_clear = true;
                }
                if self.confirmed_preferences == self.preferences() {
                    ui.label(muted("Settings saved."));
                }
            });
        });
    }
}

/// Width of the drop-down boxes on the Settings page.
const BOX: f32 = 190.0;

/// The drawing beside a section's title.
#[derive(Clone, Copy)]
enum Sign {
    Folder,
    Film,
    Bolt,
    Plus,
    Key,
}

/// A titled panel of settings, at least `height` tall under its title so that
/// neighbours line up.
fn section(ui: &mut egui::Ui, sign: Sign, title: &str, height: f32, content: impl FnOnce(&mut egui::Ui)) {
    glass::card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(26.0, 26.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, 7.0, theme::selected());
            section_icon(ui.painter(), rect.center(), sign, theme::highlight());
            ui.label(RichText::new(title).size(16.0).strong());
        });
        ui.add_space(8.0);
        ui.vertical(|ui| {
            ui.set_min_height(height);
            content(ui);
        });
    });
}

fn section_icon(painter: &egui::Painter, middle: egui::Pos2, sign: Sign, color: egui::Color32) {
    let line = egui::Stroke::new(1.5, color);
    let point = |x: f32, y: f32| middle + vec2(x, y);
    let path = |points: &[(f32, f32)]| {
        let points = points.iter().map(|&(x, y)| point(x, y)).collect();
        painter.add(egui::Shape::line(points, line));
    };
    match sign {
        Sign::Folder => path(&[
            (-7.0, -5.0), (-2.0, -5.0), (0.0, -3.0), (7.0, -3.0), (7.0, 5.0), (-7.0, 5.0), (-7.0, -5.0),
        ]),
        // A screen with a play mark.
        Sign::Film => {
            path(&[(-7.0, -6.0), (7.0, -6.0), (7.0, 6.0), (-7.0, 6.0), (-7.0, -6.0)]);
            path(&[(-2.0, -3.0), (3.0, 0.0), (-2.0, 3.0), (-2.0, -3.0)]);
        }
        Sign::Bolt => path(&[
            (1.0, -7.0), (-5.0, 1.0), (0.0, 1.0), (-1.0, 7.0), (5.0, -1.0), (0.0, -1.0), (1.0, -7.0),
        ]),
        Sign::Plus => {
            painter.circle_stroke(middle, 7.0, line);
            path(&[(-3.5, 0.0), (3.5, 0.0)]);
            path(&[(0.0, -3.5), (0.0, 3.5)]);
        }
        Sign::Key => {
            painter.circle_stroke(point(-3.5, 0.0), 3.5, line);
            path(&[(0.0, 0.0), (7.0, 0.0), (7.0, 4.0)]);
            path(&[(3.5, 0.0), (3.5, 3.0)]);
        }
    }
}

/// Names on the left in a fixed column, their controls on the right.
fn rows(ui: &mut egui::Ui, salt: &str, content: impl FnOnce(&mut egui::Ui)) {
    egui::Grid::new(salt)
        .num_columns(2)
        .min_col_width(90.0)
        .spacing([14.0, 10.0])
        .show(ui, content);
}

impl eframe::App for App {
    /// Runs even while the window is minimised, so queued downloads carry on.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.receive(ctx);
        self.check_browser(ctx);
        self.serve_phone(ctx);
        self.run_next(ctx);
        if !self.queue.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if self.applied_theme != self.theme {
            theme::select(ui.ctx(), self.theme);
            theme::title_bar(frame);
            self.applied_theme = self.theme;
        }
        let margin = |x, y| egui::Frame::new().inner_margin(egui::Margin::symmetric(x, y));
        theme::background(ui.painter(), ui.max_rect());
        drag_area(ui);
        egui::Panel::left("sidebar")
            .exact_size(200.0)
            .resizable(false)
            .frame(margin(12, 12))
            .show(ui, |ui| self.sidebar(ui));
        egui::CentralPanel::default()
            // Clear of the window buttons.
            .frame(egui::Frame::new().inner_margin(egui::Margin {
                left: 18,
                right: 18,
                top: TITLE as i8,
                bottom: 12,
            }))
            .show(ui, |ui| {
                if matches!(self.view, View::Download | View::Torrents) {
                    glass::card(ui, |ui| {
                        ui.set_width(ui.available_width());
                        self.form(ui);
                        ui.add_space(10.0);
                        self.toolbar(ui);
                    });
                    ui.add_space(12.0);
                }
                if self.view == View::Phone {
                    glass::card(ui, |ui| {
                        ui.set_width(ui.available_width());
                        self.phone_setup(ui);
                    });
                }
                if self.view == View::Browser {
                    glass::card(ui, |ui| {
                        ui.set_width(ui.available_width());
                        self.browser_setup(ui);
                    });
                    ui.add_space(12.0);
                }
                if self.view == View::Settings {
                    self.settings_page(ui);
                }
                // The list's panel fills the rest of the window.
                if self.view == View::All {
                    glass::card(ui, |ui| {
                        ui.set_min_size(ui.available_size());
                        self.list(ui);
                    });
                }
            });
        self.options_dialog(ui.ctx());
        self.files_dialog(ui.ctx());
        self.offer_dialog(ui.ctx());
        self.flight(ui.ctx());
        // Last, so a message is on top of any other pop-up.
        self.message_dialogs(ui.ctx());
        window_buttons(ui.ctx());
        resize_edges(ui.ctx());
        self.save_preferences();
    }
}

#[cfg(test)]
mod tests {
    use super::speed_and_time;

    #[test]
    fn reads_speed_and_time_left() {
        let video = "Downloading 4.9% at 10.93MiB/s, 4 min 51 sec left";
        assert_eq!(speed_and_time(video), ("10.93MiB/s", "4 min 51 sec left"));
        assert_eq!(speed_and_time("1%  115.7KiB/s  x8"), ("115.7KiB/s", ""));
        assert_eq!(speed_and_time("Downloading 0.0% at Unknown B/s"), ("", ""));
        assert_eq!(speed_and_time("Starting..."), ("", ""));
    }
}
