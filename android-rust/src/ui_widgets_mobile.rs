//! Mobile touch-friendly egui widgets, visual backdrops, visualizers, BottomNav, MiniPlayer,
//! and swipe/gesture classification helpers for FRF Music Android (Pure-Rust).

use crate::covers::{
    paint_horizontal_gradient, paint_rounded_cover, paint_spinning_vinyl, paint_vertical_gradient,
    ArtPalette, CoverArt,
};
use crate::effects::{
    paint_animated_background, paint_ring_visualizer, paint_strip_visualizer,
};
use crate::i18n;
use crate::icons::{self, Icon};
use crate::models::Track;
use crate::theme::{blend, bold_font, bold_text, with_alpha, ThemePalette};
use crate::ui_mobile::NavTab;
use egui::{Color32, CornerRadius, Id, Painter, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};

// ---------------------------------------------------------------------------
// Gesture thresholds & constants (MOBILE_UI_SPEC.md §2.4, §4.1, §4.3, §6.4)
// ---------------------------------------------------------------------------

pub const MINI_SWIPE_SKIP_DX: f32 = 56.0;
pub const MINI_SWIPE_EXPAND_DY: f32 = -40.0;
pub const MINI_SWIPE_DISMISS_DY: f32 = 90.0;
pub const NP_DISMISS_DRAG_Y: f32 = 85.0;
pub const NP_DISMISS_FLICK_MIN_Y: f32 = 22.0;
pub const NP_DISMISS_FLICK_VY: f32 = 380.0;
pub const NP_SWIPE_TAB_DX: f32 = 45.0;
pub const LONG_PRESS_SECS: f64 = 0.42;
pub const DOUBLE_TAP_SECS: f64 = 0.30;

// ---------------------------------------------------------------------------
// Equalizer Presets (10 exact built-in presets from MOBILE_UI_SPEC.md §6.4)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct EqPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub bands: [f32; 5],
    pub bass: f32,
    pub surround: f32,
}

pub const EQ_PRESETS: &[EqPreset] = &[
    EqPreset {
        id: "flat",
        name: "Flat",
        bands: [0.0, 0.0, 0.0, 0.0, 0.0],
        bass: 0.0,
        surround: 0.0,
    },
    EqPreset {
        id: "bass-boost",
        name: "Bass Boost",
        bands: [8.0, 6.0, 2.0, 0.0, 0.0],
        bass: 7.0,
        surround: 0.0,
    },
    EqPreset {
        id: "rock",
        name: "Rock",
        bands: [5.0, 3.0, -1.0, 3.0, 5.0],
        bass: 3.0,
        surround: 2.0,
    },
    EqPreset {
        id: "pop",
        name: "Pop",
        bands: [-1.0, 2.0, 5.0, 2.0, -2.0],
        bass: 2.0,
        surround: 1.0,
    },
    EqPreset {
        id: "hip-hop",
        name: "Hip-Hop",
        bands: [7.0, 5.0, 0.0, 2.0, 4.0],
        bass: 6.0,
        surround: 2.0,
    },
    EqPreset {
        id: "electronic",
        name: "Electronic",
        bands: [6.0, 4.0, -1.0, 3.0, 6.0],
        bass: 5.0,
        surround: 3.0,
    },
    EqPreset {
        id: "jazz",
        name: "Jazz",
        bands: [3.0, 2.0, 1.0, 2.0, 3.0],
        bass: 1.0,
        surround: 2.0,
    },
    EqPreset {
        id: "classical",
        name: "Classical",
        bands: [4.0, 2.0, -1.0, 2.0, 4.0],
        bass: 0.0,
        surround: 4.0,
    },
    EqPreset {
        id: "vocal",
        name: "Vocal Booster",
        bands: [-3.0, -1.0, 5.0, 6.0, 2.0],
        bass: 0.0,
        surround: 1.0,
    },
    EqPreset {
        id: "acoustic",
        name: "Acoustic",
        bands: [4.0, 2.0, 2.0, 3.0, 4.0],
        bass: 1.0,
        surround: 2.0,
    },
];

// ---------------------------------------------------------------------------
// Pure gesture / math / formatting helpers (unit tested)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MiniPlayerGesture {
    None,
    Expand,
    Next,
    Prev,
    Dismiss,
}

/// Classify a completed touch swipe delta `(dx, dy)` on the docked MiniPlayer.
pub fn classify_mini_player_swipe(dx: f32, dy: f32) -> MiniPlayerGesture {
    if dx.abs() >= MINI_SWIPE_SKIP_DX && dx.abs() > dy.abs() * 1.2 {
        if dx < 0.0 {
            MiniPlayerGesture::Next
        } else {
            MiniPlayerGesture::Prev
        }
    } else if dy <= MINI_SWIPE_EXPAND_DY && dy.abs() > dx.abs() {
        MiniPlayerGesture::Expand
    } else if dy >= MINI_SWIPE_DISMISS_DY && dy.abs() > dx.abs() {
        MiniPlayerGesture::Dismiss
    } else {
        MiniPlayerGesture::None
    }
}

/// Returns `true` when releasing a vertical drag on NowPlayingScreen (or fullscreen lyrics)
/// should dismiss/minimize it.
pub fn should_dismiss_now_playing(drag_y: f32, velocity_y: f32) -> bool {
    drag_y >= NP_DISMISS_DRAG_Y || (drag_y >= NP_DISMISS_FLICK_MIN_Y && velocity_y >= NP_DISMISS_FLICK_VY)
}

/// Classify a horizontal swipe across NowPlaying tabs or Quick Picks pages.
/// Returns `+1` for swipe-left (advance forward), `-1` for swipe-right (go back), `0` for none.
pub fn classify_horizontal_swipe(dx: f32, dy: f32, min_dx: f32) -> i32 {
    if dx.abs() >= min_dx && dx.abs() > dy.abs() * 1.1 {
        if dx < 0.0 { 1 } else { -1 }
    } else {
        0
    }
}

/// Tracks a mobile long-press (`>= 420ms` press without drifting more than `10dp`).
#[derive(Clone, Debug, Default)]
pub struct LongPressTracker {
    active_id: Option<Id>,
    started_at: f64,
    start_pos: Pos2,
    frames_held: u32,
    fired: bool,
}

impl LongPressTracker {
    /// Update tracker for an interactive widget response. Returns `true` once on the frame
    /// the long-press threshold is crossed (and requests repaint while counting down).
    /// Requires at least 2 consecutive held frames so a single slow frame can never fire falsely.
    pub fn check(&mut self, ctx: &egui::Context, id: Id, resp: &egui::Response, now_s: f64) -> bool {
        if resp.is_pointer_button_down_on() {
            let cur_pos = ctx.input(|i| i.pointer.interact_pos()).unwrap_or(resp.rect.center());
            if self.active_id != Some(id) {
                self.active_id = Some(id);
                self.started_at = now_s;
                self.start_pos = cur_pos;
                self.frames_held = 1;
                self.fired = false;
                ctx.request_repaint_after(std::time::Duration::from_millis(80));
                return false;
            }
            self.frames_held = self.frames_held.saturating_add(1);
            if cur_pos.distance(self.start_pos) > 10.0 {
                // User started scrolling/dragging — cancel long press.
                self.fired = true;
                return false;
            }
            if !self.fired {
                let elapsed = now_s - self.started_at;
                if self.frames_held >= 2 && elapsed >= LONG_PRESS_SECS {
                    self.fired = true;
                    return true;
                }
                ctx.request_repaint_after(std::time::Duration::from_millis(45));
            }
        } else if self.active_id == Some(id) {
            self.active_id = None;
            self.frames_held = 0;
            self.fired = false;
        }
        false
    }

    pub fn just_fired(&self, id: Id) -> bool {
        self.active_id == Some(id) && self.fired
    }
}

/// Paint a crisp single-line label truncated cleanly with `…` whenever it exceeds `max_w`,
/// preventing ugly mid-letter clipping across tiles, cards, headers, and MiniPlayer.
/// Returns the painted text width (clamped to `max_w`).
pub fn paint_single_line_ellipsis(
    painter: &Painter,
    pos: Pos2,
    max_w: f32,
    text: &str,
    font: egui::FontId,
    color: Color32,
) -> f32 {
    if text.is_empty() || max_w <= 6.0 {
        return 0.0;
    }
    let full = painter.layout_no_wrap(text.to_string(), font.clone(), color);
    if full.size().x <= max_w {
        let w = full.size().x;
        painter.galley(pos, full, color);
        return w;
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let mut cand: String = chars[..mid].iter().collect();
        cand.push('…');
        let g = painter.layout_no_wrap(cand, font.clone(), color);
        if g.size().x <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let mut final_str: String = chars[..lo].iter().collect();
    while final_str.ends_with(' ') && final_str.len() > 1 {
        final_str.pop();
    }
    final_str.push('…');
    let g = painter.layout_no_wrap(final_str, font, color);
    let w = g.size().x.min(max_w);
    let clip = Rect::from_min_size(pos, Vec2::new(max_w, g.size().y + 4.0));
    painter.with_clip_rect(clip).galley(pos, g, color);
    w
}

pub fn is_light_color(c: Color32) -> bool {
    let lum = 0.299 * (c.r() as f32) + 0.587 * (c.g() as f32) + 0.114 * (c.b() as f32);
    lum > 145.0
}

pub fn format_time(sec: f64) -> String {
    if !sec.is_finite() || sec < 0.0 {
        return "0:00".into();
    }
    let total = sec.floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

pub fn format_duration_words(sec: u64) -> String {
    if sec < 60 {
        format!("{sec}s")
    } else if sec < 3600 {
        format!("{}m", sec / 60)
    } else {
        let h = sec / 3600;
        let m = (sec % 3600) / 60;
        if m == 0 {
            format!("{h}h")
        } else {
            format!("{h}h {m}m")
        }
    }
}

pub fn format_file_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < MB {
        format!("{:.0} KB", b / KB)
    } else if b < GB {
        format!("{:.1} MB", b / MB)
    } else {
        format!("{:.2} GB", b / GB)
    }
}

pub fn format_history_timestamp(
    played_at_secs: u64,
    now_secs: u64,
    utc_offset_secs: i64,
    bucket: u8,
) -> String {
    let local = (played_at_secs as i64).saturating_add(utc_offset_secs);
    let day_sec = local.rem_euclid(86_400) as u64;
    let hh = day_sec / 3600;
    let mm = (day_sec % 3600) / 60;
    let clock = format!("{hh:02}:{mm:02}");

    match bucket {
        0 => {
            if now_secs >= played_at_secs {
                let diff = now_secs - played_at_secs;
                if diff < 60 {
                    format!("Just now · {clock}")
                } else if diff < 3600 {
                    format!("{}m ago · {clock}", diff / 60)
                } else {
                    format!("{}h ago · {clock}", diff / 3600)
                }
            } else {
                clock
            }
        }
        1 => clock,
        _ => {
            let z = local.div_euclid(86_400) + 719_468;
            let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
            let doe = z - era * 146_097;
            let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            let mp = (5 * doy + 2) / 153;
            let d = doy - (153 * mp + 2) / 5 + 1;
            let m = if mp < 10 { mp + 3 } else { mp - 9 };
            const MONTHS: [&str; 12] = [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ];
            let m_str = MONTHS.get((m - 1).clamp(0, 11) as usize).copied().unwrap_or("Jan");
            format!("{m_str} {d} · {clock}")
        }
    }
}

pub fn compute_reorder_target(from: usize, raw_slot: usize, len: usize) -> Option<usize> {
    if from >= len || raw_slot > len || raw_slot == from || raw_slot == from + 1 {
        return None;
    }
    let to = if raw_slot > from { raw_slot - 1 } else { raw_slot };
    if to < len && to != from {
        Some(to)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Core Mobile Touch Widgets (>=44dp friendly)
// ---------------------------------------------------------------------------

pub fn icon_btn(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    ico: Icon,
    box_size: f32,
    icon_size: f32,
    color: Color32,
    hover_bg: Color32,
) -> egui::Response {
    let alloc = box_size.max(32.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(alloc), Sense::hover());
    let hit = if alloc < 44.0 {
        rect.expand((44.0 - alloc) * 0.5)
    } else {
        rect
    };
    let resp = ui.interact(hit, Id::new(id), Sense::click());
    if resp.is_pointer_button_down_on() || resp.hovered() {
        let a = if resp.is_pointer_button_down_on() { 235 } else { 180 };
        ui.painter()
            .circle_filled(rect.center(), alloc * 0.48, with_alpha(hover_bg, a));
    }
    icons::paint(ui.painter(), ico, rect.center(), icon_size, color);
    resp
}

pub fn icon_circle_btn(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    ico: Icon,
    box_size: f32,
    icon_size: f32,
    bg: Color32,
    fg: Color32,
) -> egui::Response {
    let alloc = box_size.max(36.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(alloc), Sense::hover());
    let hit = if alloc < 44.0 {
        rect.expand((44.0 - alloc) * 0.5)
    } else {
        rect
    };
    let resp = ui.interact(hit, Id::new(id), Sense::click());
    let fill = if resp.is_pointer_button_down_on() {
        blend(bg, Color32::WHITE, 0.18)
    } else if resp.hovered() {
        blend(bg, Color32::WHITE, 0.10)
    } else {
        bg
    };
    ui.painter()
        .circle_filled(rect.center(), alloc * 0.48, fill);
    icons::paint(ui.painter(), ico, rect.center(), icon_size, fg);
    resp
}

pub fn accent_circle_btn(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    ico: Icon,
    size: f32,
    pal: &ThemePalette,
) -> egui::Response {
    let alloc = size.max(44.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(alloc), Sense::hover());
    let resp = ui.interact(rect, Id::new(id), Sense::click());
    let r = if resp.is_pointer_button_down_on() {
        alloc * 0.45
    } else {
        alloc * 0.49
    };
    ui.painter().circle_filled(rect.center(), r, pal.highlight);
    let offset = if matches!(ico, Icon::Play) {
        Vec2::new(alloc * 0.03, 0.0)
    } else {
        Vec2::ZERO
    };
    icons::paint(
        ui.painter(),
        ico,
        rect.center() + offset,
        alloc * 0.45,
        pal.text_inverse,
    );
    resp
}

pub fn pill_btn(ui: &mut Ui, label: &str, active: bool, pal: &ThemePalette) -> egui::Response {
    let bg = if active { pal.highlight } else { pal.card };
    let fg = if active {
        pal.text_inverse
    } else {
        pal.text_primary
    };
    let btn = egui::Button::new(bold_text(label, 13.0, fg))
        .fill(bg)
        .stroke(Stroke::new(
            1.0_f32,
            if active {
                Color32::TRANSPARENT
            } else {
                pal.border
            },
        ))
        .min_size(Vec2::new(40.0, 34.0))
        .corner_radius(CornerRadius::same(17));
    ui.add(btn)
}

pub fn micro_chip(ui: &mut Ui, label: &str, active: bool, pal: &ThemePalette) -> egui::Response {
    let font = egui::FontId::proportional(13.0);
    let fg = if active { pal.highlight } else { pal.text_secondary };
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let size = Vec2::new((galley.size().x + 24.0).max(46.0), 34.0);
    let (rect, own) = ui.allocate_exact_size(size, Sense::hover());
    let resp = ui.interact(rect.expand2(Vec2::new(2.0, 4.0)), own.id.with("tap"), Sense::click());
    let bg = if active {
        if resp.is_pointer_button_down_on() {
            with_alpha(pal.highlight, 56)
        } else {
            with_alpha(pal.highlight, 30)
        }
    } else if resp.is_pointer_button_down_on() {
        with_alpha(pal.card, 240)
    } else {
        with_alpha(pal.card, 185)
    };
    let stroke = if active {
        with_alpha(pal.highlight, 145)
    } else {
        with_alpha(pal.border, 165)
    };
    ui.painter().rect_filled(rect, CornerRadius::same(17), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(17),
        Stroke::new(1.0_f32, stroke),
        egui::StrokeKind::Inside,
    );
    let text_pos = Pos2::new(
        rect.center().x - galley.size().x * 0.5,
        rect.center().y - galley.size().y * 0.5,
    );
    ui.painter().galley(text_pos, galley, fg);
    resp
}

pub fn paint_small_pill(
    painter: &Painter,
    right_center: Pos2,
    label: &str,
    bg: Color32,
    stroke: Color32,
    fg: Color32,
) -> f32 {
    let font = egui::FontId::proportional(10.5);
    let galley = painter.layout_no_wrap(label.to_string(), font, fg);
    let w = (galley.size().x + 14.0).max(40.0);
    let h = 20.0_f32;
    let rect = Rect::from_min_max(
        Pos2::new(right_center.x - w, right_center.y - h * 0.5),
        Pos2::new(right_center.x, right_center.y + h * 0.5),
    );
    painter.rect_filled(rect, CornerRadius::same(10), bg);
    painter.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(1.0_f32, stroke),
        egui::StrokeKind::Inside,
    );
    let text_pos = Pos2::new(
        rect.center().x - galley.size().x * 0.5,
        rect.center().y - galley.size().y * 0.5,
    );
    painter.galley(text_pos, galley, fg);
    w
}

/// Mobile settings switch row (`>=58dp` tall, `48×28dp` pill toggle, `20dp` knob — spec §6.1).
pub fn setting_switch_row(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    title: &str,
    subtitle: &str,
    val: &mut bool,
    pal: &ThemePalette,
) -> bool {
    let w = ui.available_width().max(220.0);
    let row_h = if subtitle.is_empty() { 52.0 } else { 62.0 };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::hover());
    let resp = ui.interact(rect, Id::new(id), Sense::click());
    if resp.is_pointer_button_down_on() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(12), with_alpha(pal.card, 140));
    }

    let text_w = (w - 72.0).max(120.0);
    if subtitle.is_empty() {
        paint_single_line_ellipsis(
            ui.painter(),
            Pos2::new(rect.left() + 6.0, rect.center().y - 10.0),
            text_w,
            title,
            bold_font(15.0),
            pal.text_primary,
        );
    } else {
        paint_single_line_ellipsis(
            ui.painter(),
            Pos2::new(rect.left() + 6.0, rect.top() + 11.0),
            text_w,
            title,
            bold_font(15.0),
            pal.text_primary,
        );
        paint_single_line_ellipsis(
            ui.painter(),
            Pos2::new(rect.left() + 6.0, rect.top() + 33.0),
            text_w,
            subtitle,
            egui::FontId::proportional(12.5),
            pal.text_secondary,
        );
    }

    let sw_rect = Rect::from_center_size(
        Pos2::new(rect.right() - 28.0, rect.center().y),
        Vec2::new(48.0, 28.0),
    );
    let track_col = if *val { pal.highlight } else { pal.card };
    let knob_col = if *val { pal.text_inverse } else { pal.highlight };
    ui.painter()
        .rect_filled(sw_rect, CornerRadius::same(14), track_col);
    if !*val {
        ui.painter().rect_stroke(
            sw_rect,
            CornerRadius::same(14),
            Stroke::new(1.0_f32, pal.border),
            egui::StrokeKind::Inside,
        );
    }
    let knob_x = if *val {
        sw_rect.right() - 14.0
    } else {
        sw_rect.left() + 14.0
    };
    ui.painter()
        .circle_filled(Pos2::new(knob_x, sw_rect.center().y), 10.0, knob_col);

    if resp.clicked() {
        *val = !*val;
        return true;
    }
    false
}

/// Mobile settings tool card (`64dp` rounded-16 card with `38dp` icon tile — spec §6.2).
pub fn settings_tool_card(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    ico: Icon,
    title: &str,
    subtitle: &str,
    badge: Option<&str>,
    pal: &ThemePalette,
) -> egui::Response {
    let w = ui.available_width().max(220.0);
    let right_reserve = if let Some(b_lbl) = badge {
        (b_lbl.chars().count() as f32 * 7.5 + 36.0).max(66.0)
    } else {
        36.0
    };
    // Icon tile: 12 dp margin + 38 dp box + 12 dp gap.
    let text_w = (w - right_reserve - 62.0).max(80.0);
    let tg = ui.painter().layout(
        title.to_string(),
        egui::FontId::proportional(15.0),
        pal.text_primary,
        text_w,
    );
    let sg = ui.painter().layout(
        subtitle.to_string(),
        egui::FontId::proportional(12.0),
        pal.text_secondary,
        text_w,
    );
    let text_h = tg.size().y + 2.0 + sg.size().y;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, (text_h + 24.0).max(64.0)), Sense::hover());
    let resp = ui.interact(rect, Id::new(id), Sense::click());
    let bg = if resp.is_pointer_button_down_on() {
        blend(pal.card, Color32::WHITE, 0.08)
    } else {
        pal.card
    };
    let bdr = if resp.is_pointer_button_down_on() {
        pal.highlight
    } else {
        pal.border
    };
    ui.painter().rect_filled(rect, CornerRadius::same(16), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(16),
        Stroke::new(1.0_f32, bdr),
        egui::StrokeKind::Inside,
    );

    let icon_box = Rect::from_center_size(
        Pos2::new(rect.left() + 31.0, rect.center().y),
        Vec2::splat(38.0),
    );
    ui.painter()
        .rect_filled(icon_box, CornerRadius::same(11), pal.surface);
    ui.painter().rect_stroke(
        icon_box,
        CornerRadius::same(11),
        Stroke::new(1.0_f32, pal.border),
        egui::StrokeKind::Inside,
    );
    icons::paint(ui.painter(), ico, icon_box.center(), 18.0, pal.text_primary);

    let text_left = icon_box.right() + 12.0;
    let top = rect.center().y - text_h * 0.5;
    let sub_top = top + tg.size().y + 2.0;
    ui.painter().galley(Pos2::new(text_left, top), tg, pal.text_primary);
    ui.painter().galley(Pos2::new(text_left, sub_top), sg, pal.text_secondary);

    if let Some(b_lbl) = badge {
        let bw = (b_lbl.chars().count() as f32 * 7.5 + 22.0).max(50.0);
        let br = Rect::from_min_max(
            Pos2::new(rect.right() - 12.0 - bw, rect.center().y - 13.0),
            Pos2::new(rect.right() - 12.0, rect.center().y + 13.0),
        );
        ui.painter()
            .rect_filled(br, CornerRadius::same(13), pal.highlight);
        ui.painter().text(
            br.center(),
            egui::Align2::CENTER_CENTER,
            b_lbl,
            egui::FontId::proportional(12.0),
            pal.text_inverse,
        );
    } else {
        icons::paint(
            ui.painter(),
            Icon::ChevronRight,
            Pos2::new(rect.right() - 20.0, rect.center().y),
            16.0,
            pal.text_secondary,
        );
    }
    resp
}

/// Full-width `50dp` touch row for mobile bottom sheets & action menus.
pub fn sheet_menu_row(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    ico: Icon,
    label: &str,
    danger: bool,
    pal: &ThemePalette,
) -> egui::Response {
    sheet_action_row_right(ui, id, ico, label, None, danger, pal)
}

pub fn sheet_action_row_right(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    ico: Icon,
    label: &str,
    right_hint: Option<&str>,
    danger: bool,
    pal: &ThemePalette,
) -> egui::Response {
    let w = ui.available_width().max(200.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 50.0), Sense::hover());
    let resp = ui.interact(rect, Id::new(id), Sense::click());
    if resp.is_pointer_button_down_on() {
        let fill = if danger {
            Color32::from_rgba_unmultiplied(248, 113, 113, 36)
        } else {
            with_alpha(pal.card, 230)
        };
        ui.painter().rect_filled(rect, CornerRadius::same(12), fill);
    }
    let danger_col = Color32::from_rgb(248, 113, 113);
    let ico_col = if danger { danger_col } else { pal.text_primary };
    let txt_col = if danger { danger_col } else { pal.text_primary };

    icons::paint(
        ui.painter(),
        ico,
        Pos2::new(rect.left() + 22.0, rect.center().y),
        20.0,
        ico_col,
    );
    let hint_w = right_hint
        .map(|h| (h.chars().count() as f32 * 7.2 + 20.0).min(130.0))
        .unwrap_or(0.0);
    let text_left = rect.left() + 52.0;
    let text_w = (rect.right() - text_left - hint_w - 10.0).max(80.0);
    let galley = ui.painter().layout(
        label.to_string(),
        egui::FontId::proportional(15.5),
        txt_col,
        text_w,
    );
    let clip = Rect::from_min_size(
        Pos2::new(text_left, rect.center().y - 10.0),
        Vec2::new(text_w, 22.0),
    );
    ui.painter()
        .with_clip_rect(clip)
        .galley(clip.left_top(), galley, txt_col);

    if let Some(hint) = right_hint {
        ui.painter().text(
            Pos2::new(rect.right() - 12.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            hint,
            egui::FontId::proportional(12.5),
            pal.text_secondary,
        );
    }
    resp
}

pub fn collection_list_row(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    title: &str,
    sub: &str,
    cover: Option<&CoverArt>,
    round_circle: bool,
    pal: &ThemePalette,
) -> egui::Response {
    let w = ui.available_width().max(220.0);
    let row_h = if round_circle { 76.0 } else { 68.0 };
    let art_sz = if round_circle { 62.0 } else { 54.0 };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::hover());
    let resp = ui.interact(rect, Id::new(id), Sense::click());
    if resp.is_pointer_button_down_on() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(12), with_alpha(pal.card, 200));
    }
    let cr = Rect::from_min_size(
        rect.left_top() + Vec2::new(6.0, (row_h - art_sz) * 0.5),
        Vec2::splat(art_sz),
    );
    paint_rounded_cover(
        ui.painter(),
        cr,
        if round_circle { art_sz * 0.5 } else { 10.0 },
        cover,
        pal.card,
        pal.text_secondary,
    );
    let t_left = cr.right() + 14.0;
    let t_w = (rect.right() - t_left - 28.0).max(60.0);
    paint_single_line_ellipsis(
        ui.painter(),
        Pos2::new(t_left, rect.center().y - 19.0),
        t_w,
        title,
        bold_font(15.5),
        pal.text_primary,
    );
    paint_single_line_ellipsis(
        ui.painter(),
        Pos2::new(t_left, rect.center().y + 3.0),
        t_w,
        sub,
        egui::FontId::proportional(13.0),
        pal.text_secondary,
    );
    icons::paint(
        ui.painter(),
        Icon::ChevronRight,
        Pos2::new(rect.right() - 16.0, rect.center().y),
        16.0,
        pal.text_secondary,
    );
    resp
}

// ---------------------------------------------------------------------------
// Painters: EQ bars, Drag Handles, Collages, Liquid Glass, Animated Bg, Vinyl, Visualizers
// ---------------------------------------------------------------------------

pub fn paint_eq_bars(painter: &Painter, center: Pos2, color: Color32, now_s: f32) {
    let speeds = [7.5f32, 9.2, 6.4];
    let offsets = [0.0f32, 1.8, 3.1];
    for i in 0..3 {
        let h = 4.0 + 10.0 * (now_s * speeds[i] + offsets[i]).sin().abs();
        let x = center.x + (i as f32 - 1.0) * 5.0;
        let rect = Rect::from_min_max(
            Pos2::new(x - 1.5, center.y + 7.0 - h),
            Pos2::new(x + 1.5, center.y + 7.0),
        );
        painter.rect_filled(rect, CornerRadius::same(1), color);
    }
}

pub fn paint_drag_pill(painter: &Painter, center: Pos2, alpha: u8) {
    let pill = Rect::from_center_size(center, Vec2::new(46.0, 4.5));
    painter.rect_filled(pill, CornerRadius::same(3), Color32::from_white_alpha(alpha));
}

pub fn paint_drag_grip(painter: &Painter, center: Pos2, color: Color32) {
    let dx = 2.6_f32;
    let dy = 4.5_f32;
    for row in -1..=1 {
        let y = center.y + row as f32 * dy;
        painter.circle_filled(Pos2::new(center.x - dx, y), 1.45, color);
        painter.circle_filled(Pos2::new(center.x + dx, y), 1.45, color);
    }
}

pub fn paint_dnd_insertion_line(painter: &Painter, left: f32, right: f32, y: f32, color: Color32) {
    let x0 = left + 6.0;
    let x1 = (right - 6.0).max(x0 + 8.0);
    painter.line_segment(
        [Pos2::new(x0, y), Pos2::new(x1, y)],
        Stroke::new(5.5_f32, with_alpha(color, 58)),
    );
    painter.line_segment(
        [Pos2::new(x0, y), Pos2::new(x1, y)],
        Stroke::new(2.4_f32, color),
    );
    painter.circle_filled(Pos2::new(x0, y), 3.6, color);
    painter.circle_filled(Pos2::new(x1, y), 3.6, color);
}

pub fn paint_dnd_floating_badge(
    ctx: &egui::Context,
    pointer: Pos2,
    title: &str,
    subtitle: &str,
    pal: &ThemePalette,
) {
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        Id::new("mobile_dnd_floating_badge"),
    ));
    let screen = ctx.content_rect();
    let badge_w = 240.0_f32.min((screen.width() - 32.0).max(160.0));
    let badge_h = 46.0_f32;
    let x = (pointer.x - badge_w * 0.5).clamp(
        screen.left() + 12.0,
        (screen.right() - badge_w - 12.0).max(screen.left() + 12.0),
    );
    let y = (pointer.y - badge_h - 18.0).clamp(
        screen.top() + 12.0,
        (screen.bottom() - badge_h - 12.0).max(screen.top() + 12.0),
    );
    let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(badge_w, badge_h));
    painter.rect_filled(
        rect.translate(Vec2::new(0.0, 4.0)),
        CornerRadius::same(12),
        Color32::from_black_alpha(120),
    );
    painter.rect_filled(rect, CornerRadius::same(12), with_alpha(pal.card, 240));
    painter.rect_stroke(
        rect,
        CornerRadius::same(12),
        Stroke::new(1.2_f32, with_alpha(pal.highlight, 210)),
        egui::StrokeKind::Inside,
    );
    paint_drag_grip(&painter, Pos2::new(rect.left() + 16.0, rect.center().y), pal.highlight);

    let text_left = rect.left() + 30.0;
    let text_w = (rect.right() - text_left - 12.0).max(60.0);
    let tg = painter.layout(
        title.to_string(),
        egui::FontId::proportional(13.0),
        pal.text_primary,
        text_w,
    );
    let ag = painter.layout(
        subtitle.to_string(),
        egui::FontId::proportional(11.0),
        pal.text_secondary,
        text_w,
    );
    let t_clip = Rect::from_min_size(Pos2::new(text_left, rect.top() + 6.0), Vec2::new(text_w, 17.0));
    let a_clip = Rect::from_min_size(Pos2::new(text_left, rect.top() + 24.0), Vec2::new(text_w, 15.0));
    painter.with_clip_rect(t_clip).galley(t_clip.left_top(), tg, pal.text_primary);
    painter.with_clip_rect(a_clip).galley(a_clip.left_top(), ag, pal.text_secondary);
}

/// 2×2 collage artwork card (matching `HomeView.tsx` & `PlaylistsView.tsx` `PlaylistCollageIcon`).
pub fn paint_collage_2x2(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    covers: &[Option<&CoverArt>],
    pal: &ThemePalette,
) {
    let available: Vec<&CoverArt> = covers.iter().flatten().copied().collect();
    if available.len() >= 4 {
        let gap = 1.5_f32;
        let hw = (rect.width() - gap) * 0.5;
        let hh = (rect.height() - gap) * 0.5;
        let cells = [
            Rect::from_min_size(rect.left_top(), Vec2::new(hw, hh)),
            Rect::from_min_size(Pos2::new(rect.left() + hw + gap, rect.top()), Vec2::new(hw, hh)),
            Rect::from_min_size(Pos2::new(rect.left(), rect.top() + hh + gap), Vec2::new(hw, hh)),
            Rect::from_min_size(
                Pos2::new(rect.left() + hw + gap, rect.top() + hh + gap),
                Vec2::new(hw, hh),
            ),
        ];
        painter.rect_filled(rect, CornerRadius::same(radius as u8), pal.card);
        for (idx, cell) in cells.iter().enumerate() {
            paint_rounded_cover(
                painter,
                *cell,
                (radius * 0.35).min(6.0),
                Some(available[idx % available.len()]),
                pal.card,
                pal.text_secondary,
            );
        }
        painter.rect_stroke(
            rect,
            CornerRadius::same(radius as u8),
            Stroke::new(1.0_f32, with_alpha(pal.border, 130)),
            egui::StrokeKind::Inside,
        );
    } else if let Some(first) = available.first().copied() {
        paint_rounded_cover(painter, rect, radius, Some(first), pal.card, pal.text_secondary);
    } else {
        painter.rect_filled(rect, CornerRadius::same(radius as u8), pal.card);
        icons::paint(
            painter,
            Icon::Disc,
            rect.center(),
            (rect.width() * 0.32).clamp(24.0, 56.0),
            pal.text_secondary,
        );
    }
}

/// Liquid Glass backdrop (`LiquidGlassBackdrop.tsx` & `MOBILE_UI_SPEC.md §1.2`):
/// 1.5x blurred/scaled cover art at soft alpha + 2 drifting radial blobs + `black/45` veil.
pub fn paint_liquid_glass_backdrop(
    painter: &Painter,
    rect: Rect,
    cover: Option<&CoverArt>,
    art: Option<ArtPalette>,
    pal: &ThemePalette,
    t: f32,
) {
    let clipped = painter.with_clip_rect(rect);
    if let Some(tex) = cover {
        // Draw scaled 1.5x low-res mip for soft frosted bloom without GPU blur shader cost.
        let scaled = Rect::from_center_size(rect.center(), rect.size() * 1.5);
        let img_rect = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        clipped.image(
            tex.small.id(),
            scaled,
            img_rect,
            Color32::from_rgba_unmultiplied(255, 255, 255, 135),
        );
    }
    paint_animated_background(&clipped, rect, "off", true, art, pal, t);
    clipped.rect_filled(rect, CornerRadius::ZERO, Color32::from_black_alpha(115));
}

/// Unified workspace backdrop (Custom Wallpaper / Animated GIF + Liquid Glass + AnimatedBackground).
#[allow(clippy::too_many_arguments)]
pub fn paint_mobile_backdrop(
    painter: &Painter,
    ctx: &egui::Context,
    rect: Rect,
    bg_image: Option<&str>,
    overlay_transparency: f32,
    anim: &str,
    liquid_glass: bool,
    cover: Option<&CoverArt>,
    art: Option<ArtPalette>,
    pal: &ThemePalette,
    covers: &std::sync::Arc<crate::covers::CoverCache>,
    t: f32,
) {
    if let Some(wp) = bg_image {
        if !wp.trim().is_empty() {
            if let Some((tex_id, tex_size, _delay)) = covers.get_background(ctx, wp) {
                crate::covers::paint_background_texture(painter, rect, tex_id, tex_size);
                let alpha = ((1.0 - overlay_transparency).clamp(0.15, 0.92) * 255.0) as u8;
                painter.rect_filled(
                    rect,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(pal.primary.r(), pal.primary.g(), pal.primary.b(), alpha),
                );
            }
        }
    }
    if liquid_glass {
        paint_liquid_glass_backdrop(painter, rect, cover, art, pal, t);
    }
    if anim != "off" {
        paint_animated_background(painter, rect, anim, false, art, pal, t);
    }
}

/// Spinning Vinyl or Square Cover Art for NowPlayingScreen (spec §4.4).
#[allow(clippy::too_many_arguments)]
pub fn paint_vinyl_or_cover(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    square_mode: bool,
    vinyl_angle: f32,
    cover: Option<&CoverArt>,
    halo: Color32,
    pal: &ThemePalette,
    is_playing: bool,
    now_s: f32,
) {
    if square_mode {
        let base_side = radius * 1.96;
        let drift_scale = if is_playing {
            1.02 + 0.025 * (now_s * 0.35).sin().abs()
        } else {
            0.96
        };
        let side = base_side * drift_scale;
        let sq = Rect::from_center_size(center, Vec2::splat(side));
        if is_playing {
            let pulse = 0.36 + 0.20 * (now_s * 1.7).sin().abs();
            let halo_a = (pulse * 110.0) as u8;
            painter.rect_filled(
                sq.expand(12.0),
                CornerRadius::same(26),
                with_alpha(halo, halo_a / 2),
            );
            painter.rect_filled(
                sq.expand(6.0),
                CornerRadius::same(22),
                with_alpha(halo, halo_a),
            );
        }
        paint_rounded_cover(painter, sq, 18.0, cover, pal.card, pal.text_secondary);
        painter.rect_stroke(
            sq,
            CornerRadius::same(18),
            Stroke::new(1.0_f32, Color32::from_white_alpha(28)),
            egui::StrokeKind::Inside,
        );
    } else {
        paint_spinning_vinyl(
            painter,
            center,
            radius,
            vinyl_angle,
            cover,
            halo,
            pal.card,
            pal.primary,
            is_playing,
            now_s * 2.2,
        );
    }
}

pub fn paint_ring_viz(
    painter: &Painter,
    center: Pos2,
    base_radius: f32,
    spectrum: &[f32; 32],
    accent: Color32,
) {
    paint_ring_visualizer(painter, center, base_radius, spectrum, accent);
}

pub fn paint_strip_viz(
    painter: &Painter,
    rect: Rect,
    mode: &str,
    spectrum: &[f32; 32],
    wave: &[f32; 32],
    accent: Color32,
) {
    paint_strip_visualizer(painter, rect, mode, spectrum, wave, accent);
}

/// Pull-to-refresh indicator shown at top of Home / Library lists when pulled down.
pub fn draw_pull_to_refresh(ui: &mut Ui, pull_dp: f32, refreshing: bool, pal: &ThemePalette) {
    if !refreshing && pull_dp <= 2.0 {
        return;
    }
    let h = if refreshing { 36.0 } else { (pull_dp * 0.65).clamp(0.0, 44.0) };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());
    let frac = (pull_dp / 64.0).clamp(0.0, 1.0);
    let c = rect.center();
    ui.painter().circle_filled(c, 14.0, pal.card);
    ui.painter().circle_stroke(c, 14.0, Stroke::new(1.0_f32, pal.border));
    let col = if refreshing || frac >= 0.99 {
        pal.highlight
    } else {
        pal.text_secondary
    };
    icons::paint(ui.painter(), Icon::Refresh, c, 15.0, col);
}

/// Real edge-to-edge mobile top bar (`inset_top` aware, NO mock Android status bar).
/// Returns `true` when the optional Back button is tapped.
pub fn draw_android_header_bar(
    ui: &mut Ui,
    title: &str,
    subtitle: Option<&str>,
    inset_top: f32,
    show_back: bool,
    pal: &ThemePalette,
) -> bool {
    let mut back_clicked = false;
    ui.add_space(inset_top.max(12.0) + 6.0);
    ui.horizontal(|ui| {
        if show_back {
            if icon_circle_btn(
                ui,
                ("hdr_back", title),
                Icon::ChevronLeft,
                42.0,
                22.0,
                with_alpha(pal.card, 210),
                pal.text_primary,
            )
            .clicked()
            {
                back_clicked = true;
            }
            ui.add_space(6.0);
        }
        ui.vertical(|ui| {
            ui.add(
                egui::Label::new(bold_text(title, 26.0, pal.text_primary))
                    .truncate(),
            );
            if let Some(sub) = subtitle {
                if !sub.is_empty() {
                    ui.add(
                        egui::Label::new(
                            RichText::new(sub).size(13.5).color(pal.text_secondary),
                        )
                        .truncate(),
                    );
                }
            }
        });
    });
    back_clicked
}

// ---------------------------------------------------------------------------
// BottomNav (exact 4 tabs: Home, Search, Library, Settings — MOBILE_UI_SPEC §2.3)
// ---------------------------------------------------------------------------

pub fn draw_bottom_nav(
    ui: &mut Ui,
    active: NavTab,
    lang: &str,
    inset_bottom: f32,
    liquid_glass: bool,
    pal: &ThemePalette,
) -> Option<NavTab> {
    let mut picked = None;
    let bar_rect = ui.max_rect();

    if liquid_glass {
        paint_vertical_gradient(
            ui.painter(),
            bar_rect,
            Color32::from_rgba_unmultiplied(255, 255, 255, 30),
            Color32::from_rgba_unmultiplied(255, 255, 255, 12),
        );
        ui.painter().line_segment(
            [bar_rect.left_top(), bar_rect.right_top()],
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 56)),
        );
    } else {
        ui.painter().rect_filled(bar_rect, CornerRadius::ZERO, pal.primary);
        ui.painter().line_segment(
            [bar_rect.left_top(), bar_rect.right_top()],
            Stroke::new(1.0_f32, with_alpha(pal.border, 130)),
        );
    }

    let tabs = [
        (NavTab::Home, Icon::Home, i18n::tr(lang, "Home")),
        (NavTab::Search, Icon::Search, i18n::tr(lang, "Search")),
        (NavTab::Library, Icon::Library, i18n::tr(lang, "Library")),
        (NavTab::Settings, Icon::Settings, i18n::tr(lang, "Settings")),
    ];

    // Full touch cell covers BOTH the icon pill AND the text label cleanly down to the nav bar bottom.
    let usable_h = (bar_rect.height() - inset_bottom * 0.35).max(64.0).min(bar_rect.height());
    let col_w = (bar_rect.width() / 4.0).max(60.0);

    for (idx, (tab, ico, label)) in tabs.iter().enumerate() {
        let is_active = active == *tab;
        let x0 = bar_rect.left() + idx as f32 * col_w;
        let cell = Rect::from_min_size(
            Pos2::new(x0, bar_rect.top()),
            Vec2::new(col_w, usable_h),
        );
        let resp = ui.interact(cell, Id::new(("bottom_nav_tab", idx)), Sense::click());
        let pill_w = (col_w - 16.0).clamp(56.0, 74.0);
        let pill_rect = Rect::from_center_size(
            Pos2::new(cell.center().x, bar_rect.top() + 23.0),
            Vec2::new(pill_w, 32.0),
        );
        if is_active {
            let pill_bg = if liquid_glass {
                Color32::from_rgba_unmultiplied(255, 255, 255, 34)
            } else {
                pal.card
            };
            ui.painter()
                .rect_filled(pill_rect, CornerRadius::same(16), pill_bg);
        } else if resp.is_pointer_button_down_on() {
            ui.painter()
                .rect_filled(pill_rect, CornerRadius::same(16), with_alpha(pal.card, 110));
        }

        let col = if is_active {
            pal.highlight
        } else {
            pal.text_primary
        };
        icons::paint(ui.painter(), *ico, pill_rect.center(), 21.0, col);
        let lbl_font = if is_active {
            bold_font(12.0)
        } else {
            egui::FontId::proportional(12.0)
        };
        ui.painter().text(
            Pos2::new(cell.center().x, pill_rect.bottom() + 10.0),
            egui::Align2::CENTER_CENTER,
            *label,
            lbl_font,
            col,
        );
        if resp.clicked() {
            picked = Some(*tab);
        }
    }

    picked
}

// ---------------------------------------------------------------------------
// Docked Floating MiniPlayer (MOBILE_UI_SPEC §2.4)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MiniPlayerAction {
    None,
    OpenNowPlaying,
    TogglePlay,
    Next,
    Prev,
    Stop,
}

#[allow(clippy::too_many_arguments)]
pub fn draw_mini_player(
    ui: &mut Ui,
    track: &Track,
    is_playing: bool,
    is_resolving: bool,
    live_t: f64,
    live_d: f64,
    cover: Option<&CoverArt>,
    art_pal: Option<ArtPalette>,
    album_art_colors: bool,
    liquid_glass: bool,
    pal: &ThemePalette,
    now_s: f32,
    drag_offset: &mut Vec2,
) -> MiniPlayerAction {
    let mut action = MiniPlayerAction::None;
    let base_rect = ui.max_rect();

    // Swipe gesture capture on left/main area (leaves right control buttons cleanly clickable)
    let swipe_rect = Rect::from_min_max(
        base_rect.left_top(),
        Pos2::new((base_rect.right() - 134.0).max(base_rect.left() + 80.0), base_rect.bottom()),
    );
    let swipe_resp = ui.interact(swipe_rect, Id::new("mobile_mini_swipe"), Sense::click_and_drag());
    if swipe_resp.dragged() {
        let d = swipe_resp.drag_delta();
        drag_offset.x = (drag_offset.x + d.x).clamp(-120.0, 120.0);
        drag_offset.y = (drag_offset.y + d.y).clamp(-80.0, 140.0);
    } else if swipe_resp.drag_stopped() {
        match classify_mini_player_swipe(drag_offset.x, drag_offset.y) {
            MiniPlayerGesture::Next => action = MiniPlayerAction::Next,
            MiniPlayerGesture::Prev => action = MiniPlayerAction::Prev,
            MiniPlayerGesture::Expand => action = MiniPlayerAction::OpenNowPlaying,
            MiniPlayerGesture::Dismiss => action = MiniPlayerAction::Stop,
            MiniPlayerGesture::None => {}
        }
        *drag_offset = Vec2::ZERO;
    } else if swipe_resp.clicked() {
        action = MiniPlayerAction::OpenNowPlaying;
    } else if drag_offset.length_sq() > 0.5 {
        *drag_offset *= 0.72;
        if drag_offset.length_sq() < 0.5 {
            *drag_offset = Vec2::ZERO;
        } else {
            ui.ctx().request_repaint();
        }
    }

    let down_dy = drag_offset.y.max(0.0);
    let vis_rect = base_rect.translate(Vec2::new(drag_offset.x * 0.25, down_dy));
    let opacity_mul = if down_dy > 0.0 {
        (1.0 - down_dy / 260.0).clamp(0.3, 1.0)
    } else {
        1.0
    };
    let fade = |c: Color32| -> Color32 {
        Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (c.a() as f32 * opacity_mul) as u8)
    };

    // Background fill / gradient
    if liquid_glass {
        paint_vertical_gradient(
            ui.painter(),
            vis_rect,
            fade(Color32::from_rgba_unmultiplied(255, 255, 255, 32)),
            fade(Color32::from_rgba_unmultiplied(255, 255, 255, 14)),
        );
    } else if album_art_colors {
        if let Some(ap) = art_pal {
            paint_horizontal_gradient(ui.painter(), vis_rect, fade(ap.dark), fade(pal.primary));
        } else {
            ui.painter()
                .rect_filled(vis_rect, CornerRadius::ZERO, fade(pal.primary));
        }
    } else {
        ui.painter()
            .rect_filled(vis_rect, CornerRadius::ZERO, fade(pal.primary));
    }

    // Top hairline & 2.5dp progress bar
    ui.painter().line_segment(
        [vis_rect.left_top(), vis_rect.right_top()],
        Stroke::new(1.0_f32, fade(pal.border)),
    );
    let pct = if live_d > 0.0 {
        (live_t / live_d).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    ui.painter().rect_filled(
        Rect::from_min_size(vis_rect.left_top(), Vec2::new(vis_rect.width(), 2.5)),
        CornerRadius::ZERO,
        fade(pal.card),
    );
    ui.painter().rect_filled(
        Rect::from_min_size(vis_rect.left_top(), Vec2::new(vis_rect.width() * pct, 2.5)),
        CornerRadius::ZERO,
        fade(pal.highlight),
    );

    // Cover artwork (44x44dp rounded-8)
    let content_cy = vis_rect.top() + 2.5 + (vis_rect.height() - 2.5) * 0.5;
    let art_r = Rect::from_center_size(
        Pos2::new(vis_rect.left() + 12.0 + 22.0, content_cy),
        Vec2::splat(44.0),
    );
    paint_rounded_cover(ui.painter(), art_r, 8.0, cover, pal.card, pal.text_secondary);

    // Right control buttons (44dp each): Close, Next, Play/Pause
    let close_c = Pos2::new(vis_rect.right() - 22.0, content_cy);
    let next_c = Pos2::new(vis_rect.right() - 66.0, content_cy);
    let play_c = Pos2::new(vis_rect.right() - 110.0, content_cy);

    let play_resp = ui.interact(
        Rect::from_center_size(play_c, Vec2::splat(44.0)),
        Id::new("mini_btn_play"),
        Sense::click(),
    );
    let next_resp = ui.interact(
        Rect::from_center_size(next_c, Vec2::splat(44.0)),
        Id::new("mini_btn_next"),
        Sense::click(),
    );
    let close_resp = ui.interact(
        Rect::from_center_size(close_c, Vec2::splat(44.0)),
        Id::new("mini_btn_stop"),
        Sense::click(),
    );

    if is_resolving && !is_playing {
        // Rotating arc indicator while stream resolves
        let ang = now_s * 5.0;
        let r = 10.0;
        let p0 = play_c + Vec2::new(ang.cos() * r, ang.sin() * r);
        let p1 = play_c + Vec2::new((ang + 2.2).cos() * r, (ang + 2.2).sin() * r);
        ui.painter().circle_stroke(
            play_c,
            r,
            Stroke::new(2.0_f32, with_alpha(pal.text_secondary, 90)),
        );
        ui.painter()
            .line_segment([p0, p1], Stroke::new(2.4_f32, fade(pal.highlight)));
    } else {
        let ico = if is_playing { Icon::Pause } else { Icon::Play };
        icons::paint(ui.painter(), ico, play_c, 22.0, fade(pal.text_primary));
    }
    icons::paint(ui.painter(), Icon::SkipForward, next_c, 21.0, fade(pal.text_primary));
    icons::paint(ui.painter(), Icon::Close, close_c, 18.0, fade(pal.text_secondary));

    if play_resp.clicked() {
        action = MiniPlayerAction::TogglePlay;
    } else if next_resp.clicked() {
        action = MiniPlayerAction::Next;
    } else if close_resp.clicked() {
        action = MiniPlayerAction::Stop;
    }

    // Track title + inline EQ + artist (crisp bold title + clean ellipsis truncation)
    let meta_left = art_r.right() + 12.0;
    let eq_reserve = if is_playing { 22.0 } else { 0.0 };
    let meta_w = (play_c.x - 24.0 - meta_left).max(40.0);
    let title_w = (meta_w - eq_reserve).max(32.0);
    let actual_tw = paint_single_line_ellipsis(
        ui.painter(),
        Pos2::new(meta_left, content_cy - 17.5),
        title_w,
        &track.title,
        bold_font(14.5),
        fade(pal.text_primary),
    );
    if is_playing {
        paint_eq_bars(
            ui.painter(),
            Pos2::new(meta_left + actual_tw + 12.0, content_cy - 8.0),
            fade(pal.highlight),
            now_s,
        );
    }

    paint_single_line_ellipsis(
        ui.painter(),
        Pos2::new(meta_left, content_cy + 2.5),
        meta_w,
        &track.artist,
        egui::FontId::proportional(12.0),
        fade(pal.text_secondary),
    );

    action
}

// ---------------------------------------------------------------------------
// Unit tests for pure mobile widget & gesture helpers
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mini_player_swipe_thresholds_work() {
        assert_eq!(classify_mini_player_swipe(-60.0, 5.0), MiniPlayerGesture::Next);
        assert_eq!(classify_mini_player_swipe(60.0, -4.0), MiniPlayerGesture::Prev);
        assert_eq!(classify_mini_player_swipe(5.0, -48.0), MiniPlayerGesture::Expand);
        assert_eq!(classify_mini_player_swipe(10.0, 95.0), MiniPlayerGesture::Dismiss);
        // Too short or ambiguous diagonal
        assert_eq!(classify_mini_player_swipe(-30.0, 0.0), MiniPlayerGesture::None);
        assert_eq!(classify_mini_player_swipe(0.0, 40.0), MiniPlayerGesture::None);
        assert_eq!(classify_mini_player_swipe(56.0, 52.0), MiniPlayerGesture::None);
    }

    #[test]
    fn now_playing_dismiss_threshold_and_flick() {
        assert!(should_dismiss_now_playing(85.0, 0.0));
        assert!(should_dismiss_now_playing(25.0, 400.0));
        assert!(!should_dismiss_now_playing(84.0, 120.0));
        assert!(!should_dismiss_now_playing(15.0, 600.0));
    }

    #[test]
    fn horizontal_swipe_classification() {
        assert_eq!(classify_horizontal_swipe(-50.0, 10.0, NP_SWIPE_TAB_DX), 1);
        assert_eq!(classify_horizontal_swipe(50.0, -10.0, NP_SWIPE_TAB_DX), -1);
        assert_eq!(classify_horizontal_swipe(-30.0, 0.0, NP_SWIPE_TAB_DX), 0);
        assert_eq!(classify_horizontal_swipe(-50.0, 60.0, NP_SWIPE_TAB_DX), 0);
    }

    #[test]
    fn reorder_target_matches_remove_then_insert() {
        assert_eq!(compute_reorder_target(0, 0, 4), None);
        assert_eq!(compute_reorder_target(0, 1, 4), None);
        assert_eq!(compute_reorder_target(0, 2, 4), Some(1));
        assert_eq!(compute_reorder_target(0, 4, 4), Some(3));
        assert_eq!(compute_reorder_target(3, 0, 4), Some(0));
        assert_eq!(compute_reorder_target(3, 1, 4), Some(1));
        assert_eq!(compute_reorder_target(4, 1, 4), None);
    }

    #[test]
    fn luminance_rule_matches_spec() {
        assert!(is_light_color(Color32::WHITE));
        assert!(is_light_color(Color32::from_rgb(251, 191, 36))); // solar amber
        assert!(!is_light_color(Color32::BLACK));
        assert!(!is_light_color(Color32::from_rgb(126, 34, 206))); // purple
    }

    #[test]
    fn eq_presets_count_and_flat_values() {
        assert_eq!(EQ_PRESETS.len(), 10);
        assert_eq!(EQ_PRESETS[0].id, "flat");
        assert_eq!(EQ_PRESETS[0].bands, [0.0; 5]);
        assert_eq!(EQ_PRESETS[1].id, "bass-boost");
        assert_eq!(EQ_PRESETS[1].bass, 7.0);
    }
}

/// A sideways row that leaves up and down swipes to the page.
///
/// A plain horizontal `ScrollArea` takes every drag that starts on it, so the page
/// could not be scrolled from a row. Here the row's own dragging is off (the page
/// gets the drag and follows the finger itself) and only a sideways swipe moves it.
pub trait SidewaysRow {
    fn show_row<R>(self, ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::scroll_area::ScrollAreaOutput<R>;
}

impl SidewaysRow for egui::ScrollArea {
    fn show_row<R>(self, ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::scroll_area::ScrollAreaOutput<R> {
        let source = egui::scroll_area::ScrollSource { drag: false, ..egui::scroll_area::ScrollSource::ALL };
        let mut out = self.scroll_source(source).show(ui, add);

        let ctx = ui.ctx().clone();
        let key = out.id.with("sideways_swipe");
        // (is this swipe sideways, speed left over from it)
        let (mut sideways, mut speed) = ctx.data(|d| d.get_temp::<(Option<bool>, f32)>(key)).unwrap_or((None, 0.0));
        let (down, origin, pos, delta, velocity, dt) = ctx.input(|i| {
            (
                i.pointer.primary_down(),
                i.pointer.press_origin(),
                i.pointer.interact_pos(),
                i.pointer.delta().x,
                i.pointer.velocity().x,
                i.stable_dt.min(0.05),
            )
        });
        let mut offset = out.state.offset.x;
        if down {
            let started_here = origin.is_some_and(|o| out.inner_rect.contains(o) && ctx.layer_id_at(o) == Some(ui.layer_id()));
            speed = 0.0;
            if let (true, Some(origin), Some(pos)) = (started_here, origin, pos) {
                let moved = pos - origin;
                if sideways.is_none() && moved.length() > 8.0 {
                    sideways = Some(moved.x.abs() > moved.y.abs());
                    offset -= moved.x * f32::from(u8::from(sideways == Some(true)));
                } else if sideways == Some(true) {
                    offset -= delta;
                    speed = -velocity;
                }
                if sideways == Some(true) {
                    speed = -velocity;
                }
            }
        } else {
            sideways = None;
            if speed.abs() > 20.0 {
                offset += speed * dt;
                speed *= (-4.5 * dt).exp();
                ctx.request_repaint();
            } else {
                speed = 0.0;
            }
        }
        let limit = (out.content_size.x - out.inner_rect.width()).max(0.0);
        let offset = offset.clamp(0.0, limit);
        if (offset - out.state.offset.x).abs() > 0.1 {
            out.state.offset.x = offset;
            out.state.store(&ctx, out.id);
            ctx.request_repaint();
        }
        ctx.data_mut(|d| d.insert_temp(key, (sideways, speed)));
        out
    }
}

/// The part of a picture that fills `target` without stretching. `focus_y` picks which
/// part to keep when the top or bottom must go (0 = top, 0.5 = middle).
pub fn cover_uv(picture: egui::Vec2, target: egui::Vec2, focus_y: f32) -> egui::Rect {
    let (pw, ph) = (picture.x.max(1.0), picture.y.max(1.0));
    let want = target.x.max(1.0) / target.y.max(1.0);
    let have = pw / ph;
    let (w, h) = if have > want { (want / have, 1.0) } else { (1.0, have / want) };
    egui::Rect::from_min_size(egui::pos2((1.0 - w) * 0.5, (1.0 - h) * focus_y), egui::vec2(w, h))
}
