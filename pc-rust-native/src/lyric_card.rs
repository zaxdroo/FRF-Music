use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use image::{imageops::FilterType, Rgba, RgbaImage};
use std::path::Path;

#[derive(Clone)]
pub struct LyricCardInput {
    pub title: String,
    pub artist: String,
    pub cover_url: Option<String>,
    pub before: Vec<String>,
    pub line: String,
    pub after: Vec<String>,
}

const W: u32 = 720;
const H: u32 = 900;

fn load_font() -> Option<FontRef<'static>> {
    static FONT_BYTES: std::sync::OnceLock<Option<Vec<u8>>> = std::sync::OnceLock::new();
    let bytes = FONT_BYTES.get_or_init(|| {
        for p in [
            "/system/fonts/Roboto-Bold.ttf",
            "/system/fonts/Roboto-Regular.ttf",
            "/system/fonts/DroidSans.ttf",
            "C:\\Windows\\Fonts\\segoeuib.ttf",
            "C:\\Windows\\Fonts\\segoeui.ttf",
            "C:\\Windows\\Fonts\\arial.ttf",
        ] {
            if let Ok(b) = std::fs::read(p) {
                return Some(b);
            }
        }
        None
    });
    bytes.as_deref().and_then(|b| FontRef::try_from_slice(b).ok())
}

fn measure_text(font: &FontRef<'_>, scale: PxScale, text: &str) -> f32 {
    let scaled = font.as_scaled(scale);
    let mut w = 0.0f32;
    let mut prev = None;
    for ch in text.chars() {
        let g = scaled.glyph_id(ch);
        if let Some(p) = prev {
            w += scaled.kern(p, g);
        }
        w += scaled.h_advance(g);
        prev = Some(g);
    }
    w
}

fn wrap_lines(font: &FontRef<'_>, scale: PxScale, text: &str, max_w: f32) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let cand = if cur.is_empty() {
            word.to_string()
        } else {
            format!("{cur} {word}")
        };
        if !cur.is_empty() && measure_text(font, scale, &cand) > max_w {
            out.push(cur);
            cur = word.to_string();
        } else {
            cur = cand;
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn blend_pixel(dst: &mut Rgba<u8>, r: u8, g: u8, b: u8, a: f32) {
    if a <= 0.001 {
        return;
    }
    let inv = 1.0 - a;
    dst[0] = (dst[0] as f32 * inv + r as f32 * a).clamp(0.0, 255.0) as u8;
    dst[1] = (dst[1] as f32 * inv + g as f32 * a).clamp(0.0, 255.0) as u8;
    dst[2] = (dst[2] as f32 * inv + b as f32 * a).clamp(0.0, 255.0) as u8;
    dst[3] = 255;
}

fn draw_text(
    img: &mut RgbaImage,
    font: &FontRef<'_>,
    scale: PxScale,
    x: f32,
    baseline_y: f32,
    text: &str,
    color: [u8; 4],
) {
    let scaled = font.as_scaled(scale);
    let mut pen_x = x;
    let mut prev = None;
    for ch in text.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(p) = prev {
            pen_x += scaled.kern(p, gid);
        }
        let g = gid.with_scale_and_position(scale, ab_glyph::point(pen_x, baseline_y));
        if let Some(outlined) = font.outline_glyph(g) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, cov| {
                let px = bounds.min.x as i32 + gx as i32;
                let py = bounds.min.y as i32 + gy as i32;
                if px >= 0 && py >= 0 && (px as u32) < img.width() && (py as u32) < img.height() {
                    let a = (color[3] as f32 / 255.0) * cov;
                    let pix = img.get_pixel_mut(px as u32, py as u32);
                    blend_pixel(pix, color[0], color[1], color[2], a);
                }
            });
        }
        pen_x += scaled.h_advance(gid);
        prev = Some(gid);
    }
}

pub fn render_lyric_card_rgba(
    input: &LyricCardInput,
    cover_bytes: Option<&[u8]>,
) -> Result<RgbaImage, String> {
    let font = load_font().ok_or_else(|| "System UI font not available".to_string())?;
    let mut canvas = RgbaImage::new(W, H);

    let decoded_cover = cover_bytes.and_then(|b| image::load_from_memory(b).ok());

    // Background gradient (#2b1b4a -> #0c0c14)
    for y in 0..H {
        for x in 0..W {
            let t = ((x as f32 / W as f32) + (y as f32 / H as f32)) * 0.5;
            let r = (43.0 * (1.0 - t) + 12.0 * t) as u8;
            let g = (27.0 * (1.0 - t) + 12.0 * t) as u8;
            let b = (74.0 * (1.0 - t) + 20.0 * t) as u8;
            canvas.put_pixel(x, y, Rgba([r, g, b, 255]));
        }
    }

    // Blurred darkened album art background if available
    if let Some(ref cov) = decoded_cover {
        let small = cov.resize_to_fill(96, 120, FilterType::Triangle);
        let blurred = small.blur(6.0);
        let stretched = blurred.resize_exact(W, H, FilterType::Triangle).to_rgba8();
        for y in 0..H {
            for x in 0..W {
                let s = stretched.get_pixel(x, y);
                let pix = canvas.get_pixel_mut(x, y);
                blend_pixel(pix, s[0], s[1], s[2], 0.42);
                blend_pixel(pix, 0, 0, 0, 0.36);
            }
        }
    }

    let pad = 60.0f32;
    let max_w = W as f32 - pad * 2.0;

    // Layout text blocks centered in upper 660px
    struct Block {
        lines: Vec<String>,
        size: f32,
        alpha: u8,
    }
    let mut blocks = Vec::new();
    for b in &input.before {
        let sc = PxScale::from(28.0);
        blocks.push(Block {
            lines: wrap_lines(&font, sc, b, max_w),
            size: 28.0,
            alpha: 120,
        });
    }
    {
        let sc = PxScale::from(48.0);
        blocks.push(Block {
            lines: wrap_lines(&font, sc, &input.line, max_w),
            size: 48.0,
            alpha: 255,
        });
    }
    for a in &input.after {
        let sc = PxScale::from(28.0);
        blocks.push(Block {
            lines: wrap_lines(&font, sc, a, max_w),
            size: 28.0,
            alpha: 120,
        });
    }

    let gap = 18.0f32;
    let total_h: f32 = blocks
        .iter()
        .map(|b| b.lines.len() as f32 * b.size * 1.25 + gap)
        .sum();
    let mut y = ((640.0 - total_h) * 0.5).max(80.0);
    for b in blocks {
        let sc = PxScale::from(b.size);
        for l in b.lines {
            y += b.size * 1.25;
            draw_text(&mut canvas, &font, sc, pad, y, &l, [255, 255, 255, b.alpha]);
        }
        y += gap;
    }

    // Footer divider line
    let div_y = 708u32;
    for x in (pad as u32)..(W - pad as u32) {
        let pix = canvas.get_pixel_mut(x, div_y);
        blend_pixel(pix, 255, 255, 255, 0.16);
    }

    // Footer cover thumbnail
    let thumb_size = 96u32;
    let foot_x = pad as u32;
    let foot_y = 740u32;
    if let Some(ref cov) = decoded_cover {
        let thumb = cov
            .resize_to_fill(thumb_size, thumb_size, FilterType::Lanczos3)
            .to_rgba8();
        let rad = 14.0f32;
        for dy in 0..thumb_size {
            for dx in 0..thumb_size {
                let cx = if dx < 14 {
                    14.0 - dx as f32
                } else if dx >= thumb_size - 14 {
                    dx as f32 - (thumb_size as f32 - 15.0)
                } else {
                    0.0
                };
                let cy = if dy < 14 {
                    14.0 - dy as f32
                } else if dy >= thumb_size - 14 {
                    dy as f32 - (thumb_size as f32 - 15.0)
                } else {
                    0.0
                };
                if cx * cx + cy * cy <= rad * rad {
                    let s = thumb.get_pixel(dx, dy);
                    canvas.put_pixel(foot_x + dx, foot_y + dy, *s);
                }
            }
        }
    }

    let text_x = (foot_x + thumb_size + 22) as f32;
    let title_str: String = input.title.chars().take(34).collect();
    let artist_str: String = input.artist.chars().take(38).collect();
    draw_text(&mut canvas, &font, PxScale::from(28.0), text_x, 782.0, &title_str, [255, 255, 255, 255]);
    draw_text(&mut canvas, &font, PxScale::from(22.0), text_x, 814.0, &artist_str, [215, 215, 225, 210]);
    draw_text(&mut canvas, &font, PxScale::from(15.0), text_x, 842.0, "FRF Music", [255, 255, 255, 130]);

    Ok(canvas)
}

pub fn save_rgba_png(img: &RgbaImage, path: &Path) -> Result<(), String> {
    img.save(path).map_err(|e| format!("Failed saving PNG: {e}"))
}
