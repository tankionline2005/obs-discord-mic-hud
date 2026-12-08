//! Отрисовка оверлея (без логики: получает готовую модель представления).

use std::f32::consts::PI;
use std::time::Duration;

use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Vec2, pos2, vec2};

use crate::config::Colors;
use crate::i18n::Strings;
use crate::state::{Mic, OffReason, SourceState, Summary};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    On,
    Off,
    Unknown,
}

/// Чей это значок (куда отправлять клик).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Discord,
    Obs,
}

/// Что делает круглая кнопка-значок.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    /// Микрофон.
    Mic,
    /// Звук (наушники), только Discord.
    Sound,
}

pub struct Button {
    pub kind: ButtonKind,
    pub color: Color32,
    pub glyph: Glyph,
    /// Клик переключает состояние в приложении.
    pub clickable: bool,
}

pub struct Row {
    pub source: Source,
    pub name: &'static str,
    /// Логотип приложения; если не загрузился — вместо него пишется `name`.
    pub logo: Option<egui::TextureId>,
    pub text: String,
    /// Цвет текста состояния.
    pub color: Color32,
    /// Значки-кнопки: микрофон и (для Discord, по желанию) звук.
    pub buttons: Vec<Button>,
    /// Приглушённо (например, Discord вне голосового канала).
    pub dim: bool,
    /// `text` — временное сообщение (например, ошибка переключения).
    pub notice: bool,
}

pub struct View {
    pub rows: Vec<Row>,
    pub summary: Option<(String, Color32)>,
    /// Показывать текст состояния рядом со значком.
    pub show_text: bool,
    /// Значки справа от логотипа (иначе слева).
    pub icons_right: bool,
    /// Рамка, привлекающая внимание: цвет и мигание.
    pub alert: Option<(Color32, bool)>,
}

pub fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// Текст, цвет и значок для состояния источника.
pub fn describe(
    state: &SourceState,
    t: &Strings,
    colors: &Colors,
    lost_timeout: Duration,
) -> (String, Color32, Glyph, bool) {
    let grey = rgb(colors.unavailable);
    let mic = |m: &Mic| -> (String, Color32, Glyph) {
        match m {
            Mic::On => (t.mic_on.into(), rgb(colors.on), Glyph::On),
            Mic::PushToTalk => (t.mic_ptt.into(), rgb(colors.ptt), Glyph::On),
            Mic::Off(r) => {
                let text = match r {
                    OffReason::Muted => t.mic_muted,
                    OffReason::Deafened => t.mic_deafened,
                    OffReason::ServerMuted => t.mic_server_muted,
                    OffReason::Inactive => t.mic_inactive,
                };
                (text.into(), rgb(colors.off), Glyph::Off)
            }
        }
    };
    match state {
        SourceState::Live(m) => {
            let (s, c, g) = mic(m);
            (s, c, g, false)
        }
        SourceState::NoVoice(m) => {
            let (_, c, g) = mic(m);
            (t.no_voice.into(), c, g, true)
        }
        SourceState::ConnectionLost { since } if since.elapsed() < lost_timeout => {
            (t.st_lost.into(), rgb(colors.ptt), Glyph::Unknown, false)
        }
        SourceState::ConnectionLost { .. } => (t.st_unavailable.into(), grey, Glyph::Unknown, false),
        SourceState::Unknown => (t.st_checking.into(), grey, Glyph::Unknown, false),
        SourceState::Connecting => (t.st_connecting.into(), grey, Glyph::Unknown, false),
        SourceState::Disabled => (t.st_disabled.into(), grey, Glyph::Unknown, true),
        SourceState::NotConfigured => (t.st_not_configured.into(), grey, Glyph::Unknown, false),
        SourceState::NotRunning => (t.st_not_running.into(), grey, Glyph::Unknown, false),
        SourceState::AuthRequired => (t.st_auth_required.into(), rgb(colors.ptt), Glyph::Unknown, false),
        SourceState::AccessDenied(_) => (t.st_access_denied.into(), rgb(colors.ptt), Glyph::Unknown, false),
        SourceState::Incompatible(_) => (t.st_incompatible.into(), rgb(colors.ptt), Glyph::Unknown, false),
        SourceState::SourceMissing(_) => (t.st_source_missing.into(), rgb(colors.ptt), Glyph::Unknown, false),
        SourceState::Error(_) => (t.st_error.into(), rgb(colors.ptt), Glyph::Unknown, false),
    }
}

pub fn summary_text(s: Summary, on_names: &[&str], conflict: bool, t: &Strings, colors: &Colors) -> (String, Color32) {
    match s {
        Summary::SomeOn => {
            let mut text = format!("(!) {}: {}", t.sum_on, on_names.join(" + "));
            if conflict {
                text = format!("{text} · {}", t.sum_conflict);
            }
            (text, rgb(colors.on))
        }
        Summary::PttOnly => (t.sum_ptt.into(), rgb(colors.ptt)),
        Summary::AllOff => (t.sum_all_off.into(), rgb(colors.off)),
        Summary::Unknown => (t.sum_unknown.into(), rgb(colors.unavailable)),
        Summary::Nothing => (t.sum_nothing.into(), rgb(colors.unavailable)),
    }
}

pub struct Response {
    /// Нужный размер окна (в точках).
    pub size: Vec2,
    pub start_drag: bool,
    /// Новый масштаб, если пользователь тянет за угол.
    pub new_scale: Option<f32>,
    /// По какому значку кликнули.
    pub clicked: Option<(Source, ButtonKind)>,
    /// Области кликабельных значков (в точках, от левого верхнего угла окна).
    pub icon_rects: Vec<Rect>,
}

/// Нарисовать оверлей в `ui`. `edit` — режим перемещения (не сквозной).
/// `pointer_valid` — можно ли верить положению курсора (в сквозном режиме окно не узнаёт, что курсор ушёл).
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut egui::Ui,
    view: &View,
    scale: f32,
    colors: &Colors,
    bg_opacity: f32,
    edit: bool,
    pointer_valid: bool,
    time: f64,
) -> Response {
    let s = scale;
    let pad = 8.0 * s;
    let row_h = 26.0 * s;
    let icon_d = 20.0 * s;
    let logo_d = 20.0 * s;
    let gap = 8.0 * s;
    let name_font = FontId::proportional(12.0 * s);
    let text_font = FontId::proportional(14.0 * s);
    let sum_font = FontId::proportional(12.5 * s);
    let text_col = rgb(colors.text);

    // --- Измерение ---
    let measure = |text: &str, font: &FontId| -> f32 {
        ui.fonts_mut(|f| {
            f.layout_no_wrap(text.to_string(), font.clone(), Color32::WHITE)
                .size()
                .x
        })
    };
    let name_w = view
        .rows
        .iter()
        .map(|r| {
            if r.logo.is_some() {
                logo_d
            } else {
                measure(r.name, &name_font)
            }
        })
        .fold(0.0, f32::max);
    let text_w = view
        .rows
        .iter()
        .filter(|r| view.show_text || r.forced_text())
        .map(|r| measure(&r.text, &text_font) + gap)
        .fold(0.0, f32::max);
    let icon_gap = 4.0 * s;
    let icons_w = view
        .rows
        .iter()
        .map(|r| r.buttons.len() as f32 * (icon_d + icon_gap) - icon_gap)
        .fold(0.0, f32::max);
    let mut width = pad * 2.0 + icons_w + gap + name_w + text_w;
    let sum_h = if view.summary.is_some() { 22.0 * s } else { 0.0 };
    if let Some((text, _)) = &view.summary {
        width = width.max(pad * 2.0 + measure(text, &sum_font) + 8.0 * s);
    }
    let mut height = pad * 2.0 + row_h * view.rows.len() as f32 + sum_h;
    if view.rows.is_empty() && view.summary.is_none() {
        width = 40.0 * s;
        height = 20.0 * s;
    }
    let size = vec2(width.ceil(), height.ceil());

    let rect = Rect::from_min_size(Pos2::ZERO, size);
    let painter = ui.painter();
    let radius = CornerRadius::same((10.0 * s) as u8);

    // --- Фон и рамка ---
    let bg = rgb(colors.background).gamma_multiply(bg_opacity);
    painter.rect_filled(rect, radius, bg);
    if let Some((c, blink)) = view.alert {
        let pulse = if blink {
            0.55 + 0.45 * ((time * 2.0 * PI as f64 * 0.8).sin() as f32)
        } else {
            1.0
        };
        painter.rect_stroke(
            rect.shrink(1.5 * s),
            radius,
            Stroke::new(3.0 * s, c.gamma_multiply(pulse)),
            StrokeKind::Inside,
        );
    } else if edit {
        painter.rect_stroke(
            rect.shrink(0.5),
            radius,
            Stroke::new(1.0, text_col.gamma_multiply(0.35)),
            StrokeKind::Inside,
        );
    }

    // --- Взаимодействие с окном (только в режиме редактирования) ---
    // Регистрируется до значков, чтобы клик по значку достался значку, а перетаскивание — окну.
    let body = edit.then(|| ui.interact(rect, ui.scope_id().with("body"), Sense::click_and_drag()));

    // --- Строки ---
    let mut clicked = None;
    let mut icon_rects = Vec::new();
    let mut y = pad;
    // Колонки: [значки][логотип] или [логотип][значки], затем текст.
    let (icons_x, name_x) = if view.icons_right {
        (pad + name_w + gap, pad)
    } else {
        (pad, pad + icons_w + gap)
    };
    let text_x = pad + icons_w + gap + name_w + gap;
    for row in &view.rows {
        let alpha = if row.dim { 0.55 } else { 1.0 };
        let cy = y + row_h / 2.0;
        for (i, b) in row.buttons.iter().enumerate() {
            let center = pos2(icons_x + icon_d / 2.0 + i as f32 * (icon_d + icon_gap), cy);
            if b.clickable {
                let hit = Rect::from_center_size(center, Vec2::splat(icon_d + icon_gap));
                icon_rects.push(hit);
                let resp = ui.interact(hit, ui.scope_id().with((row.name, i)), Sense::click());
                if resp.hovered() && pointer_valid {
                    painter.circle_stroke(center, icon_d / 2.0 + 2.0 * s, Stroke::new(1.5 * s, text_col));
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() && pointer_valid {
                    clicked = Some((row.source, b.kind));
                }
            }
            let color = b.color.gamma_multiply(alpha);
            match b.kind {
                ButtonKind::Mic => draw_mic_icon(painter, center, icon_d / 2.0, color, b.glyph),
                ButtonKind::Sound => draw_headphones_icon(painter, center, icon_d / 2.0, color, b.glyph),
            }
        }
        let center = pos2(name_x, cy);
        match row.logo {
            Some(tex) => {
                let r = Rect::from_min_size(pos2(name_x, center.y - logo_d / 2.0), vec2(logo_d, logo_d));
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                painter.image(tex, r, uv, Color32::WHITE.gamma_multiply(alpha));
            }
            None => {
                painter.text(
                    pos2(name_x, center.y),
                    Align2::LEFT_CENTER,
                    row.name,
                    name_font.clone(),
                    text_col.gamma_multiply(0.75 * alpha),
                );
            }
        }
        if view.show_text || row.forced_text() {
            painter.text(
                pos2(text_x, center.y),
                Align2::LEFT_CENTER,
                &row.text,
                text_font.clone(),
                lighten(row.color).gamma_multiply(alpha),
            );
        }
        y += row_h;
    }
    if let Some((text, color)) = &view.summary {
        let r = Rect::from_min_size(pos2(pad, y + 2.0 * s), vec2(width - pad * 2.0, sum_h - 4.0 * s));
        painter.rect_filled(r, CornerRadius::same((5.0 * s) as u8), color.gamma_multiply(0.22));
        painter.text(r.center(), Align2::CENTER_CENTER, text, sum_font, lighten(*color));
    }

    // --- Перетаскивание и масштаб (только в режиме редактирования) ---
    let mut start_drag = false;
    let mut new_scale = None;
    if let Some(body) = body {
        let grip = Rect::from_min_max(rect.max - vec2(14.0, 14.0), rect.max);
        let grip_resp = ui.interact(grip, ui.scope_id().with("grip"), Sense::drag());
        for i in 0..3 {
            let o = 4.0 + i as f32 * 3.5;
            painter.line_segment(
                [
                    pos2(rect.max.x - o, rect.max.y - 2.0),
                    pos2(rect.max.x - 2.0, rect.max.y - o),
                ],
                Stroke::new(1.0, text_col.gamma_multiply(0.5)),
            );
        }
        if grip_resp.dragged() {
            let d = grip_resp.drag_delta();
            let ratio = ((height + d.y) / height).max((width + d.x) / width);
            new_scale = Some((scale * ratio).clamp(0.5, 4.0));
        } else if body.drag_started() {
            start_drag = true;
        }
        if grip_resp.hovered() || grip_resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
        } else if body.hovered() && clicked.is_none() && !icon_rects.iter().any(|r| ui.rect_contains_pointer(*r)) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
    }

    Response {
        size,
        start_drag,
        new_scale,
        clicked,
        icon_rects,
    }
}

impl Row {
    /// Текст показывается даже в минималистичном режиме: это сообщение, а не состояние.
    fn forced_text(&self) -> bool {
        self.notice
    }
}

fn lighten(c: Color32) -> Color32 {
    let f = |v: u8| (v as f32 + (255.0 - v as f32) * 0.25) as u8;
    Color32::from_rgba_unmultiplied(f(c.r()), f(c.g()), f(c.b()), c.a())
}

/// Значок: цветной круг с наушниками (перечёркнутыми, если звук выключен).
fn draw_headphones_icon(p: &egui::Painter, c: Pos2, r: f32, color: Color32, glyph: Glyph) {
    p.circle_filled(c, r, color);
    let fg = Color32::from_rgba_unmultiplied(255, 255, 255, (color.a() as f32 * 0.95) as u8);
    let w = r * 0.13;
    // Оголовье (верхняя полуокружность).
    let arc_c = pos2(c.x, c.y + r * 0.05);
    let ar = r * 0.48;
    let pts: Vec<Pos2> = (0..=16)
        .map(|i| {
            let a = PI + PI * i as f32 / 16.0;
            pos2(arc_c.x + ar * a.cos(), arc_c.y + ar * a.sin())
        })
        .collect();
    p.add(Shape::line(pts, Stroke::new(w, fg)));
    // Чашки.
    for dx in [-1.0, 1.0] {
        let x = c.x + dx * (ar - r * 0.06);
        let cup = Rect::from_center_size(pos2(x, c.y + r * 0.22), vec2(r * 0.26, r * 0.42));
        p.rect_filled(cup, CornerRadius::same((r * 0.08) as u8), fg);
    }
    if glyph == Glyph::Off {
        let a = pos2(c.x - r * 0.62, c.y - r * 0.62);
        let b = pos2(c.x + r * 0.62, c.y + r * 0.62);
        p.line_segment([a, b], Stroke::new(w * 2.6, color));
        p.line_segment([a, b], Stroke::new(w * 1.2, fg));
    }
}

/// Значок: цветной круг с микрофоном (перечёркнутым, если выключен) или «?».
fn draw_mic_icon(p: &egui::Painter, c: Pos2, r: f32, color: Color32, glyph: Glyph) {
    p.circle_filled(c, r, color);
    let fg = Color32::from_rgba_unmultiplied(255, 255, 255, (color.a() as f32 * 0.95) as u8);
    if glyph == Glyph::Unknown {
        p.text(c, Align2::CENTER_CENTER, "?", FontId::proportional(r * 1.3), fg);
        return;
    }
    let w = r * 0.13;
    // Капсула.
    let cap = Rect::from_min_max(
        pos2(c.x - r * 0.24, c.y - r * 0.62),
        pos2(c.x + r * 0.24, c.y + r * 0.12),
    );
    p.rect_filled(cap, CornerRadius::same((r * 0.24) as u8), fg);
    // Дужка (нижняя полуокружность).
    let arc_c = pos2(c.x, c.y - r * 0.12);
    let ar = r * 0.45;
    let pts: Vec<Pos2> = (0..=16)
        .map(|i| {
            let a = PI * i as f32 / 16.0;
            pos2(arc_c.x + ar * a.cos(), arc_c.y + ar * a.sin())
        })
        .collect();
    p.add(Shape::line(pts, Stroke::new(w, fg)));
    // Ножка и подставка.
    p.line_segment(
        [pos2(c.x, c.y + r * 0.33), pos2(c.x, c.y + r * 0.58)],
        Stroke::new(w, fg),
    );
    p.line_segment(
        [pos2(c.x - r * 0.25, c.y + r * 0.6), pos2(c.x + r * 0.25, c.y + r * 0.6)],
        Stroke::new(w, fg),
    );
    if glyph == Glyph::Off {
        let a = pos2(c.x - r * 0.62, c.y - r * 0.62);
        let b = pos2(c.x + r * 0.62, c.y + r * 0.62);
        p.line_segment([a, b], Stroke::new(w * 2.6, color));
        p.line_segment([a, b], Stroke::new(w * 1.2, fg));
    }
}
