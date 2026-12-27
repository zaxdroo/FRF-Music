use crate::covers::{paint_vertical_gradient, ArtPalette};
use crate::theme::{blend, with_alpha, ThemePalette};
use egui::{epaint::PathShape, Color32, CornerRadius, Mesh, Painter, Pos2, Rect, Stroke, Vec2};
use std::path::PathBuf;
use std::sync::Mutex;

struct Lcg(u64);

impl Lcg {
    fn next_f32(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 40) as u32) as f32 / ((1u32 << 24) as f32)
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + self.next_f32() * (hi - lo)
    }
}

struct BgStar {
    nx: f32,
    ny: f32,
    radius: f32,
    base_alpha: f32,
    twinkle_speed: f32,
    phase: f32,
}

struct MeteorBody {
    x: f32,
    y: f32,
    length: f32,
    speed: f32,
    thickness: f32,
    alpha: f32,
    is_fireball: bool,
    spark_accum: f32,
}

struct MeteorSpark {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    radius: f32,
    alpha: f32,
    life: f32,
    max_life: f32,
    warm: bool,
}

struct MeteorShowerState {
    rng: Lcg,
    stars: Vec<BgStar>,
    meteors: Vec<MeteorBody>,
    sparks: Vec<MeteorSpark>,
    width: f32,
    height: f32,
    last_t: f32,
    fireball_timer: f32,
}

impl MeteorShowerState {
    fn new(width: f32, height: f32, t: f32) -> Self {
        let mut rng = Lcg(0x5EED_F00D_CAFE_1234);
        let mut stars = Vec::with_capacity(64);
        for _ in 0..64 {
            stars.push(BgStar {
                nx: rng.next_f32(),
                ny: rng.next_f32(),
                radius: rng.range(0.55, 1.95),
                base_alpha: rng.range(0.30, 0.88),
                twinkle_speed: rng.range(0.8, 2.4),
                phase: rng.range(0.0, std::f32::consts::TAU),
            });
        }
        let mut meteors = Vec::with_capacity(16);
        for _ in 0..14 {
            let mut m = Self::spawn_meteor(&mut rng, width, height, false);
            // Stagger initial positions across the sky so the effect looks alive immediately
            m.y = rng.range(-height * 0.45, height * 0.85);
            meteors.push(m);
        }
        Self {
            rng,
            stars,
            meteors,
            sparks: Vec::with_capacity(180),
            width,
            height,
            last_t: t,
            fireball_timer: 1.5,
        }
    }

    fn spawn_meteor(rng: &mut Lcg, w: f32, h: f32, is_fireball: bool) -> MeteorBody {
        let speed = if is_fireball {
            rng.range(95.0, 210.0)
        } else {
            rng.range(42.0, 112.0)
        };
        MeteorBody {
            x: rng.range(-w * 0.12, w * 1.15),
            y: rng.range(-h * 0.45, -32.0),
            length: if is_fireball {
                rng.range(88.0, 185.0)
            } else {
                rng.range(46.0, 118.0)
            },
            speed,
            thickness: if is_fireball {
                rng.range(2.1, 3.6)
            } else {
                rng.range(0.95, 2.0)
            },
            alpha: rng.range(0.62, 0.96),
            is_fireball,
            spark_accum: 0.0,
        }
    }

    fn step_and_paint(&mut self, painter: &Painter, rect: Rect, accent: Color32, t: f32) {
        let w = rect.width().max(320.0);
        let h = rect.height().max(240.0);
        if (w - self.width).abs() > 1.0 || (h - self.height).abs() > 1.0 {
            let sx = w / self.width.max(1.0);
            let sy = h / self.height.max(1.0);
            for m in &mut self.meteors {
                m.x *= sx;
                m.y *= sy;
            }
            for sp in &mut self.sparks {
                sp.x *= sx;
                sp.y *= sy;
            }
            self.width = w;
            self.height = h;
        }

        let dt = if t > self.last_t {
            (t - self.last_t).clamp(0.0, 0.05)
        } else {
            0.0
        };
        self.last_t = t;

        // 1. Twinkling Starfield (64 stars)
        let clipped = painter.with_clip_rect(rect);
        for s in &self.stars {
            let a = (s.base_alpha + (t * s.twinkle_speed + s.phase).sin() * 0.25).clamp(0.14, 1.0);
            let p = Pos2::new(rect.left() + s.nx * w, rect.top() + s.ny * h);
            if s.radius > 1.35 {
                clipped.circle_filled(p, s.radius * 2.1, with_alpha(accent, (a * 36.0) as u8));
            }
            clipped.circle_filled(p, s.radius, with_alpha(Color32::WHITE, (a * 225.0) as u8));
        }

        // 2. Occasional bright Fireball spawning (matching AnimatedBackground.tsx)
        self.fireball_timer += dt;
        if self.fireball_timer >= 3.6 {
            self.fireball_timer = 0.0;
            if self.rng.next_f32() > 0.35 && self.meteors.len() < 18 {
                let fb = Self::spawn_meteor(&mut self.rng, w, h, true);
                self.meteors.push(fb);
            }
        }

        // 3. Meteors with smooth 12-segment glowing gradient tails & outer head bloom
        let mut i = self.meteors.len();
        while i > 0 {
            i -= 1;
            let dx = self.meteors[i].speed * 1.0;
            let dy = self.meteors[i].speed * 1.1;
            self.meteors[i].x += dx * dt;
            self.meteors[i].y += dy * dt;
            self.meteors[i].spark_accum += dt;

            // Emit glowing drifting sparks behind the head
            let spark_interval = if self.meteors[i].is_fireball { 0.022 } else { 0.048 };
            if self.meteors[i].spark_accum >= spark_interval && self.sparks.len() < 180 {
                self.meteors[i].spark_accum = 0.0;
                if self.rng.next_f32() > 0.35 {
                    let mx = self.meteors[i].x;
                    let my = self.meteors[i].y;
                    let ma = self.meteors[i].alpha;
                    let fb = self.meteors[i].is_fireball;
                    self.sparks.push(MeteorSpark {
                        x: mx - dx * 0.012 + self.rng.range(-1.5, 1.5),
                        y: my - dy * 0.012 + self.rng.range(-1.5, 1.5),
                        vx: self.rng.range(-14.0, 14.0),
                        vy: self.rng.range(-14.0, 14.0),
                        radius: if fb { self.rng.range(0.8, 1.7) } else { self.rng.range(0.55, 1.3) },
                        alpha: ma * 0.72,
                        life: 0.0,
                        max_life: self.rng.range(0.32, 0.78),
                        warm: fb && self.rng.next_f32() > 0.5,
                    });
                }
            }

            let m = &self.meteors[i];
            let head = Pos2::new(rect.left() + m.x, rect.top() + m.y);
            let tail = Pos2::new(head.x - m.length * 0.65, head.y - m.length * 0.75);

            // Multi-stop tapered gradient tail: #ffffff (0.0) -> accent (0.3) -> transparent (1.0)
            const SEGS: usize = 12;
            for s in 0..SEGS {
                let u0 = s as f32 / SEGS as f32;
                let u1 = (s + 1) as f32 / SEGS as f32;
                let um = (u0 + u1) * 0.5;
                let p0 = Pos2::new(head.x + (tail.x - head.x) * u0, head.y + (tail.y - head.y) * u0);
                let p1 = Pos2::new(head.x + (tail.x - head.x) * u1, head.y + (tail.y - head.y) * u1);
                let col_rgb = if um < 0.32 {
                    blend(Color32::WHITE, accent, um / 0.32)
                } else {
                    accent
                };
                let fade = (1.0 - um).powf(1.65);
                let seg_alpha = (m.alpha * fade * 230.0).clamp(0.0, 255.0) as u8;
                let seg_w = (m.thickness * (1.0 - um * 0.85)).max(0.45);
                if seg_alpha > 2 {
                    clipped.line_segment([p0, p1], Stroke::new(seg_w, with_alpha(col_rgb, seg_alpha)));
                }
            }

            // Soft luminous head halo + crisp white core
            let halo_a = (m.alpha * 64.0) as u8;
            let mid_a = (m.alpha * 145.0) as u8;
            let core_a = (m.alpha * 255.0) as u8;
            clipped.circle_filled(head, m.thickness * 3.4, with_alpha(accent, halo_a));
            clipped.circle_filled(head, m.thickness * 1.85, with_alpha(Color32::WHITE, mid_a));
            clipped.circle_filled(head, m.thickness * 1.1, with_alpha(Color32::WHITE, core_a));

            if m.y > h + 95.0 || m.x > w * 1.28 {
                if m.is_fireball {
                    self.meteors.remove(i);
                } else {
                    self.meteors[i] = Self::spawn_meteor(&mut self.rng, w, h, false);
                }
            }
        }

        // 4. Drifting fading sparks
        let mut si = self.sparks.len();
        while si > 0 {
            si -= 1;
            self.sparks[si].x += self.sparks[si].vx * dt;
            self.sparks[si].y += self.sparks[si].vy * dt;
            self.sparks[si].life += dt;
            let fade = 1.0 - (self.sparks[si].life / self.sparks[si].max_life);
            if fade <= 0.0 {
                self.sparks.remove(si);
                continue;
            }
            let sp = &self.sparks[si];
            let col = if sp.warm { Color32::WHITE } else { accent };
            let a = (sp.alpha * fade * 220.0).clamp(0.0, 255.0) as u8;
            clipped.circle_filled(Pos2::new(rect.left() + sp.x, rect.top() + sp.y), sp.radius, with_alpha(col, a));
        }
    }
}

static METEOR_STATE: Mutex<Option<MeteorShowerState>> = Mutex::new(None);

pub fn paint_animated_background(
    painter: &Painter,
    rect: Rect,
    anim: &str,
    liquid_glass: bool,
    art: Option<ArtPalette>,
    pal: &ThemePalette,
    t: f32,
) {
    if liquid_glass {
        let dom_rgb = art.map(|a| a.rgb).unwrap_or(Color32::from_rgb(120, 120, 255));
        let base_accent = art.map(|a| a.accent).unwrap_or(pal.highlight);
        let dark_tint = art.map(|a| a.dark).unwrap_or(pal.surface);
        paint_vertical_gradient(
            painter,
            rect,
            with_alpha(dark_tint, 175),
            with_alpha(pal.primary, 225),
        );
        let c1 = Pos2::new(
            rect.left() + rect.width() * (0.28 + 0.12 * (t * 0.25).sin()),
            rect.top() + rect.height() * (0.22 + 0.10 * (t * 0.31).cos()),
        );
        let c2 = Pos2::new(
            rect.right() - rect.width() * (0.24 + 0.12 * (t * 0.22).cos()),
            rect.bottom() - rect.height() * (0.20 + 0.12 * (t * 0.29).sin()),
        );
        for &(r_scale, alpha) in &[(0.45, 24), (0.30, 36), (0.18, 48)] {
            painter.circle_filled(c1, rect.width() * r_scale, with_alpha(dom_rgb, alpha));
            painter.circle_filled(c2, rect.width() * r_scale, with_alpha(base_accent, alpha));
        }
    }

    match anim {
        "gradient" => {
            let phase = (t * 0.35).sin() * 0.5 + 0.5;
            let top = Color32::from_rgba_unmultiplied(
                (pal.highlight.r() as f32 * (0.15 + 0.12 * phase)) as u8,
                (pal.highlight.g() as f32 * (0.12 + 0.14 * (1.0 - phase))) as u8,
                (pal.highlight.b() as f32 * 0.28) as u8,
                60,
            );
            paint_vertical_gradient(painter, rect, top, Color32::TRANSPARENT);
        }
        "orbs" => {
            for idx in 0..5 {
                let f = idx as f32;
                let cx = rect.left()
                    + rect.width() * ((0.18 + 0.19 * f + 0.08 * (t * (0.22 + 0.05 * f) + f).sin()) % 1.0);
                let cy = rect.top()
                    + rect.height() * ((0.20 + 0.21 * f + 0.09 * (t * (0.18 + 0.04 * f) + f * 1.7).cos()) % 1.0);
                let r = 90.0 + (idx as f32) * 28.0;
                painter.circle_filled(Pos2::new(cx, cy), r, with_alpha(pal.highlight, 18));
                painter.circle_filled(Pos2::new(cx, cy), r * 0.55, with_alpha(pal.highlight, 22));
            }
        }
        "stars" => {
            for i in 0..42 {
                let h = ((i as u32).wrapping_mul(2654435761)) as f32 / u32::MAX as f32;
                let h2 = ((i as u32).wrapping_mul(2246822519)) as f32 / u32::MAX as f32;
                let x = rect.left() + rect.width() * h;
                let y = rect.top() + rect.height() * ((h2 + t * (0.01 + 0.02 * (i % 3) as f32)) % 1.0);
                let twinkle = ((t * 2.1 + i as f32).sin() * 0.5 + 0.5) * 140.0 + 40.0;
                painter.circle_filled(
                    Pos2::new(x, y),
                    1.0 + (i % 3) as f32 * 0.55,
                    with_alpha(Color32::WHITE, twinkle as u8),
                );
            }
        }
        "aurora" => {
            // Layered drifting violet & sky-blue aurora glows matching AnimatedBackground.tsx
            let clipped = painter.with_clip_rect(rect);
            let violet = Color32::from_rgb(192, 132, 252);
            let sky = Color32::from_rgb(56, 189, 248);
            let w = rect.width().max(320.0);
            let h = rect.height().max(240.0);
            let o1 = Pos2::new(
                rect.left() + w * (0.28 + 0.14 * (t * 0.21).sin()),
                rect.top() + h * (0.18 + 0.08 * (t * 0.17).cos()),
            );
            let o2 = Pos2::new(
                rect.left() + w * (0.74 + 0.13 * (t * 0.18 + 1.4).cos()),
                rect.top() + h * (0.26 + 0.10 * (t * 0.23 + 0.8).sin()),
            );
            let o3 = Pos2::new(
                rect.left() + w * (0.50 + 0.18 * (t * 0.15 + 2.6).sin()),
                rect.top() + h * (0.12 + 0.06 * (t * 0.20).sin()),
            );
            let base_r = w.max(h) * 0.42;
            for &(scale, alpha) in &[(1.0_f32, 10u8), (0.76, 14), (0.52, 18), (0.32, 20)] {
                clipped.circle_filled(o1, base_r * scale, with_alpha(violet, alpha));
                clipped.circle_filled(o2, base_r * scale * 0.95, with_alpha(sky, alpha));
                clipped.circle_filled(o3, base_r * scale * 0.72, with_alpha(pal.highlight, alpha / 2 + 4));
            }
            for band in 0..2 {
                let y_base = rect.top() + h * (0.22 + band as f32 * 0.16);
                let col = if band == 0 { violet } else { sky };
                let pts: Vec<Pos2> = (0..=18)
                    .map(|step| {
                        let fx = step as f32 / 18.0;
                        let wave = (fx * 4.2 + t * (0.32 + band as f32 * 0.11) + band as f32 * 1.9).sin();
                        Pos2::new(rect.left() + fx * w, y_base + wave * 26.0)
                    })
                    .collect();
                clipped.add(PathShape::line(pts, Stroke::new(42.0_f32, with_alpha(col, 14))));
            }
        }
        "meteors" => {
            let mut guard = METEOR_STATE.lock().unwrap();
            let state = guard.get_or_insert_with(|| MeteorShowerState::new(rect.width(), rect.height(), t));
            state.step_and_paint(painter, rect, pal.highlight, t);
        }
        "particles" => {
            for i in 0..54 {
                let h = ((i as u32).wrapping_mul(2654435761)) as f32 / u32::MAX as f32;
                let h2 = ((i as u32).wrapping_mul(2246822519)) as f32 / u32::MAX as f32;
                let drift_x = (t * (0.04 + h * 0.05) + i as f32).sin() * 24.0;
                let x = rect.left() + rect.width() * h + drift_x;
                let y = rect.top() + rect.height() * ((1.0 + h2 - t * (0.015 + 0.02 * (i % 4) as f32) % 1.0) % 1.0);
                let pulse = ((t * 1.4 + i as f32).sin() * 0.5 + 0.5) * 85.0 + 30.0;
                let r = 1.4 + (i % 4) as f32 * 0.9;
                painter.circle_filled(Pos2::new(x, y), r, with_alpha(pal.highlight, pulse as u8));
            }
        }
        "matrix" => {
            // Falling green monospace hex columns matching AnimatedBackground.tsx Matrix Rain
            const HEX: &[u8] = b"0123456789ABCDEF";
            let clipped = painter.with_clip_rect(rect);
            let step_x = 22.0_f32;
            let step_y = 16.0_f32;
            let cols = ((rect.width() / step_x) as usize).clamp(14, 64);
            let rows = ((rect.height() / step_y) as usize).max(12);
            let font = egui::FontId::monospace(12.5);
            let tick = (t * 6.5) as u32;
            for c in 0..cols {
                let h = ((c as u32).wrapping_mul(2654435761)) as f32 / u32::MAX as f32;
                let h2 = ((c as u32).wrapping_mul(2246822519)) as f32 / u32::MAX as f32;
                let speed = 5.5 + h * 7.5; // rows per second
                let cycle = (rows + 14) as f32;
                let head_row = ((t * speed + h2 * cycle) % cycle) as i32;
                let x = rect.left() + (c as f32 + 0.5) * (rect.width() / cols as f32);
                let tail_len = 9 + (c % 5) as i32;
                for seg in 0..tail_len {
                    let row = head_row - seg;
                    if row < 0 || row as usize >= rows {
                        continue;
                    }
                    let y = rect.top() + (row as f32 + 0.5) * step_y;
                    let glyph_hash = (c as u32)
                        .wrapping_mul(73856093)
                        ^ (row as u32).wrapping_mul(19349663)
                        ^ ((tick + (c as u32 % 5)) / 3).wrapping_mul(83492791);
                    let ch = HEX[(glyph_hash as usize) & 15] as char;
                    let mut buf = [0u8; 4];
                    let s = ch.encode_utf8(&mut buf);
                    let fade = 1.0 - (seg as f32 / tail_len as f32);
                    let col = if seg == 0 {
                        Color32::from_rgba_unmultiplied(210, 255, 224, 215)
                    } else if seg == 1 {
                        Color32::from_rgba_unmultiplied(74, 222, 128, 175)
                    } else {
                        Color32::from_rgba_unmultiplied(34, 197, 94, (fade * 125.0) as u8)
                    };
                    clipped.text(Pos2::new(x, y), egui::Align2::CENTER_CENTER, s, font.clone(), col);
                }
            }
        }
        "rain" => {
            for i in 0..48 {
                let h = ((i as u32).wrapping_mul(2654435761)) as f32 / u32::MAX as f32;
                let h2 = ((i as u32).wrapping_mul(2246822519)) as f32 / u32::MAX as f32;
                let speed = 0.75 + (i % 4) as f32 * 0.22;
                let yf = (t * speed + h2 * 3.0) % 1.08;
                let x = rect.left() + rect.width() * h;
                let y = rect.top() + rect.height() * yf;
                let len = 14.0 + (i % 3) as f32 * 7.0;
                painter.line_segment(
                    [Pos2::new(x, y), Pos2::new(x - 3.0, y + len)],
                    Stroke::new(1.1_f32, with_alpha(pal.highlight, 68)),
                );
            }
        }
        "fireflies" => {
            let clipped = painter.with_clip_rect(rect);
            let w = rect.width().max(320.0);
            let h = rect.height().max(240.0);
            for i in 0..32 {
                let h1 = ((i as u32).wrapping_mul(2654435761)) as f32 / u32::MAX as f32;
                let h2 = ((i as u32).wrapping_mul(2246822519)) as f32 / u32::MAX as f32;
                let fi = i as f32;
                let cx = rect.left() + w * ((h1 + 0.06 * (t * (0.38 + h2 * 0.25) + fi).sin()).rem_euclid(1.0));
                let cy = rect.top() + h * ((h2 + 0.06 * (t * (0.31 + h1 * 0.22) + fi * 1.4).cos()).rem_euclid(1.0));
                let glow = ((t * (1.8 + h1 * 1.2) + fi * 1.7).sin() * 0.5 + 0.5).clamp(0.15, 1.0);
                let col = if i % 3 == 0 {
                    Color32::from_rgb(253, 230, 138)
                } else {
                    pal.highlight
                };
                clipped.circle_filled(Pos2::new(cx, cy), 12.0 + glow * 8.0, with_alpha(col, (glow * 28.0) as u8));
                clipped.circle_filled(Pos2::new(cx, cy), 2.2 + glow * 1.1, with_alpha(Color32::WHITE, (glow * 210.0) as u8));
            }
        }
        "waves" => {
            let clipped = painter.with_clip_rect(rect);
            let w = rect.width().max(320.0);
            let h = rect.height().max(240.0);
            for band in 0..3 {
                let bf = band as f32;
                let y_base = rect.top() + h * (0.64 + bf * 0.11);
                let amp = 20.0 + bf * 10.0;
                let freq = 3.2 + bf * 1.2;
                let pts: Vec<Pos2> = (0..=28)
                    .map(|step| {
                        let fx = step as f32 / 28.0;
                        let wave = (fx * freq * std::f32::consts::TAU * 0.3 + t * (0.9 + bf * 0.22) + bf * 1.4).sin();
                        Pos2::new(rect.left() + fx * w, y_base + wave * amp)
                    })
                    .collect();
                let col = if band == 1 {
                    Color32::from_rgb(56, 189, 248)
                } else {
                    pal.highlight
                };
                clipped.add(PathShape::line(pts, Stroke::new(14.0_f32 - bf * 2.5, with_alpha(col, 32 - band as u8 * 6))));
            }
        }
        "pulse" => {
            let clipped = painter.with_clip_rect(rect);
            let center = rect.center();
            let max_r = rect.width().hypot(rect.height()) * 0.56;
            for i in 0..4 {
                let prog = (t * 0.22 + i as f32 * 0.25).fract();
                let r = 24.0 + prog * max_r;
                let alpha = ((1.0 - prog) * 58.0) as u8;
                clipped.circle_stroke(center, r, Stroke::new(2.0_f32, with_alpha(pal.highlight, alpha)));
            }
        }
        _ => {}
    }
}

pub fn paint_playlist_hero_backdrop(painter: &Painter, rect: Rect) {
    // Signature magenta -> purple -> dark vertical gradient matching PlaylistHero.tsx
    let mut mesh = Mesh::default();
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.left_top(),
        uv: egui::epaint::WHITE_UV,
        color: Color32::from_rgb(106, 60, 196),
    });
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.right_top(),
        uv: egui::epaint::WHITE_UV,
        color: Color32::from_rgb(186, 48, 152),
    });
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.right_bottom(),
        uv: egui::epaint::WHITE_UV,
        color: Color32::from_rgb(12, 8, 14),
    });
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.left_bottom(),
        uv: egui::epaint::WHITE_UV,
        color: Color32::from_rgb(12, 8, 14),
    });
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(mesh);

    painter.circle_filled(
        Pos2::new(rect.right() - rect.width() * 0.18, rect.bottom() - rect.height() * 0.25),
        rect.height() * 0.55,
        Color32::from_rgba_unmultiplied(228, 80, 90, 85),
    );
    paint_vertical_gradient(
        painter,
        Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - 46.0), rect.right_bottom()),
        Color32::TRANSPARENT,
        Color32::BLACK,
    );

    // Beamed eighth note silhouette matching PlaylistHero.tsx SVG
    let c = rect.center();
    let s = (rect.height() * 0.44).clamp(44.0, 96.0);
    let col = Color32::from_white_alpha(235);
    let left_head = Pos2::new(c.x - s * 0.30, c.y + s * 0.34);
    let right_head = Pos2::new(c.x + s * 0.28, c.y + s * 0.20);
    painter.circle_filled(left_head, s * 0.16, col);
    painter.circle_filled(right_head, s * 0.16, col);
    let stem_w = s * 0.11;
    let l_top = Pos2::new(left_head.x + s * 0.10, c.y - s * 0.36);
    let r_top = Pos2::new(right_head.x + s * 0.10, c.y - s * 0.48);
    painter.line_segment([left_head + Vec2::new(s * 0.10, 0.0), l_top], Stroke::new(stem_w, col));
    painter.line_segment([right_head + Vec2::new(s * 0.10, 0.0), r_top], Stroke::new(stem_w, col));
    painter.line_segment([l_top, r_top], Stroke::new(s * 0.16, col));
}

pub fn paint_strip_visualizer(
    painter: &Painter,
    rect: Rect,
    mode: &str,
    spectrum: &[f32; 32],
    wave: &[f32; 32],
    accent: Color32,
) {
    if mode == "wave" {
        let mid_y = rect.center().y;
        let amp = rect.height() * 0.44;
        // Smooth interpolated 63-point waveform matching AudioVisualizer.tsx quadratic curve + glow
        let total = 63usize;
        let mut pts = Vec::with_capacity(total);
        for s in 0..total {
            let t = s as f32 / (total - 1) as f32;
            let fidx = t * 31.0;
            let i0 = (fidx.floor() as usize).min(31);
            let i1 = (i0 + 1).min(31);
            let frac = fidx - i0 as f32;
            let sample = wave[i0] * (1.0 - frac) + wave[i1] * frac;
            // Subtle window taper at left/right edges so wave floats cleanly
            let edge = (t * std::f32::consts::PI).sin().powf(0.45);
            let x = rect.left() + t * rect.width();
            let y = mid_y + sample * amp * edge;
            pts.push(Pos2::new(x, y));
        }
        // Soft outer glow halo + bright inner core
        painter.add(PathShape::line(pts.clone(), Stroke::new(7.0_f32, with_alpha(accent, 42))));
        painter.add(PathShape::line(pts.clone(), Stroke::new(3.8_f32, with_alpha(accent, 115))));
        painter.add(PathShape::line(
            pts,
            Stroke::new(2.0_f32, with_alpha(blend(accent, Color32::WHITE, 0.25), 245)),
        ));
    } else if mode == "mirror" {
        let count = 32usize;
        let half = count as f32 * 0.5;
        let gap = 3.0_f32;
        let bar_w = ((rect.width() - gap * (count - 1) as f32) / count as f32).max(2.5);
        let radius = ((bar_w * 0.5).ceil() as u8).max(2);
        let mid_y = rect.center().y;
        let max_h = (rect.height() - 6.0).max(8.0);
        for i in 0..count {
            let dist = ((i as f32 + 0.5) - half).abs() / half;
            let bin = ((dist * 24.0).floor() as usize).min(31);
            let v = spectrum[bin].clamp(0.0, 1.0);
            let h = (4.0 + v * (max_h - 6.0)).clamp(4.0, max_h);
            let x = rect.left() + i as f32 * (bar_w + gap);
            let r = Rect::from_min_max(
                Pos2::new(x, mid_y - h * 0.5),
                Pos2::new(x + bar_w, mid_y + h * 0.5),
            );
            let bar_col = blend(accent, Color32::WHITE, v * 0.22);
            let alpha = ((0.42 + v * 0.58) * 255.0).clamp(100.0, 255.0) as u8;
            painter.rect_filled(r, CornerRadius::same(radius), with_alpha(bar_col, alpha));
            // Mirrored peak tips
            let cap_y_top = (r.top() - 3.5).max(rect.top());
            let cap_y_bot = (r.bottom() + 1.5).min(rect.bottom() - 2.0);
            painter.rect_filled(
                Rect::from_min_size(Pos2::new(x, cap_y_top), Vec2::new(bar_w, 2.0)),
                CornerRadius::same(1),
                with_alpha(Color32::WHITE, 210),
            );
            painter.rect_filled(
                Rect::from_min_size(Pos2::new(x, cap_y_bot), Vec2::new(bar_w, 2.0)),
                CornerRadius::same(1),
                with_alpha(Color32::WHITE, 210),
            );
        }
    } else if mode == "pulse" {
        let energy: f32 = spectrum.iter().take(12).sum::<f32>() / 12.0;
        let e = energy.clamp(0.0, 1.0);
        let c = rect.center();
        for layer in 0..4 {
            let frac = (layer + 1) as f32 / 4.0;
            let rx = rect.width() * (0.14 + frac * (0.28 + e * 0.14));
            let ry = (rect.height() * 0.42 * (0.3 + e * 0.7) * (1.0 - layer as f32 * 0.14)).max(2.0);
            let alpha = ((0.55 - layer as f32 * 0.1) * (0.35 + e * 0.65) * 255.0) as u8;
            let rr = Rect::from_center_size(c, Vec2::new(rx * 2.0, ry * 2.0));
            painter.rect_stroke(
                rr,
                CornerRadius::same((ry as u8).max(4)),
                Stroke::new((2.4 - layer as f32 * 0.35).max(1.0), with_alpha(accent, alpha)),
                egui::StrokeKind::Inside,
            );
        }
    } else if mode == "bars" {
        // 32 rounded pill bars mirrored symmetrically from center (low bass in center, highs outward)
        // matching AudioVisualizer.tsx bars mode
        let count = 32usize;
        let half = count as f32 * 0.5;
        let gap = 3.0_f32;
        let bar_w = ((rect.width() - gap * (count - 1) as f32) / count as f32).max(2.5);
        let radius = ((bar_w * 0.5).ceil() as u8).max(2);
        let mid_y = rect.center().y;
        let max_h = (rect.height() - 4.0).max(6.0);
        for i in 0..count {
            let dist = ((i as f32 + 0.5) - half).abs() / half; // 0.0 at center -> 1.0 at edges
            let bin = ((dist * 24.0).floor() as usize).min(31);
            let v = spectrum[bin].clamp(0.0, 1.0);
            let h = (4.0 + v * (max_h - 4.0)).clamp(4.0, max_h);
            let x = rect.left() + i as f32 * (bar_w + gap);
            let r = Rect::from_min_max(
                Pos2::new(x, mid_y - h * 0.5),
                Pos2::new(x + bar_w, mid_y + h * 0.5),
            );
            // Soft outer glow behind energetic bars
            if v > 0.12 {
                let glow_alpha = ((v * 68.0).clamp(12.0, 72.0)) as u8;
                painter.rect_filled(
                    r.expand2(Vec2::new(1.8, 2.2)),
                    CornerRadius::same(radius.saturating_add(2)),
                    with_alpha(accent, glow_alpha),
                );
            }
            let core_alpha = ((0.35 + v * 0.65) * 255.0).clamp(90.0, 255.0) as u8;
            let bar_col = blend(accent, Color32::WHITE, v * 0.18);
            painter.rect_filled(r, CornerRadius::same(radius), with_alpha(bar_col, core_alpha));
        }
    }
}

pub fn paint_ring_visualizer(
    painter: &Painter,
    center: Pos2,
    base_radius: f32,
    spectrum: &[f32; 32],
    accent: Color32,
) {
    // 72 radiating rounded bars symmetrically mirrored around the cover art (AudioVisualizer.tsx ring mode)
    let count = 72usize;
    let half = count / 2;
    let glow_col_base = with_alpha(accent, 48);
    for i in 0..count {
        let mirror = if i < half { i } else { count - 1 - i };
        let idx = (mirror * 26 / half).min(31);
        let v = spectrum[idx].clamp(0.0, 1.0);
        let len = 4.0 + v * (base_radius * 0.30).clamp(16.0, 44.0);
        let ang = (i as f32 / count as f32) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        let (sa, ca) = ang.sin_cos();
        let p0 = center + Vec2::new(ca * (base_radius + 4.5), sa * (base_radius + 4.5));
        let p1 = center + Vec2::new(ca * (base_radius + 4.5 + len), sa * (base_radius + 4.5 + len));
        if v > 0.15 {
            painter.line_segment([p0, p1], Stroke::new(5.4_f32, glow_col_base));
        }
        let core_alpha = ((0.38 + v * 0.62) * 255.0).clamp(95.0, 255.0) as u8;
        let col = with_alpha(blend(accent, Color32::WHITE, v * 0.2), core_alpha);
        painter.line_segment([p0, p1], Stroke::new(2.6_f32, col));
        painter.circle_filled(p1, 1.3, col);
    }
}

pub fn paint_orbit_visualizer(
    painter: &Painter,
    center: Pos2,
    base_radius: f32,
    spectrum: &[f32; 32],
    accent: Color32,
    phase: f32,
) {
    let bass = ((spectrum[0] + spectrum[1]) * 0.5).clamp(0.0, 1.0);
    painter.circle_stroke(
        center,
        base_radius + 6.0 + bass * 8.0,
        Stroke::new(1.5_f32, with_alpha(accent, (55.0 + bass * 65.0) as u8)),
    );
    let count = 24usize;
    for i in 0..count {
        let idx = (i * 24 / count).min(31);
        let v = spectrum[idx].clamp(0.0, 1.0);
        let ang = phase + (i as f32 / count as f32) * std::f32::consts::TAU;
        let (sa, ca) = ang.sin_cos();
        let orbit_r = base_radius + 8.0 + v * (base_radius * 0.28).clamp(12.0, 38.0);
        let pos = center + Vec2::new(ca * orbit_r, sa * orbit_r);
        let rad = 2.2 + v * 5.0;
        let alpha = ((0.45 + v * 0.55) * 255.0) as u8;
        if v > 0.18 {
            painter.circle_filled(pos, rad + 2.5, with_alpha(accent, 48));
        }
        painter.circle_filled(pos, rad, with_alpha(blend(accent, Color32::WHITE, v * 0.25), alpha));
    }
}

pub fn run_win_open_audio_files() -> Vec<PathBuf> {
    let script = r#"
Add-Type -AssemblyName System.Windows.Forms
$d = New-Object System.Windows.Forms.OpenFileDialog
$d.Title = 'Add Local Audio Files'
$d.Multiselect = $true
$d.Filter = 'Audio Files|*.mp3;*.flac;*.wav;*.ogg;*.m4a;*.aac|All Files|*.*'
if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {
  $d.FileNames | ForEach-Object { Write-Output $_ }
}
"#;
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-STA", "-Command", script])
        .output();
    let Ok(out) = out else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect()
}

pub fn run_win_save_json_dialog() -> Option<PathBuf> {
    let script = r#"
Add-Type -AssemblyName System.Windows.Forms
$d = New-Object System.Windows.Forms.SaveFileDialog
$d.Title = 'Export FRF Music Backup'
$d.Filter = 'JSON Backup|*.json'
$d.FileName = 'frf-music-backup.json'
if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {
  Write-Output $d.FileName
}
"#;
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-STA", "-Command", script])
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(PathBuf::from(s)) }
}

pub fn run_win_open_json_dialog() -> Option<PathBuf> {
    let script = r#"
Add-Type -AssemblyName System.Windows.Forms
$d = New-Object System.Windows.Forms.OpenFileDialog
$d.Title = 'Import FRF Music Backup'
$d.Filter = 'JSON Backup|*.json|All Files|*.*'
if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {
  Write-Output $d.FileName
}
"#;
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-STA", "-Command", script])
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(PathBuf::from(s)) }
}

pub fn run_win_open_image_dialog(title: &str) -> Option<PathBuf> {
    let safe = title.replace('\'', "");
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms\n\
         $d = New-Object System.Windows.Forms.OpenFileDialog\n\
         $d.Title = '{safe}'\n\
         $d.Filter = 'Images|*.png;*.jpg;*.jpeg;*.webp|All Files|*.*'\n\
         if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ Write-Output $d.FileName }}"
    );
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-STA", "-Command", &script])
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(PathBuf::from(s)) }
}

pub fn run_win_open_import_text_dialog() -> Option<PathBuf> {
    let script = r#"
Add-Type -AssemblyName System.Windows.Forms
$d = New-Object System.Windows.Forms.OpenFileDialog
$d.Title = 'Choose CSV or Song List File'
$d.Filter = 'Playlist Files|*.csv;*.txt;*.json|All Files|*.*'
if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {
  Write-Output $d.FileName
}
"#;
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-STA", "-Command", script])
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(PathBuf::from(s)) }
}

fn run_win_save_file_dialog(title: &str, filter: &str, default_name: &str) -> Option<PathBuf> {
    let safe_title = title.replace('\'', "");
    let safe_filter = filter.replace('\'', "");
    let safe_name = default_name.replace('\'', "");
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms\n\
         $d = New-Object System.Windows.Forms.SaveFileDialog\n\
         $d.Title = '{safe_title}'\n\
         $d.Filter = '{safe_filter}'\n\
         $d.FileName = '{safe_name}'\n\
         if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ Write-Output $d.FileName }}"
    );
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-STA", "-Command", &script])
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(PathBuf::from(s)) }
}

pub fn run_win_save_png_dialog(default_name: &str) -> Option<PathBuf> {
    run_win_save_file_dialog("Save Lyric Card", "PNG Image|*.png", default_name)
}

pub fn run_win_save_csv_dialog(default_name: &str) -> Option<PathBuf> {
    run_win_save_file_dialog("Export Playlist CSV", "CSV File|*.csv", default_name)
}

pub fn run_win_save_m3u_dialog(default_name: &str) -> Option<PathBuf> {
    run_win_save_file_dialog("Export Playlist M3U", "M3U Playlist|*.m3u;*.m3u8", default_name)
}

pub fn run_win_open_lyrics_dialog() -> Option<PathBuf> {
    let script = r#"
Add-Type -AssemblyName System.Windows.Forms
$d = New-Object System.Windows.Forms.OpenFileDialog
$d.Title = 'Load Lyrics File (.lrc / .txt)'
$d.Filter = 'Lyrics Files|*.lrc;*.txt|All Files|*.*'
if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {
  Write-Output $d.FileName
}
"#;
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-STA", "-Command", script])
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(PathBuf::from(s)) }
}

pub fn run_win_open_folder_dialog(title: &str) -> Option<PathBuf> {
    let safe = title.replace('\'', "");
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms\n\
         $d = New-Object System.Windows.Forms.FolderBrowserDialog\n\
         $d.Description = '{safe}'\n\
         $d.ShowNewFolderButton = $false\n\
         if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ Write-Output $d.SelectedPath }}"
    );
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-STA", "-Command", &script])
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(PathBuf::from(s)) }
}

pub fn is_supported_audio_path(path: &std::path::Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "mp3" | "flac" | "wav" | "ogg" | "m4a" | "aac" | "opus" | "wma"
    )
}

pub fn collect_audio_files_recursive(paths: &[PathBuf]) -> Vec<PathBuf> {
    const MAX_FILES: usize = 500;
    const MAX_DEPTH: usize = 6;
    fn walk(dir: &std::path::Path, depth: usize, out: &mut Vec<PathBuf>) {
        if depth > MAX_DEPTH || out.len() >= MAX_FILES {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if out.len() >= MAX_FILES {
                break;
            }
            if p.is_dir() {
                walk(&p, depth + 1, out);
            } else if p.is_file() && is_supported_audio_path(&p) {
                out.push(p);
            }
        }
    }

    let mut out = Vec::new();
    for p in paths {
        if out.len() >= MAX_FILES {
            break;
        }
        if p.is_dir() {
            walk(p, 0, &mut out);
        } else if p.is_file() && is_supported_audio_path(p) {
            out.push(p.clone());
        }
    }
    out
}

pub fn open_folder_in_explorer(path: &std::path::Path) {
    let _ = std::fs::create_dir_all(path);
    let _ = std::process::Command::new("explorer").arg(path).spawn();
}

pub fn reveal_file_in_explorer(path: &std::path::Path) {
    if path.is_file() {
        let arg = format!("/select,{}", path.display());
        let _ = std::process::Command::new("explorer").arg(arg).spawn();
    } else if let Some(parent) = path.parent() {
        open_folder_in_explorer(parent);
    }
}
