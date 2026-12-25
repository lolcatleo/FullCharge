//! The window. Compact, it shows one page at a time with tabs in the title
//! bar. Expanded, it shows both pages side by side.

use crate::theme::{
    self, arc, body, cat_button, display, icon, mix, strong, stroke, Icon, Spring, WindowButton,
};
use eframe::egui::{
    self, emath::easing, epaint::PathShape, pos2, vec2, Align2, Color32, Id, Key, Painter,
    PointerButton, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, ViewportCommand,
    WidgetInfo, WidgetType,
};
use std::f32::consts::{PI, TAU};
use std::time::Duration;
use fullcharge::core::{blocked, LogKind, CUTOFF_PERCENT};
use fullcharge::engine::{Engine, LogLine, Snapshot};
use fullcharge::platform;

/// One page, title bar included. The expanded window is two pages wide.
const PAGE: egui::Vec2 = vec2(400.0, 640.0);
const BAR: f32 = 52.0;
const MARGIN: f32 = 24.0;
const INNER: f32 = PAGE.x - 2.0 * MARGIN;
const TABS: [(&str, &str); 2] = [("tab-performance", "Performance"), ("tab-restore", "Restore")];

const RISKS: [(Icon, &str, &str); 5] = [
    (Icon::Clock, "Shorter battery life", "The charge drops much faster than usual."),
    (Icon::Flame, "More heat and fan noise", "Keep the vents clear. Don't run it in a bag."),
    (Icon::Battery, "Battery wear", "Heat and heavy drain age a battery sooner."),
    (Icon::Power, "Sudden shutdown", "A weak battery can cut out. Save your work."),
    (Icon::Sliders, platform::SETTINGS_RISK, "Turning it off puts them back."),
];

pub fn run() -> Result<(), String> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size(PAGE)
        .with_resizable(false)
        .with_maximize_button(false)
        // The app draws its own title bar.
        .with_decorations(false)
        .with_app_id("fullcharge");
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")) {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions { viewport, centered: true, ..Default::default() };
    eframe::run_native(
        "Fullcharge",
        options,
        Box::new(|cc| {
            theme::install_fonts(&cc.egui_ctx);
            cc.egui_ctx.set_theme(egui::Theme::Dark);
            // The layout has fixed sizes, so it can't follow a zoom.
            cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
            let window = frame::handle(cc);
            let ctx = cc.egui_ctx.clone();
            let engine = Engine::start(move || ctx.request_repaint())?;
            let rounded = frame::round_corners(window);
            Ok(Box::new(App::new(engine, window, rounded, platform::animations_enabled())))
        }),
    )
    .map_err(|e| e.to_string())
}

/// The window itself, in pixels.
#[cfg(windows)]
mod frame {
    use fullcharge::win;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    pub use win::round_corners;

    pub fn handle(cc: &eframe::CreationContext<'_>) -> isize {
        match cc.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => 0,
        }
    }

    pub fn screen_size(_: &eframe::egui::Context, window: isize) -> Option<(f32, f32)> {
        win::screen_size(window)
    }

    pub fn resize(_: &eframe::egui::Context, window: isize, width: f32, height: f32) -> bool {
        win::resize(window, width, height)
    }
}

/// The window itself, in pixels. On Linux the desktop decides where it goes.
#[cfg(not(windows))]
mod frame {
    use eframe::egui::{vec2, Context, ViewportCommand};

    pub fn handle(_: &eframe::CreationContext<'_>) -> isize {
        0
    }

    pub fn round_corners(_: isize) -> bool {
        false
    }

    pub fn screen_size(ctx: &Context, _: isize) -> Option<(f32, f32)> {
        let size = ctx.input(|i| i.viewport().monitor_size)? * ctx.pixels_per_point();
        // Leave room for a panel. Some desktops don't say how big theirs is.
        (size.y > 0.0).then_some((size.x, size.y - 48.0 * ctx.native_pixels_per_point().unwrap_or(1.0)))
    }

    /// False, without any change, when the screen is not wide enough.
    pub fn resize(ctx: &Context, window: isize, width: f32, height: f32) -> bool {
        if screen_size(ctx, window).is_some_and(|(w, _)| w < width) {
            return false;
        }
        let size = vec2(width, height) / ctx.pixels_per_point();
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
        true
    }
}

struct App {
    engine: Engine,
    window: isize,
    /// Windows 11 rounds the window. Elsewhere it needs a line around it.
    rounded: bool,
    /// The window was made to fit a small screen, if it had to be.
    fitted: bool,
    /// The warning is open.
    asking: bool,
    understood: bool,
    /// A control that takes the keyboard focus as soon as it can.
    focus: Option<&'static str>,
    /// False when animations are off in the system settings.
    motion: bool,
    tab: usize,
    expanded: bool,
    /// Which page is in view: 0, 1, or in between while sliding.
    page: Spring,
    /// 0 when compact, 1 when both pages are side by side.
    wide: Spring,
    /// False while drawing something that can be seen but not used.
    interactive: bool,
    /// Log lines revealed so far. The fraction is the line fading in.
    log_shown: f32,
}

#[derive(Clone, Copy)]
struct Look {
    fill: Color32,
    text: Color32,
    icon: Option<Icon>,
}

const PROMINENT: Look = Look { fill: theme::ACCENT, text: theme::ON_ACCENT, icon: None };
const QUIET: Look = Look { fill: theme::FILL_STRONG, text: theme::TEXT, icon: None };

/// Where a page is while it slides.
#[derive(Clone, Copy)]
struct Place {
    left: f32,
    slide: f32,
}

impl Place {
    /// Left edge for a part of the page. Parts with a higher `lag` trail
    /// behind and catch up, which gives the slide some depth.
    fn x(self, lag: f32) -> f32 {
        self.left + self.slide * lag
    }
}

impl eframe::App for App {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        theme::BACKGROUND.to_normalized_gamma_f32()
    }

    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.fit_small_screen(ctx);
        let snap = self.engine.snapshot();
        let seconds = if self.asking { theme::ENTER } else { theme::EXIT };
        let sheet = self.transition(ctx, "sheet", self.asking, seconds);
        let dt = ctx.input(|i| i.stable_dt);
        let (page, wide) = (self.tab as f32, if self.expanded { 1.0 } else { 0.0 });
        if !self.motion {
            self.page = Spring { at: page, speed: 0.0 };
            self.wide = Spring { at: wide, speed: 0.0 };
        } else if self.page.step(page, dt) | self.wide.step(wide, dt) {
            ctx.request_repaint();
        }
        let panel = egui::Frame::new().fill(theme::BACKGROUND);
        egui::CentralPanel::default().frame(panel).show(ctx, |ui| {
            // Nothing behind the warning can be clicked or tabbed to.
            self.interactive = !self.asking;
            self.title_bar(ui);
            self.pages(ui, &snap);
            self.interactive = true;
            if sheet > 0.0 {
                self.warning(ui, sheet);
            }
            // Last, so the window can be closed while the warning is open.
            self.window_buttons(ui);
            if !self.rounded {
                let edge = stroke(1.0, theme::FILL_STRONG);
                ui.painter().rect_stroke(ui.max_rect(), 0.0, edge, StrokeKind::Inside);
            }
        });
    }
}

impl App {
    fn new(engine: Engine, window: isize, rounded: bool, motion: bool) -> Self {
        Self {
            engine,
            window,
            rounded,
            fitted: false,
            asking: false,
            understood: false,
            focus: None,
            motion,
            tab: 0,
            expanded: false,
            page: Spring { at: 0.0, speed: 0.0 },
            wide: Spring { at: 0.0, speed: 0.0 },
            interactive: true,
            log_shown: 0.0,
        }
    }

    /// 0 to 1, moving toward `on` over `seconds`. Can be reversed midway.
    fn transition(&self, ctx: &egui::Context, id: &str, on: bool, seconds: f32) -> f32 {
        ctx.animate_bool_with_time(Id::new(id), on, if self.motion { seconds } else { 0.0 })
    }

    /// Scales everything down once if the screen is too low for the window,
    /// as on small laptops with a large display scale.
    fn fit_small_screen(&mut self, ctx: &egui::Context) {
        if self.fitted {
            return;
        }
        self.fitted = true;
        let scale = ctx.pixels_per_point();
        if let Some((_, height)) = frame::screen_size(ctx, self.window) {
            let zoom = height / (PAGE.y * scale);
            if zoom < 1.0 {
                ctx.set_zoom_factor(zoom * ctx.zoom_factor());
                frame::resize(ctx, self.window, PAGE.x * scale * zoom, height);
            }
        }
    }

    fn toggle_expanded(&mut self, ctx: &egui::Context) {
        let pages = if self.expanded { 1.0 } else { 2.0 };
        let scale = ctx.pixels_per_point();
        // Rounding may not make the window a pixel higher than the screen.
        let height = (PAGE.y * scale).floor();
        if frame::resize(ctx, self.window, PAGE.x * pages * scale, height) {
            self.expanded = !self.expanded;
            ctx.request_repaint();
        }
    }

    /// The bar moves the window. The tabs sit in its middle.
    fn title_bar(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let bar = Rect::from_min_size(Pos2::ZERO, vec2(ui.max_rect().width(), BAR));
        let response = ui.interact(bar, Id::new("title-bar"), Sense::click_and_drag());
        if response.double_clicked() {
            self.toggle_expanded(&ctx);
        } else if response.drag_started_by(PointerButton::Primary) {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        let wide = self.wide.at.clamp(0.0, 1.0);
        let mut painter = ui.painter().clone();
        painter.multiply_opacity(wide);
        painter.text(bar.center(), Align2::CENTER_CENTER, "Fullcharge", strong(14.0), theme::TEXT);
        if !self.expanded {
            ui.scope(|ui| {
                ui.multiply_opacity(1.0 - wide);
                self.tabs(ui);
            });
        }
    }

    fn tabs(&mut self, ui: &mut Ui) {
        let track = Rect::from_center_size(pos2(PAGE.x / 2.0, BAR / 2.0), vec2(200.0, 32.0));
        let painter = ui.painter().clone();
        painter.rect_filled(track, 16.0, theme::FILL);
        let width = (track.width() - 4.0) / TABS.len() as f32;
        // The thumb follows the pages and stretches with their speed.
        let stretch = (self.page.speed.abs() * 3.0).min(18.0);
        let left = track.left() + 2.0 + self.page.at * width - stretch / 2.0;
        let thumb = Rect::from_min_size(pos2(left, track.top() + 2.0), vec2(width + stretch, 28.0));
        painter.rect_filled(thumb.intersect(track.shrink(2.0)), 14.0, theme::SELECTED);

        let keys = ui.input(|i| {
            let pressed = |key| i.modifiers.command && i.key_pressed(key);
            if pressed(Key::Num1) { Some(0) } else { pressed(Key::Num2).then_some(1) }
        });
        if let (Some(tab), true) = (keys, self.interactive) {
            self.tab = tab;
        }
        for (i, (id, label)) in TABS.into_iter().enumerate() {
            let at = pos2(track.left() + 2.0 + i as f32 * width, track.top() - 4.0);
            let rect = Rect::from_min_size(at, vec2(width, 40.0));
            let response = self.clickable(ui, id, rect.shrink2(vec2(0.0, 6.0)), 14.0, true);
            let (interactive, selected) = (self.interactive, self.tab == i);
            response.widget_info(|| {
                WidgetInfo::selected(WidgetType::SelectableLabel, interactive, selected, label)
            });
            if response.clicked() {
                self.tab = i;
            }
            let near = (1.0 - (i as f32 - self.page.at).abs()).clamp(0.0, 1.0);
            let hover = self.hover(ui, id, &response);
            let color = mix(theme::TEXT_MUTED, theme::TEXT, near.max(hover));
            painter.text(rect.center(), Align2::CENTER_CENTER, label, strong(13.0), color);
        }
    }

    /// Close, minimize and expand, shaped like the app icon.
    fn window_buttons(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let zoom = if self.expanded {
            (WindowButton::Collapse, "Show one page", theme::ACCENT)
        } else {
            (WindowButton::Expand, "Show both pages", theme::ACCENT)
        };
        let buttons = [
            ("window-close", WindowButton::Close, "Close and restore settings", theme::CLOSE),
            ("window-minimize", WindowButton::Minimize, "Minimize", theme::WARNING),
            ("window-expand", zoom.0, zoom.1, zoom.2),
        ];
        let group = Rect::from_min_size(pos2(8.0, 10.0), vec2(80.0, 32.0));
        let over = ui.rect_contains_pointer(group);
        let near = self.transition(&ctx, "window-buttons", over, theme::FAST);
        let active = ctx.input(|i| i.viewport().focused != Some(false));
        for (i, (id, kind, label, color)) in buttons.into_iter().enumerate() {
            let center = pos2(24.0 + i as f32 * 24.0, BAR / 2.0 + 1.0);
            let rect = Rect::from_center_size(center, vec2(24.0, 28.0));
            let response = self.clickable(ui, id, rect.shrink(1.0), 8.0, true);
            response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
            // The symbol also shows for the keyboard.
            let near = if response.has_focus() { 1.0 } else { near };
            let color = if active || over { color } else { theme::SELECTED };
            let down = response.is_pointer_button_down_on();
            let color = if down { mix(color, Color32::BLACK, 0.25) } else { color };
            cat_button(ui.painter(), center, kind, color, near);
            if response.on_hover_text(label).clicked() {
                match kind {
                    WindowButton::Close => ctx.send_viewport_cmd(ViewportCommand::Close),
                    WindowButton::Minimize => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
                    WindowButton::Expand | WindowButton::Collapse => self.toggle_expanded(&ctx),
                }
            }
        }
    }

    fn pages(&mut self, ui: &mut Ui, snap: &Snapshot) {
        let wide = self.wide.at;
        for i in 0..TABS.len() {
            let place = Place {
                left: i as f32 * PAGE.x * wide,
                slide: (i as f32 - self.page.at) * PAGE.x * (1.0 - wide),
            };
            if place.slide.abs() >= PAGE.x - 1.0 {
                continue;
            }
            self.interactive = !self.asking && (self.expanded || self.tab == i);
            ui.scope(|ui| {
                ui.multiply_opacity((1.0 - place.slide.abs() / PAGE.x * 1.4).clamp(0.0, 1.0));
                if i == 0 { self.performance(ui, snap, place) } else { self.restore(ui, snap, place) }
            });
        }
        let line = theme::FILL.gamma_multiply(wide.clamp(0.0, 1.0));
        ui.painter().line_segment([pos2(PAGE.x, BAR + 8.0), pos2(PAGE.x, PAGE.y - 24.0)], stroke(1.0, line));
        ui.painter().text(
            pos2(PAGE.x / 2.0, 616.0), Align2::CENTER_CENTER, "Created by lolcat", body(12.0),
            theme::TEXT_MUTED,
        );
    }

    fn performance(&mut self, ui: &mut Ui, snap: &Snapshot, place: Place) {
        let ctx = ui.ctx().clone();
        let painter = ui.painter().clone();
        let on = self.transition(&ctx, "on", snap.on, theme::POWER_UP);
        self.cat(&ctx, &painter, pos2(PAGE.x / 2.0 + place.x(1.0), 188.0), snap, on);

        let why = blocked(&snap.status).filter(|_| !snap.on);
        let status = &snap.status;
        let (title, detail) = if snap.on && status.plugged_in {
            ("Full performance is ready", "It stays on when you unplug.".to_string())
        } else if snap.on {
            ("Full performance is on", format!("It turns off at {CUTOFF_PERCENT}% battery."))
        } else if !status.has_battery {
            ("No battery", String::new())
        } else if status.plugged_in {
            ("Plugged in", "Turn it on now to stay fast when you unplug.".to_string())
        } else if is_low(snap) {
            ("Battery is low", String::new())
        } else {
            ("Saving battery", format!("{} may slow this laptop down.", platform::NAME))
        };
        let x = place.x(1.1);
        let center = PAGE.x / 2.0 + x;
        painter.text(pos2(center, 308.0), Align2::CENTER_CENTER, title, strong(22.0), theme::TEXT);
        let message = match (&snap.notice, why.as_ref()) {
            (Some(n), _) => Some((n.text.as_str(), n.error)),
            (None, Some(why)) => Some((why.as_str(), false)),
            (None, None) => None,
        };
        let shown = match message {
            Some((text, error)) => {
                notice(&painter, x, text, if error { theme::DANGER } else { theme::WARNING });
                text
            }
            None => {
                let at = pos2(center, 336.0);
                painter.text(at, Align2::CENTER_CENTER, &detail, body(14.0), theme::TEXT_MUTED);
                &detail
            }
        };
        let percent = status.percent.map_or("unknown".into(), |p| format!("{p}%"));
        let area = Rect::from_min_max(pos2(MARGIN + x, 60.0), pos2(PAGE.x - MARGIN + x, 386.0));
        describe(ui, "status", area, format!("{title}. {shown} Battery {percent}."));

        let label = match (snap.busy, snap.on) {
            (true, true) => "Turning off…",
            (true, false) => "Turning on…",
            (false, true) => "Turn off",
            (false, false) => "Turn on full performance",
        };
        // Turning on is the one prominent button. Turning off is quieter.
        let look = Look {
            fill: mix(PROMINENT.fill, QUIET.fill, on),
            text: mix(PROMINENT.text, QUIET.text, on),
            icon: None,
        };
        let rect = Rect::from_min_size(pos2(MARGIN + place.x(1.2), 394.0), vec2(INNER, 44.0));
        if self.button(ui, "main", rect, label, look, !snap.busy && why.is_none()).clicked() {
            if snap.on {
                self.engine.set_on(false);
            } else {
                self.understood = false;
                self.asking = true;
                self.focus = Some("cancel");
            }
        }
        self.details(ui, &painter, snap, place.x(1.3));
    }

    fn details(&mut self, ui: &mut Ui, painter: &Painter, snap: &Snapshot, x: f32) {
        const ROW: f32 = 44.0;
        const PAD: f32 = 16.0;
        let power = match (snap.status.plugged_in, snap.status.seconds_left) {
            (true, _) => "Charger".to_string(),
            (false, Some(s)) => format!("Battery, {} left", duration(s)),
            (false, None) => "Battery".to_string(),
        };
        let plan = snap.plan.clone().unwrap_or_else(|| "Unknown".into());
        let settings = if snap.on {
            format!("{} of {} in place", snap.matched.done, snap.matched.total)
        } else {
            "Original".to_string()
        };
        let group = Rect::from_min_size(pos2(MARGIN + x, 458.0), vec2(INNER, 3.0 * ROW));
        painter.rect_filled(group, 18.0, theme::GROUP);
        let rows = [("Power", power), (platform::PLAN_LABEL, plan), ("Settings", settings)];
        for (i, (name, value)) in rows.into_iter().enumerate() {
            let row = Rect::from_min_size(group.min + vec2(0.0, i as f32 * ROW), vec2(INNER, ROW));
            let y = row.center().y;
            if i > 0 {
                let ends = [pos2(row.left() + PAD, row.top()), pos2(row.right() - PAD, row.top())];
                painter.line_segment(ends, stroke(1.0, theme::FILL_STRONG));
            }
            painter.text(pos2(row.left() + PAD, y), Align2::LEFT_CENTER, name, body(14.0), theme::TEXT);
            // With one page in view, the last row leads to the log.
            let link = i == 2 && !self.expanded;
            let mut color = theme::TEXT_MUTED;
            if link {
                let response = self.clickable(ui, "open-log", row.shrink(3.0), 14.0, true);
                let text = format!("{name}: {value}. Open the log");
                response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &text));
                let hover = self.hover(ui, "open-log", &response);
                color = mix(theme::TEXT_MUTED, theme::TEXT, hover);
                let tip = pos2(row.right() - PAD + 2.0 * hover, y);
                let chevron = vec![tip + vec2(-4.5, -4.5), tip, tip + vec2(-4.5, 4.5)];
                painter.add(PathShape::line(chevron, stroke(1.8, color)));
                if response.clicked() {
                    self.tab = 1;
                }
            } else {
                describe(ui, name, row, format!("{name}: {value}"));
            }
            // Plan names can be any length: cut them with an ellipsis.
            let galley = limited(painter, &value, 14.0, color, INNER - 2.0 * PAD - 112.0, 1);
            let left = row.right() - if link { PAD + 14.0 } else { PAD } - galley.size().x;
            painter.galley(pos2(left, y - galley.size().y / 2.0), galley, color);
        }
    }

    /// Everything that was changed, and the way back.
    fn restore(&mut self, ui: &mut Ui, snap: &Snapshot, place: Place) {
        let ctx = ui.ctx().clone();
        let painter = ui.painter().clone();
        let left = MARGIN + place.x(1.0);
        let available = snap.saved > 0;
        let error = snap.notice.as_ref().filter(|n| n.error);
        let (title, detail) = match (snap.busy, error, available) {
            (true, _, _) => ("Working…", "This takes a moment.".to_string()),
            (_, Some(n), _) => ("A change failed", n.text.clone()),
            (_, _, true) => (
                "Original settings saved",
                format!("Restore undoes {} changes and turns full performance off.", snap.saved),
            ),
            _ => ("Nothing to restore", "This laptop uses its original settings.".to_string()),
        };
        let lit = self.transition(&ctx, "saved", available, theme::ENTER);
        let badge = pos2(left + 28.0, 100.0);
        painter.circle_filled(badge, 28.0, mix(theme::GROUP, theme::ACCENT_DEEP, 0.55 * lit));
        // One smooth turn back whenever the originals return, and on while working.
        let turned = 1.0 - self.transition(&ctx, "turn", available, 0.8);
        let mut turn = if self.motion { easing::cubic_in_out(turned) } else { 0.0 };
        if snap.busy && self.motion {
            turn += ctx.input(|i| i.time * 1.2).fract() as f32;
            ctx.request_repaint();
        }
        if error.is_some() {
            icon(&painter, badge, 26.0, Icon::Alert, theme::DANGER);
        } else {
            theme::undo(&painter, badge, 30.0, turn, mix(theme::TEXT_MUTED, theme::ACCENT, lit));
        }
        let text = limited(&painter, &detail, 13.0, theme::TEXT_MUTED, INNER - 72.0, 2);
        let top = badge.y - (26.0 + text.size().y) / 2.0;
        painter.text(pos2(left + 72.0, top), Align2::LEFT_TOP, title, strong(17.0), theme::TEXT);
        painter.galley(pos2(left + 72.0, top + 26.0), text, theme::TEXT_MUTED);
        let area = Rect::from_min_size(pos2(left, 68.0), vec2(INNER, 68.0));
        describe(ui, "restore-status", area, format!("{title}. {detail}"));

        let rect = Rect::from_min_size(pos2(MARGIN + place.x(1.1), 152.0), vec2(INNER, 44.0));
        // Where both pages show, turning on keeps the only prominent button.
        let look = if self.expanded { QUIET } else { PROMINENT };
        let enabled = available && !snap.busy;
        if self.button(ui, "restore", rect, "Restore original settings", look, enabled).clicked() {
            self.engine.set_on(false);
        }

        let x = place.x(1.2);
        painter.text(pos2(MARGIN + x, 232.0), Align2::LEFT_CENTER, "Activity", strong(17.0), theme::TEXT);
        let look = Look { icon: Some(Icon::Folder), ..QUIET };
        let rect = Rect::from_min_size(pos2(PAGE.x - MARGIN - 148.0 + x, 216.0), vec2(148.0, 32.0));
        if self.button(ui, "folder", rect, "Backup folder", look, true).clicked() {
            platform::open_folder();
        }
        self.log(ui, snap, place.x(1.3));
    }

    /// The log. New lines stream in, a few at a time.
    fn log(&mut self, ui: &mut Ui, snap: &Snapshot, x: f32) {
        let group = Rect::from_min_size(pos2(MARGIN + x, 262.0), vec2(INNER, 328.0));
        let painter = ui.painter();
        painter.rect_filled(group, 18.0, theme::GROUP);
        if snap.log.is_empty() {
            let c = group.center();
            painter.text(
                c - vec2(0.0, 12.0), Align2::CENTER_CENTER, "No changes yet", strong(15.0), theme::TEXT,
            );
            painter.text(
                c + vec2(0.0, 12.0), Align2::CENTER_CENTER, "Turn on full performance to see them here.",
                body(13.0), theme::TEXT_MUTED,
            );
        }
        // The end of the fade runs a few lines past the last one.
        const FADE: f32 = 4.0;
        let goal = if snap.log.is_empty() { 0.0 } else { snap.log.len() as f32 + FADE };
        if !self.motion || self.log_shown > goal {
            self.log_shown = goal;
        } else if self.log_shown < goal && (self.tab == 1 || self.expanded) {
            let speed = ((goal - self.log_shown) * 3.0).max(16.0);
            self.log_shown = (self.log_shown + speed * ui.input(|i| i.stable_dt).min(0.05)).min(goal);
            ui.ctx().request_repaint();
        }
        let shown = self.log_shown;
        let area = group.shrink2(vec2(0.0, 10.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            egui::ScrollArea::vertical()
                .id_salt("log")
                .auto_shrink(false)
                .stick_to_bottom(true)
                .enable_scrolling(self.interactive)
                .show(ui, |ui| {
                    for (i, line) in snap.log.iter().enumerate() {
                        let t = easing::cubic_out(((shown - i as f32) / FADE).clamp(0.0, 1.0));
                        if t <= 0.0 {
                            break;
                        }
                        log_line(ui, line, t);
                    }
                });
        });
    }

    /// The battery ring. `on` moves the ears, the eyes and the color.
    fn cat(&self, ctx: &egui::Context, painter: &Painter, c: Pos2, snap: &Snapshot, on: f32) {
        const R: f32 = 82.0;
        let perk = if self.motion { easing::back_out(on) } else { on };
        let percent = snap.status.percent.unwrap_or(0) as f32;
        let seconds = if self.motion { theme::POWER_UP } else { 0.0 };
        let level = ctx.animate_value_with_time(Id::new("level"), percent / 100.0, seconds);
        let quiet = mix(theme::SELECTED, theme::TEXT_MUTED, 0.6);
        let color = if is_low(snap) { theme::DANGER } else { mix(quiet, theme::ACCENT, on) };

        // One ring runs outward as it powers up.
        if snap.on && on < 1.0 && self.motion {
            let wave = theme::ACCENT.gamma_multiply(0.5 * (1.0 - on));
            let line = stroke(3.0 * (1.0 - on) + 0.5, wave);
            painter.circle_stroke(c, R + 60.0 * easing::cubic_out(on), line);
        }

        // Ears: lying low while off, upright while on.
        for side in [-1.0_f32, 1.0] {
            let angle = side * (0.76 - 0.14 * perk);
            let height = 27.0 + 11.0 * perk;
            let ear = |spread: f32, base: f32, height: f32| {
                let at = |a: f32, r: f32| c + vec2(a.sin(), -a.cos()) * r;
                vec![
                    at(angle - spread, base),
                    at(angle + side * 0.07, base + height),
                    at(angle + spread, base),
                ]
            };
            let outer = mix(theme::FILL_STRONG, theme::ACCENT, on);
            let shape = ear(0.29, R - 4.0, height + 4.0);
            painter.add(Shape::convex_polygon(shape, outer, stroke(6.0, outer)));
            let inner = mix(theme::BACKGROUND, theme::ACCENT_DEEP, on);
            let shape = ear(0.15, R + 6.0, height - 13.0);
            painter.add(Shape::convex_polygon(shape, inner, stroke(2.5, inner)));
        }

        painter.circle_filled(c, R + 7.0, theme::BACKGROUND);
        arc(painter, c, R, 1.0, 12.0, theme::FILL);
        arc(painter, c, R, level, 12.0, color);
        // The 10% stop.
        let a = CUTOFF_PERCENT as f32 / 100.0 * TAU;
        let dir = vec2(a.sin(), -a.cos());
        painter.line_segment([c + dir * (R - 12.0), c + dir * (R + 7.0)], stroke(2.5, theme::TEXT));

        // Eyes: asleep while off, open while on, with a blink now and then.
        let open = on * self.blink(ctx, snap.on);
        for side in [-1.0_f32, 1.0] {
            let eye = c + vec2(side * 22.0, -35.0);
            if open > 0.15 {
                let ring = (0..24).map(|i| {
                    let a = i as f32 / 24.0 * TAU;
                    eye + vec2(a.cos() * 5.5, a.sin() * 7.5 * open)
                });
                painter.add(Shape::convex_polygon(ring.collect(), theme::TEXT, Stroke::NONE));
                let slit = vec2(0.0, 5.0 * open);
                painter.line_segment([eye - slit, eye + slit], stroke(2.2, theme::BACKGROUND));
            } else {
                let lid = (0..=10).map(|i| {
                    let t = i as f32 / 10.0;
                    eye + vec2((t - 0.5) * 13.0, (t * PI).sin() * 3.5)
                });
                painter.add(PathShape::line(lid.collect(), stroke(2.2, theme::TEXT_MUTED)));
            }
        }

        let number = match snap.status.percent {
            Some(_) => format!("{:.0}%", level * 100.0),
            None => "--".to_string(),
        };
        painter.text(c + vec2(0.0, 6.0), Align2::CENTER_CENTER, number, display(40.0), theme::TEXT);
        let source = if snap.status.plugged_in { "Plugged in" } else { "On battery" };
        painter.text(c + vec2(0.0, 38.0), Align2::CENTER_CENTER, source, body(13.0), theme::TEXT_MUTED);
    }

    /// How far the eyes are open. Sleeps between blinks instead of redrawing,
    /// so the app itself does not drain the battery.
    fn blink(&self, ctx: &egui::Context, awake: bool) -> f32 {
        const PERIOD: f32 = 5.0;
        const LENGTH: f32 = 0.22;
        let focused = ctx.input(|i| i.viewport().focused != Some(false));
        if !self.motion || !awake || !focused || self.asking {
            return 1.0;
        }
        let t = ctx.input(|i| i.time % PERIOD as f64) as f32;
        if t < LENGTH {
            ctx.request_repaint();
            1.0 - (t / LENGTH * PI).sin()
        } else {
            ctx.request_repaint_after(Duration::from_secs_f32(PERIOD - t));
            1.0
        }
    }

    /// The consequences, shown every time before anything changes.
    fn warning(&mut self, ui: &mut Ui, t: f32) {
        const SIZE: egui::Vec2 = vec2(384.0, 492.0);
        const PAD: f32 = 20.0;
        let slide = easing::cubic_out(t);
        let window = ui.max_rect();
        let painter = ui.painter().clone();
        painter.rect_filled(window, 0.0, Color32::from_black_alpha((150.0 * slide) as u8));
        let left = window.center().x - SIZE.x / 2.0;
        let top = window.bottom() - (SIZE.y + 8.0) * slide;
        let sheet = Rect::from_min_size(pos2(left, top), SIZE);
        painter.rect_filled(sheet, 26.0, theme::SHEET);

        let title = "Turn on full performance?";
        painter.text(pos2(left + PAD, top + 36.0), Align2::LEFT_CENTER, title, strong(20.0), theme::TEXT);
        let mut spoken = format!("{title} ");
        for (i, (kind, title, text)) in RISKS.into_iter().enumerate() {
            let y = top + 68.0 + i as f32 * 50.0;
            icon(&painter, pos2(left + PAD + 12.0, y + 18.0), 21.0, kind, theme::WARNING);
            let x = left + PAD + 38.0;
            painter.text(pos2(x, y), Align2::LEFT_TOP, title, strong(14.0), theme::TEXT);
            painter.text(pos2(x, y + 20.0), Align2::LEFT_TOP, text, body(13.0), theme::TEXT_MUTED);
            spoken += &format!("{title}. {text} ");
        }
        let limit = "Some laptops also cap their speed in hardware on battery. Apps can't change that.";
        let galley = limited(&painter, limit, 13.0, theme::TEXT_MUTED, SIZE.x - 2.0 * PAD, 2);
        painter.galley(pos2(left + PAD, top + 324.0), galley, theme::TEXT_MUTED);
        spoken += limit;
        describe(ui, "risks", Rect::from_min_size(sheet.min, vec2(SIZE.x, 362.0)), spoken);

        let ready = self.asking && t > 0.95;
        let width = SIZE.x - 2.0 * PAD;
        let row = Rect::from_min_size(pos2(left + PAD, top + 368.0), vec2(width, 44.0));
        if self.checkbox(ui, row, ready) {
            self.understood = !self.understood;
        }

        let gap = 12.0;
        let size = vec2((width - gap) / 2.0, 44.0);
        let cancel = Rect::from_min_size(pos2(left + PAD, top + 428.0), size);
        let accept = cancel.translate(vec2(size.x + gap, 0.0));
        let cancelled = self.button(ui, "cancel", cancel, "Cancel", QUIET, ready).clicked();
        if cancelled || (self.asking && ui.input(|i| i.key_pressed(Key::Escape))) {
            self.close_warning();
        }
        let ok = ready && self.asking && self.understood;
        if self.button(ui, "accept", accept, "Turn on", PROMINENT, ok).clicked() {
            self.close_warning();
            self.engine.set_on(true);
        }
    }

    /// Hands the keyboard focus back to the button that opened the warning.
    fn close_warning(&mut self) {
        self.asking = false;
        self.focus = Some("main");
    }

    fn checkbox(&mut self, ui: &mut Ui, row: Rect, enabled: bool) -> bool {
        let label = "I understand the risks";
        let response = self.clickable(ui, "understood", row, 12.0, enabled);
        response.widget_info(|| {
            WidgetInfo::selected(WidgetType::Checkbox, enabled, self.understood, label)
        });
        let t = self.transition(ui.ctx(), "understood-mark", self.understood, theme::FAST);
        let center = pos2(row.left() + 12.0, row.center().y);
        let square = Rect::from_center_size(center, vec2(22.0, 22.0));
        let painter = ui.painter();
        let edge = stroke(1.5, mix(theme::TEXT_MUTED, theme::ACCENT, t));
        painter.rect(square, 7.0, mix(theme::FILL, theme::ACCENT, t), edge, StrokeKind::Inside);
        if t > 0.0 {
            icon(painter, center, 17.0 * t, Icon::Check, theme::ON_ACCENT);
        }
        let at = pos2(row.left() + 38.0, center.y);
        painter.text(at, Align2::LEFT_CENTER, label, body(14.0), theme::TEXT);
        response.clicked()
    }

    fn clickable(&mut self, ui: &mut Ui, id: &'static str, rect: Rect, radius: f32, enabled: bool) -> Response {
        let enabled = enabled && self.interactive;
        let sense = if enabled { Sense::click() } else { Sense::hover() };
        let response = ui.interact(rect, Id::new(id), sense);
        if enabled && self.focus == Some(id) {
            self.focus = None;
            response.request_focus();
        }
        if response.has_focus() {
            let ring = stroke(3.0, theme::FOCUS);
            ui.painter().rect_stroke(rect.expand(2.0), radius + 2.0, ring, StrokeKind::Outside);
        }
        response
    }

    fn hover(&self, ui: &Ui, id: &str, response: &Response) -> f32 {
        let on = self.interactive && response.hovered();
        self.transition(ui.ctx(), &format!("{id}-hover"), on, theme::FAST)
    }

    fn button(
        &mut self, ui: &mut Ui, id: &'static str, rect: Rect, label: &str, look: Look, enabled: bool,
    ) -> Response {
        let radius = rect.height() / 2.0;
        let response = self.clickable(ui, id, rect, radius, enabled);
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));
        let hover = if enabled { self.hover(ui, id, &response) } else { 0.0 };
        let down = response.is_pointer_button_down_on();
        let press = self.transition(ui.ctx(), &format!("{id}-press"), down, theme::FAST);
        let live = self.transition(ui.ctx(), &format!("{id}-live"), enabled, theme::FAST);

        let fill = mix(look.fill, Color32::WHITE, 0.10 * hover);
        let fill = mix(fill, Color32::BLACK, 0.20 * press);
        let fill = mix(theme::FILL, fill, live);
        let text = mix(theme::TEXT_MUTED, look.text, live);
        let painter = ui.painter();
        // The shape gives a little under the pointer. The click area stays.
        painter.rect_filled(rect.shrink2(vec2(3.0, 1.0) * press), radius, fill);
        let size = if rect.height() < 40.0 { 13.0 } else { 15.0 };
        let galley = painter.layout_no_wrap(label.into(), strong(size), text);
        let mark = if look.icon.is_some() { 22.0 } else { 0.0 };
        let left = rect.center().x - (galley.size().x + mark) / 2.0;
        if let Some(kind) = look.icon {
            icon(painter, pos2(left + 7.5, rect.center().y), 15.0, kind, text);
        }
        let at = pos2(left + mark, rect.center().y - galley.size().y / 2.0);
        painter.galley(at, galley, text);
        response
    }
}

fn is_low(snap: &Snapshot) -> bool {
    !snap.status.plugged_in && snap.status.percent.is_some_and(|p| p <= CUTOFF_PERCENT)
}

/// One log entry. `t` is how far it has faded and slid in.
fn log_line(ui: &mut Ui, line: &LogLine, t: f32) {
    let (kind, color) = match line.kind {
        LogKind::Info => (Icon::Info, theme::TEXT_MUTED),
        LogKind::Created => (Icon::Plus, theme::ACCENT),
        LogKind::Changed => (Icon::Sliders, theme::ACCENT),
        LogKind::Deleted => (Icon::Minus, theme::WARNING),
        LogKind::Restored => (Icon::Undo, theme::ACCENT),
        LogKind::Failed => (Icon::Alert, theme::DANGER),
    };
    // Registry paths have no spaces, so let them break anywhere.
    let mut job = egui::text::LayoutJob::simple(line.text.clone(), body(12.5), theme::TEXT, INNER - 124.0);
    job.wrap.break_anywhere = line.text.contains(['\\', '/']);
    let galley = ui.painter().layout_job(job);
    let height = galley.size().y + 12.0;
    let (rect, response) = ui.allocate_exact_size(vec2(INNER, height), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &line.text));
    let mut painter = ui.painter().clone();
    painter.multiply_opacity(t);
    let at = rect.min + vec2(14.0 * (1.0 - t), 6.0);
    icon(&painter, at + vec2(22.0, 8.0), 13.0, kind, color);
    painter.galley(at + vec2(38.0, 0.0), galley, theme::TEXT);
    painter.text(at + vec2(INNER - 16.0, 1.0), Align2::RIGHT_TOP, &line.time, body(11.5), theme::TEXT_MUTED);
}

/// Gives painted text to screen readers.
fn describe(ui: &mut Ui, id: &str, rect: Rect, text: String) {
    let response = ui.interact(rect, Id::new(("describe", id)), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &text));
}

/// Text cut with an ellipsis after `rows` lines.
fn limited(
    painter: &Painter, text: &str, size: f32, color: Color32, width: f32, rows: usize,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(text.into(), body(size), color, width);
    job.wrap.max_rows = rows;
    painter.layout_job(job)
}

/// A message in the space between the headline and the button.
fn notice(painter: &Painter, x: f32, text: &str, color: Color32) {
    let galley = limited(painter, text, 12.5, theme::TEXT, INNER - 54.0, 3);
    let rect = Rect::from_min_size(pos2(MARGIN + x, 330.0), vec2(INNER, (galley.size().y + 12.0).max(36.0)));
    painter.rect_filled(rect, 14.0, mix(theme::BACKGROUND, color, 0.16));
    icon(painter, pos2(rect.left() + 22.0, rect.center().y), 17.0, Icon::Alert, color);
    let at = pos2(rect.left() + 42.0, rect.center().y - galley.size().y / 2.0);
    painter.galley(at, galley, theme::TEXT);
}

fn duration(seconds: u32) -> String {
    match (seconds / 3600, seconds % 3600 / 60) {
        (0, m) => format!("{m} min"),
        (h, m) => format!("{h} h {m} min"),
    }
}
