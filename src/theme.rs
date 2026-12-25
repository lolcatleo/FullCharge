//! Design tokens and icons. Colors, type and motion are only defined here.

use eframe::egui::{
    epaint::PathShape, pos2, vec2, Color32, Context, FontData, FontDefinitions, FontFamily, FontId,
    Painter, Pos2, Rect, Shape, Stroke, StrokeKind,
};
use std::f32::consts::TAU;
use std::sync::Arc;

// Apple's dark system colors.
pub const BACKGROUND: Color32 = Color32::from_rgb(0x1C, 0x1C, 0x1E);
/// Grouped rows on the background.
pub const GROUP: Color32 = Color32::from_rgb(0x2C, 0x2C, 0x2E);
/// Sheets, above everything else.
pub const SHEET: Color32 = Color32::from_rgb(0x2C, 0x2C, 0x2E);
/// Quiet buttons, tracks and lines.
pub const FILL: Color32 = Color32::from_rgb(0x3A, 0x3A, 0x3C);
pub const FILL_STRONG: Color32 = Color32::from_rgb(0x48, 0x48, 0x4A);
pub const SELECTED: Color32 = Color32::from_rgb(0x63, 0x63, 0x66);
pub const TEXT: Color32 = Color32::WHITE;
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0xAE, 0xAE, 0xB2);
pub const ACCENT: Color32 = Color32::from_rgb(0x30, 0xD1, 0x58);
pub const ACCENT_DEEP: Color32 = Color32::from_rgb(0x18, 0x7A, 0x32);
pub const ON_ACCENT: Color32 = Color32::from_rgb(0x06, 0x1C, 0x0B);
pub const WARNING: Color32 = Color32::from_rgb(0xFF, 0xD6, 0x00);
pub const DANGER: Color32 = Color32::from_rgb(0xFF, 0x61, 0x65);
pub const CLOSE: Color32 = Color32::from_rgb(0xFF, 0x42, 0x45);
pub const FOCUS: Color32 = Color32::from_rgb(0x5C, 0xB8, 0xFF);

/// Seconds. Leaving is faster than arriving.
pub const FAST: f32 = 0.12;
pub const ENTER: f32 = 0.32;
pub const EXIT: f32 = 0.20;
pub const POWER_UP: f32 = 0.6;

pub fn body(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("strong".into()))
}

pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

pub fn install_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    let sources: [(FontFamily, &str, &'static [u8]); 3] = [
        (FontFamily::Proportional, "inter", include_bytes!("../assets/fonts/Inter_400Regular.ttf")),
        (
            FontFamily::Name("strong".into()),
            "inter-semibold",
            include_bytes!("../assets/fonts/Inter_600SemiBold.ttf"),
        ),
        (
            FontFamily::Name("display".into()),
            "inter-bold",
            include_bytes!("../assets/fonts/Inter_700Bold.ttf"),
        ),
    ];
    for (family, name, bytes) in sources {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(bytes)));
        let names = std::iter::once(name.to_string()).chain(fallback.iter().cloned()).collect();
        fonts.families.insert(family, names);
    }
    ctx.set_fonts(fonts);
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t.clamp(0.0, 1.0))
}

pub fn stroke(width: f32, color: Color32) -> Stroke {
    Stroke::new(width, color)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Alert,
    Battery,
    Check,
    Clock,
    Flame,
    Folder,
    Info,
    Minus,
    Plus,
    Power,
    Sliders,
    Undo,
}

/// One outline family, drawn on a 24 by 24 grid.
pub fn icon(painter: &Painter, center: Pos2, size: f32, kind: Icon, color: Color32) {
    let s = size / 24.0;
    let at = |x: f32, y: f32| center + vec2(x - 12.0, y - 12.0) * s;
    let pen = stroke((2.0 * s).max(1.4), color);
    let line = |points: &[(f32, f32)]| {
        let points = points.iter().map(|p| at(p.0, p.1)).collect();
        painter.add(PathShape::line(points, pen));
    };
    let closed = |points: &[(f32, f32)]| {
        let points = points.iter().map(|p| at(p.0, p.1)).collect();
        painter.add(PathShape::closed_line(points, pen));
    };
    match kind {
        Icon::Alert => {
            closed(&[(12.0, 3.5), (22.0, 20.5), (2.0, 20.5)]);
            line(&[(12.0, 10.0), (12.0, 14.5)]);
            painter.circle_filled(at(12.0, 17.5), 1.3 * s, color);
        }
        Icon::Battery => {
            let shell = Rect::from_min_max(at(2.0, 7.0), at(19.0, 17.0));
            painter.rect_stroke(shell, 2.5 * s, pen, StrokeKind::Middle);
            line(&[(22.0, 10.5), (22.0, 13.5)]);
            line(&[(6.0, 10.5), (6.0, 13.5)]);
        }
        Icon::Check => line(&[(5.0, 12.5), (10.0, 17.5), (19.5, 7.0)]),
        Icon::Clock => {
            painter.circle_stroke(center, 9.5 * s, pen);
            line(&[(12.0, 6.5), (12.0, 12.0), (15.5, 14.0)]);
        }
        Icon::Flame => closed(&[
            (12.0, 2.5), (13.5, 6.5), (17.0, 10.0), (18.5, 14.0), (17.5, 18.0), (14.5, 21.0),
            (12.0, 21.5), (9.5, 21.0), (6.5, 18.0), (5.5, 14.5), (7.0, 11.0), (9.5, 12.5), (10.5, 8.0),
        ]),
        Icon::Folder => closed(&[
            (3.0, 5.0), (9.0, 5.0), (11.5, 8.0), (21.0, 8.0), (21.0, 19.0), (3.0, 19.0),
        ]),
        Icon::Info => {
            painter.circle_stroke(center, 9.5 * s, pen);
            line(&[(12.0, 11.0), (12.0, 16.5)]);
            painter.circle_filled(at(12.0, 7.5), 1.3 * s, color);
        }
        Icon::Minus => line(&[(5.0, 12.0), (19.0, 12.0)]),
        Icon::Plus => {
            line(&[(5.0, 12.0), (19.0, 12.0)]);
            line(&[(12.0, 5.0), (12.0, 19.0)]);
        }
        Icon::Undo => undo(painter, center, size, 0.0, color),
        Icon::Power => {
            line(&[(12.0, 2.5), (12.0, 11.5)]);
            let arc = (0..=24).map(|i| {
                let a = (0.13 + 0.74 * i as f32 / 24.0) * TAU;
                center + vec2(a.sin(), -a.cos()) * 9.0 * s + vec2(0.0, 0.8 * s)
            });
            painter.add(PathShape::line(arc.collect(), pen));
        }
        Icon::Sliders => {
            for (y, knob) in [(7.0, 15.5), (17.0, 8.5)] {
                line(&[(3.0, y), (knob - 3.0, y)]);
                line(&[(knob + 3.0, y), (21.0, y)]);
                painter.circle_stroke(at(knob, y), 3.0 * s, pen);
            }
        }
    }
}

/// Part of a ring, clockwise from the top. `to` is 0 to 1.
pub fn arc(painter: &Painter, c: Pos2, r: f32, to: f32, width: f32, color: Color32) {
    if to < 0.002 {
        return;
    }
    let steps = (to * 160.0).ceil().max(2.0) as usize;
    let point = |i: usize| {
        let a = to * i as f32 / steps as f32 * TAU;
        pos2(c.x + a.sin() * r, c.y - a.cos() * r)
    };
    if to >= 0.999 {
        let ring = (0..steps).map(point).collect();
        painter.add(PathShape::closed_line(ring, stroke(width, color)));
        return;
    }
    painter.add(PathShape::line((0..=steps).map(point).collect(), stroke(width, color)));
    painter.circle_filled(point(0), width / 2.0, color);
    painter.circle_filled(point(steps), width / 2.0, color);
}

/// The restore arrow. `turn` spins it counterclockwise, in full turns.
pub fn undo(painter: &Painter, center: Pos2, size: f32, turn: f32, color: Color32) {
    let s = size / 24.0;
    let pen = stroke((2.0 * s).max(1.4), color);
    let at = |a: f32, r: f32| center + vec2(a.sin(), -a.cos()) * r * s;
    let start = -(0.17 + turn) * TAU;
    let points = (0..=30).map(|i| at(start + 0.80 * TAU * i as f32 / 30.0, 8.5));
    painter.add(PathShape::line(points.collect(), pen));
    let tip = at(start, 8.5);
    let along = vec2(start.cos(), start.sin()) * 5.5 * s;
    let across = vec2(-along.y, along.x);
    painter.add(PathShape::line(vec![tip + along - across * 0.75, tip, tip + along + across * 0.75], pen));
}

/// A damped spring: moves with momentum and can change direction midway.
pub struct Spring {
    pub at: f32,
    pub speed: f32,
}

impl Spring {
    /// Moves toward `target`. True while still moving.
    pub fn step(&mut self, target: f32, dt: f32) -> bool {
        const STIFFNESS: f32 = 320.0;
        const DAMPING: f32 = 30.0;
        // Small fixed steps feel the same at 60 and at 240 frames per second.
        let steps = (dt.clamp(0.0, 0.05) / 0.002).ceil().max(1.0);
        let h = dt.clamp(0.0, 0.05) / steps;
        for _ in 0..steps as usize {
            self.speed += ((target - self.at) * STIFFNESS - self.speed * DAMPING) * h;
            self.at += self.speed * h;
        }
        let moving = (target - self.at).abs() > 0.0005 || self.speed.abs() > 0.005;
        if !moving {
            (self.at, self.speed) = (target, 0.0);
        }
        moving
    }
}

/// What a window button does. Its symbol shows while the pointer is near.
#[derive(Clone, Copy, PartialEq)]
pub enum WindowButton {
    Close,
    Minimize,
    Expand,
    Collapse,
}

/// A window button in the shape of the app icon: a small cat head. `near`
/// raises the ears and shows the symbol.
pub fn cat_button(painter: &Painter, c: Pos2, kind: WindowButton, color: Color32, near: f32) {
    const R: f32 = 6.5;
    for side in [-1.0_f32, 1.0] {
        let at = |a: f32, r: f32| c + vec2(side * a.sin(), -a.cos()) * r;
        let ear = vec![at(0.18, R - 0.8), at(0.72, R + 4.0 + 1.2 * near), at(1.18, R - 0.8)];
        painter.add(Shape::convex_polygon(ear, color, stroke(0.8, color)));
    }
    painter.circle_filled(c, R, color);
    if near <= 0.0 {
        return;
    }
    let pen = stroke(1.4, Color32::from_black_alpha((190.0 * near) as u8));
    let line = |x1: f32, y1: f32, x2: f32, y2: f32| {
        painter.line_segment([c + vec2(x1, y1), c + vec2(x2, y2)], pen);
    };
    match kind {
        WindowButton::Close => {
            line(-2.5, -2.5, 2.5, 2.5);
            line(2.5, -2.5, -2.5, 2.5);
        }
        WindowButton::Minimize => line(-3.2, 0.0, 3.2, 0.0),
        // Arrows pointing apart, or toward each other.
        WindowButton::Expand => {
            for s in [-1.0, 1.0] {
                line(s * 3.6, 0.0, s * 1.6, -2.0);
                line(s * 3.6, 0.0, s * 1.6, 2.0);
            }
        }
        WindowButton::Collapse => {
            for s in [-1.0, 1.0] {
                line(s * 1.2, 0.0, s * 3.2, -2.0);
                line(s * 1.2, 0.0, s * 3.2, 2.0);
            }
        }
    }
}
